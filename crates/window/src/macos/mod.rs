//! La ventana en macOS: `NSWindow`, una vista propia y el bucle de sucesos.
//!
//! Hay dos caminos para los sucesos. Los del ratón se leen en el bucle, tal como los da `NSApplication`. Los del teclado
//! llegan a la vista, porque el texto compuesto (acentos, japonés) solo existe tras pasar por el sistema de entrada, que
//! habla con la vista a través del protocolo `NSTextInputClient`.
//!
//! Todo vive en el hilo principal. El estado compartido con las funciones que llama AppKit está en una variable local al
//! hilo ([`STATE`]), así que no hace falta guardar punteros dentro de los objetos de Objective-C.

mod layers;
mod memory;
mod objc;
mod pulse;
mod surface;
mod view;

use std::cell::{Cell, OnceCell, RefCell};
use std::collections::VecDeque;
use std::ffi::{CString, c_char, c_int, c_void};
use std::path::{Path, PathBuf};
use std::ptr::null;
use std::rc::Rc;
use std::time::{Instant, SystemTime, UNIX_EPOCH};

use self::layers::Layers;
use self::objc::{
    CgPoint, CgRect, CgSize, Id, NIL, Owned, Sel, autorelease_pool, class, from_ns_string, msg, msg_rect, ns_string,
    sel,
};
pub use self::pulse::Pulse;
pub(crate) use self::surface::{Held, Surface};
use crate::full::Turning;
use crate::{App, Cursor, Error, Event, Menu, Modifiers, MouseButton, Scene, Swipe, WindowOptions};

type CfRef = *const c_void;

#[link(name = "AppKit", kind = "framework")]
unsafe extern "C" {
    static NSDefaultRunLoopMode: Id;
    static NSPasteboardTypeString: Id;
}

// De `libSystem`, que ya enlaza `std`.
unsafe extern "C" {
    fn setxattr(
        path: *const c_char,
        name: *const c_char,
        value: *const c_void,
        size: usize,
        position: u32,
        options: c_int,
    ) -> c_int;
}

unsafe extern "C" {
    fn malloc_zone_pressure_relief(zone: *mut c_void, goal: usize) -> usize;
    fn sysctlbyname(
        name: *const c_char,
        old: *mut c_void,
        old_size: *mut usize,
        new: *const c_void,
        new_size: usize,
    ) -> c_int;
    fn dlsym(handle: *mut c_void, name: *const c_char) -> *mut c_void;
}

/// Para que `dlsym` busque en todas las bibliotecas.
const RTLD_DEFAULT: *mut c_void = std::ptr::without_provenance_mut(-2isize as usize);

#[link(name = "QuartzCore", kind = "framework")]
unsafe extern "C" {}

#[link(name = "CoreFoundation", kind = "framework")]
unsafe extern "C" {
    fn CFRelease(object: CfRef);
}

#[link(name = "CoreGraphics", kind = "framework")]
unsafe extern "C" {
    static kCGColorSpaceSRGB: CfRef;
    fn CGColorSpaceCreateWithName(name: CfRef) -> CfRef;
    fn CGColorCreate(space: CfRef, components: *const f64) -> CfRef;
    fn CGBitmapContextCreate(
        data: *mut c_void,
        width: usize,
        height: usize,
        bits: usize,
        stride: usize,
        space: CfRef,
        info: u32,
    ) -> CfRef;
    fn CGContextDrawImage(context: CfRef, rect: CgRect, image: CfRef);
    fn CGImageGetWidth(image: CfRef) -> usize;
    fn CGImageGetHeight(image: CfRef) -> usize;
    fn CGEventGetIntegerValueField(event: CfRef, field: u32) -> i64;
}

/// Lo que comparten el bucle y las funciones que llama AppKit.
struct State {
    window: Window,
    app: RefCell<Box<dyn App>>,
    queue: RefCell<VecDeque<Event>>,
}

thread_local! {
    static STATE: OnceCell<Rc<State>> = const { OnceCell::new() };
}

/// Anota un suceso y, si la aplicación no está ya atendiendo otro, se lo entrega.
///
/// AppKit llama a la vista en medio de otras llamadas nuestras: `show` puede acabar en un cambio de tamaño. Si la
/// aplicación está ocupada, el suceso espera en la cola a que termine.
fn deliver(event: Event) {
    let Some(state) = STATE.with(|s| s.get().cloned()) else { return };
    state.queue.borrow_mut().push_back(event);
    drain(&state);
}

fn drain(state: &State) {
    let Ok(mut app) = state.app.try_borrow_mut() else { return };
    loop {
        // En una línea aparte: el préstamo de la cola no puede seguir vivo mientras la aplicación trabaja.
        let next = state.queue.borrow_mut().pop_front();
        match next {
            Some(event) => app.event(&state.window, event),
            None => return,
        }
    }
}

/// Cómo van los colores en una imagen: rojo, verde, azul y opacidad, ya multiplicados por ella.
const PREMULTIPLIED_LAST: u32 = 1;

/// Deja dibujar a la aplicación en medio de un bucle interno de AppKit, como el de arrastrar el borde de la ventana.
fn redraw_now() {
    let Some(state) = STATE.with(|s| s.get().cloned()) else { return };
    if let Ok(mut app) = state.app.try_borrow_mut() {
        app.idle(&state.window);
    }
}

