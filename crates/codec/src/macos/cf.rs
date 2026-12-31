//! CoreFoundation: los objetos con los que se le explican las cosas a los demás.
//!
//! Todos llevan una cuenta de referencias. La regla de Apple es que quien llama a una función con `Create` o `Copy` en el nombre tiene que soltar lo que
//! devuelve, y quien llama a una con `Get` no. De eso se ocupa [`Owned`].

use std::ffi::{CStr, c_char, c_void};
use std::ptr::{NonNull, null};

/// Un objeto cualquiera de CoreFoundation, o nulo.
pub type Ref = *const c_void;

/// Las funciones con las que una colección retiene y suelta lo que guarda. Solo se usa su dirección.
#[repr(C)]
struct Callbacks([u8; 0]);

#[link(name = "CoreFoundation", kind = "framework")]
unsafe extern "C" {
    fn CFRetain(object: Ref) -> Ref;
    fn CFRelease(object: Ref);
    fn CFEqual(a: Ref, b: Ref) -> u8;
    fn CFNumberCreate(allocator: Ref, kind: isize, value: *const c_void) -> Ref;
    fn CFStringCreateWithCString(allocator: Ref, text: *const c_char, encoding: u32) -> Ref;
    fn CFDataCreate(allocator: Ref, bytes: *const u8, len: isize) -> Ref;
    fn CFArrayCreate(allocator: Ref, values: *const Ref, count: isize, callbacks: *const Callbacks) -> Ref;
    fn CFDictionaryCreate(
        allocator: Ref,
        keys: *const Ref,
        values: *const Ref,
        count: isize,
        key_callbacks: *const Callbacks,
        value_callbacks: *const Callbacks,
    ) -> Ref;
    static kCFTypeArrayCallBacks: Callbacks;
    static kCFTypeDictionaryKeyCallBacks: Callbacks;
    static kCFTypeDictionaryValueCallBacks: Callbacks;
    static kCFBooleanTrue: Ref;
    static kCFBooleanFalse: Ref;
}

/// Una referencia propia, que se suelta sola.
#[derive(Debug)]
pub struct Owned(NonNull<c_void>);

// SAFETY: la cuenta de referencias de CoreFoundation es atómica, y por aquí solo pasan objetos que no cambian después de crearlos, o que Apple permite usar
// desde cualquier hilo de uno en uno (las sesiones y los búferes de imagen).
unsafe impl Send for Owned {}

impl Owned {
    /// Toma posesión de lo que devuelve una función `Create` o `Copy`. `None` si es nulo.
    ///
    /// # Safety
    ///
    /// Tiene que ser nulo, o un objeto vivo con una referencia que nos toque soltar a nosotros.
    pub unsafe fn from_new(object: Ref) -> Option<Owned> {
        NonNull::new(object.cast_mut()).map(Owned)
    }

    /// Añade una referencia nuestra a un objeto prestado. `None` si es nulo.
    ///
    /// # Safety
    ///
    /// Tiene que ser nulo o un objeto vivo.
    pub unsafe fn from_borrowed(object: Ref) -> Option<Owned> {
        let object = NonNull::new(object.cast_mut())?;
        // SAFETY: no es nulo, y quien llama garantiza que está vivo.
        unsafe { CFRetain(object.as_ptr()) };
        Some(Owned(object))
    }

    /// El objeto, prestado.
    pub fn get(&self) -> Ref {
        self.0.as_ptr()
    }
}

impl Drop for Owned {
    fn drop(&mut self) {
        // SAFETY: los constructores garantizan que tenemos una referencia, y solo se suelta aquí.
        unsafe { CFRelease(self.0.as_ptr()) }
    }
}

/// Si dos objetos dicen lo mismo.
///
/// # Safety
///
/// Los dos tienen que ser nulos u objetos vivos.
pub unsafe fn is_equal(a: Ref, b: Ref) -> bool {
    // SAFETY: `CFEqual` no admite nulos, que se descartan antes; lo demás lo garantiza quien llama.
    !a.is_null() && !b.is_null() && unsafe { CFEqual(a, b) } != 0
}

/// Un número entero.
pub fn number(value: i32) -> Option<Owned> {
    const INT32: isize = 3;
    // SAFETY: el tipo que se declara es el de `value`, que CoreFoundation copia. El resultado es nuestro.
    unsafe { Owned::from_new(CFNumberCreate(null(), INT32, (&raw const value).cast())) }
}

/// Un texto.
pub fn string(text: &'static CStr) -> Option<Owned> {
    const UTF8: u32 = 0x0800_0100;
    // SAFETY: acaba en cero, y CoreFoundation lo copia. El resultado es nuestro.
    unsafe { Owned::from_new(CFStringCreateWithCString(null(), text.as_ptr(), UTF8)) }
}

/// Una copia de unos octetos.
pub fn data(bytes: &[u8]) -> Option<Owned> {
    // SAFETY: el puntero y la medida son los del trozo, que CoreFoundation copia. El resultado es nuestro.
    unsafe { Owned::from_new(CFDataCreate(null(), bytes.as_ptr(), bytes.len() as isize)) }
}

/// Verdadero o falso. Son dos objetos que viven siempre.
pub fn boolean(value: bool) -> Ref {
    // SAFETY: son constantes que CoreFoundation rellena al cargarse, antes de que se ejecute nada nuestro.
    unsafe { if value { kCFBooleanTrue } else { kCFBooleanFalse } }
}

/// Una lista, que se queda con una referencia a cada objeto.
pub fn array(values: &[Ref]) -> Option<Owned> {
    debug_assert!(values.iter().all(|value| !value.is_null()));
    // SAFETY: el puntero y la medida son los del trozo; los objetos están vivos porque quien llama los tiene, y con estas funciones la lista los retiene.
    unsafe {
        let count = values.len() as isize;
        Owned::from_new(CFArrayCreate(null(), values.as_ptr(), count, &raw const kCFTypeArrayCallBacks))
    }
}

/// Un diccionario, que se queda con una referencia a cada clave y a cada valor.
pub fn dictionary(pairs: &[(Ref, Ref)]) -> Option<Owned> {
    debug_assert!(pairs.iter().all(|(key, value)| !key.is_null() && !value.is_null()));
    let (keys, values): (Vec<Ref>, Vec<Ref>) = pairs.iter().copied().unzip();
    // SAFETY: las dos listas miden lo mismo; los objetos están vivos porque quien llama los tiene, y con estas funciones el diccionario los retiene.
    unsafe {
        Owned::from_new(CFDictionaryCreate(
            null(),
            keys.as_ptr(),
            values.as_ptr(),
            pairs.len() as isize,
            &raw const kCFTypeDictionaryKeyCallBacks,
            &raw const kCFTypeDictionaryValueCallBacks,
        ))
    }
}
