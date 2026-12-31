//! El runtime de Objective-C y los tipos de C que hacen falta para llamar a AppKit.
//!
//! Una llamada `[objeto metodo:argumento]` es una llamada a `objc_msgSend` con el objeto, el selector y los argumentos, hecha
//! **con la firma exacta del método**: la función no comprueba nada. Por eso [`msg!`] obliga a escribir el tipo de cada
//! argumento y del resultado, y por eso todo el que la usa necesita un bloque `unsafe` con su porqué.

use std::ffi::{CStr, c_char, c_void};

/// Objeto de Objective-C de cualquier clase, o nulo. Enviar un mensaje a un objeto nulo no hace nada y devuelve cero.
pub type Id = *mut c_void;
/// Nombre de un método, ya registrado.
pub type Sel = *const c_void;

/// Objeto nulo.
pub const NIL: Id = std::ptr::null_mut();

#[repr(C)]
#[derive(Debug, Clone, Copy, Default)]
pub struct CgPoint {
    pub x: f64,
    pub y: f64,
}

#[repr(C)]
#[derive(Debug, Clone, Copy, Default)]
pub struct CgSize {
    pub width: f64,
    pub height: f64,
}

#[repr(C)]
#[derive(Debug, Clone, Copy, Default)]
pub struct CgRect {
    pub origin: CgPoint,
    pub size: CgSize,
}

#[repr(C)]
#[derive(Debug, Clone, Copy)]
pub struct NsRange {
    pub location: usize,
    pub length: usize,
}

/// `NSNotFound`
pub const NOT_FOUND: usize = isize::MAX as usize;

#[link(name = "objc")]
unsafe extern "C" {
    pub fn objc_msgSend();
    #[cfg(target_arch = "x86_64")]
    pub fn objc_msgSend_stret();
    fn objc_getClass(name: *const c_char) -> Id;
    fn objc_getProtocol(name: *const c_char) -> Id;
    fn sel_registerName(name: *const c_char) -> Sel;
    fn objc_allocateClassPair(superclass: Id, name: *const c_char, extra: usize) -> Id;
    fn objc_registerClassPair(class: Id);
    fn class_addMethod(class: Id, sel: Sel, imp: unsafe extern "C" fn(), types: *const c_char) -> bool;
    fn class_addProtocol(class: Id, protocol: Id) -> bool;
    fn objc_autoreleasePoolPush() -> *mut c_void;
    fn objc_autoreleasePoolPop(pool: *mut c_void);
    fn objc_release(object: Id);
}

/// Envía un mensaje: `msg![objeto, c"setTitle:", titulo => Id; ()]` es `[objeto setTitle:titulo]`.
///
/// # Safety
///
/// Los tipos de los argumentos y del resultado tienen que ser los del método, y el objeto tiene que entenderlo.
macro_rules! msg {
    ($object:expr, $sel:literal $(, $arg:expr => $ty:ty)*; $ret:ty) => {{
        let send: unsafe extern "C" fn($crate::platform::objc::Id, $crate::platform::objc::Sel $(, $ty)*) -> $ret =
            std::mem::transmute($crate::platform::objc::objc_msgSend as unsafe extern "C" fn());
        send($object, $crate::platform::objc::sel($sel) $(, $arg)*)
    }};
}
pub(crate) use msg;

/// Como `msg!` para los métodos sin argumentos que devuelven un `NSRect`. En x86-64, los resultados que no caben en dos
/// registros se devuelven por memoria y hay que llamar a otra función.
///
/// # Safety
///
/// El método tiene que existir y devolver un `NSRect`.
pub unsafe fn msg_rect(object: Id, name: &'static CStr) -> CgRect {
    if object.is_null() {
        return CgRect::default();
    }
    #[cfg(target_arch = "x86_64")]
    let function = objc_msgSend_stret as unsafe extern "C" fn();
    #[cfg(not(target_arch = "x86_64"))]
    let function = objc_msgSend as unsafe extern "C" fn();
    // SAFETY: quien llama garantiza la firma; el compilador se ocupa del puntero oculto al resultado.
    unsafe {
        let send: unsafe extern "C" fn(Id, Sel) -> CgRect = std::mem::transmute(function);
        send(object, sel(name))
    }
}

/// Selector de un nombre. El runtime los guarda en una tabla: el mismo nombre da siempre el mismo puntero.
pub fn sel(name: &'static CStr) -> Sel {
    // SAFETY: `name` acaba en cero, y el runtime copia lo que necesita.
    unsafe { sel_registerName(name.as_ptr()) }
}

/// Clase por su nombre.
///
/// # Panics
///
/// Si no existe. Solo se piden clases de AppKit y de QuartzCore, que están enlazadas.
pub fn class(name: &'static CStr) -> Id {
    // SAFETY: `name` acaba en cero.
    let class = unsafe { objc_getClass(name.as_ptr()) };
    assert!(!class.is_null(), "no existe la clase {name:?}");
    class
}

