//! Memoria que también lee la tarjeta gráfica.
//!
//! Con una imagen corriente, el sistema hace otra copia cada vez que se le entrega y le convierte los colores a los de la pantalla con el
//! procesador, punto por punto. Un adorno de diez filas que se mueve sin parar gastaba así casi un tercio de un núcleo. Una
//! `IOSurface` no se copia, y los colores los convierte la gráfica mientras la enseña.

use std::ffi::{c_int, c_void};
use std::ptr::NonNull;
use std::sync::Arc;

use super::objc::{Id, Owned, class, msg, ns_string};
use super::{CfRef, kCGColorSpaceSRGB};

#[link(name = "IOSurface", kind = "framework")]
unsafe extern "C" {
    static kIOSurfaceWidth: Id;
    static kIOSurfaceHeight: Id;
    static kIOSurfaceBytesPerElement: Id;
    static kIOSurfacePixelFormat: Id;
    static kIOSurfaceCacheMode: Id;
    fn IOSurfaceCreate(properties: Id) -> Id;
    fn IOSurfaceSetValue(surface: Id, key: Id, value: CfRef);
    fn IOSurfaceLock(surface: Id, options: u32, seed: *mut u32) -> c_int;
    fn IOSurfaceUnlock(surface: Id, options: u32, seed: *mut u32) -> c_int;
    fn IOSurfaceGetBaseAddress(surface: Id) -> *mut c_void;
    fn IOSurfaceGetBytesPerRow(surface: Id) -> usize;
    fn IOSurfaceIsInUse(surface: Id) -> bool;
}

/// Rojo, verde, azul y opacidad: el orden en el que se dibuja.
const RGBA: u32 = u32::from_be_bytes(*b"RGBA");
/// Lo que se escribe pasa enseguida a la memoria (`kIOMapWriteThruCache`). Leer y mezclar cuesta lo mismo que en memoria corriente; copiar filas
/// enteras, la mitad que con el modo que trae.
const WRITE_THROUGH: usize = 2 << 8;
/// Solo se va a leer.
const READ_ONLY: u32 = 1;

/// Una superficie de `width` por `height` puntos, transparente al crearla. A su memoria se llega con [`Held`].
#[derive(Debug)]
pub(crate) struct Surface {
    object: Owned,
    width: usize,
    height: usize,
}

// SAFETY: las funciones de IOSurface se pueden llamar desde cualquier hilo, y soltar la última referencia, también. A la memoria solo se llega con
// `Held`, que no deja escribir mientras haya alguien más que pueda leerla.
unsafe impl Send for Surface {}
// SAFETY: igual.
unsafe impl Sync for Surface {}

impl Surface {
    /// `None` si el sistema no da memoria.
    pub fn new(width: usize, height: usize) -> Option<Surface> {
        let number = |value: usize| {
            // SAFETY: `alloc` e `initWithUnsignedInteger:` son de NSNumber, y el resultado es nuestro.
            unsafe {
                let number = msg![class(c"NSNumber"), c"alloc"; Id];
                Owned::from_new(msg![number, c"initWithUnsignedInteger:", value => usize; Id])
            }
        };
        // SAFETY: el diccionario se queda con su propia referencia de cada número. `IOSurfaceCreate` lo lee y da la propiedad de la superficie, o
        // nulo. El espacio de color es una cadena del sistema que vive siempre.
        unsafe {
            let properties = Owned::from_new(msg![class(c"NSMutableDictionary"), c"new"; Id]);
            for (key, value) in [
                (kIOSurfaceWidth, width),
                (kIOSurfaceHeight, height),
                (kIOSurfaceBytesPerElement, 4),
                (kIOSurfacePixelFormat, RGBA as usize),
                (kIOSurfaceCacheMode, WRITE_THROUGH),
            ] {
                msg![properties.id(), c"setObject:forKey:", number(value).id() => Id, key => Id; ()];
            }
            let object = IOSurfaceCreate(properties.id());
            if object.is_null() {
                return None;
            }
            IOSurfaceSetValue(object, ns_string("IOSurfaceColorSpace").id(), kCGColorSpaceSRGB);
            Some(Surface { object: Owned::from_new(object), width, height })
        }
    }

