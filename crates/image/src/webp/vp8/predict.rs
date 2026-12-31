//! Predicción de bloques a partir de sus vecinos y transformadas inversas (RFC 6386, secciones 12 y 14).

/// El macrobloque en construcción: 16×16 de brillo y 8×8 de cada color, con una fila de vecinos por arriba y una columna por la izquierda.
/// Trabajar en un cuadro aparte evita tratar los bordes de la imagen como casos especiales.
pub(super) struct Work {
    pub samples: [u8; STRIDE * 27],
}

/// 32 columnas: el brillo ocupa de la 1 a la 16 y cuatro más por arriba a la derecha; debajo van los dos colores, uno al lado del otro.
pub(super) const STRIDE: usize = 32;
/// Primera muestra de cada plano.
pub(super) const Y: usize = STRIDE + 8;
pub(super) const U: usize = STRIDE * 18 + 8;
pub(super) const V: usize = STRIDE * 18 + 8 + 16;

/// Formas de predecir un bloque entero.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Mode {
    /// La media de los bordes.
    Dc,
    /// Los bordes de arriba y de la izquierda, sumados.
    TrueMotion,
    Vertical,
    Horizontal,
}

/// Formas de predecir un bloque de 4×4, en el orden de las tablas.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum SubMode {
    Dc,
    TrueMotion,
    Vertical,
    Horizontal,
    RightDown,
    VerticalRight,
    LeftDown,
    VerticalLeft,
    HorizontalDown,
    HorizontalUp,
}

impl Work {
    pub fn new() -> Work {
        Work { samples: [0; STRIDE * 27] }
    }

    fn above<const N: usize>(&self, at: usize) -> [u8; N] {
        std::array::from_fn(|i| self.samples[at - STRIDE + i])
    }

    fn left<const N: usize>(&self, at: usize) -> [u8; N] {
        std::array::from_fn(|i| self.samples[at - 1 + i * STRIDE])
    }

    /// Predice un cuadro de `N`×`N`. `has_above` y `has_left` dicen si hay vecinos de verdad: la media no cuenta los inventados.
    pub fn predict<const N: usize>(&mut self, at: usize, mode: Mode, has_above: bool, has_left: bool) {
        let (above, left) = (self.above::<N>(at), self.left::<N>(at));
        let corner = i32::from(self.samples[at - STRIDE - 1]);
        let sum = |v: [u8; N]| v.iter().map(|&v| u32::from(v)).sum::<u32>();
        let n = N as u32;
        let mean = match (has_above, has_left) {
            (true, true) => (sum(above) + sum(left) + n) / (2 * n),
            (true, false) => (sum(above) + n / 2) / n,
            (false, true) => (sum(left) + n / 2) / n,
            (false, false) => 128,
        };
        for (y, &side) in left.iter().enumerate() {
            let row = &mut self.samples[at + y * STRIDE..][..N];
            match mode {
                Mode::Dc => row.fill(mean as u8),
                Mode::Vertical => row.copy_from_slice(&above),
                Mode::Horizontal => row.fill(side),
                Mode::TrueMotion => {
                    for (out, &up) in row.iter_mut().zip(&above) {
                        *out = (i32::from(up) + i32::from(side) - corner).clamp(0, 255) as u8;
                    }
                }
            }
        }
    }

