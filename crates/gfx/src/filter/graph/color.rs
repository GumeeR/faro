//! De sRGB a luz lineal y al revés.
//!
//! Con 8 bits por canal la luz lineal apenas distingue los oscuros, pero es lo que hacen los navegadores: con más precisión el resultado sería
//! otro.

use std::sync::LazyLock;

use crate::pixel::Pixel;

/// Valores de la tabla. Entre dos de ellos la curva es casi recta.
const STEPS: usize = 4096;

fn table(curve: impl Fn(f32) -> f32) -> Vec<f32> {
    (0..=STEPS).map(|i| curve(i as f32 / STEPS as f32)).collect()
}

pub(super) fn linear(v: f32) -> f32 {
    if v <= 0.040_45 { v / 12.92 } else { ((v + 0.055) / 1.055).powf(2.4) }
}

fn encoded(v: f32) -> f32 {
    if v <= 0.003_130_8 { v * 12.92 } else { 1.055 * v.powf(1.0 / 2.4) - 0.055 }
}

/// Pasa unos píxeles a luz lineal o, sin `to_linear`, de ella a sRGB.
pub(super) fn convert(pixels: &mut [Pixel], to_linear: bool) {
    static LINEAR: LazyLock<Vec<f32>> = LazyLock::new(|| table(linear));
    static ENCODED: LazyLock<Vec<f32>> = LazyLock::new(|| table(encoded));
    let table: &[f32] = if to_linear { &LINEAR } else { &ENCODED };
    let mut last = ([0; 4], [0; 4]);
    for p in pixels {
        if p[3] == 0 {
            continue;
        }
        // Los colores lisos se repiten mucho.
        if last.0 != *p {
            let alpha = f32::from(p[3]);
            let channel = |v: u8| {
                let at = (f32::from(v) / alpha).min(1.0) * STEPS as f32;
                let i = (at as usize).min(STEPS - 1);
                let value = table[i] + (table[i + 1] - table[i]) * (at - i as f32);
                (value * alpha + 0.5) as u8
            };
            last = (*p, [channel(p[0]), channel(p[1]), channel(p[2]), p[3]]);
        }
        *p = last.1;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ida_y_vuelta() {
        let mut pixels = [[255, 128, 0, 255], [64, 32, 0, 128], [0; 4]];
        convert(&mut pixels, true);
        assert_eq!(pixels, [[255, 55, 0, 255], [27, 7, 0, 128], [0; 4]]);
        convert(&mut pixels, false);
        assert_eq!(pixels, [[255, 128, 0, 255], [64, 33, 0, 128], [0; 4]]);
    }
}