/// Ejecuta algo con una reserva de liberación automática: los objetos temporales que cree AppKit se sueltan al salir.
pub fn autorelease_pool<T>(body: impl FnOnce() -> T) -> T {
    struct Pool(*mut c_void);
    impl Drop for Pool {
        fn drop(&mut self) {
            // SAFETY: es la reserva que se abrió en este mismo hilo, y las de dentro ya se han cerrado.
            unsafe { objc_autoreleasePoolPop(self.0) }
        }
    }
    // SAFETY: siempre se puede abrir una reserva; `Pool` la cierra incluso si hay un pánico.
    let _pool = Pool(unsafe { objc_autoreleasePoolPush() });
    body()
}

/// Objeto del que tenemos una referencia propia, que se suelta sola.
#[derive(Debug)]
pub struct Owned(Id);

impl Owned {
    /// Toma posesión de un objeto recién creado con `alloc`, `new` o `copy`.
    ///
    /// # Safety
    ///
    /// La referencia tiene que ser nuestra y de nadie más, o el objeto se liberaría dos veces.
    pub unsafe fn from_new(object: Id) -> Owned {
        Owned(object)
    }

    /// El objeto, prestado.
    pub fn id(&self) -> Id {
        self.0
    }
}

impl Drop for Owned {
    fn drop(&mut self) {
        // SAFETY: `from_new` garantiza que la referencia es nuestra. `objc_release` admite nulos.
        unsafe { objc_release(self.0) }
    }
}

/// `NSString` con el contenido de un texto.
pub fn ns_string(text: &str) -> Owned {
    const UTF8: usize = 4;
    // SAFETY: las firmas son las de NSString, que copia los bytes; `alloc`/`init` nos da la propiedad del resultado.
    unsafe {
        let string = msg![class(c"NSString"), c"alloc"; Id];
        Owned::from_new(msg![string, c"initWithBytes:length:encoding:",
            text.as_ptr().cast() => *const c_void, text.len() => usize, UTF8 => usize; Id])
    }
}

/// Texto de un `NSString`. Vacío si es nulo.
///
/// # Safety
///
/// `string` tiene que ser nulo o un `NSString`.
pub unsafe fn from_ns_string(string: Id) -> String {
    // SAFETY: lo garantiza quien llama. `UTF8String` acaba en cero y vive hasta que se cierre la reserva.
    unsafe {
        let bytes = msg![string, c"UTF8String"; *const c_char];
        if bytes.is_null() { String::new() } else { CStr::from_ptr(bytes).to_string_lossy().into_owned() }
    }
}

/// Clase nueva a medio definir.
pub struct ClassBuilder(Id);

impl ClassBuilder {
    /// Empieza una clase que hereda de otra. El nombre no puede estar en uso.
    pub fn new(name: &'static CStr, superclass: &'static CStr) -> ClassBuilder {
        // SAFETY: los dos nombres acaban en cero y `class` devuelve una clase válida.
        let pair = unsafe { objc_allocateClassPair(class(superclass), name.as_ptr(), 0) };
        assert!(!pair.is_null(), "la clase {name:?} ya existe");
        ClassBuilder(pair)
    }

    /// Añade o redefine un método. `types` es su firma con la codificación de Objective-C (`v@:@` es `void (id, SEL, id)`).
    ///
    /// # Safety
    ///
    /// `function` tiene que ser una función `extern "C"` con la firma que dice `types`: `(Id, Sel, argumentos…) -> resultado`.
    pub unsafe fn method(&mut self, name: &'static CStr, types: &'static CStr, function: *const c_void) -> &mut Self {
        // SAFETY: la clase aún no está registrada, y quien llama garantiza que la firma es la del método.
        let added = unsafe {
            let imp = std::mem::transmute::<*const c_void, unsafe extern "C" fn()>(function);
            class_addMethod(self.0, sel(name), imp, types.as_ptr())
        };
        assert!(added, "el método {name:?} está repetido");
        self
    }

    /// Declara que la clase cumple un protocolo.
    pub fn protocol(&mut self, name: &'static CStr) -> &mut Self {
        // SAFETY: nombre acabado en cero; si el protocolo no está cargado, `class_addProtocol` no hace nada con el nulo.
        unsafe {
            let protocol = objc_getProtocol(name.as_ptr());
            if !protocol.is_null() {
                class_addProtocol(self.0, protocol);
            }
        }
        self
    }

    /// Termina la clase. Desde aquí se puede usar.
    pub fn register(self) {
        // SAFETY: es la clase que creó `new`, y se registra una sola vez porque `self` se consume.
        unsafe { objc_registerClassPair(self.0) }
    }
}
