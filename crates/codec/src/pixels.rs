//! Pasar a RGBA lo que da el descodificador: un plano de brillo y otro, casi siempre más pequeño, con los dos de color entrelazados.
//!
//! Es lo único caro que hace el procesador al enseñar un vídeo. El bucle está escrito a trozos de medida fija para que el compilador lo convierta en
//! instrucciones que hacen varios píxeles a la vez.

use crate::format::{Color, Matrix};

/// Una imagen tal como sale del descodificador.
pub struct Planes<'a> {
    pub width: usize,
    pub height: usize,
    pub luma: &'a [u8],
    /// Octetos de una fila de `luma` a la siguiente.
    pub luma_stride: usize,
    pub chroma: &'a [u8],
    pub chroma_stride: usize,
    /// Cada valor ocupa dos octetos, con diez bits en los de más peso.
    pub is_deep: bool,
    /// Si el color va a la mitad a lo ancho y a lo alto.
    pub shrink: (bool, bool),
    pub color: Color,
}

/// Píxeles que se hacen de una vez. Tiene que ser par.
const STEP: usize = 128;

/// Bits de los factores por debajo de la coma, contando los dos que sobran de trabajar con valores de diez.
const SHIFT: i32 = 14;

/// Los factores para pasar de un valor de diez bits a uno de ocho.
#[derive(Clone, Copy)]
struct Factors {
    luma: i32,
    /// Lo que se suma a todo: quita el negro y redondea.
    bias: i32,
    red: i32,
    green: (i32, i32),
    blue: i32,
}

impl Factors {
    fn new(color: Color, height: usize, is_deep: bool) -> Factors {
        // Cuánto pesan el rojo y el azul en el brillo.
        let (red, blue) = match color.matrix {
            Matrix::Bt601 => (0.299, 0.114),
            Matrix::Bt709 => (0.2126, 0.0722),
            Matrix::Smpte240 => (0.212, 0.087),
            Matrix::Bt2020 => (0.2627, 0.0593),
            // Lo más probable es la de la televisión de cada tamaño: la normal o la de alta definición.
            Matrix::Unknown if height < 720 => (0.299, 0.114),
            Matrix::Unknown => (0.2126, 0.0722),
        };
        let green = 1.0 - red - blue;
        // Con ocho bits, el máximo multiplicado por cuatro es 1020. Con diez es 1023.
        let top = if is_deep { 1023.0 } else { 1020.0 };
        let (black, luma, chroma) = if color.is_full { (0, top, top) } else { (64, 876.0, 896.0) };
        let one = f64::from(1 << SHIFT);
        let (luma, chroma) = (255.0 / luma * one, 255.0 / chroma * one);
        let fixed = |x: f64| x.round() as i32;
        Factors {
            luma: fixed(luma),
            bias: (1 << (SHIFT - 1)) - fixed(luma * f64::from(black)),
            red: fixed(2.0 * (1.0 - red) * chroma),
            green: (
                fixed(-2.0 * (1.0 - blue) * blue / green * chroma),
                fixed(-2.0 * (1.0 - red) * red / green * chroma),
            ),
            blue: fixed(2.0 * (1.0 - blue) * chroma),
        }
    }
}

/// Un valor de un plano, leído como si tuviera diez bits.
trait Value: Copy {
    const SIZE: usize;
    fn read(bytes: &[u8]) -> i16;
}

#[derive(Clone, Copy)]
struct Byte;
#[derive(Clone, Copy)]
struct Deep;

impl Value for Byte {
    const SIZE: usize = 1;
    #[inline(always)]
    fn read(bytes: &[u8]) -> i16 {
        i16::from(bytes[0]) << 2
    }
}

impl Value for Deep {
    const SIZE: usize = 2;
    #[inline(always)]
    fn read(bytes: &[u8]) -> i16 {
        (u16::from_le_bytes([bytes[0], bytes[1]]) >> 6) as i16
    }
}

