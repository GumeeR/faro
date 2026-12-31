//! De los bytes de una fila, en cualquiera de las quince combinaciones de tipo de color y profundidad, a RGBA de 8 bits.

use crate::{Error, Result};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Channels {
    Gray,
    Rgb,
    Indexed,
    GrayAlpha,
    Rgba,
}

/// Tipo de color y bits por canal.
#[derive(Debug, Clone, Copy)]
pub(super) struct PixelFormat {
    channels: Channels,
    depth: u8,
}

impl PixelFormat {
    /// `None` si la norma no permite esa combinación.
    pub fn new(color: u8, depth: u8) -> Option<PixelFormat> {
        let (channels, depths): (_, &[u8]) = match color {
            0 => (Channels::Gray, &[1, 2, 4, 8, 16]),
            2 => (Channels::Rgb, &[8, 16]),
            3 => (Channels::Indexed, &[1, 2, 4, 8]),
            4 => (Channels::GrayAlpha, &[8, 16]),
            6 => (Channels::Rgba, &[8, 16]),
            _ => return None,
        };
        depths.contains(&depth).then_some(PixelFormat { channels, depth })
    }

    pub fn is_indexed(self) -> bool {
        self.channels == Channels::Indexed
    }

    pub fn is_gray(self) -> bool {
        matches!(self.channels, Channels::Gray | Channels::GrayAlpha)
    }

    fn pixel_bits(self) -> usize {
        let channels = match self.channels {
            Channels::Gray | Channels::Indexed => 1,
            Channels::GrayAlpha => 2,
            Channels::Rgb => 3,
            Channels::Rgba => 4,
        };
        channels * usize::from(self.depth)
    }

    /// Bytes de una fila, sin contar el del filtro.
    pub fn row_bytes(self, width: u32) -> usize {
        (width as usize * self.pixel_bits()).div_ceil(8)
    }

    /// Bytes por píxel, uno como mínimo: es la distancia que usan los filtros.
    pub fn pixel_bytes(self) -> usize {
        self.pixel_bits().div_ceil(8)
    }

    /// Convierte una fila.
    pub fn expand(self, row: &[u8], out: &mut [u8], t: &Transparency) {
        let out = out.as_chunks_mut::<4>().0;
        match (self.channels, self.depth) {
            (Channels::Rgba, 8) => out.as_flattened_mut().copy_from_slice(row),
            (Channels::Rgb, 8) => {
                for (o, &[r, g, b]) in out.iter_mut().zip(row.as_chunks().0) {
                    *o = [r, g, b, 255];
                }
                if let Some(key) = t.key {
                    let key = key.map(|v| v as u8);
                    out.iter_mut().filter(|o| o[..3] == key).for_each(|o| o[3] = 0);
                }
            }
            (Channels::Gray, 8) => {
                let key = t.key.map(|[v, ..]| v as u8);
                for (o, &v) in out.iter_mut().zip(row) {
                    *o = [v, v, v, if key == Some(v) { 0 } else { 255 }];
                }
            }
            (Channels::GrayAlpha, 8) => {
                for (o, &[v, a]) in out.iter_mut().zip(row.as_chunks().0) {
                    *o = [v, v, v, a];
                }
            }
            (Channels::Indexed, 8) => {
                for (o, &i) in out.iter_mut().zip(row) {
                    *o = t.palette[usize::from(i)];
                }
            }
            (Channels::Indexed, depth) => {
                for (o, i) in out.iter_mut().zip(samples(row, depth)) {
                    *o = t.palette[usize::from(i)];
                }
            }
            (Channels::Gray, depth @ 1..=4) => {
                let key = t.key.map(|[v, ..]| v);
                let scale = 255 / ((1u16 << depth) - 1) as u8;
                for (o, v) in out.iter_mut().zip(samples(row, depth)) {
                    let g = v * scale;
                    *o = [g, g, g, if key == Some(v.into()) { 0 } else { 255 }];
                }
            }
            // De 16 bits. El color transparente se compara con toda la precisión.
            (Channels::Gray, _) => {
                let key = t.key.map(|[v, ..]| v);
                for (o, &v) in out.iter_mut().zip(row.as_chunks::<2>().0) {
                    let (v, g) = (u16::from_be_bytes(v), narrow(v));
                    *o = [g, g, g, if key == Some(v) { 0 } else { 255 }];
                }
            }
            (Channels::Rgb, _) => {
                for (o, v) in out.iter_mut().zip(row.as_chunks::<2>().0.as_chunks::<3>().0) {
                    let transparent = t.key == Some(v.map(u16::from_be_bytes));
                    let [r, g, b] = v.map(narrow);
                    *o = [r, g, b, if transparent { 0 } else { 255 }];
                }
            }
            (Channels::GrayAlpha, _) => {
                for (o, v) in out.iter_mut().zip(row.as_chunks::<2>().0.as_chunks::<2>().0) {
                    let [g, a] = v.map(narrow);
                    *o = [g, g, g, a];
                }
            }
            (Channels::Rgba, _) => {
                for (o, v) in out.iter_mut().zip(row.as_chunks::<2>().0.as_chunks::<4>().0) {
                    *o = v.map(narrow);
                }
            }
        }
    }
}

