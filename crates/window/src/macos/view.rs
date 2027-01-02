//! Las dos clases de Objective-C que definimos: la vista, que recibe el teclado, y el delegado de la ventana.

use std::ffi::c_void;
use std::sync::Once;
use std::time::Instant;

use super::objc::{
    CgPoint, CgRect, CgSize, ClassBuilder, Id, NIL, NOT_FOUND, NsRange, Sel, class, from_ns_string, msg, msg_rect, sel,
};
use super::{STATE, Window, deliver, modifiers, redraw_now};
use crate::keys::from_key_code;
use crate::{Event, Key, KeyEvent};

/// Define las clases la primera vez que se llama.
pub(super) fn register_classes() {
    static ONCE: Once = Once::new();
    ONCE.call_once(|| {
        let mut view = ClassBuilder::new(c"FaroView", c"NSView");
        // SAFETY: cada función tiene la firma que dice su codificación: `B` es BOOL, `v` nada, `@` un objeto, `:` un
        // selector, `Q` un entero sin signo de 64 bits, y las estructuras van con sus campos.
        unsafe {
            view.method(c"acceptsFirstResponder", c"B@:", yes as *const c_void)
                .method(c"acceptsFirstMouse:", c"B@:@", yes_to as *const c_void)
                .method(c"isOpaque", c"B@:", yes as *const c_void)
                .method(c"keyDown:", c"v@:@", key_down as *const c_void)
                .method(c"setFrameSize:", c"v@:{CGSize=dd}", set_frame_size as *const c_void)
                .method(c"viewDidChangeBackingProperties", c"v@:", backing_changed as *const c_void)
                .method(c"doCommandBySelector:", c"v@::", do_command as *const c_void)
                .method(c"insertText:replacementRange:", c"v@:@{_NSRange=QQ}", insert_text as *const c_void)
                .method(
                    c"setMarkedText:selectedRange:replacementRange:",
                    c"v@:@{_NSRange=QQ}{_NSRange=QQ}",
                    set_marked_text as *const c_void,
                )
                .method(c"unmarkText", c"v@:", unmark_text as *const c_void)
                .method(c"hasMarkedText", c"B@:", has_marked_text as *const c_void)
                .method(c"markedRange", c"{_NSRange=QQ}@:", marked_range as *const c_void)
                .method(c"selectedRange", c"{_NSRange=QQ}@:", selected_range as *const c_void)
                .method(c"validAttributesForMarkedText", c"@@:", valid_attributes as *const c_void)
                .method(
                    c"attributedSubstringForProposedRange:actualRange:",
                    c"@@:{_NSRange=QQ}^{_NSRange=QQ}",
                    substring as *const c_void,
                )
                .method(c"characterIndexForPoint:", c"Q@:{CGPoint=dd}", character_index as *const c_void)
                .method(
                    c"firstRectForCharacterRange:actualRange:",
                    c"{CGRect={CGPoint=dd}{CGSize=dd}}@:{_NSRange=QQ}^{_NSRange=QQ}",
                    first_rect as *const c_void,
                );
        }
        view.protocol(c"NSTextInputClient");
        view.register();

        let mut delegate = ClassBuilder::new(c"FaroDelegate", c"NSObject");
        // SAFETY: como arriba.
        unsafe {
            delegate
                .method(c"windowShouldClose:", c"B@:@", should_close as *const c_void)
                .method(c"applicationShouldTerminate:", c"Q@:@", should_terminate as *const c_void)
                .method(c"windowDidBecomeKey:", c"v@:@", became_key as *const c_void)
                .method(c"windowDidResignKey:", c"v@:@", resigned_key as *const c_void)
                .method(c"windowDidChangeOcclusionState:", c"v@:@", occlusion_changed as *const c_void)
                .method(c"windowWillEnterFullScreen:", c"v@:@", will_turn as *const c_void)
                .method(c"windowWillExitFullScreen:", c"v@:@", will_turn as *const c_void)
                .method(c"windowDidEnterFullScreen:", c"v@:@", is_full as *const c_void)
                .method(c"windowDidExitFullScreen:", c"v@:@", is_not_full as *const c_void)
                .method(c"windowDidFailToEnterFullScreen:", c"v@:@", stays_small as *const c_void)
                .method(c"windowDidFailToExitFullScreen:", c"v@:@", stays_full as *const c_void)
                .method(c"faroScreensSlept:", c"v@:@", screens_slept as *const c_void)
                .method(c"faroScreensWoke:", c"v@:@", screens_woke as *const c_void)
                .method(c"faroMenu:", c"v@:@", menu as *const c_void);
        }
        delegate.protocol(c"NSWindowDelegate");
        delegate.register();
    });
}

