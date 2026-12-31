//! Glifos con colores propios: los emoji y las fuentes de iconos.

use faro_base::{Affine, Color, Path, Point};

use crate::synth;
use crate::tables::sbix::Bitmap;

/// Un glifo que no se pinta con el color del texto.
#[derive(Debug, Clone)]
pub enum ColorGlyph {
    /// Una imagen.
    Image(GlyphImage),
    /// Varios dibujos, del de más abajo al de más arriba.
    Layers(Vec<ColorLayer>),
}

/// La imagen de un glifo.
#[derive(Debug, Clone, PartialEq)]
pub struct GlyphImage {
    /// El archivo PNG, sin descodificar.
    pub png: Vec<u8>,
    /// De los píxeles de la imagen, con el (0, 0) arriba a la izquierda, a los del texto, con el lápiz en el origen y
    /// la y hacia abajo. Chromium la coloca después en píxeles enteros.
    pub transform: Affine,
}

/// Una de las capas de un glifo.
#[derive(Debug, Clone)]
pub struct ColorLayer {
    /// Su dibujo, como el que da [`Font::outline`](crate::Font::outline).
    pub path: Path,
    /// Su color, o `None` si es el del texto.
    pub color: Option<Color>,
}

impl GlyphImage {
    /// `size` son los píxeles de CSS que mide un em en la imagen, y `corner`, dónde está la esquina inferior izquierda
    /// de la caja del glifo, que es desde donde ella cuenta. También en píxeles, y con la y hacia abajo.
    pub(crate) fn new(bitmap: Bitmap, size: f32, corner: Point, is_oblique: bool) -> GlyphImage {
        let scale = size / f32::from(bitmap.ppem.max(1));
        let (width, height) = (bitmap.width as f32, bitmap.height as f32);
        let left = corner.x + f32::from(bitmap.origin.0) * scale;
        let top = corner.y - (f32::from(bitmap.origin.1) + height) * scale;
        let place = if bitmap.is_mirrored {
            Affine::new(-scale, 0.0, 0.0, scale, left + width * scale, top)
        } else {
            Affine::new(scale, 0.0, 0.0, scale, left, top)
        };
        let slant = Affine::new(1.0, 0.0, if is_oblique { -synth::SLANT } else { 0.0 }, 1.0, 0.0, 0.0);
        GlyphImage { png: bitmap.png, transform: slant.then_inner(&place) }
    }
}
