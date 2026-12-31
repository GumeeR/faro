//! Las letras ya convertidas en máscaras, para no rasterizar la misma mil veces.

use faro_base::hash::HashMap;
use std::sync::{Arc, Mutex, PoisonError};

use faro_base::{Affine, FillRule, Point};
use faro_font::{Font, GlyphId};
use faro_gfx::Mask;

use faro_svg::smoothing::{smoothed, toned};

/// Partes en las que se divide un píxel para colocar una letra: las mismas que en Skia.
const STEPS: f32 = 4.0;

/// Lo que pueden ocupar las máscaras guardadas en cada cajón. Al pasarse se vacía entero: rehacerlas es rápido.
const MAX_BYTES: usize = 4 << 20;

/// Cajones con cerrojo propio, para que los hilos que dibujan a la vez casi nunca se esperen.
const SHARDS: usize = 16;

#[derive(Clone, Copy, PartialEq, Eq, Hash)]
struct Key {
    font: u32,
    glyph: GlyphId,
    /// Fracción de píxel, en cuartos: la horizontal y la vertical.
    fraction: (u8, u8),
    /// La parte lineal de la transformación.
    matrix: [u32; 4],
    /// Con el suavizado de macOS, lo claro que es el color.
    tone: Option<u8>,
}

#[derive(Default)]
struct Shard {
    masks: HashMap<Key, Arc<Mask>>,
    bytes: usize,
}

/// Máscaras de letras, compartidas entre hilos y entre un dibujo y el siguiente.
#[derive(Default)]
pub(crate) struct GlyphCache {
    shards: [Mutex<Shard>; SHARDS],
}

/// Dónde cae una letra: el píxel y la fracción.
pub(crate) fn place(at: Point, matrix: &Affine) -> (Point<i32>, (u8, u8)) {
    // Un punto justo entre dos cuartos va al siguiente, como en Skia.
    let split = |v: f32| {
        let v = v + 0.5 / STEPS;
        let whole = v.floor();
        (whole as i32, ((v - whole) * STEPS) as u8)
    };
    // Con el texto derecho solo hay fracciones a lo largo de la línea: así todas las letras se apoyan en el mismo píxel.
    let (is_level, is_upright) = (matrix.b == 0.0 && matrix.c == 0.0, matrix.a == 0.0 && matrix.d == 0.0);
    let (x, fx) = if is_upright && !is_level { ((at.x + 0.5).floor() as i32, 0) } else { split(at.x) };
    let (y, fy) = if is_level { ((at.y + 0.5).floor() as i32, 0) } else { split(at.y) };
    (Point::new(x, y), (fx, fy))
}

impl GlyphCache {
    /// La máscara de una letra y el píxel en el que se coloca. `matrix` pasa las coordenadas del texto a píxeles. Con `tone`, lleva el suavizado de
    /// macOS para un color de ese nivel.
    pub fn get(
        &self,
        font: &Font,
        glyph: GlyphId,
        at: Point,
        matrix: &Affine,
        tone: Option<u8>,
    ) -> (Arc<Mask>, Point<i32>) {
        let (pixel, fraction) = place(matrix.apply(at), matrix);
        let linear = [matrix.a, matrix.b, matrix.c, matrix.d];
        let key = Key { font: font.id(), glyph, fraction, matrix: linear.map(f32::to_bits), tone };
        let shard = &self.shards[(usize::from(glyph) ^ font.id() as usize) % SHARDS];
        // Lo que guarda un cajón nunca queda a medias: si un hilo se cayó con él abierto, sigue valiendo.
        if let Some(found) = shard.lock().unwrap_or_else(PoisonError::into_inner).masks.get(&key) {
            return (found.clone(), pixel);
        }
        let [a, b, c, d] = linear;
        let shift = |v: u8| f32::from(v) / STEPS;
        let own = Affine::new(a, b, c, d, shift(fraction.0), shift(fraction.1));
        let outline = font.outline(glyph);
        let mask = match tone {
            Some(tone) => {
                let scale = matrix.mean_scale().max(1e-6);
                toned(Mask::from_path(&smoothed(&outline, font.size() * scale, scale), FillRule::NonZero, &own), tone)
            }
            None => Mask::from_path(&outline, FillRule::NonZero, &own),
        };
        let mask = Arc::new(mask);
        let mut shard = shard.lock().unwrap_or_else(PoisonError::into_inner);
        if shard.bytes > MAX_BYTES {
            *shard = Shard::default();
        }
        shard.bytes += mask.data().len() + size_of::<Key>() + 64;
        shard.masks.insert(key, mask.clone());
        (mask, pixel)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn las_letras_van_por_cuartos_de_pixel_a_lo_largo_de_la_linea() {
        let level = Affine::scale(2.0, 2.0);
        assert_eq!(place(Point::new(10.0, 5.4), &level), (Point::new(10, 5), (0, 0)));
        assert_eq!(place(Point::new(10.12, 5.5), &level), (Point::new(10, 6), (0, 0)));
        assert_eq!(place(Point::new(10.13, 5.0), &level), (Point::new(10, 5), (1, 0)));
        assert_eq!(place(Point::new(10.9, 5.0), &level), (Point::new(11, 5), (0, 0)));
        assert_eq!(place(Point::new(-0.3, 5.0), &level), (Point::new(-1, 5), (3, 0)));
        let turned = Affine::rotate(std::f32::consts::FRAC_PI_4);
        assert_eq!(place(Point::new(1.5, 2.25), &turned), (Point::new(1, 2), (2, 1)));
    }
}
