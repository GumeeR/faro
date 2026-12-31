//! Filtros de color: una matriz que mezcla los canales de cada píxel.

use crate::pixel::Pixel;

/// Matriz de 4×5 que da un color nuevo a partir del de un píxel: cada fila es un canal del resultado, y sus columnas lo que
/// pesan el rojo, el verde, el azul, el alfa y un término fijo. Se aplica al color sin premultiplicar, entre 0 y 1, y lo
/// que se sale del intervalo se recorta. Es `feColorMatrix`, y las funciones de `filter` en CSS son casos particulares.
///
/// ```
/// use faro_gfx::ColorMatrix;
/// let negative = ColorMatrix::invert(1.0);
/// assert_eq!(negative.apply([1.0, 0.25, 0.0, 0.5]), [0.0, 0.75, 1.0, 0.5]);
/// ```
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct ColorMatrix(pub [f32; 20]);

/// Una matriz que no toca el alfa ni suma nada.
const fn mix(m: [f32; 9]) -> ColorMatrix {
    let [a, b, c, d, e, f, g, h, i] = m;
    ColorMatrix([a, b, c, 0.0, 0.0, d, e, f, 0.0, 0.0, g, h, i, 0.0, 0.0, 0.0, 0.0, 0.0, 1.0, 0.0])
}

/// La que va de `from` (con `k = 0`) a no hacer nada (con `k = 1`).
fn toward_identity(from: [f32; 9], k: f32) -> ColorMatrix {
    const IDENTITY: [f32; 9] = [1.0, 0.0, 0.0, 0.0, 1.0, 0.0, 0.0, 0.0, 1.0];
    mix(std::array::from_fn(|i| from[i] + (IDENTITY[i] - from[i]) * k))
}

/// Cada canal por separado: `v·slope + shift`.
fn linear(slope: f32, shift: f32) -> ColorMatrix {
    let mut m = mix([slope, 0.0, 0.0, 0.0, slope, 0.0, 0.0, 0.0, slope]);
    [4, 9, 14].into_iter().for_each(|i| m.0[i] = shift);
    m
}

impl ColorMatrix {
    /// La que no cambia nada.
    pub const IDENTITY: ColorMatrix = mix([1.0, 0.0, 0.0, 0.0, 1.0, 0.0, 0.0, 0.0, 1.0]);

    /// `brightness()`: 0 es negro, 1 no cambia nada.
    pub fn brightness(amount: f32) -> ColorMatrix {
        linear(amount.max(0.0), 0.0)
    }

    /// `contrast()`: 0 es gris, 1 no cambia nada.
    pub fn contrast(amount: f32) -> ColorMatrix {
        let k = amount.max(0.0);
        linear(k, 0.5 - 0.5 * k)
    }

    /// `invert()`: con 1, el negativo.
    pub fn invert(amount: f32) -> ColorMatrix {
        let k = amount.clamp(0.0, 1.0);
        linear(1.0 - 2.0 * k, k)
    }

    /// `opacity()`.
    pub fn opacity(amount: f32) -> ColorMatrix {
        let mut m = ColorMatrix::IDENTITY;
        m.0[18] = amount.clamp(0.0, 1.0);
        m
    }

    /// `grayscale()`: con 1, sin color.
    pub fn grayscale(amount: f32) -> ColorMatrix {
        let gray = [0.2126, 0.7152, 0.0722, 0.2126, 0.7152, 0.0722, 0.2126, 0.7152, 0.0722];
        toward_identity(gray, 1.0 - amount.clamp(0.0, 1.0))
    }

    /// `sepia()`.
    pub fn sepia(amount: f32) -> ColorMatrix {
        let sepia = [0.393, 0.769, 0.189, 0.349, 0.686, 0.168, 0.272, 0.534, 0.131];
        toward_identity(sepia, 1.0 - amount.clamp(0.0, 1.0))
    }

    /// `saturate()`: 0 es sin color, 1 no cambia nada y más de 1 aviva los colores.
    pub fn saturate(amount: f32) -> ColorMatrix {
        toward_identity([0.213, 0.715, 0.072, 0.213, 0.715, 0.072, 0.213, 0.715, 0.072], amount.max(0.0))
    }