/// La ventana abierta. Solo existe en el hilo principal.
#[derive(Debug)]
pub struct Window {
    app: Id,
    window: Owned,
    view: Owned,
    layers: RefCell<Layers>,
    delegate: Owned,
    cursor: Cell<Cursor>,
    closed: Cell<bool>,
    /// Dónde está el cursor de texto, para que la lista de candidatos del sistema de entrada salga a su lado.
    caret: Cell<CgRect>,
    composing: Cell<bool>,
    is_screen_off: Cell<bool>,
    /// Lo último que se contó con [`Event::Covered`].
    was_covered: Cell<bool>,
    turning: RefCell<Turning>,
}

/// Despierta el bucle de la ventana desde cualquier hilo: llega un [`Event::Woken`].
#[derive(Debug, Clone)]
pub struct Waker(());

impl Waker {
    /// Avisa al hilo de la ventana. Varios avisos seguidos pueden dar un solo suceso.
    pub fn wake(&self) {
        // SAFETY: Apple documenta que `postEvent:atStart:` se puede llamar desde cualquier hilo, y la reserva es de este.
        autorelease_pool(|| unsafe {
            let app = msg![class(c"NSApplication"), c"sharedApplication"; Id];
            let event = msg![class(c"NSEvent"),
                c"otherEventWithType:location:modifierFlags:timestamp:windowNumber:context:subtype:data1:data2:",
                EVENT_APPLICATION_DEFINED => usize, CgPoint::default() => CgPoint, 0 => usize, 0.0 => f64, 0 => isize,
                NIL => Id, 0 => i16, 0 => isize, 0 => isize; Id];
            msg![app, c"postEvent:atStart:", event => Id, false => bool; ()];
        });
    }
}

// `NSEventType`
const EVENT_LEFT_DOWN: usize = 1;
const EVENT_LEFT_UP: usize = 2;
const EVENT_RIGHT_DOWN: usize = 3;
const EVENT_RIGHT_UP: usize = 4;
const EVENT_MOVED: usize = 5;
const EVENT_LEFT_DRAGGED: usize = 6;
const EVENT_RIGHT_DRAGGED: usize = 7;
const EVENT_KEY_UP: usize = 11;
const EVENT_FLAGS_CHANGED: usize = 12;
const EVENT_APPLICATION_DEFINED: usize = 15;
const EVENT_SCROLL: usize = 22;
const EVENT_OTHER_DOWN: usize = 25;
const EVENT_OTHER_UP: usize = 26;
const EVENT_OTHER_DRAGGED: usize = 27;
const EVENT_MAGNIFY: usize = 30;

/// Modificadores de un `NSEventModifierFlags`.
fn modifiers(flags: usize) -> Modifiers {
    Modifiers {
        shift: flags & (1 << 17) != 0,
        control: flags & (1 << 18) != 0,
        option: flags & (1 << 19) != 0,
        command: flags & (1 << 20) != 0,
    }
}

/// Los puntos de cada línea de una rueda de las que van a saltos, como en Chromium.
const NOTCH: f64 = 40.0;

/// Las muescas de un suceso de una rueda, a lo ancho y a lo alto, tal como han salido de ella.
///
/// # Safety
///
/// `event` tiene que ser un `NSEvent` de la rueda.
unsafe fn notches_of(event: Id) -> (f64, f64) {
    /// `kCGScrollWheelEventDeltaAxis1`, a lo alto, y `kCGScrollWheelEventDeltaAxis2`, a lo ancho.
    const DOWN: u32 = 11;
    const ACROSS: u32 = 12;
    // SAFETY: firmas de NSEvent y de CGEvent.h. El suceso sigue siendo del `NSEvent`.
    unsafe {
        let raw = msg![event, c"CGEvent"; CfRef];
        let read = |field| if raw.is_null() { 0 } else { CGEventGetIntegerValueField(raw, field) };
        (read(ACROSS) as f64, read(DOWN) as f64)
    }
}

/// En qué momento de un gesto está un suceso de la rueda, por sus dos `NSEventPhase`: la de los dedos y la de la inercia.
fn swipe(fingers: usize, coasting: usize) -> Swipe {
    const BEGAN: usize = 1;
    const ENDED: usize = 1 << 3;
    const CANCELLED: usize = 1 << 4;
    const MAY_BEGIN: usize = 1 << 5;
    let is_over = |phase: usize| phase & (ENDED | CANCELLED) != 0;
    match (fingers, coasting) {
        (0, 0) => Swipe::Notch,
        (0, coasting) if is_over(coasting) => Swipe::Rest,
        (0, _) => Swipe::Coast,
        (fingers, _) if is_over(fingers) => Swipe::End,
        (fingers, _) if fingers & (BEGAN | MAY_BEGIN) != 0 => Swipe::Begin,
        _ => Swipe::Move,
    }
}

