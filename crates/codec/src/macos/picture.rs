//! Una imagen de CoreVideo: vive en memoria que comparten el chip de vídeo y el procesador, y aquí solo se lee.

use std::ffi::c_void;
use std::ptr::null_mut;
use std::slice;

use super::cf::{Owned, Ref, is_equal};
use crate::format::{Color, Matrix};
use crate::pixels::{self, Planes};

#[link(name = "CoreVideo", kind = "framework")]
unsafe extern "C" {
    fn CVPixelBufferLockBaseAddress(buffer: Ref, flags: u64) -> i32;
    fn CVPixelBufferUnlockBaseAddress(buffer: Ref, flags: u64) -> i32;
    fn CVPixelBufferGetPixelFormatType(buffer: Ref) -> u32;
    fn CVPixelBufferGetWidth(buffer: Ref) -> usize;
    fn CVPixelBufferGetHeight(buffer: Ref) -> usize;
    fn CVPixelBufferGetPlaneCount(buffer: Ref) -> usize;
    fn CVPixelBufferGetBaseAddressOfPlane(buffer: Ref, plane: usize) -> *mut c_void;
    fn CVPixelBufferGetBytesPerRowOfPlane(buffer: Ref, plane: usize) -> usize;
    fn CVPixelBufferGetHeightOfPlane(buffer: Ref, plane: usize) -> usize;
    fn CVPixelBufferGetIOSurface(buffer: Ref) -> Ref;
    fn CVBufferSetAttachment(buffer: Ref, key: Ref, value: Ref, mode: u32);
    static kCVImageBufferCGColorSpaceKey: Ref;
    static kCVImageBufferTransferFunctionKey: Ref;
    static kCVImageBufferTransferFunction_SMPTE_ST_2084_PQ: Ref;
    static kCVImageBufferTransferFunction_ITU_R_2100_HLG: Ref;
    fn CVBufferCopyAttachment(buffer: Ref, key: Ref, mode: *mut u32) -> Ref;
    static kCVImageBufferYCbCrMatrixKey: Ref;
    static kCVImageBufferYCbCrMatrix_ITU_R_601_4: Ref;
    static kCVImageBufferYCbCrMatrix_ITU_R_709_2: Ref;
    static kCVImageBufferYCbCrMatrix_SMPTE_240M_1995: Ref;
    static kCVImageBufferYCbCrMatrix_ITU_R_2020: Ref;
}

#[link(name = "CoreGraphics", kind = "framework")]
unsafe extern "C" {
    fn CGColorSpaceCreateWithName(name: Ref) -> Ref;
    static kCGColorSpaceSRGB: Ref;
}

/// Bloquear solo para leer.
const READ_ONLY: u64 = 1;

/// Cómo están puestos los valores en un formato de dos planos.
struct Layout {
    name: [u8; 4],
    is_deep: bool,
    shrink: (bool, bool),
    is_full: bool,
}

const fn layout(name: &[u8; 4], is_deep: bool, shrink: (bool, bool), is_full: bool) -> Layout {
    Layout { name: *name, is_deep, shrink, is_full }
}

/// Los formatos que se saben leer. El descodificador elige el que menos trabajo le da.
const LAYOUTS: [Layout; 12] = [
    layout(b"420v", false, (true, true), false),
    layout(b"420f", false, (true, true), true),
    layout(b"422v", false, (true, false), false),
    layout(b"422f", false, (true, false), true),
    layout(b"444v", false, (false, false), false),
    layout(b"444f", false, (false, false), true),
    layout(b"x420", true, (true, true), false),
    layout(b"xf20", true, (true, true), true),
    layout(b"x422", true, (true, false), false),
    layout(b"xf22", true, (true, false), true),
    layout(b"x444", true, (false, false), false),
    layout(b"xf44", true, (false, false), true),
];

/// Los nombres de los formatos que se saben leer.
pub fn formats() -> impl Iterator<Item = i32> {
    LAYOUTS.iter().map(|layout| i32::from_be_bytes(layout.name))
}

/// El nombre con el que CoreVideo llama a una fórmula, si tiene uno.
pub fn matrix_name(matrix: Matrix) -> Option<Ref> {
    // SAFETY: son constantes que CoreVideo rellena al cargarse, antes de que se ejecute nada nuestro.
    unsafe {
        match matrix {
            Matrix::Bt601 => Some(kCVImageBufferYCbCrMatrix_ITU_R_601_4),
            Matrix::Bt709 => Some(kCVImageBufferYCbCrMatrix_ITU_R_709_2),
            Matrix::Smpte240 => Some(kCVImageBufferYCbCrMatrix_SMPTE_240M_1995),
            Matrix::Bt2020 => Some(kCVImageBufferYCbCrMatrix_ITU_R_2020),
            Matrix::Unknown => None,
        }
    }
}

/// Un búfer de imagen del que tenemos una referencia.
#[derive(Debug)]
pub struct Picture {
    buffer: Owned,
    width: u32,
    height: u32,
}

// SAFETY: después de recibirla nadie escribe en ella, y CoreVideo permite bloquearla para leer desde varios hilos a la vez.
unsafe impl Sync for Picture {}