    /// `hue-rotate()`, en radianes.
    pub fn hue_rotate(radians: f32) -> ColorMatrix {
        let (sin, cos) = radians.sin_cos();
        let still = [0.213, 0.715, 0.072, 0.213, 0.715, 0.072, 0.213, 0.715, 0.072];
        let with_cos = [0.787, -0.715, -0.072, -0.213, 0.285, -0.072, -0.213, -0.715, 0.928];
        let with_sin = [-0.213, -0.715, 0.928, 0.143, 0.140, -0.283, -0.787, 0.715, 0.072];
        mix(std::array::from_fn(|i| still[i] + cos * with_cos[i] + sin * with_sin[i]))
    }

    /// `luminanceToAlpha` de SVG: negro con la luminancia como alfa.
    pub fn luminance_to_alpha() -> ColorMatrix {
        let mut m = ColorMatrix([0.0; 20]);
        m.0[15..18].copy_from_slice(&LUMINANCE);
        m
    }

    /// El color de un píxel, sin premultiplicar.
    #[inline(always)]
    pub fn apply(&self, [r, g, b, a]: [f32; 4]) -> [f32; 4] {
        let m = &self.0;
        std::array::from_fn(|i| {
            let row = &m[i * 5..i * 5 + 5];
            (row[0] * r + row[1] * g + row[2] * b + row[3] * a + row[4]).clamp(0.0, 1.0)
        })
    }
}

/// Lo que aporta cada canal a la luminancia, según SVG.
const LUMINANCE: [f32; 3] = [0.2125, 0.7154, 0.0721];

/// Aplica varias matrices seguidas a una fila, redondeando a 8 bits solo al final.
pub(super) fn apply(pixels: &mut [Pixel], matrices: &[ColorMatrix]) {
    let run = |straight: [f32; 4]| {
        let [r, g, b, a] = matrices.iter().fold(straight, |color, m| m.apply(color));
        [r * a, g * a, b * a, a].map(|v| (v * 255.0 + 0.5) as u8)
    };
    // Los términos fijos pueden pintar también donde no había nada.
    let empty = run([0.0; 4]);
    for p in pixels {
        *p = if p[3] == 0 {
            empty
        } else {
            let k = 1.0 / f32::from(p[3]);
            run([f32::from(p[0]) * k, f32::from(p[1]) * k, f32::from(p[2]) * k, f32::from(p[3]) / 255.0])
        };
    }
}

/// Deja en el alfa la luminancia multiplicada por el alfa, que es el valor de una máscara de luminancia.
pub(super) fn luminance(pixels: &mut [Pixel]) {
    for p in pixels {
        // Con el color premultiplicado, la luminancia ya viene multiplicada.
        let v = f32::from(p[0]) * LUMINANCE[0] + f32::from(p[1]) * LUMINANCE[1] + f32::from(p[2]) * LUMINANCE[2];
        *p = [0, 0, 0, (v + 0.5) as u8];
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn los_valores_neutros_no_cambian_nada() {
        let color = [0.2, 0.6, 0.9, 0.7];
        for m in [
            ColorMatrix::IDENTITY,
            ColorMatrix::brightness(1.0),
            ColorMatrix::contrast(1.0),
            ColorMatrix::invert(0.0),
            ColorMatrix::opacity(1.0),
            ColorMatrix::grayscale(0.0),
            ColorMatrix::sepia(0.0),
            ColorMatrix::saturate(1.0),
            ColorMatrix::hue_rotate(0.0),
        ] {
            let out = m.apply(color);
            assert!(out.iter().zip(color).all(|(a, b)| (a - b).abs() < 1e-6), "{m:?}: {out:?}");
        }
    }

    #[test]
    fn el_gris_no_cambia_de_tono_ni_de_saturacion() {
        for m in [ColorMatrix::hue_rotate(1.3), ColorMatrix::saturate(3.0), ColorMatrix::grayscale(1.0)] {
            let out = m.apply([0.5, 0.5, 0.5, 1.0]);
            assert!(out[..3].iter().all(|v| (v - 0.5).abs() < 2e-3), "{out:?}");
        }
    }

    #[test]
    fn la_luminancia_de_una_mascara() {
        let mut pixels = [[255, 255, 255, 255], [128, 128, 128, 128], [0, 0, 0, 255], [255, 0, 0, 255]];
        luminance(&mut pixels);
        assert_eq!(pixels.map(|p| p[3]), [255, 128, 0, 54]);
    }
}