/// Abre la ventana y atiende sucesos hasta que se cierre.
///
/// # Errors
///
/// Si no se llama desde el hilo principal o si ya hay una ventana abierta.
pub fn run(options: WindowOptions, app: impl App + 'static) -> Result<(), Error> {
    // SAFETY: `+[NSThread isMainThread]` devuelve un BOOL y se puede llamar siempre.
    if !unsafe { msg![class(c"NSThread"), c"isMainThread"; bool] } {
        return Err(Error::NotMainThread);
    }
    if STATE.with(|s| s.get().is_some()) {
        return Err(Error::AlreadyRunning);
    }
    let window = autorelease_pool(|| Window::open(&options));
    let state = Rc::new(State { window, app: RefCell::new(Box::new(app)), queue: RefCell::default() });
    let _ = STATE.with(|s| s.set(state.clone()));
    // Si se abre con la pantalla bloqueada no ha cambiado nada, y el sistema no avisa: hay que mirarlo. Antes de un segundo puede no saberlo aún.
    // SAFETY: es de NSObject. Lo llama este mismo hilo desde su bucle, y el sistema retiene al delegado hasta entonces.
    unsafe {
        msg![state.window.delegate.id(), c"performSelector:withObject:afterDelay:",
            sel(c"windowDidChangeOcclusionState:") => Sel, NIL => Id, 1.0 => f64; ()];
    }
    deliver(Event::Resized);
    while !state.window.closed.get() {
        autorelease_pool(|| state.step());
    }
    Ok(())
}

impl State {
    /// Una vuelta del bucle: dibujar si toca, esperar a que pase algo y atenderlo.
    fn step(&self) {
        drain(self);
        let deadline = self.app.borrow_mut().idle(&self.window);
        if self.window.closed.get() {
            return;
        }
        let mut wait = deadline.map(|at| at.saturating_duration_since(Instant::now()).as_secs_f64());
        // Se vacía la cola entera antes de volver a dibujar: si no, con la rueda del ratón se acumularían sucesos.
        loop {
            // SAFETY: `NSApplication` y `NSDate` tienen estos métodos con estas firmas, y es el hilo principal.
            let event = unsafe {
                let date = match wait {
                    Some(seconds) => msg![class(c"NSDate"), c"dateWithTimeIntervalSinceNow:", seconds => f64; Id],
                    None => msg![class(c"NSDate"), c"distantFuture"; Id],
                };
                msg![self.window.app, c"nextEventMatchingMask:untilDate:inMode:dequeue:",
                    usize::MAX => usize, date => Id, NSDefaultRunLoopMode => Id, true => bool; Id]
            };
            if event.is_null() || self.window.closed.get() {
                return;
            }
            self.window.translate(event);
            // SAFETY: `event` es el NSEvent que acaba de dar la cola.
            unsafe { msg![self.window.app, c"sendEvent:", event => Id; ()] };
            wait = Some(0.0);
        }
    }
}

impl Window {
    fn open(options: &WindowOptions) -> Window {
        view::register_classes();
        // SAFETY: todas las firmas son las de la documentación de AppKit. Lo que se crea con `alloc`/`new` se guarda en
        // un `Owned`; el resto son objetos prestados que viven tanto como la aplicación.
        unsafe {
            let app = msg![class(c"NSApplication"), c"sharedApplication"; Id];
            msg![app, c"setActivationPolicy:", 0 => isize; bool];
            install_menus(app, options);

            const TITLED_CLOSABLE_MINIATURIZABLE_RESIZABLE: usize = 1 | 2 | 4 | 8;
            const FULL_SIZE_CONTENT: usize = 1 << 15;
            let style = TITLED_CLOSABLE_MINIATURIZABLE_RESIZABLE
                | if options.content_under_titlebar { FULL_SIZE_CONTENT } else { 0 };
            let frame =
                CgRect { origin: CgPoint::default(), size: CgSize { width: options.width, height: options.height } };
            let window = msg![class(c"NSWindow"), c"alloc"; Id];
            let window = Owned::from_new(msg![window, c"initWithContentRect:styleMask:backing:defer:",
                frame => CgRect, style => usize, 2 => usize, false => bool; Id]);
            let id = window.id();
            // El `Owned` suelta la ventana. Si además lo hiciera ella al cerrarse, se liberaría dos veces.
            msg![id, c"setReleasedWhenClosed:", false => bool; ()];
            msg![id, c"setTitle:", ns_string(&options.title).id() => Id; ()];
            if options.content_under_titlebar {
                msg![id, c"setTitlebarAppearsTransparent:", true => bool; ()];
                msg![id, c"setTitleVisibility:", 1 => isize; ()];
            }
            let (width, height) = options.min_size;
            msg![id, c"setContentMinSize:", CgSize { width, height } => CgSize; ()];
            msg![id, c"setAcceptsMouseMovedEvents:", true => bool; ()];
            msg![id, c"setTabbingMode:", 2 => isize; ()];
            /// `NSWindowCollectionBehaviorFullScreenPrimary`: el botón verde la lleva a su propio escritorio.
            const FULL_SCREEN: usize = 1 << 7;
            msg![id, c"setCollectionBehavior:", FULL_SCREEN => usize; ()];

            // La vista *aloja* su capa: ponérsela antes de `setWantsLayer:` hace que AppKit no dibuje nunca en ella.
            let view = Owned::from_new(msg![class(c"FaroView"), c"new"; Id]);
            let layer = Owned::from_new(msg![class(c"CALayer"), c"new"; Id]);
            msg![view.id(), c"setLayer:", layer.id() => Id; ()];
            msg![view.id(), c"setWantsLayer:", true => bool; ()];
            msg![id, c"setContentView:", view.id() => Id; ()];
            msg![id, c"makeFirstResponder:", view.id() => Id; bool];

            let delegate = Owned::from_new(msg![class(c"FaroDelegate"), c"new"; Id]);
            msg![id, c"setDelegate:", delegate.id() => Id; ()];
            // Para enterarse de que se cierra la sesión del equipo, o de «Salir» en el Dock.
            msg![app, c"setDelegate:", delegate.id() => Id; ()];
            let workspace = msg![class(c"NSWorkspace"), c"sharedWorkspace"; Id];
            let center = msg![workspace, c"notificationCenter"; Id];
            for (name, method) in [
                ("NSWorkspaceScreensDidSleepNotification", c"faroScreensSlept:"),
                ("NSWorkspaceScreensDidWakeNotification", c"faroScreensWoke:"),
            ] {
                msg![center, c"addObserver:selector:name:object:",
                    delegate.id() => Id, sel(method) => Sel, ns_string(name).id() => Id, NIL => Id; ()];
            }
            msg![id, c"center"; ()];
            msg![app, c"finishLaunching"; ()];
            msg![id, c"makeKeyAndOrderFront:", NIL => Id; ()];
            msg![app, c"activateIgnoringOtherApps:", true => bool; ()];
            Window {
                app,
                window,
                view,
                layers: RefCell::new(Layers::new(layer)),
                delegate,
                cursor: Cell::default(),
                closed: Cell::new(false),
                caret: Cell::default(),
                composing: Cell::new(false),
                is_screen_off: Cell::new(false),
                was_covered: Cell::new(false),
                turning: RefCell::default(),
            }
        }
    }