extern "C" fn yes(_: Id, _: Sel) -> bool {
    true
}

extern "C" fn yes_to(_: Id, _: Sel, _: Id) -> bool {
    true
}

/// El sistema de entrada decide qué hacer con la tecla: escribir (`insertText:`), componer (`setMarkedText:`) u ordenar
/// (`doCommandBySelector:`). Antes, la aplicación recibe la tecla tal cual.
extern "C" fn key_down(this: Id, _: Sel, event: Id) {
    // SAFETY: AppKit llama con un NSEvent de teclado, y `interpretKeyEvents:` recibe un NSArray de ellos.
    unsafe {
        report(event, true);
        // Con ⌘ no se escribe: si ningún menú la quiso, la tecla acaba aquí. Con ⌃ el sistema traduce atajos de Emacs.
        if msg![event, c"modifierFlags"; usize] & (1 << 20) == 0 {
            let events = msg![class(c"NSArray"), c"arrayWithObject:", event => Id; Id];
            msg![this, c"interpretKeyEvents:", events => Id; ()];
        }
    }
}

/// Teclas que se sueltan y modificadores que cambian, leídos en el bucle.
///
/// # Safety
///
/// `event` tiene que ser un `NSEvent` de tipo `keyUp` o `flagsChanged`.
pub(super) unsafe fn key_event(event: Id, is_key_up: bool) {
    // SAFETY: `keyCode` y `modifierFlags` existen en los dos tipos.
    unsafe {
        if is_key_up {
            return report(event, false);
        }
        // Un modificador no dice si baja o sube: hay que mirar si su bit está puesto.
        let (code, flags) = (msg![event, c"keyCode"; u16], msg![event, c"modifierFlags"; usize]);
        let bit = match from_key_code(code).1 {
            Some("Shift") => 17,
            Some("Control") => 18,
            Some("Alt") => 19,
            Some("Meta") => 20,
            _ => return,
        };
        report(event, flags & (1 << bit) != 0);
    }
}

/// # Safety
///
/// `event` tiene que ser un `NSEvent` de teclado.
unsafe fn report(event: Id, down: bool) {
    // SAFETY: `characters*` e `isARepeat` lanzan una excepción con `flagsChanged`, y por eso se mira antes el tipo.
    unsafe {
        let code = msg![event, c"keyCode"; u16];
        let modifiers = modifiers(msg![event, c"modifierFlags"; usize]);
        let is_flags = msg![event, c"type"; usize] == super::EVENT_FLAGS_CHANGED;
        let (code, named) = from_key_code(code);
        let key = match named {
            Some(name) => Key::Named(name),
            None if is_flags => return,
            None => {
                // Con ⌥ interesa el carácter que escribe (`|`, `@`); con ⌘ y ⌃, la letra sin transformar.
                let text = if modifiers.command || modifiers.control {
                    msg![event, c"charactersIgnoringModifiers"; Id]
                } else {
                    msg![event, c"characters"; Id]
                };
                from_ns_string(text).chars().next().map_or(Key::Dead, Key::Char)
            }
        };
        let repeat = !is_flags && down && msg![event, c"isARepeat"; bool];
        let event = KeyEvent { key, code, modifiers, repeat };
        deliver(if down { Event::KeyDown(event) } else { Event::KeyUp(event) });
    }
}

/// Órdenes como «borrar» o «ir al principio de la línea». La aplicación ya ha recibido la tecla y sabe qué hacer; si no se
/// redefine este método, el sistema pita.
extern "C" fn do_command(_: Id, _: Sel, _: Sel) {}

