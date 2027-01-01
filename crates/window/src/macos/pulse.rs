//! El refresco de la pantalla.

use std::cell::OnceCell;
use std::ffi::c_void;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::sync_channel;
use std::sync::{Arc, Mutex, PoisonError};
use std::time::{Duration, Instant};

use super::objc::{ClassBuilder, Id, Owned, Sel, autorelease_pool, class, msg, sel};
use super::{CFRelease, CfRef, Window, put_thread_first};

#[link(name = "QuartzCore", kind = "framework")]
unsafe extern "C" {
    fn CACurrentMediaTime() -> f64;
}

/// `CFRunLoopSourceContext`
#[repr(C)]
struct SourceContext {
    version: isize,
    info: *mut c_void,
    retain: *const c_void,
    release: *const c_void,
    describe: *const c_void,
    equal: *const c_void,
    hash: *const c_void,
    schedule: *const c_void,
    cancel: *const c_void,
    perform: extern "C" fn(*mut c_void),
}

#[link(name = "CoreFoundation", kind = "framework")]
unsafe extern "C" {
    static kCFRunLoopCommonModes: CfRef;
    fn CFRunLoopGetCurrent() -> CfRef;
    fn CFRunLoopRun();
    fn CFRunLoopStop(run_loop: CfRef);
    fn CFRunLoopWakeUp(run_loop: CfRef);
    fn CFRunLoopAddSource(run_loop: CfRef, source: CfRef, mode: CfRef);
    fn CFRunLoopSourceCreate(allocator: CfRef, order: isize, context: *mut SourceContext) -> CfRef;
    fn CFRunLoopSourceSignal(source: CfRef);
    fn CFRetain(object: CfRef) -> CfRef;
}

/// Avisa en cada refresco de la pantalla en la que está la ventana, desde un hilo suyo. Mientras no se le pide, o si la ventana no se ve, no gasta
/// nada.
#[derive(Debug)]
pub struct Pulse {
    shared: Arc<Shared>,
    /// El bucle de su hilo, y lo que lo despierta.
    run_loop: CfRef,
    source: CfRef,
}

#[derive(Debug)]
struct Shared {
    is_wanted: AtomicBool,
    is_over: AtomicBool,
    last: Mutex<Option<(Duration, Instant)>>,
}

// SAFETY: Apple documenta que las funciones de CFRunLoop con las que se despierta y se para el de otro hilo se pueden llamar desde cualquiera. Las
// dos referencias son nuestras y se sueltan una vez.
unsafe impl Send for Pulse {}
// SAFETY: igual.
unsafe impl Sync for Pulse {}

/// Lo que usa el hilo del pulso.
struct Local {
    shared: Arc<Shared>,
    link: Owned,
    beat: Box<dyn Fn()>,
}

thread_local! {
    static LOCAL: OnceCell<Local> = const { OnceCell::new() };
}

/// Un objeto que pasa de un hilo a otro.
struct Moved(Owned);
// SAFETY: solo se usa con el enlace de la pantalla, que se crea en el hilo principal y desde entonces es solo del suyo.
unsafe impl Send for Moved {}

impl Window {
    /// Prepara los avisos de cada refresco, que se dan llamando a `beat`. `None` si este sistema no los da: entonces hay que contar el tiempo.
    pub fn pulse(&self, beat: impl Fn() + Send + 'static) -> Option<Pulse> {
        // SAFETY: las firmas son las de NSObject y NSView. El enlace llega prestado, así que se le añade una referencia nuestra; él se queda con la
        // suya del destino.
        let link = autorelease_pool(|| unsafe {
            if !msg![self.view.id(), c"respondsToSelector:", sel(c"displayLinkWithTarget:selector:") => Sel; bool] {
                return None;
            }
            let target = Owned::from_new(msg![register(), c"new"; Id]);
            let link = msg![self.view.id(), c"displayLinkWithTarget:selector:", target.id() => Id, sel(c"faroBeat:") => Sel; Id];
            (!link.is_null()).then(|| Moved(Owned::from_new(CFRetain(link).cast_mut())))
        })?;
        let shared = Arc::new(Shared {
            is_wanted: AtomicBool::new(false),
            is_over: AtomicBool::new(false),
            last: Mutex::default(),
        });
        let (ready, started) = sync_channel(1);
        let local = shared.clone();
        std::thread::Builder::new()
            .name("refresco".into())
            .stack_size(256 << 10)
            .spawn(move || {
                let link = link;
                autorelease_pool(|| listen(local, link.0, Box::new(beat), |ends| drop(ready.send(ends))));
            })
            .ok()?;
        let Ends(run_loop, source) = started.recv().ok()?;
        Some(Pulse { shared, run_loop, source })
    }
}

/// Los dos objetos con los que se avisa a un hilo.
struct Ends(CfRef, CfRef);
// SAFETY: ver `Pulse`.
unsafe impl Send for Ends {}