impl Picture {
    /// Se queda con una referencia a la imagen que da el descodificador. `None` si es nula o está vacía.
    ///
    /// # Safety
    ///
    /// `buffer` tiene que ser nulo o un `CVPixelBuffer` vivo.
    pub unsafe fn new(buffer: Ref) -> Option<Picture> {
        // SAFETY: lo garantiza quien llama.
        let buffer = unsafe { Owned::from_borrowed(buffer)? };
        // SAFETY: es un búfer de imagen vivo.
        let (width, height) = unsafe { (CVPixelBufferGetWidth(buffer.get()), CVPixelBufferGetHeight(buffer.get())) };
        let (width, height) = (u32::try_from(width).ok()?, u32::try_from(height).ok()?);
        let picture = Picture { buffer, width, height };
        picture.set_colors();
        (width > 0 && height > 0).then_some(picture)
    }

    /// Le dice al sistema que los colores son los de la web, que es como los convierte [`to_rgba`](Self::to_rgba): así se ve igual lo pinte quien lo pinte.
    /// Los de alto rango se dejan como están, porque los sabe adaptar a la pantalla.
    fn set_colors(&self) {
        /// Que también lo sepan las copias.
        const PROPAGATE: u32 = 1;
        // SAFETY: el búfer está vivo y aún no lo tiene nadie más; las claves y los nombres son constantes, y lo que se crea se suelta solo.
        unsafe {
            let buffer = self.buffer.get();
            let curve = Owned::from_new(CVBufferCopyAttachment(buffer, kCVImageBufferTransferFunctionKey, null_mut()));
            let bright =
                [kCVImageBufferTransferFunction_SMPTE_ST_2084_PQ, kCVImageBufferTransferFunction_ITU_R_2100_HLG];
            if curve.is_some_and(|curve| bright.iter().any(|name| is_equal(curve.get(), *name))) {
                return;
            }
            if let Some(space) = Owned::from_new(CGColorSpaceCreateWithName(kCGColorSpaceSRGB)) {
                CVBufferSetAttachment(buffer, kCVImageBufferCGColorSpaceKey, space.get(), PROPAGATE);
            }
        }
    }

    /// Lo que se le da a una capa del sistema para que la enseñe. Nulo si no está en memoria que pueda compartir.
    pub fn layer_contents(&self) -> *const c_void {
        // SAFETY: el búfer está vivo. Lo que devuelve es suyo: dura lo que él.
        unsafe { CVPixelBufferGetIOSurface(self.buffer.get()) }
    }

    pub fn size(&self) -> (u32, u32) {
        (self.width, self.height)
    }

    /// La fórmula que dice el propio búfer.
    fn matrix(&self) -> Matrix {
        // SAFETY: el búfer está vivo, la clave es una constante y se admite no pedir el modo. El resultado es nuestro.
        let told = unsafe {
            Owned::from_new(CVBufferCopyAttachment(self.buffer.get(), kCVImageBufferYCbCrMatrixKey, null_mut()))
        };
        let Some(told) = told else { return Matrix::Unknown };
        let all = [Matrix::Bt709, Matrix::Bt601, Matrix::Bt2020, Matrix::Smpte240];
        // SAFETY: los dos son objetos vivos: uno es nuestro y el otro una constante.
        let is_it = |matrix: &Matrix| matrix_name(*matrix).is_some_and(|name| unsafe { is_equal(told.get(), name) });
        all.into_iter().find(is_it).unwrap_or(Matrix::Unknown)
    }

    /// Escribe la imagen en RGBA. Si no se puede leer, queda en negro.
    pub fn to_rgba(&self, out: &mut Vec<u8>) {
        let buffer = self.buffer.get();
        let (width, height) = (self.width as usize, self.height as usize);
        // SAFETY: el búfer está vivo.
        let (name, planes) = unsafe { (CVPixelBufferGetPixelFormatType(buffer), CVPixelBufferGetPlaneCount(buffer)) };
        let layout = LAYOUTS.iter().find(|layout| layout.name == name.to_be_bytes()).filter(|_| planes == 2);
        let empty = Layout { name: [0; 4], ..LAYOUTS[0] };
        let layout = layout.unwrap_or(&empty);
        // SAFETY: el búfer está vivo; si se bloquea, `Lock` lo desbloquea al salir.
        let lock = (layout.name != empty.name && unsafe { CVPixelBufferLockBaseAddress(buffer, READ_ONLY) } == 0)
            .then_some(Lock(buffer));
        let plane = |index: usize| -> (&[u8], usize) {
            if lock.is_none() {
                return (&[], 0);
            }
            // SAFETY: el búfer está bloqueado y tiene dos planos. Cada uno ocupa `alto * octetos por fila` desde su dirección, y mientras `lock` siga vivo
            // no se mueve ni escribe nadie en él.
            unsafe {
                let stride = CVPixelBufferGetBytesPerRowOfPlane(buffer, index);
                let data = CVPixelBufferGetBaseAddressOfPlane(buffer, index);
                let len = stride * CVPixelBufferGetHeightOfPlane(buffer, index);
                if data.is_null() { (&[], 0) } else { (slice::from_raw_parts(data.cast_const().cast(), len), stride) }
            }
        };
        let ((luma, luma_stride), (chroma, chroma_stride)) = (plane(0), plane(1));
        let color = Color { matrix: self.matrix(), is_full: layout.is_full };
        let (is_deep, shrink) = (layout.is_deep, layout.shrink);
        let planes = Planes { width, height, luma, luma_stride, chroma, chroma_stride, is_deep, shrink, color };
        pixels::to_rgba(&planes, out);
    }
}

/// Un búfer bloqueado para leerlo.
struct Lock(Ref);

impl Drop for Lock {
    fn drop(&mut self) {
        // SAFETY: lo bloqueó quien creó esto, con las mismas opciones, y el búfer sigue vivo porque `Picture` lo tiene.
        unsafe { CVPixelBufferUnlockBaseAddress(self.0, READ_ONLY) };
    }
}