/// Convierte toda la imagen. `out` se queda con la medida justa, y si ya la tenía no se vuelve a reservar.
///
/// Si los planos son más cortos de lo que dicen las medidas, lo que falta queda en negro.
pub fn to_rgba(planes: &Planes<'_>, out: &mut Vec<u8>) {
    let len = planes.width * planes.height * 4;
    if out.len() != len {
        out.clear();
        out.resize(len, 0);
    }
    let factors = Factors::new(planes.color, planes.height, planes.is_deep);
    match (planes.is_deep, planes.shrink.0) {
        (false, true) => rows::<Byte, true>(planes, factors, out),
        (false, false) => rows::<Byte, false>(planes, factors, out),
        (true, true) => rows::<Deep, true>(planes, factors, out),
        (true, false) => rows::<Deep, false>(planes, factors, out),
    }
}

fn rows<V: Value, const HALF: bool>(planes: &Planes<'_>, factors: Factors, out: &mut [u8]) {
    let width = planes.width;
    let chroma_len = if HALF { width.div_ceil(2) } else { width } * 2 * V::SIZE;
    let mut work = Work::default();
    for (y, out) in out.chunks_exact_mut((width * 4).max(1)).enumerate() {
        let luma = part(planes.luma, y * planes.luma_stride, width * V::SIZE);
        let chroma_row = y >> usize::from(planes.shrink.1);
        let chroma = part(planes.chroma, chroma_row * planes.chroma_stride, chroma_len);
        let (Some(luma), Some(chroma)) = (luma, chroma) else {
            black(out);
            continue;
        };

        let chroma_step = if HALF { STEP } else { STEP * 2 };
        let chunks = luma.chunks(STEP * V::SIZE).zip(chroma.chunks(chroma_step * V::SIZE));
        for ((luma, chroma), out) in chunks.zip(out.chunks_mut(STEP * 4)) {
            work.block::<V, HALF>(factors, luma, chroma, out);
        }
    }
}

fn part(data: &[u8], start: usize, len: usize) -> Option<&[u8]> {
    data.get(start..)?.get(..len)
}

fn black(out: &mut [u8]) {
    for pixel in out.as_chunks_mut().0 {
        *pixel = [0, 0, 0, 255];
    }
}

/// Donde se va dejando cada paso de un trozo de fila.
///
/// Cada bucle hace una sola cosa con listas seguidas, que es lo que el compilador sabe convertir en instrucciones de varios datos a la vez. Hacerlo todo
/// píxel a píxel cuesta casi el triple.
struct Work {
    brightness: [i32; STEP],
    blue: [i16; STEP],
    red: [i16; STEP],
    out: [[u8; STEP]; 3],
}

impl Default for Work {
    fn default() -> Work {
        Work { brightness: [0; STEP], blue: [0; STEP], red: [0; STEP], out: [[0; STEP]; 3] }
    }
}