    /// Predice un bloque de 4×4.
    pub fn predict_sub_block(&mut self, at: usize, mode: SubMode) {
        match mode {
            SubMode::Dc => return self.predict::<4>(at, Mode::Dc, true, true),
            SubMode::TrueMotion => return self.predict::<4>(at, Mode::TrueMotion, true, true),
            _ => {}
        }
        // El borde de corrido: de abajo a la izquierda, por la esquina, hasta arriba a la derecha. La norma lo llama E.
        let (left, above) = (self.left::<4>(at), self.above::<8>(at));
        let edge: [u32; 13] = std::array::from_fn(|i| match i {
            0..4 => left[3 - i].into(),
            4 => self.samples[at - STRIDE - 1].into(),
            _ => above[i - 5].into(),
        });
        let two = |i: usize| ((edge[i] + edge[i + 1] + 1) >> 1) as u8;
        // Media ponderada alrededor de `i`; más allá de los extremos se repite el último.
        let three = |i: usize| {
            let (before, after) = (edge[i.saturating_sub(1)], edge[(i + 1).min(12)]);
            ((before + 2 * edge[i] + after + 2) >> 2) as u8
        };
        let mut put = |f: &dyn Fn(usize, usize) -> u8| {
            for y in 0..4 {
                for x in 0..4 {
                    self.samples[at + y * STRIDE + x] = f(x, y);
                }
            }
        };
        match mode {
            SubMode::Vertical => put(&|x, _| three(5 + x)),
            SubMode::Horizontal => put(&|_, y| three(3 - y)),
            SubMode::RightDown => put(&|x, y| three(4 + x - y)),
            SubMode::LeftDown => put(&|x, y| three(6 + x + y)),
            SubMode::VerticalRight => put(&|x, y| match (2 * x).checked_sub(y) {
                // Por encima de la diagonal alternan medias de dos y de tres.
                Some(d) if d % 2 == 0 => two(4 + d / 2),
                Some(d) => three(4 + d.div_ceil(2)),
                None => three(5 + 2 * x - y),
            }),
            SubMode::HorizontalDown => put(&|x, y| match (2 * y).checked_sub(x) {
                Some(d) if d % 2 == 0 => two(3 - d / 2),
                Some(d) => three(4 - d.div_ceil(2)),
                None => three(3 + x - 2 * y),
            }),
            SubMode::VerticalLeft => put(&|x, y| match (x, y) {
                // Los dos últimos no siguen el patrón: se quedaron así en el primer codificador y ya no se pudieron cambiar.
                (3, 2) => three(10),
                (3, 3) => three(11),
                _ if y % 2 == 0 => two(5 + x + y / 2),
                _ => three(6 + x + y / 2),
            }),
            SubMode::HorizontalUp => put(&|x, y| match x + 2 * y {
                d @ (0 | 2 | 4) => two(2 - d / 2),
                d @ (1 | 3 | 5) => three(2 - d / 2),
                _ => left[3],
            }),
            SubMode::Dc | SubMode::TrueMotion => {}
        }
    }

    /// Suma a un bloque de 4×4 la transformada inversa de sus coeficientes.
    pub fn add_residual(&mut self, at: usize, coefficients: &[i16; 16]) {
        // Multiplicaciones por raíz de 2 por el coseno y el seno de 22,5°, en coma fija. Con los coeficientes de una imagen de verdad caben de
        // sobra; con los de un archivo dañado pueden desbordar, y entonces da igual qué salga mientras salga algo.
        let cosine = |v: i32| v + (v.wrapping_mul(20091) >> 16);
        let sine = |v: i32| v.wrapping_mul(35468) >> 16;
        let butterfly = |v: [i32; 4]| {
            let (a, b) = (v[0] + v[2], v[0] - v[2]);
            let (c, d) = (sine(v[1]) - cosine(v[3]), cosine(v[1]) + sine(v[3]));
            [a + d, b + c, b - c, a - d]
        };
        let v = coefficients.map(i32::from);
        let columns: [[i32; 4]; 4] = std::array::from_fn(|x| butterfly([v[x], v[4 + x], v[8 + x], v[12 + x]]));
        for y in 0..4 {
            let row = butterfly([columns[0][y] + 4, columns[1][y], columns[2][y], columns[3][y]]);
            for (out, delta) in self.samples[at + y * STRIDE..][..4].iter_mut().zip(row) {
                *out = (i32::from(*out) + (delta >> 3)).clamp(0, 255) as u8;
            }
        }
    }
}

/// La transformada de Walsh-Hadamard de los dieciséis coeficientes continuos de un macrobloque.
pub(super) fn inverse_walsh_hadamard(v: &[i16; 16]) -> [i16; 16] {
    let butterfly = |v: [i32; 4]| {
        let (a, b, c, d) = (v[0] + v[3], v[1] + v[2], v[1] - v[2], v[0] - v[3]);
        [a + b, d + c, a - b, d - c]
    };
    let v = v.map(i32::from);
    let columns: [[i32; 4]; 4] = std::array::from_fn(|x| butterfly([v[x], v[4 + x], v[8 + x], v[12 + x]]));
    let rows: [[i32; 4]; 4] =
        std::array::from_fn(|y| butterfly([columns[0][y] + 3, columns[1][y], columns[2][y], columns[3][y]]));
    std::array::from_fn(|i| (rows[i / 4][i % 4] >> 3) as i16)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Solo un archivo dañado los tiene tan grandes. Lo encontró una mutación al azar.
    #[test]
    fn los_coeficientes_disparatados_no_desbordan() {
        faro_base::rng::check("coeficientes", 2000, |rng| {
            let values = std::array::from_fn(|_| *rng.pick(&[i16::MIN, i16::MAX, 0, -1]));
            let mut work = Work::new();
            work.add_residual(Y, &values);
            inverse_walsh_hadamard(&values);
        });
    }
}