    /// No se ve nada de ella.
    fn is_covered(&self) -> bool {
        /// `NSWindowOcclusionStateVisible`
        const VISIBLE: usize = 1 << 1;
        // SAFETY: es una propiedad de NSWindow desde macOS 10.9.
        self.is_screen_off.get() || unsafe { msg![self.window.id(), c"occlusionState"; usize] } & VISIBLE == 0
    }

    /// Medidas del contenido, en puntos.
    pub fn size(&self) -> (f64, f64) {
        // SAFETY: `bounds` es de NSView y devuelve un NSRect.
        let bounds = unsafe { msg_rect(self.view.id(), c"bounds") };
        (bounds.size.width, bounds.size.height)
    }

    /// Píxeles por punto: 2 en las pantallas Retina.
    pub fn scale(&self) -> f64 {
        // SAFETY: `backingScaleFactor` es de NSWindow y devuelve un CGFloat.
        let scale = unsafe { msg![self.window.id(), c"backingScaleFactor"; f64] };
        if scale > 0.0 { scale } else { 1.0 }
    }

    /// Medidas del contenido, en píxeles: las que tiene que llenar lo que se da a [`show`](Self::show).
    pub fn pixel_size(&self) -> (usize, usize) {
        let ((width, height), scale) = (self.size(), self.scale());
        ((width * scale).round() as usize, (height * scale).round() as usize)
    }

    /// Enseña una escena entera. Lo que siga igual que la última vez no cuesta nada.
    pub fn show(&self, scene: &Scene<'_>) {
        let (height, scale) = (self.pixel_size().1, self.scale());
        autorelease_pool(|| {
            let transaction = class(c"CATransaction");
            // SAFETY: son métodos de clase de CATransaction, que se cierra más abajo en el mismo hilo.
            unsafe {
                msg![transaction, c"begin"; ()];
                // Sin esto, cada fotograma entraría con un fundido de un cuarto de segundo.
                msg![transaction, c"setDisableActions:", true => bool; ()];
            }
            self.layers.borrow_mut().show(scene, (height, scale));
            // SAFETY: cierra la que se ha abierto arriba.
            unsafe { msg![transaction, c"commit"; ()] };
        });
    }

    /// Lo que se le ha dado al sistema para que lo enseñe, juntado aquí: RGBA, con su anchura y su altura. Es para comprobar que es lo que se ha
    /// dibujado, así que es lento.
    pub fn picture(&self) -> (Vec<u8>, usize, usize) {
        let (width, height) = self.pixel_size();
        (self.layers.borrow().picture((width, height)), width, height)
    }

    /// La ventana fotografiada por el sistema, con todo lo que ha juntado él: RGBA con su anchura y su altura. No hace falta permiso porque es la
    /// nuestra. `None` si este sistema ya no sabe hacerlo.
    pub fn photograph(&self) -> Option<(Vec<u8>, usize, usize)> {
        type Take = unsafe extern "C" fn(CgRect, u32, u32, u32) -> CfRef;
        /// Solo esa ventana.
        const ONLY_IT: u32 = 8;
        /// Sin su sombra.
        const NO_FRAME: u32 = 1;
        // SAFETY: `dlsym` busca la función entre las bibliotecas ya cargadas, y si está tiene esa forma desde macOS 10.5. El contexto escribe en
        // `pixels`, que mide justo lo que se le dice. Todo lo creado se suelta una vez.
        unsafe {
            let found = dlsym(RTLD_DEFAULT, c"CGWindowListCreateImage".as_ptr());
            if found.is_null() {
                return None;
            }
            let take = std::mem::transmute::<*mut c_void, Take>(found);
            let everything = CgRect {
                origin: CgPoint { x: f64::INFINITY, y: f64::INFINITY },
                size: CgSize { width: 0.0, height: 0.0 },
            };
            let number = msg![self.window.id(), c"windowNumber"; isize];
            let image = take(everything, ONLY_IT, u32::try_from(number).ok()?, NO_FRAME);
            if image.is_null() {
                return None;
            }
            let (width, height) = (CGImageGetWidth(image), CGImageGetHeight(image));
            let mut pixels = vec![0u8; width * height * 4];
            let space = CGColorSpaceCreateWithName(kCGColorSpaceSRGB);
            let data = pixels.as_mut_ptr().cast();
            let context = CGBitmapContextCreate(data, width, height, 8, width * 4, space, PREMULTIPLIED_LAST);
            let is_done = !context.is_null();
            if is_done {
                let size = CgSize { width: width as f64, height: height as f64 };
                CGContextDrawImage(context, CgRect { origin: CgPoint::default(), size }, image);
            }
            for object in [context, space, image] {
                if !object.is_null() {
                    CFRelease(object);
                }
            }
            is_done.then_some((pixels, width, height))
        }
    }

