//! Letras con colores propios: los emoji.
//!
//! Una letra corriente es una figura del color del texto. Estas son una imagen, o varias figuras de un color cada una, y del texto solo cogen la
//! opacidad. Las usan el texto de SVG y el de la página, que las dibuja `faro-paint`.

use std::collections::HashMap;
use std::sync::{Arc, Mutex, PoisonError};

use faro_base::{Affine, Color, FillRule, Path, Point};
use faro_font::{ColorGlyph, ColorLayer, Font, GlyphId};
use faro_gfx::{Canvas, Extend, Pattern, Surface};

/// Lo que pueden ocupar las imágenes guardadas. Al pasarse se tiran todas: volver a leerlas es rápido.
const MAX_BYTES: usize = 24 << 20;

/// Lado de la mayor imagen que se descodifica. Las de los emoji de Apple miden 160 píxeles.
const MAX_SIDE: u32 = 2048;

/// Tamaño, en píxeles de la pantalla, a partir del cual una letra ya no se coloca en píxeles enteros.
const LARGE: f32 = 256.0;

/// Una letra lista para dibujar.
enum Ready {
    /// Una imagen, y lo que la lleva a las coordenadas del texto con el lápiz en el origen.
    Image(Surface, Affine),
    Layers(Vec<ColorLayer>),
}

impl Ready {
    fn new(font: &Font, glyph: GlyphId, scale: f32) -> Option<Ready> {
        match font.color_glyph(glyph, scale)? {
            ColorGlyph::Layers(layers) => Some(Ready::Layers(layers)),
            ColorGlyph::Image(image) => {
                let (width, height) = faro_image::dimensions(&image.png).ok()?;
                if width.max(height) > MAX_SIDE {
                    return None;
                }
                // De un PNG animado, que no debería haber, solo se quiere el primer fotograma.
                let options = faro_image::Options { max_animation_pixels: 0, ..Default::default() };
                let decoded = faro_image::decode_with(&image.png, &options).ok()?;
                Some(Ready::Image(Surface::from_image(decoded.image()), image.transform))
            }
        }
    }

    fn bytes(&self) -> usize {
        match self {
            // Con las copias reducidas, que se hacen al dibujarla.
            Ready::Image(image, _) => image.bytes().len() * 4 / 3,
            Ready::Layers(layers) => layers.iter().map(|l| size_of_val(l.path.cmds()) + size_of_val(l)).sum(),
        }
    }
}

/// Qué letra: su fuente, su número y los píxeles de la pantalla por unidad.
type Key = (u32, GlyphId, u32);

#[derive(Default)]
struct Known {
    glyphs: HashMap<Key, Option<Arc<Ready>>>,
    bytes: usize,
}

/// Dibuja letras en color y guarda sus imágenes para la próxima vez. Se puede usar desde varios hilos.
#[derive(Default)]
pub struct ColorGlyphs {
    known: Mutex<Known>,
}

impl ColorGlyphs {
    /// Dibuja una letra con el lápiz en `at`, en las coordenadas del lienzo. `color` es el del texto. Falso, sin dibujar nada, si la letra es de
    /// las corrientes.
    pub fn draw(&self, canvas: &mut Canvas<'_>, font: &Font, glyph: GlyphId, at: Point, color: Color) -> bool {
        if !font.has_color() {
            return false;
        }
        let m = canvas.transform();
        // Si se estira más en un sentido que en otro, manda la altura de la letra, como en Skia.
        let scale = m.determinant().abs() / m.a.hypot(m.b);
        if !(scale > 0.0 && scale.is_finite()) {
            return font.color_glyph(glyph, 1.0).is_some();
        }
        let Some(ready) = self.get(font, glyph, scale) else { return false };
        let mut pen = m.apply(at);
        if font.size() * scale <= LARGE {
            pen = whole(pen, &m);
        }
        canvas.save();
        canvas.set_transform(Affine::new(m.a, m.b, m.c, m.d, pen.x, pen.y));
        match &*ready {
            Ready::Image(image, place) => {
                canvas.concat(place);
                canvas.set_opacity(color.a);
                // Con un píxel de sobra por cada lado, para que el borde de la imagen se funda con lo de fuera.
                let area = image.rect().to_f32().outset(faro_base::Sides::all(1.0));
                let pattern = Pattern { extend_x: Extend::None, extend_y: Extend::None, ..Pattern::new(image) };
                canvas.fill_path(&Path::rect(area), FillRule::NonZero, pattern);
            }
            Ready::Layers(layers) => {
                for layer in layers {
                    let own = layer.color.map_or(color, |own| Color { a: own.a * color.a, ..own });
                    canvas.fill_path(&layer.path, FillRule::NonZero, own);
                }
            }
        }
        canvas.restore();
        true
    }

    fn get(&self, font: &Font, glyph: GlyphId, scale: f32) -> Option<Arc<Ready>> {
        let key = (font.id(), glyph, scale.to_bits());
        // Lo que se guarda nunca queda a medias: si un hilo se cayó con el cerrojo echado, sigue valiendo.
        let lock = || self.known.lock().unwrap_or_else(PoisonError::into_inner);
        if let Some(found) = lock().glyphs.get(&key) {
            return found.clone();
        }
        // Se descodifica sin el cerrojo. Si dos hilos lo hacen a la vez, sale lo mismo.
        let ready = Ready::new(font, glyph, scale).map(Arc::new);
        let mut known = lock();
        if known.bytes > MAX_BYTES {
            *known = Known::default();
        }
        known.bytes += ready.as_ref().map_or(0, |r| r.bytes()) + size_of::<Key>() + 64;
        known.glyphs.insert(key, ready.clone());
        ready
    }
}

/// El píxel en el que se apoya una letra en color. Skia le da la posición en cuartos de píxel a lo largo de la línea, y Core Graphics, que las
/// dibuja, la redondea.
fn whole(pen: Point, m: &Affine) -> Point {
    let quarter = |v: f32| (v * 4.0 + 0.5).floor() / 4.0;
    let (is_level, is_upright) = (m.b == 0.0 && m.c == 0.0, m.a == 0.0 && m.d == 0.0);
    let x = if is_upright { pen.x } else { quarter(pen.x) };
    // Core Graphics cuenta hacia arriba: una mitad sube.
    let y = if is_level { (pen.y + 0.5).floor() } else { (quarter(pen.y) - 0.5).ceil() };
    Point::new((x + 0.5).floor(), y)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn el_pixel_de_un_emoji_es_el_de_chromium() {
        let at = |x: f32, y: f32, m: Affine| {
            let p = whole(Point::new(x, y), &m);
            (p.x, p.y)
        };
        // El primer desplazamiento de cada eje en el que Chromium salta al píxel siguiente.
        let level = Affine::scale(2.0, 2.0);
        assert_eq!((at(5.37, 7.49, level), at(5.38, 7.5, level)), ((5.0, 7.0), (6.0, 8.0)));
        let upright = Affine::new(0.0, 1.0, -1.0, 0.0, 0.0, 0.0);
        assert_eq!((at(5.49, 7.62, upright), at(5.5, 7.63, upright)), ((5.0, 7.0), (6.0, 8.0)));
    }
}