/// Texto de un argumento que puede ser un `NSString` o un `NSAttributedString`.
///
/// # Safety
///
/// `text` tiene que ser uno de los dos, o nulo.
unsafe fn plain_text(text: Id) -> String {
    // SAFETY: todo objeto responde a `isKindOfClass:`, y `string` es de NSAttributedString.
    unsafe {
        if msg![text, c"isKindOfClass:", class(c"NSAttributedString") => Id; bool] {
            from_ns_string(msg![text, c"string"; Id])
        } else {
            from_ns_string(text)
        }
    }
}

fn set_composing(on: bool) -> bool {
    STATE.with(|s| s.get().is_some_and(|state| state.window.composing.replace(on)))
}

extern "C" fn insert_text(_: Id, _: Sel, text: Id, _: NsRange) {
    // SAFETY: el protocolo garantiza que es un NSString o un NSAttributedString.
    let text = unsafe { plain_text(text) };
    let was_composing = set_composing(false);
    // Las teclas de función llegan como caracteres de uso privado: ya se han entregado como teclas.
    let printable: String =
        text.chars().filter(|c| !c.is_control() && !('\u{f700}'..='\u{f8ff}').contains(c)).collect();
    if !printable.is_empty() {
        deliver(Event::Text(printable));
    } else if was_composing {
        deliver(Event::Composing(String::new()));
    }
}

extern "C" fn set_marked_text(_: Id, _: Sel, text: Id, _: NsRange, _: NsRange) {
    // SAFETY: como en `insert_text`.
    let text = unsafe { plain_text(text) };
    set_composing(!text.is_empty());
    deliver(Event::Composing(text));
}

extern "C" fn unmark_text(_: Id, _: Sel) {
    if set_composing(false) {
        deliver(Event::Composing(String::new()));
    }
}

extern "C" fn has_marked_text(_: Id, _: Sel) -> bool {
    STATE.with(|s| s.get().is_some_and(|state| state.window.composing.get()))
}

extern "C" fn marked_range(this: Id, cmd: Sel) -> NsRange {
    let location = if has_marked_text(this, cmd) { 0 } else { NOT_FOUND };
    NsRange { location, length: 0 }
}

extern "C" fn selected_range(_: Id, _: Sel) -> NsRange {
    NsRange { location: 0, length: 0 }
}

extern "C" fn valid_attributes(_: Id, _: Sel) -> Id {
    // SAFETY: `+[NSArray array]` da un array vacío con liberación automática, que es lo que pide el protocolo.
    unsafe { msg![class(c"NSArray"), c"array"; Id] }
}

extern "C" fn substring(_: Id, _: Sel, _: NsRange, _: *mut NsRange) -> Id {
    NIL
}

extern "C" fn character_index(_: Id, _: Sel, _: CgPoint) -> usize {
    NOT_FOUND
}

/// Dónde está el cursor de texto, en coordenadas de la pantalla.
extern "C" fn first_rect(this: Id, _: Sel, _: NsRange, _: *mut NsRange) -> CgRect {
    let caret = STATE.with(|s| s.get().map(|state| state.window.caret.get()).unwrap_or_default());
    // SAFETY: `this` es nuestra vista, y las firmas son las de NSView y NSWindow. En x86-64, `convertRectToScreen:`
    // devolvería el rectángulo por memoria, así que se convierte solo el punto.
    unsafe {
        let height = msg_rect(this, c"bounds").size.height;
        let corner = CgPoint { x: caret.origin.x, y: height - caret.origin.y - caret.size.height };
        let window = msg![this, c"window"; Id];
        let origin = msg![window, c"convertPointToScreen:", corner => CgPoint; CgPoint];
        CgRect { origin, size: caret.size }
    }
}