/// La clase del objeto al que avisa el sistema.
fn register() -> Id {
    static ONCE: std::sync::Once = std::sync::Once::new();
    ONCE.call_once(|| {
        let mut target = ClassBuilder::new(c"FaroPulse", c"NSObject");
        // SAFETY: la función tiene la firma que se dice: recibe el enlace y no devuelve nada.
        unsafe { target.method(c"faroBeat:", c"v@:@", faro_beat as *const c_void) };
        target.register();
    });
    class(c"FaroPulse")
}

/// Atiende al sistema hasta que se suelte el [`Pulse`].
fn listen(shared: Arc<Shared>, link: Owned, beat: Box<dyn Fn()>, tell: impl FnOnce(Ends)) {
    put_thread_first(true);
    // SAFETY: las firmas son las de CoreFoundation y CADisplayLink. El sistema copia el contexto, y no usa las funciones que faltan. La fuente y el
    // bucle que se dan fuera llevan su propia referencia. `invalidate` quita el enlace del bucle y suelta su destino.
    unsafe {
        let none = std::ptr::null();
        let mut context = SourceContext {
            version: 0,
            info: std::ptr::null_mut(),
            retain: none,
            release: none,
            describe: none,
            equal: none,
            hash: none,
            schedule: none,
            cancel: none,
            perform: obey,
        };
        let (run_loop, source) = (CFRunLoopGetCurrent(), CFRunLoopSourceCreate(none, 0, &raw mut context));
        CFRunLoopAddSource(run_loop, source, kCFRunLoopCommonModes);
        msg![link.id(), c"setPaused:", true => bool; ()];
        msg![link.id(), c"addToRunLoop:forMode:",
            msg![class(c"NSRunLoop"), c"currentRunLoop"; Id] => Id, kCFRunLoopCommonModes.cast_mut() => Id; ()];
        LOCAL.with(|local| drop(local.set(Local { shared, link, beat })));
        tell(Ends(CFRetain(run_loop), source));
        CFRunLoopRun();
        LOCAL.with(|local| local.get().map(|local| msg![local.link.id(), c"invalidate"; ()]));
    }
}

/// Han pedido que empiece, que pare o que acabe.
extern "C" fn obey(_: *mut c_void) {
    LOCAL.with(|local| {
        let Some(local) = local.get() else { return };
        // SAFETY: es una propiedad de CADisplayLink, y este es su hilo.
        unsafe {
            msg![local.link.id(), c"setPaused:", !local.shared.is_wanted.load(Ordering::Acquire) => bool; ()];
            if local.shared.is_over.load(Ordering::Acquire) {
                CFRunLoopStop(CFRunLoopGetCurrent());
            }
        }
    });
}

/// La pantalla acaba de refrescarse.
extern "C" fn faro_beat(_: Id, _: Sel, link: Id) {
    LOCAL.with(|local| {
        let Some(local) = local.get().filter(|local| local.shared.is_wanted.load(Ordering::Acquire)) else { return };
        // SAFETY: son propiedades de CADisplayLink, en segundos. La hora va en el reloj de `CACurrentMediaTime`, que se puede mirar siempre.
        let (lasts, ago) =
            unsafe { (msg![link, c"duration"; f64], CACurrentMediaTime() - msg![link, c"timestamp"; f64]) };
        let [lasts, ago] = [lasts, ago].map(|seconds| Duration::try_from_secs_f64(seconds).unwrap_or_default());
        let now = Instant::now();
        let last = Some((lasts, now.checked_sub(ago).unwrap_or(now)));
        *local.shared.last.lock().unwrap_or_else(PoisonError::into_inner) = last;
        autorelease_pool(|| (local.beat)());
    });
}

impl Pulse {
    /// Empieza a avisar, o deja de hacerlo.
    pub fn run(&self, is_wanted: bool) {
        if self.shared.is_wanted.swap(is_wanted, Ordering::AcqRel) != is_wanted {
            self.wake();
        }
    }

    /// Cada cuánto se refresca la pantalla y a qué hora lo hizo la última vez que se avisó. Al pasar la ventana a otra pantalla, cambia solo. `None` si
    /// aún no se ha avisado nunca.
    pub fn last(&self) -> Option<(Duration, Instant)> {
        *self.shared.last.lock().unwrap_or_else(PoisonError::into_inner)
    }

    fn wake(&self) {
        // SAFETY: las dos referencias siguen siendo nuestras.
        unsafe {
            CFRunLoopSourceSignal(self.source);
            CFRunLoopWakeUp(self.run_loop);
        }
    }
}

impl Drop for Pulse {
    fn drop(&mut self) {
        self.shared.is_over.store(true, Ordering::Release);
        self.run(false);
        self.wake();
        // SAFETY: son las dos referencias que se recibieron, y no se vuelven a usar.
        unsafe {
            CFRelease(self.source);
            CFRelease(self.run_loop);
        }
    }
}