    /// Cambia el título.
    pub fn set_title(&self, title: &str) {
        // SAFETY: `setTitle:` recibe un NSString y lo copia.
        unsafe { msg![self.window.id(), c"setTitle:", ns_string(title).id() => Id; ()] }
    }

    /// Cambia el puntero mientras esté sobre la ventana.
    pub fn set_cursor(&self, cursor: Cursor) {
        if self.cursor.replace(cursor) != cursor {
            self.apply_cursor();
        }
    }

    fn apply_cursor(&self) {
        let name = match self.cursor.get() {
            Cursor::Arrow => c"arrowCursor",
            Cursor::Pointer => c"pointingHandCursor",
            Cursor::Text => c"IBeamCursor",
            Cursor::Crosshair => c"crosshairCursor",
            Cursor::Grab => c"openHandCursor",
            Cursor::Grabbing => c"closedHandCursor",
            Cursor::NotAllowed => c"operationNotAllowedCursor",
            Cursor::ResizeHorizontal => c"resizeLeftRightCursor",
            Cursor::ResizeVertical => c"resizeUpDownCursor",
            Cursor::Hidden => c"arrowCursor",
        };
        // SAFETY: son métodos de clase de NSCursor sin argumentos que devuelven un cursor compartido. `sel` acepta el
        // nombre elegido porque los diez son literales. Ocultar «hasta que se mueva» no necesita deshacerse.
        unsafe {
            let send: unsafe extern "C" fn(Id, objc::Sel) -> Id =
                std::mem::transmute(objc::objc_msgSend as unsafe extern "C" fn());
            msg![send(class(c"NSCursor"), sel(name)), c"set"; ()];
            if self.cursor.get() == Cursor::Hidden {
                msg![class(c"NSCursor"), c"setHiddenUntilMouseMoves:", true => bool; ()];
            }
        }
    }

    /// Dice dónde está el cursor de texto, para que el sistema de entrada enseñe ahí sus candidatos.
    pub fn set_caret(&self, x: f64, y: f64, height: f64) {
        self.caret.set(CgRect { origin: CgPoint { x, y }, size: CgSize { width: 1.0, height } });
    }

    /// Olvida lo que se estuviera componiendo: ha dejado de haber dónde escribirlo. No avisa.
    pub fn stop_composing(&self) {
        if !self.composing.replace(false) {
            return;
        }
        // SAFETY: la vista es nuestra. `inputContext` puede ser nulo, y con nulo no se llama.
        unsafe {
            let context = msg![self.view.id(), c"inputContext"; Id];
            if !context.is_null() {
                msg![context, c"discardMarkedText"; ()];
            }
        }
    }

    /// Empieza a arrastrar la ventana. Se llama al recibir un [`Event::MouseDown`] en una zona que hace de título.
    pub fn start_drag(&self) {
        // SAFETY: `currentEvent` da el suceso que se está atendiendo o nulo, y con nulo no se llama.
        unsafe {
            let event = msg![self.app, c"currentEvent"; Id];
            if !event.is_null() {
                msg![self.window.id(), c"performWindowDragWithEvent:", event => Id; ()];
            }
        }
    }

    /// Alterna entre el tamaño normal y el ampliado, como un doble clic en el título.
    pub fn toggle_zoom(&self) {
        // SAFETY: `zoom:` recibe el remitente, que puede ser nulo.
        unsafe { msg![self.window.id(), c"zoom:", NIL => Id; ()] }
    }

    /// Ocupa toda la pantalla, en su propio escritorio. Mientras cambia, no.
    pub fn is_full_screen(&self) -> bool {
        let turning = self.turning.borrow();
        turning.is_full && !turning.is_busy()
    }

    /// La pone a pantalla completa o la deja como estaba. Tarda casi un segundo: al acabar llega un [`Event::FullScreen`].
    pub fn set_full_screen(&self, is_full: bool) {
        if self.turning.borrow_mut().ask(is_full, Instant::now()) {
            self.toggle_full_screen();
        }
    }

    fn toggle_full_screen(&self) {
        // SAFETY: es de NSObject, y `toggleFullScreen:` recibe el remitente, que puede ser nulo. Se hace en la siguiente vuelta del bucle: cambia el tamaño
        // de la ventana, y ahora puede haber un suceso a medio atender.
        unsafe {
            msg![self.window.id(), c"performSelector:withObject:afterDelay:",
                sel(c"toggleFullScreen:") => Sel, NIL => Id, 0.0 => f64; ()];
        }
    }

    /// Cierra la ventana. [`run`] vuelve cuando la aplicación termine lo que está haciendo.
    pub fn close(&self) {
        if !self.closed.replace(true) {
            // SAFETY: `close` no tiene argumentos, y la ventana sigue viva porque `releasedWhenClosed` es falso.
            unsafe { msg![self.window.id(), c"close"; ()] };
        }
    }

    /// Para despertar el bucle desde otros hilos.
    pub fn waker(&self) -> Waker {
        Waker(())
    }