extern "C" fn set_frame_size(this: Id, _: Sel, size: CgSize) {
    // SAFETY: es la llamada `[super setFrameSize:size]`: misma firma, con la implementación de NSView.
    unsafe {
        let method = msg![class(c"NSView"), c"instanceMethodForSelector:", sel(c"setFrameSize:") => Sel; *const c_void];
        let original: unsafe extern "C" fn(Id, Sel, CgSize) = std::mem::transmute(method);
        original(this, sel(c"setFrameSize:"), size);
    }
    // Mientras se arrastra el borde, AppKit no devuelve el control al bucle: hay que dibujar aquí.
    deliver(Event::Resized);
    redraw_now();
}

extern "C" fn backing_changed(_: Id, _: Sel) {
    deliver(Event::Resized);
}

extern "C" fn should_close(_: Id, _: Sel, _: Id) -> bool {
    deliver(Event::CloseRequested);
    false
}

/// Si se deja seguir, AppKit termina el proceso sin más: antes hay que darle a la aplicación la ocasión de guardar, como al cerrar la ventana.
extern "C" fn should_terminate(_: Id, _: Sel, _: Id) -> usize {
    const CANCEL: usize = 0;
    const NOW: usize = 1;
    deliver(Event::CloseRequested);
    // Con un diálogo del sistema abierto la aplicación está ocupada, y se cerrará en cuanto acabe.
    let is_closed = STATE.with(|s| s.get().is_none_or(|state| state.window.closed.get()));
    if is_closed { NOW } else { CANCEL }
}

extern "C" fn became_key(_: Id, _: Sel, _: Id) {
    deliver(Event::Focused(true));
}

extern "C" fn resigned_key(_: Id, _: Sel, _: Id) {
    deliver(Event::Focused(false));
}

extern "C" fn will_turn(_: Id, _: Sel, _: Id) {
    with_window(|window| window.turning.borrow_mut().begin(Instant::now()));
}

extern "C" fn is_full(_: Id, _: Sel, _: Id) {
    has_turned(true);
}

extern "C" fn is_not_full(_: Id, _: Sel, _: Id) {
    has_turned(false);
}

fn has_turned(is_full: bool) {
    let mut goes_back = false;
    with_window(|window| {
        goes_back = window.turning.borrow_mut().end(is_full, Instant::now());
        if goes_back {
            window.toggle_full_screen();
        }
    });
    // Si vuelve atrás no es así como se va a quedar.
    if !goes_back {
        deliver(Event::FullScreen(is_full));
    }
}

extern "C" fn stays_small(_: Id, _: Sel, _: Id) {
    with_window(|window| window.turning.borrow_mut().fail(false));
    deliver(Event::FullScreen(false));
}

extern "C" fn stays_full(_: Id, _: Sel, _: Id) {
    with_window(|window| window.turning.borrow_mut().fail(true));
    deliver(Event::FullScreen(true));
}

fn with_window(work: impl FnOnce(&Window)) {
    if let Some(state) = STATE.with(|s| s.get().cloned()) {
        work(&state.window);
    }
}

extern "C" fn occlusion_changed(_: Id, _: Sel, _: Id) {
    look_at_cover(|_| {});
}

/// Con las pantallas apagadas, el sistema sigue diciendo que la ventana se ve.
extern "C" fn screens_slept(_: Id, _: Sel, _: Id) {
    look_at_cover(|window| window.is_screen_off.set(true));
}

extern "C" fn screens_woke(_: Id, _: Sel, _: Id) {
    look_at_cover(|window| window.is_screen_off.set(false));
}

/// Mira si la ventana se ve después de ese cambio, y lo cuenta si es distinto de lo último que se contó.
fn look_at_cover(change: impl FnOnce(&Window)) {
    let Some(state) = STATE.with(|s| s.get().cloned()) else { return };
    change(&state.window);
    let is_covered = state.window.is_covered();
    if state.window.was_covered.replace(is_covered) != is_covered {
        deliver(Event::Covered(is_covered));
    }
}

/// Destino de las órdenes de menú. AppKit busca quién las atiende y, tras la vista y la ventana, pregunta a su delegado.
extern "C" fn menu(_: Id, _: Sel, item: Id) {
    // SAFETY: el remitente es el NSMenuItem elegido.
    deliver(Event::Menu(unsafe { msg![item, c"tag"; isize] } as u32));
}