/// De 16 bits a 8. Redondear al más cercano sería mejor, pero los navegadores se quedan con el byte de más peso.
fn narrow([high, _]: [u8; 2]) -> u8 {
    high
}

/// Las muestras de menos de un byte, empezando por los bits de más peso.
fn samples(row: &[u8], depth: u8) -> impl Iterator<Item = u8> {
    let mask = ((1u16 << depth) - 1) as u8;
    row.iter().flat_map(move |&byte| (1..=8 / depth).map(move |i| (byte >> (8 - i * depth)) & mask))
}

/// La paleta y el color transparente.
#[derive(Debug, Clone)]
pub(super) struct Transparency {
    /// Con su opacidad. Un índice que se sale usa el último color, como en los navegadores.
    palette: Box<[[u8; 4]; 256]>,
    len: usize,
    /// Muestras del color transparente, sin ampliar.
    key: Option<[u16; 3]>,
}

impl Default for Transparency {
    fn default() -> Transparency {
        Transparency { palette: Box::new([[0, 0, 0, 255]; 256]), len: 0, key: None }
    }
}

impl Transparency {
    pub fn palette_len(&self) -> usize {
        self.len
    }

    /// Trozo `PLTE`.
    pub fn set_palette(&mut self, data: &[u8]) -> Result<()> {
        let (colors, rest) = data.as_chunks::<3>();
        if colors.is_empty() || colors.len() > 256 || !rest.is_empty() {
            return Err(Error::Invalid("paleta de PNG"));
        }
        for (slot, &[r, g, b]) in self.palette.iter_mut().zip(colors) {
            *slot = [r, g, b, 255];
        }
        self.len = colors.len();
        self.fill_missing();
        Ok(())
    }

    fn fill_missing(&mut self) {
        let last = self.palette[self.len - 1];
        self.palette[self.len..].fill(last);
    }

    /// Trozo `tRNS`. Los que no cuadran se ignoran.
    pub fn set_transparent(&mut self, data: &[u8], format: PixelFormat) {
        let number = |i: usize| data.get(i..i + 2).map(|b| u16::from_be_bytes([b[0], b[1]]));
        match format.channels {
            Channels::Indexed if self.len > 0 && data.len() <= self.len => {
                for (slot, &alpha) in self.palette.iter_mut().zip(data) {
                    slot[3] = alpha;
                }
                self.fill_missing();
            }
            Channels::Gray if data.len() == 2 => self.key = number(0).map(|v| [v; 3]),
            Channels::Rgb if data.len() == 6 => {
                if let (Some(r), Some(g), Some(b)) = (number(0), number(2), number(4)) {
                    self.key = Some([r, g, b]);
                }
            }
            _ => {}
        }
    }
}