impl Work {
    /// Hasta [`STEP`] píxeles seguidos.
    #[inline(always)]
    fn block<V: Value, const HALF: bool>(&mut self, factors: Factors, luma: &[u8], chroma: &[u8], out: &mut [u8]) {
        for (value, bytes) in self.brightness.iter_mut().zip(luma.chunks_exact(V::SIZE)) {
            *value = i32::from(V::read(bytes)) * factors.luma + factors.bias;
        }
        let pairs = chroma.chunks_exact(2 * V::SIZE);
        if HALF {
            // El color de cada dos píxeles es el mismo.
            let both = self.blue.as_chunks_mut().0.iter_mut().zip(self.red.as_chunks_mut().0);
            for ((blue, red), bytes) in both.zip(pairs) {
                *blue = [V::read(bytes) - 512; 2];
                *red = [V::read(&bytes[V::SIZE..]) - 512; 2];
            }
        } else {
            for ((blue, red), bytes) in self.blue.iter_mut().zip(&mut self.red).zip(pairs) {
                *blue = V::read(bytes) - 512;
                *red = V::read(&bytes[V::SIZE..]) - 512;
            }
        }
        let clamp = |value: i32| (value >> SHIFT).clamp(0, 255) as u8;
        let [r, g, b] = &mut self.out;
        for ((out, base), red) in r.iter_mut().zip(&self.brightness).zip(&self.red) {
            *out = clamp(base + i32::from(*red) * factors.red);
        }
        for (((out, base), blue), red) in g.iter_mut().zip(&self.brightness).zip(&self.blue).zip(&self.red) {
            *out = clamp(base + i32::from(*blue) * factors.green.0 + i32::from(*red) * factors.green.1);
        }
        for ((out, base), blue) in b.iter_mut().zip(&self.brightness).zip(&self.blue) {
            *out = clamp(base + i32::from(*blue) * factors.blue);
        }
        for (((pixel, r), g), b) in out.as_chunks_mut().0.iter_mut().zip(&*r).zip(&*g).zip(&*b) {
            *pixel = [*r, *g, *b, 255];
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// La misma cuenta con decimales, para un píxel.
    fn exact(y: f64, cb: f64, cr: f64, matrix: Matrix, is_full: bool) -> [f64; 3] {
        let (kr, kb) = match matrix {
            Matrix::Bt601 => (0.299, 0.114),
            Matrix::Bt2020 => (0.2627, 0.0593),
            _ => (0.2126, 0.0722),
        };
        let (y, scale) = if is_full { (y / 255.0, 255.0) } else { ((y - 16.0) / 219.0, 224.0) };
        let (cb, cr) = ((cb - 128.0) / scale, (cr - 128.0) / scale);
        let (r, b) = (y + 2.0 * (1.0 - kr) * cr, y + 2.0 * (1.0 - kb) * cb);
        [r, (y - kr * r - kb * b) / (1.0 - kr - kb), b].map(|value| (value * 255.0).clamp(0.0, 255.0))
    }

    fn convert(y: u8, cb: u8, cr: u8, color: Color, is_deep: bool, width: usize) -> Vec<u8> {
        let wide = |values: &[u8]| -> Vec<u8> {
            if is_deep { values.iter().flat_map(|value| [0, *value]).collect() } else { values.to_vec() }
        };
        let (luma, chroma) = (wide(&vec![y; width * 2]), wide(&[cb, cr].repeat(width.div_ceil(2))));
        let planes = Planes {
            width,
            height: 2,
            luma: &luma,
            luma_stride: luma.len() / 2,
            chroma: &chroma,
            chroma_stride: chroma.len(),
            is_deep,
            shrink: (true, true),
            color,
        };
        let mut out = Vec::new();
        to_rgba(&planes, &mut out);
        out
    }

    #[test]
    fn da_lo_mismo_que_la_formula_con_decimales() {
        for matrix in [Matrix::Bt601, Matrix::Bt709, Matrix::Bt2020] {
            for is_full in [false, true] {
                for i in 0..1000u32 {
                    let [y, cb, cr] = [i * 37 % 256, i * 101 % 256, i * 59 % 256].map(|value| value as u8);
                    let out = convert(y, cb, cr, Color { matrix, is_full }, false, 2);
                    let exact = exact(f64::from(y), f64::from(cb), f64::from(cr), matrix, is_full);
                    for (got, want) in out.iter().zip(exact) {
                        // Medio punto de redondear y un poco de que los factores son enteros.
                        assert!(
                            (f64::from(*got) - want).abs() < 0.6,
                            "{y} {cb} {cr} {matrix:?}: {out:?} y no {exact:?}"
                        );
                    }
                }
            }
        }
    }

    #[test]
    fn cualquier_anchura_da_los_mismos_pixeles() {
        let color = Color { matrix: Matrix::Bt709, is_full: false };
        for width in [1, 2, 15, 16, 127, 128, 129, 300] {
            for is_deep in [false, true] {
                let out = convert(180, 90, 200, color, is_deep, width);
                assert_eq!(out, convert(180, 90, 200, color, is_deep, 16)[..4].repeat(width * 2), "{width}");
            }
        }
    }

    #[test]
    fn el_blanco_y_el_negro_lo_son() {
        for (is_full, black, white) in [(false, 16, 235), (true, 0, 255)] {
            let color = Color { matrix: Matrix::Unknown, is_full };
            assert_eq!(convert(black, 128, 128, color, false, 1)[..4], [0, 0, 0, 255]);
            assert_eq!(convert(white, 128, 128, color, false, 1)[..4], [255; 4]);
        }
    }

    #[test]
    fn un_plano_corto_queda_en_negro() {
        let color = Color { matrix: Matrix::Bt601, is_full: true };
        let planes = Planes {
            width: 2,
            height: 2,
            luma: &[255; 2],
            luma_stride: 2,
            chroma: &[128; 2],
            chroma_stride: 2,
            is_deep: false,
            shrink: (true, true),
            color,
        };
        let mut out = vec![7; 3];
        to_rgba(&planes, &mut out);
        assert_eq!(out, [[255; 8], [0, 0, 0, 255, 0, 0, 0, 255]].concat());
    }
}