    /// Convierte un `NSEvent` del ratón en uno nuestro. El teclado lo recibe la vista.
    fn translate(&self, event: Id) {
        // SAFETY: `event` es un NSEvent vivo. Cada método se llama solo para los tipos que lo admiten: `clickCount` y
        // `buttonNumber` con los del ratón, `scrollingDelta*` con la rueda y `magnification` con el pellizco.
        unsafe {
            let kind = msg![event, c"type"; usize];
            if kind == EVENT_APPLICATION_DEFINED {
                return deliver(Event::Woken);
            }
            if kind == EVENT_KEY_UP || kind == EVENT_FLAGS_CHANGED {
                // Con ⌘ pulsada, AppKit no reparte las teclas que se sueltan. Leerlas aquí las recibe todas.
                return view::key_event(event, kind == EVENT_KEY_UP);
            }
            let point = msg![event, c"locationInWindow"; CgPoint];
            let (width, height) = self.size();
            // En AppKit la y crece hacia arriba.
            let (x, y) = (point.x, height - point.y);
            let modifiers = modifiers(msg![event, c"modifierFlags"; usize]);
            let ours = msg![event, c"window"; Id] == self.window.id();
            let inside = x >= 0.0 && y >= 0.0 && x < width && y < height;
            match kind {
                EVENT_MOVED | EVENT_LEFT_DRAGGED | EVENT_RIGHT_DRAGGED | EVENT_OTHER_DRAGGED if ours => {
                    // Al arrastrar se sigue el ratón también fuera, para poder seleccionar hasta el borde.
                    if inside || kind != EVENT_MOVED {
                        deliver(Event::MouseMoved { x, y, modifiers });
                        self.apply_cursor();
                    } else {
                        deliver(Event::MouseLeft);
                    }
                }
                EVENT_LEFT_DOWN | EVENT_RIGHT_DOWN | EVENT_OTHER_DOWN if ours && inside => {
                    let button = match kind {
                        EVENT_LEFT_DOWN => MouseButton::Left,
                        EVENT_RIGHT_DOWN => MouseButton::Right,
                        _ => MouseButton::Middle,
                    };
                    let clicks = msg![event, c"clickCount"; isize].max(1) as u32;
                    deliver(Event::MouseDown { button, x, y, clicks, modifiers });
                }
                EVENT_LEFT_UP | EVENT_RIGHT_UP | EVENT_OTHER_UP if ours => {
                    let button = match kind {
                        EVENT_LEFT_UP => MouseButton::Left,
                        EVENT_RIGHT_UP => MouseButton::Right,
                        _ => MouseButton::Middle,
                    };
                    deliver(Event::MouseUp { button, x, y, modifiers });
                }
                EVENT_SCROLL if ours && inside => {
                    let (mut dx, mut dy) = (msg![event, c"scrollingDeltaX"; f64], msg![event, c"scrollingDeltaY"; f64]);
                    let mut notches = (dx / NOTCH, dy / NOTCH);
                    let is_coarse = !msg![event, c"hasPreciseScrollingDeltas"; bool];
                    if is_coarse {
                        // Una rueda clásica no cuenta puntos, sino líneas: más cuanto más deprisa se gira. Las muescas van aparte.
                        (dx, dy) = (dx * NOTCH, dy * NOTCH);
                        notches = notches_of(event);
                    }
                    let swipe = swipe(msg![event, c"phase"; usize], msg![event, c"momentumPhase"; usize]);
                    if dx != 0.0 || dy != 0.0 || matches!(swipe, Swipe::Begin | Swipe::End | Swipe::Rest) {
                        let (dx, dy, notches) = (-dx, -dy, (-notches.0, -notches.1));
                        deliver(Event::Scroll { x, y, dx, dy, notches, is_coarse, modifiers, swipe });
                    }
                }
                EVENT_MAGNIFY if ours => {
                    deliver(Event::Magnify { x, y, amount: msg![event, c"magnification"; f64] });
                }
                _ => {}
            }
        }
    }
}

