//! Las cuatro transformaciones con que un codificador deja los píxeles más fáciles de comprimir, y cómo deshacerlas.

use super::codes::BitReader;
use super::decode_sub_image;
use crate::Result;

const BLACK: u32 = 0xff00_0000;

pub(super) enum Transform {
    /// Cada píxel es la diferencia con una predicción hecha con sus vecinos; cada cuadro de la imagen elige la suya.
    Predictor(Blocks),
    /// Rojo y azul llevan restado parte del verde y del rojo.
    CrossColor(Blocks),
    /// Rojo y azul llevan restado el verde entero.
    SubtractGreen,
    /// Los píxeles son índices de una paleta. Con pocos colores van varios en cada uno.
    Palette { colors: Vec<u32>, bits: u32, width: usize },
}

/// Un valor por cada cuadro de la imagen.
pub(super) struct Blocks {
    /// Lado de los cuadros, en potencias de dos.
    bits: u32,
    wide: usize,
    width: usize,
    values: Vec<u32>,
}

impl Blocks {
    fn read(r: &mut BitReader, width: usize, height: usize) -> Result<Blocks> {
        let bits = r.take(3) + 2;
        let wide = width.div_ceil(1 << bits);
        let values = decode_sub_image(r, wide, height.div_ceil(1 << bits))?;
        Ok(Blocks { bits, wide, width, values })
    }

    /// El valor que toca en cada tramo de una fila: columnas y valor.
    fn runs(&self, y: usize) -> impl Iterator<Item = (std::ops::Range<usize>, u32)> {
        let side = 1 << self.bits;
        let row = &self.values[(y >> self.bits) * self.wide..][..self.wide];
        row.iter().enumerate().map(move |(i, &value)| (i * side..((i + 1) * side).min(self.width), value))
    }
}

impl Transform {
    pub fn read(r: &mut BitReader, width: usize, height: usize) -> Result<Transform> {
        Ok(match r.take(2) {
            0 => Transform::Predictor(Blocks::read(r, width, height)?),
            1 => Transform::CrossColor(Blocks::read(r, width, height)?),
            2 => Transform::SubtractGreen,
            _ => {
                let count = r.take(8) as usize + 1;
                let mut colors = decode_sub_image(r, count, 1)?;
                // Cada color es la diferencia con el anterior.
                for i in 1..colors.len() {
                    colors[i] = add(colors[i], colors[i - 1]);
                }
                // Un índice que se sale de la paleta es transparente.
                colors.resize(256, 0);
                let bits = match count {
                    0..=2 => 3,
                    3..=4 => 2,
                    5..=16 => 1,
                    _ => 0,
                };
                Transform::Palette { colors, bits, width }
            }
        })
    }

    /// Un número distinto para cada clase: el archivo no puede repetir ninguna.
    pub fn kind(&self) -> u8 {
        match self {
            Transform::Predictor(_) => 0,
            Transform::CrossColor(_) => 1,
            Transform::SubtractGreen => 2,
            Transform::Palette { .. } => 3,
        }
    }

    /// El ancho que tienen los píxeles guardados.
    pub fn packed_width(&self, width: usize) -> usize {
        match self {
            Transform::Palette { bits, .. } => width.div_ceil(1 << bits),
            _ => width,
        }
    }

    /// Deshace la transformación en las primeras `rows` filas, que son las que hay.
    pub fn undo(&self, mut pixels: Vec<u32>, rows: usize) -> Vec<u32> {
        match self {
            Transform::SubtractGreen => {
                for argb in &mut pixels {
                    let green = *argb >> 8 & 0xff;
                    let red_blue = (*argb & 0x00ff_00ff) + (green << 16 | green);
                    *argb = *argb & 0xff00_ff00 | red_blue & 0x00ff_00ff;
                }
            }
            Transform::CrossColor(blocks) => {
                for (y, row) in pixels.chunks_exact_mut(blocks.width).enumerate() {
                    for (columns, value) in blocks.runs(y) {
                        row[columns].iter_mut().for_each(|argb| *argb = undo_cross_color(*argb, value));
                    }
                }
            }
            Transform::Predictor(blocks) => undo_prediction(blocks, &mut pixels),
            &Transform::Palette { ref colors, bits, width } => {
                let per_pixel = 1 << bits;
                let (depth, mask) = (8 >> bits, (1u32 << (8 >> bits)) - 1);
                let mut out = Vec::with_capacity(width * rows);
                for row in pixels.chunks_exact(width.div_ceil(per_pixel)) {
                    out.extend((0..width).map(|x| {
                        let packed = row[x >> bits] >> 8 & 0xff;
                        colors[(packed >> (depth * (x % per_pixel)) & mask) as usize]
                    }));
                }
                return out;
            }
        }
        pixels
    }
}

