//! La imagen de la ventana en una memoria que también lee la tarjeta gráfica.
//!
//! Con una imagen corriente, el sistema hace otra copia cada vez que se le entrega y le convierte los colores a los de la pantalla con el
//! procesador, punto por punto. Un adorno de diez filas que se mueve sin parar gastaba así casi un tercio de un núcleo. Una `IOSurface` no se copia, y
//! los colores los convierte la gráfica mientras la enseña.

use std::ffi::{c_int, c_void};

use super::objc::{Id, Owned, class, msg, ns_string};
use super::{CfRef, kCGColorSpaceSRGB};
use crate::Painter;

#[link(name = "IOSurface", kind = "framework")]
unsafe extern "C" {
    static kIOSurfaceWidth: Id;
    static kIOSurfaceHeight: Id;
    static kIOSurfaceBytesPerElement: Id;
    static kIOSurfacePixelFormat: Id;
    fn IOSurfaceCreate(properties: Id) -> Id;
    fn IOSurfaceSetValue(surface: Id, key: Id, value: CfRef);
    fn IOSurfaceLock(surface: Id, options: u32, seed: *mut u32) -> c_int;
    fn IOSurfaceUnlock(surface: Id, options: u32, seed: *mut u32) -> c_int;
    fn IOSurfaceGetBaseAddress(surface: Id) -> *mut c_void;
    fn IOSurfaceGetBytesPerRow(surface: Id) -> usize;
    fn IOSurfaceIsInUse(surface: Id) -> bool;
}

/// Azul, verde, rojo y opacidad: el orden que entienden todas las gráficas.
const BGRA: u32 = u32::from_be_bytes(*b"BGRA");
/// Solo se va a leer.
const READ_ONLY: u32 = 1;

/// Una superficie de `width` por `height` puntos.
#[derive(Debug)]
struct Surface {
    object: Owned,
    width: usize,
    height: usize,
}

impl Surface {
    fn new(width: usize, height: usize) -> Option<Surface> {
        let number = |value: usize| {
            // SAFETY: `alloc` e `initWithUnsignedInteger:` son de NSNumber, y el resultado es nuestro.
            unsafe {
                let number = msg![class(c"NSNumber"), c"alloc"; Id];
                Owned::from_new(msg![number, c"initWithUnsignedInteger:", value => usize; Id])
            }
        };
        // SAFETY: el diccionario se queda con su propia referencia de cada número. `IOSurfaceCreate` lo lee y da la propiedad de la superficie, o nulo.
        // El espacio de color es una cadena del sistema que vive siempre.
        unsafe {
            let properties = Owned::from_new(msg![class(c"NSMutableDictionary"), c"new"; Id]);
            for (key, value) in [
                (kIOSurfaceWidth, width),
                (kIOSurfaceHeight, height),
                (kIOSurfaceBytesPerElement, 4),
                (kIOSurfacePixelFormat, BGRA as usize),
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
    fn is_in_use(&self) -> bool {
        // SAFETY: la superficie está viva.
        unsafe { IOSurfaceIsInUse(self.object.id()) }
    }

    /// Da sus filas, cada una con `width` puntos. `None` si no se puede llegar a su memoria.
    fn with_rows<T>(
        &self,
        options: u32,
        work: impl FnOnce(&mut dyn Iterator<Item = &mut [[u8; 4]]>) -> T,
    ) -> Option<T> {
        let surface = self.object.id();
        // SAFETY: entre `Lock` y `Unlock` la memoria es del procesador y mide `stride · height`, con `stride` de al menos `width · 4`. Cada fila se da
        // una sola vez, y ninguna sale de `work`.
        unsafe {
            if IOSurfaceLock(surface, options, std::ptr::null_mut()) != 0 {
                return None;
            }
            let (base, stride) = (IOSurfaceGetBaseAddress(surface).cast::<u8>(), IOSurfaceGetBytesPerRow(surface));
            let out = (!base.is_null() && stride >= self.width * 4).then(|| {
                let row = |y: usize| std::slice::from_raw_parts_mut(base.add(y * stride).cast::<[u8; 4]>(), self.width);
                work(&mut (0..self.height).map(row))
            });
            IOSurfaceUnlock(surface, options, std::ptr::null_mut());
            out
        }
    }

    /// Pide a `paint` cada fila, en RGBA, y la deja en su sitio.
    fn write(&self, paint: &mut Painter<'_, '_>) -> bool {
        let mut row = vec![[0; 4]; self.width];
        let write = |rows: &mut dyn Iterator<Item = &mut [[u8; 4]]>| {
            for (y, to) in rows.enumerate() {
                let ready = paint(y, &mut row).filter(|ready| ready.len() == row.len());
                for (to, [r, g, b, a]) in to.iter_mut().zip(ready.unwrap_or(&row)) {
                    *to = [*b, *g, *r, *a];
                }
            }
        };
        self.with_rows(0, write).is_some()
    }
}

/// Una franja de la ventana. Mientras el sistema enseña una superficie se escribe en otra: si no, se vería a medio cambiar.
#[derive(Debug)]
pub(super) struct Strip {
    pub layer: Owned,
    /// La última es la que se ve.
    surfaces: Vec<Surface>,
}

impl Strip {
    pub fn new(layer: Owned) -> Strip {
        Strip { layer, surfaces: Vec::new() }
    }

    /// Enseña `height` filas de `width` puntos. `paint` escribe cada una, en RGBA premultiplicado. Falso si el sistema no da memoria.
    pub fn show(&mut self, (width, height): (usize, usize), paint: &mut Painter<'_, '_>) -> bool {
        /// La que se ve, la que se va a ver y la que se escribe.
        const MOST: usize = 3;
        self.surfaces.retain(|surface| (surface.width, surface.height) == (width, height));
        let hidden = self.surfaces.len().saturating_sub(1);
        let free = self.surfaces[..hidden].iter().position(|surface| !surface.is_in_use());
        let next = match free {
            Some(at) => self.surfaces.remove(at),
            // Si están todas ocupadas, la que lleva más tiempo sin verse.
            None if self.surfaces.len() >= MOST => self.surfaces.remove(0),
            None => match Surface::new(width, height) {
                Some(surface) => surface,
                None => return false,
            },
        };
        if !next.write(paint) {
            return false;
        }
        // SAFETY: `contents` admite una `IOSurface`, y la capa se queda con su propia referencia.
        unsafe { msg![self.layer.id(), c"setContents:", next.object.id() => Id; ()] };
        self.surfaces.push(next);
        true
    }

    /// Añade a `out` lo que se está viendo, en RGBA.
    pub fn read(&self, out: &mut Vec<u8>) {
        let Some(shown) = self.surfaces.last() else { return };
        shown.with_rows(READ_ONLY, |rows| {
            rows.for_each(|row| out.extend(row.iter().flat_map(|[b, g, r, a]| [*r, *g, *b, *a])));
        });
    }
}