    /// Verdadero si el sistema la está enseñando, o aún no la ha soltado.
    pub fn is_in_use(&self) -> bool {
        // SAFETY: la superficie está viva.
        unsafe { IOSurfaceIsInUse(self.object.id()) }
    }

    /// Lo que se le da a una capa para que la enseñe.
    pub fn contents(&self) -> Id {
        self.object.id()
    }
}

/// Una superficie con la que está trabajando el procesador.
#[derive(Debug)]
pub(crate) struct Held {
    surface: Arc<Surface>,
    /// Dónde empieza su memoria, que sigue ahí mientras esté cerrada.
    base: NonNull<[u8; 4]>,
    stride: usize,
    is_ours: bool,
}

// SAFETY: `base` es memoria de la superficie, que va con ella. Para escribir hace falta una referencia exclusiva.
unsafe impl Send for Held {}
// SAFETY: igual.
unsafe impl Sync for Held {}

impl Held {
    /// Para leerla. `None` si no se puede llegar a su memoria.
    pub fn read(surface: &Arc<Surface>) -> Option<Held> {
        Held::lock(surface.clone(), false)
    }

    /// Para escribir en ella. `None` si la tiene alguien más, o si no se puede llegar a su memoria.
    pub fn write(surface: Arc<Surface>) -> Option<Held> {
        // Es la única referencia y se queda aquí dentro: mientras dure, nadie más la puede leer.
        if Arc::strong_count(&surface) == 1 { Held::lock(surface, true) } else { None }
    }

    fn lock(surface: Arc<Surface>, is_ours: bool) -> Option<Held> {
        let (object, options) = (surface.object.id(), if is_ours { 0 } else { READ_ONLY });
        // SAFETY: la superficie está viva. La pareja del cierre está en `drop`, y si no se puede usar se vuelve a abrir aquí.
        unsafe {
            if IOSurfaceLock(object, options, std::ptr::null_mut()) != 0 {
                return None;
            }
            let (base, stride) = (IOSurfaceGetBaseAddress(object), IOSurfaceGetBytesPerRow(object) / 4);
            match NonNull::new(base.cast()).filter(|_| stride >= surface.width) {
                Some(base) => Some(Held { surface, base, stride, is_ours }),
                None => {
                    IOSurfaceUnlock(object, options, std::ptr::null_mut());
                    None
                }
            }
        }
    }

    /// Cuántos puntos hay de una fila a la siguiente.
    pub fn stride(&self) -> usize {
        self.stride
    }

    fn len(&self) -> usize {
        self.stride * (self.surface.height - 1) + self.surface.width
    }

    /// Sus puntos, desde el primero.
    pub fn pixels(&self) -> &[[u8; 4]] {
        // SAFETY: desde `base` hay `height` filas de `stride` puntos, que el sistema da a cero y no se mueven mientras esté cerrada. Nadie las
        // cambia: para escribir hace falta ser el único que la tiene.
        unsafe { std::slice::from_raw_parts(self.base.as_ptr(), self.len()) }
    }

    /// Lo mismo, para escribir. Vacío si se cerró solo para leer.
    pub fn pixels_mut(&mut self) -> &mut [[u8; 4]] {
        if !self.is_ours {
            return &mut [];
        }
        // SAFETY: igual, y además es la única referencia que hay a la superficie, así que nadie más la está leyendo ni escribiendo.
        unsafe { std::slice::from_raw_parts_mut(self.base.as_ptr(), self.len()) }
    }

    /// La deja, para enseñarla o para otra vez.
    pub fn release(self) -> Arc<Surface> {
        self.surface.clone()
    }
}

impl Drop for Held {
    fn drop(&mut self) {
        let options = if self.is_ours { 0 } else { READ_ONLY };
        // SAFETY: es la pareja del cierre que se hizo al crearla.
        unsafe { IOSurfaceUnlock(self.surface.object.id(), options, std::ptr::null_mut()) };
    }
}
