//! De los planos de cada componente a filas RGBA: ampliación del color y cambio de espacio.
//!
//! El ojo distingue peor el color que el brillo, así que casi todos los JPEG guardan los dos planos de color a la mitad de tamaño. Ampliarlos
//! repitiendo muestras dejaría escalones; libjpeg interpola con pesos de tres cuartos y un cuarto, y aquí se hacen las mismas cuentas.

/// Las muestras de un componente, en bloques completos.
#[derive(Debug, Default)]
pub(super) struct Plane {
    pub samples: Vec<u8>,
    pub stride: usize,
    /// Las que de verdad son de la imagen.
    pub width: usize,
    pub height: usize,
    /// Cuántas veces menos tiene que la imagen, a lo ancho y a lo alto.
    pub across: usize,
    pub down: usize,
}

impl Plane {
    fn row(&self, y: usize) -> &[u8] {
        &self.samples[y.min(self.height - 1) * self.stride..][..self.width]
    }

    /// Escribe en `out` la fila `y` de la imagen, con la ampliación hecha. `sums` es espacio de trabajo.
    pub fn upsample(&self, y: usize, out: &mut [u8], sums: &mut Vec<u16>) {
        // Con dos columnas o menos no hay a los lados con qué interpolar.
        let wide = self.width > 2;
        match (self.across, self.down) {
            (1, 1) => out.copy_from_slice(&self.row(y)[..out.len()]),
            (2, 1) if wide => {
                sums.clear();
                sums.extend(self.row(y).iter().map(|&v| u16::from(v)));
                blend_across(sums, out, [1, 2], 2);
            }
            (2, 2) if wide => {
                let (near, far) = self.two_rows(y);
                sums.clear();
                sums.extend(near.iter().zip(far).map(|(&a, &b)| u16::from(a) * 3 + u16::from(b)));
                blend_across(sums, out, [8, 7], 4);
            }
            (1, 2) => {
                let (near, far) = self.two_rows(y);
                // El redondeo alterna para que la media de las dos filas no se desplace.
                let bias = 1 + (y % 2) as u16;
                for ((o, &a), &b) in out.iter_mut().zip(near).zip(far) {
                    *o = ((u16::from(a) * 3 + u16::from(b) + bias) >> 2) as u8;
                }
            }
            (across, down) => {
                let row = self.row(y / down);
                for (chunk, &v) in out.chunks_mut(across).zip(row) {
                    chunk.fill(v);
                }
            }
        }
    }

    /// Para una fila de la imagen, la fila de muestras que le toca y la otra más cercana.
    fn two_rows(&self, y: usize) -> (&[u8], &[u8]) {
        let near = y / 2;
        let far = if y.is_multiple_of(2) { near.saturating_sub(1) } else { near + 1 };
        (self.row(near), self.row(far))
    }
}

/// Interpola a lo ancho: cada muestra da dos píxeles, con tres cuartos suyos y un cuarto de la vecina de ese lado. En los bordes, la vecina es
/// ella misma.
fn blend_across(sums: &mut Vec<u16>, out: &mut [u8], rounding: [u16; 2], shift: u32) {
    let (Some(&first), Some(&last)) = (sums.first(), sums.last()) else { return };
    sums.insert(0, first);
    sums.push(last);
    let left = |w: &[u16]| ((w[1] * 3 + w[0] + rounding[0]) >> shift) as u8;
    let right = |w: &[u16]| ((w[1] * 3 + w[2] + rounding[1]) >> shift) as u8;
    let (pairs, odd) = out.as_chunks_mut::<2>();
    for (pair, w) in pairs.iter_mut().zip(sums.windows(3)) {
        *pair = [left(w), right(w)];
    }
    if let [o] = odd {
        *o = left(&sums[pairs.len()..][..3]);
    }
}

/// Qué significan los componentes.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum ColorSpace {
    Gray,
    Rgb,
    /// Brillo y dos diferencias de color.
    YCbCr,
    /// Tintas de imprenta, guardadas al revés: 255 es papel sin tinta.
    Cmyk,
    /// Lo mismo con las tres primeras tintas pasadas a brillo y color.
    Ycck,
}

/// Convierte a RGBA una fila con todos sus componentes ya ampliados.
pub(super) fn convert_row(space: ColorSpace, rows: &[Vec<u8>], out: &mut [u8]) {
    let out = out.as_chunks_mut::<4>().0;
    match (space, rows) {
        (ColorSpace::YCbCr, [y, cb, cr, ..]) => {
            for (((o, &y), &cb), &cr) in out.iter_mut().zip(y).zip(cb).zip(cr) {
                let [r, g, b] = ycc_to_rgb(y, cb, cr);
                *o = [r, g, b, 255];
            }
        }
        (ColorSpace::Rgb, [r, g, b, ..]) => {
            for (((o, &r), &g), &b) in out.iter_mut().zip(r).zip(g).zip(b) {
                *o = [r, g, b, 255];
            }
        }
        (ColorSpace::Cmyk, [c, m, y, k]) => {
            for ((((o, &c), &m), &y), &k) in out.iter_mut().zip(c).zip(m).zip(y).zip(k) {
                *o = [ink(c, k), ink(m, k), ink(y, k), 255];
            }
        }
        (ColorSpace::Ycck, [y, cb, cr, k]) => {
            for ((((o, &y), &cb), &cr), &k) in out.iter_mut().zip(y).zip(cb).zip(cr).zip(k) {
                // La norma de Adobe da el RGB de las tintas del revés, y las tintas ya están del revés.
                let [r, g, b] = ycc_to_rgb(y, cb, cr);
                *o = [ink(255 - r, k), ink(255 - g, k), ink(255 - b, k), 255];
            }
        }
        (_, [gray, ..]) => {
            for (o, &v) in out.iter_mut().zip(gray) {
                *o = [v, v, v, 255];
            }
        }
        (_, []) => {}
    }
}

/// La luz que deja pasar una tinta junto con la negra.
fn ink(ink: u8, black: u8) -> u8 {
    (u16::from(ink) * u16::from(black) / 255) as u8
}

/// La conversión de JFIF con 16 bits de fracción, redondeada como en libjpeg.
#[inline(always)]
fn ycc_to_rgb(y: u8, cb: u8, cr: u8) -> [u8; 3] {
    let (y, cb, cr) = (i32::from(y), i32::from(cb) - 128, i32::from(cr) - 128);
    const HALF: i32 = 1 << 15;
    let r = y + ((91881 * cr + HALF) >> 16);
    let g = y + ((-22554 * cb - 46802 * cr + HALF) >> 16);
    let b = y + ((116_130 * cb + HALF) >> 16);
    [r, g, b].map(|v| v.clamp(0, 255) as u8)
}