/// Crea la barra de menús: el de la aplicación y los que pida `options`.
///
/// # Safety
///
/// `app` tiene que ser la `NSApplication`, y hay que estar en el hilo principal.
unsafe fn install_menus(app: Id, options: &WindowOptions) {
    // SAFETY: firmas de NSMenu y NSMenuItem. Los menús guardan su propia referencia a lo que se les añade.
    unsafe {
        let bar = Owned::from_new(msg![class(c"NSMenu"), c"new"; Id]);
        let add_menu = |title: &str| {
            let holder = Owned::from_new(msg![class(c"NSMenuItem"), c"new"; Id]);
            let menu = msg![class(c"NSMenu"), c"alloc"; Id];
            let menu = Owned::from_new(msg![menu, c"initWithTitle:", ns_string(title).id() => Id; Id]);
            msg![holder.id(), c"setSubmenu:", menu.id() => Id; ()];
            msg![bar.id(), c"addItem:", holder.id() => Id; ()];
            menu
        };
        let add_item = |menu: &Owned, title: &str, action: objc::Sel, key: &str| {
            let item = msg![class(c"NSMenuItem"), c"alloc"; Id];
            let item = Owned::from_new(msg![item, c"initWithTitle:action:keyEquivalent:",
                ns_string(title).id() => Id, action => objc::Sel, ns_string(key).id() => Id; Id]);
            msg![menu.id(), c"addItem:", item.id() => Id; ()];
            item
        };
        let name = &options.title;
        let main = add_menu(name);
        add_item(&main, &format!("Ocultar {name}"), sel(c"hide:"), "h");
        add_item(&main, "Ocultar otros", sel(c"hideOtherApplications:"), "");
        add_item(&main, "Mostrar todo", sel(c"unhideAllApplications:"), "");
        msg![main.id(), c"addItem:", msg![class(c"NSMenuItem"), c"separatorItem"; Id] => Id; ()];
        // «Salir» pide cerrar la ventana en vez de `terminate:`, que mataría el proceso sin guardar nada.
        add_item(&main, &format!("Salir de {name}"), sel(c"performClose:"), "q");
        for Menu { title, items } in &options.menus {
            let menu = add_menu(title);
            for item in items {
                let Some(item) = item else {
                    msg![menu.id(), c"addItem:", msg![class(c"NSMenuItem"), c"separatorItem"; Id] => Id; ()];
                    continue;
                };
                let key = item.shortcut.map(|(key, _)| key.to_string()).unwrap_or_default();
                let entry = add_item(&menu, &item.title, sel(c"faroMenu:"), &key);
                msg![entry.id(), c"setTag:", item.id as isize => isize; ()];
                if let Some((_, m)) = item.shortcut {
                    let mask = 1 << 20
                        | usize::from(m.shift) << 17
                        | usize::from(m.control) << 18
                        | usize::from(m.option) << 19;
                    msg![entry.id(), c"setKeyEquivalentModifierMask:", mask => usize; ()];
                }
            }
        }
        msg![app, c"setMainMenu:", bar.id() => Id; ()];
    }
}

/// Marca un archivo como traído de internet: macOS preguntará antes de abrirlo si es un programa, y mirará si es malicioso.
pub fn mark_as_downloaded(path: &Path) {
    use std::os::unix::ffi::OsStrExt as _;
    let Ok(path) = CString::new(path.as_os_str().as_bytes()) else { return };
    let now = SystemTime::now().duration_since(UNIX_EPOCH).map_or(0, |time| time.as_secs());
    // Qué se sabe del archivo (lo mismo que ponen los demás navegadores), cuándo llegó y quién lo trajo.
    let mark = format!("0081;{now:08x};Faro;");
    // SAFETY: los dos textos acaban en cero, y la longitud es la del valor. Si el disco no admite marcas, no pasa nada.
    unsafe { setxattr(path.as_ptr(), c"com.apple.quarantine".as_ptr(), mark.as_ptr().cast(), mark.len(), 0, 0) };
}

/// Texto del portapapeles, si lo que hay es texto.
pub fn clipboard_text() -> Option<String> {
    // SAFETY: firmas de NSPasteboard; `stringForType:` devuelve un NSString prestado o nulo.
    autorelease_pool(|| unsafe {
        let board = msg![class(c"NSPasteboard"), c"generalPasteboard"; Id];
        let text = msg![board, c"stringForType:", NSPasteboardTypeString => Id; Id];
        (!text.is_null()).then(|| from_ns_string(text))
    })
}

/// Pone un texto en el portapapeles.
pub fn set_clipboard_text(text: &str) {
    // SAFETY: firmas de NSPasteboard, que copia el texto.
    autorelease_pool(|| unsafe {
        let board = msg![class(c"NSPasteboard"), c"generalPasteboard"; Id];
        msg![board, c"clearContents"; isize];
        msg![board, c"setString:forType:", ns_string(text).id() => Id, NSPasteboardTypeString => Id; bool];
    });
}

/// Verdadero si el sistema está en modo oscuro.
pub fn system_is_dark() -> bool {
    // SAFETY: firmas de NSUserDefaults. La clave no existe en modo claro, y entonces el resultado es nulo.
    autorelease_pool(|| unsafe {
        let defaults = msg![class(c"NSUserDefaults"), c"standardUserDefaults"; Id];
        let key = ns_string("AppleInterfaceStyle");
        from_ns_string(msg![defaults, c"stringForKey:", key.id() => Id; Id]) == "Dark"
    })
}

/// El idioma que la persona ha puesto en primer lugar en los ajustes del equipo, como `es-CO`. Vacío si no se sabe.
pub fn system_language() -> String {
    // SAFETY: firmas de NSLocale y de NSArray. `firstObject` da nulo si la lista está vacía.
    autorelease_pool(|| unsafe {
        let languages = msg![class(c"NSLocale"), c"preferredLanguages"; Id];
        from_ns_string(msg![languages, c"firstObject"; Id])
    })
}

pub use memory::{Memory, mark_short_lived, short_lived_sheets, with_own_memory};

/// Al equipo le falta memoria: está comprimiendo la de los programas, o llevándola al disco.
pub fn is_short_of_memory() -> bool {
    /// A partir de aquí macOS avisa a los programas de que suelten lo que puedan. Lo normal es 1.
    const WARNING: c_int = 2;
    let mut level: c_int = 0;
    let mut size = size_of::<c_int>();
    // SAFETY: el sistema escribe en `level`, que mide lo que dice `size`. No se cambia nada: el valor nuevo es nulo.
    let status = unsafe {
        let name = c"kern.memorystatus_vm_pressure_level";
        sysctlbyname(name.as_ptr(), (&raw mut level).cast(), &raw mut size, null(), 0)
    };
    status == 0 && level >= WARNING
}