/// Suma canal a canal, sin que el desbordamiento de uno pase al siguiente.
#[inline(always)]
fn add(a: u32, b: u32) -> u32 {
    let high = (a & 0xff00_ff00).wrapping_add(b & 0xff00_ff00);
    let low = (a & 0x00ff_00ff).wrapping_add(b & 0x00ff_00ff);
    high & 0xff00_ff00 | low & 0x00ff_00ff
}

fn undo_cross_color(argb: u32, factors: u32) -> u32 {
    let delta = |factor: u32, channel: u32| (i32::from(factor as i8) * i32::from(channel as i8)) >> 5;
    let green = argb >> 8;
    let red = (argb >> 16).wrapping_add_signed(delta(factors, green)) & 0xff;
    let blue = argb.wrapping_add_signed(delta(factors >> 8, green)).wrapping_add_signed(delta(factors >> 16, red));
    argb & 0xff00_ff00 | red << 16 | blue & 0xff
}

/// Media de cada canal, hacia abajo.
#[inline(always)]
fn average(a: u32, b: u32) -> u32 {
    (((a ^ b) & 0xfefe_fefe) >> 1) + (a & b)
}

/// Combina los canales de tres píxeles.
#[inline(always)]
fn per_channel(a: u32, b: u32, c: u32, f: impl Fn(i32, i32, i32) -> i32) -> u32 {
    let (a, b, c) = (a.to_le_bytes(), b.to_le_bytes(), c.to_le_bytes());
    u32::from_le_bytes(std::array::from_fn(|i| f(a[i].into(), b[i].into(), c[i].into()).clamp(0, 255) as u8))
}

/// De los vecinos de arriba y de la izquierda, el que esté en la dirección en que menos cambia la imagen.
fn select(left: u32, top: u32, corner: u32) -> u32 {
    let (l, t, c) = (left.to_le_bytes(), top.to_le_bytes(), corner.to_le_bytes());
    let distance = |a: [u8; 4]| (0..4).map(|i| i32::from(a[i].abs_diff(c[i]))).sum::<i32>();
    // Lo que cambia hacia un lado es la distancia de la esquina al otro vecino.
    if distance(l) <= distance(t) { top } else { left }
}

fn predict(mode: u32, left: u32, top: u32, corner: u32, right: u32) -> u32 {
    match mode {
        1 => left,
        2 => top,
        3 => right,
        4 => corner,
        5 => average(average(left, right), top),
        6 => average(left, corner),
        7 => average(left, top),
        8 => average(corner, top),
        9 => average(top, right),
        10 => average(average(left, corner), average(top, right)),
        11 => select(left, top, corner),
        12 => per_channel(left, top, corner, |l, t, c| l + t - c),
        13 => per_channel(average(left, top), corner, 0, |a, c, _| a + (a - c) / 2),
        _ => BLACK,
    }
}

fn undo_prediction(blocks: &Blocks, pixels: &mut [u32]) {
    let width = blocks.width;
    let Some(first) = pixels.first_mut() else { return };
    // Los bordes tienen su propia regla: arriba se predice con la izquierda, y a la izquierda, con lo de arriba.
    *first = add(*first, BLACK);
    for x in 1..width {
        pixels[x] = add(pixels[x], pixels[x - 1]);
    }
    for y in 1..pixels.len() / width {
        let (above, row) = pixels.split_at_mut(y * width);
        let above = &above[(y - 1) * width..];
        row[0] = add(row[0], above[0]);
        let mut left = row[0];
        for (columns, value) in blocks.runs(y) {
            let mode = value >> 8 & 15;
            for x in columns.start.max(1)..columns.end {
                // A la derecha de la última columna el formato pone el primer píxel de la fila actual.
                let right = above.get(x + 1).copied().unwrap_or(row[0]);
                left = add(row[x], predict(mode, left, above[x], above[x - 1], right));
                row[x] = left;
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn cuentas_por_canales() {
        assert_eq!(add(0xff01_80ff, 0x0201_8001), 0x0102_0000);
        assert_eq!(average(0xff00_0307, 0x0100_0404), 0x8000_0305);
        assert_eq!(predict(12, 0xff_f0_10_80, 0xff_f0_10_80, 0xff_10_f0_80, 0), 0xff_ff_00_80);
        assert_eq!(predict(13, 0x0a, 0x0a, 0x0d, 0), 0x09, "la mitad de -3 es -1");
        assert_eq!(select(0x10, 0x20, 0x12), 0x20);
        // Factor 32 (uno) del verde al rojo.
        assert_eq!(undo_cross_color(0xff10_0500, 0x20), 0xff15_0500);
    }
}