/// Devuelve al sistema la memoria que ya no se usa. Al liberarla se queda en el programa por si vuelve a hacer falta.
pub fn release_memory() {
    memory::trim_spare();
    // SAFETY: con una zona nula recorre las del programa, y solo toca lo que está libre.
    unsafe { malloc_zone_pressure_relief(std::ptr::null_mut(), 0) };
}

/// Con el equipo ocupado, el sistema atiende antes a este hilo que a los demás, porque lo que hace se está viendo. O deja de hacerlo. Los hilos que abra
/// no lo heredan.
pub fn put_thread_first(is_first: bool) {
    // De `libSystem`, que ya enlaza `std`.
    unsafe extern "C" {
        fn pthread_set_qos_class_self_np(class: u32, priority: c_int) -> c_int;
    }
    /// `QOS_CLASS_USER_INTERACTIVE`
    const SEEN: u32 = 0x21;
    /// `QOS_CLASS_DEFAULT`, con la que nacen todos.
    const USUAL: u32 = 0x15;
    // SAFETY: es la firma de `pthread/qos.h`. Solo cambia el hilo que llama, y si el sistema no quiere se queda como estaba.
    unsafe { pthread_set_qos_class_self_np(if is_first { SEEN } else { USUAL }, 0) };
}

/// Verdadero si la persona ha pedido en Accesibilidad que las cosas se muevan lo menos posible.
pub fn system_reduces_motion() -> bool {
    // SAFETY: firmas de NSWorkspace; la propiedad existe desde macOS 10.12.
    autorelease_pool(|| unsafe {
        let workspace = msg![class(c"NSWorkspace"), c"sharedWorkspace"; Id];
        msg![workspace, c"accessibilityDisplayShouldReduceMotion"; bool]
    })
}

/// Verdadero si lo que se desplaza a saltos tiene que llegar poco a poco. Viene así de serie: se quita con
/// `defaults write -g NSScrollAnimationEnabled -bool NO`.
pub fn system_scrolls_gradually() -> bool {
    // SAFETY: firmas de NSUserDefaults y NSNumber.
    autorelease_pool(|| unsafe {
        let (defaults, key) =
            (msg![class(c"NSUserDefaults"), c"standardUserDefaults"; Id], ns_string("NSScrollAnimationEnabled"));
        let choice = msg![defaults, c"objectForKey:", key.id() => Id; Id];
        choice.is_null() || msg![choice, c"boolValue"; bool]
    })
}

/// Diálogo para elegir archivos. Vacío si se cancela.
pub fn pick_files(multiple: bool) -> Vec<PathBuf> {
    // SAFETY: firmas de NSOpenPanel y NSArray, desde el hilo principal, que es donde se atienden los sucesos.
    autorelease_pool(|| unsafe {
        let panel = msg![class(c"NSOpenPanel"), c"openPanel"; Id];
        msg![panel, c"setAllowsMultipleSelection:", multiple => bool; ()];
        if msg![panel, c"runModal"; isize] != 1 {
            return Vec::new();
        }
        let urls = msg![panel, c"URLs"; Id];
        let count = msg![urls, c"count"; usize];
        (0..count)
            .map(|i| {
                let url = msg![urls, c"objectAtIndex:", i => usize; Id];
                PathBuf::from(from_ns_string(msg![url, c"path"; Id]))
            })
            .collect()
    })
}

/// Diálogo para elegir dónde guardar un archivo. `None` si se cancela.
pub fn pick_save_path(name: &str) -> Option<PathBuf> {
    // SAFETY: firmas de NSSavePanel, desde el hilo principal.
    autorelease_pool(|| unsafe {
        let panel = msg![class(c"NSSavePanel"), c"savePanel"; Id];
        msg![panel, c"setNameFieldStringValue:", ns_string(name).id() => Id; ()];
        if msg![panel, c"runModal"; isize] != 1 {
            return None;
        }
        let url = msg![panel, c"URL"; Id];
        Some(PathBuf::from(from_ns_string(msg![url, c"path"; Id])))
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn las_fases_de_un_gesto_se_entienden() {
        // Las dos de cada suceso, la de los dedos y la de la inercia, como las manda el sistema.
        const NONE: usize = 0;
        const BEGAN: usize = 1;
        const STATIONARY: usize = 1 << 1;
        const CHANGED: usize = 1 << 2;
        const ENDED: usize = 1 << 3;
        const CANCELLED: usize = 1 << 4;
        const MAY_BEGIN: usize = 1 << 5;
        let flick = [
            ((MAY_BEGIN, NONE), Swipe::Begin),
            ((BEGAN, NONE), Swipe::Begin),
            ((CHANGED, NONE), Swipe::Move),
            ((STATIONARY, NONE), Swipe::Move),
            ((ENDED, NONE), Swipe::End),
            ((NONE, BEGAN), Swipe::Coast),
            ((NONE, CHANGED), Swipe::Coast),
            ((NONE, ENDED), Swipe::Rest),
        ];
        for ((fingers, coasting), expected) in flick {
            assert_eq!(swipe(fingers, coasting), expected, "{fingers:b} {coasting:b}");
        }
        assert_eq!(swipe(CANCELLED, NONE), Swipe::End, "se han apoyado los dedos y no se han movido");
        assert_eq!(swipe(NONE, CANCELLED), Swipe::Rest, "un toque para la inercia");
        assert_eq!(swipe(NONE, NONE), Swipe::Notch, "una rueda no tiene fases");
    }
}
