//! VP9: lo que dice la cabecera de una imagen, y juntar las que no se enseñan con la siguiente.
//!
//! En WebM una pista de VP9 no trae configuración, y el sistema la pide. Todo lo que lleva está al principio de cualquier imagen clave.

use crate::Error;
use crate::bits::Bits;
use crate::format::{Color, Matrix};

/// Las imágenes que caben en un paquete.
const MAX_PARTS: usize = 8;

/// Lo que puede medir lo que está esperando a una imagen que se enseñe.
const MAX_HELD: usize = 32 << 20;

/// Lo que cuenta la cabecera de una imagen clave.
#[derive(Clone, Copy, PartialEq, Debug)]
pub struct KeyHeader {
    pub width: u32,
    pub height: u32,
    pub profile: u8,
    pub depth: u8,
    /// Reducción del color a lo ancho y a lo alto.
    pub shrink: (bool, bool),
    pub color: Color,
}

struct Header {
    is_shown: bool,
    key: Option<KeyHeader>,
}

fn header(frame: &[u8]) -> Option<Header> {
    let mut bits = Bits::new(frame);
    if bits.read(2)? != 2 {
        return None;
    }
    let profile = bits.read(1)? | bits.read(1)? << 1;
    if profile == 3 {
        bits.skip(1)?;
    }
    // Repite una imagen que ya se tenía.
    if bits.flag()? {
        return Some(Header { is_shown: true, key: None });
    }
    let is_key = !bits.flag()?;
    let is_shown = bits.flag()?;
    bits.skip(1)?;
    if !is_key {
        return Some(Header { is_shown, key: None });
    }
    if bits.read(24)? != 0x49_8342 {
        return None;
    }
    let depth = match profile {
        0 | 1 => 8,
        _ if bits.flag()? => 12,
        _ => 10,
    };
    let space = bits.read(3)?;
    let is_rgb = space == 7;
    let is_full = is_rgb || bits.flag()?;
    let shrink = match profile {
        1 | 3 if is_rgb => (false, false),
        1 | 3 => (bits.flag()?, bits.flag()?),
        _ => (true, true),
    };
    if profile % 2 == 1 {
        bits.skip(1)?;
    }
    let (width, height) = (bits.read(16)? + 1, bits.read(16)? + 1);
    let matrix = match space {
        1 | 3 => Matrix::Bt601,
        2 => Matrix::Bt709,
        4 => Matrix::Smpte240,
        5 => Matrix::Bt2020,
        _ => Matrix::Unknown,
    };
    let key = KeyHeader { width, height, profile: profile as u8, depth, shrink, color: Color { matrix, is_full } };
    Some(Header { is_shown, key: Some(key) })
}

/// Las imágenes que van en un paquete. Si lleva más de una, acaba con un índice de lo que miden.
fn parts(data: &[u8]) -> Vec<&[u8]> {
    let read = || {
        let last = *data.last()?;
        if last >> 5 != 0b110 {
            return None;
        }
        let (count, size) = (usize::from(last & 7) + 1, usize::from(last >> 3 & 3) + 1);
        let (mut rest, index) = data.split_at_checked(data.len().checked_sub(2 + count * size)?)?;
        if index[0] != last {
            return None;
        }
        let mut parts = Vec::with_capacity(count);
        for len in index[1..index.len() - 1].chunks(size) {
            let len = len.iter().rev().fold(0usize, |n, byte| n << 8 | usize::from(*byte));
            let (part, after) = rest.split_at_checked(len)?;
            rest = after;
            if !part.is_empty() {
                parts.push(part);
            }
        }
        Some(parts)
    };
    read().unwrap_or_else(|| vec![data])
}

/// Lo que se sabe de una imagen clave, si lo es.
pub fn key_header(data: &[u8]) -> Option<KeyHeader> {
    header(parts(data).first()?)?.key
}

/// Junta las imágenes que no se enseñan con la siguiente que sí.
///
/// El sistema quiere una imagen que enseñar en cada paquete. Casi todos los archivos vienen así, pero hay codificadores que mandan aparte las escondidas.
#[derive(Default, Debug)]
pub struct Joiner {
    held: Vec<Vec<u8>>,
}

impl Joiner {
    /// Los datos que hay que descodificar, o nada si hay que esperar al paquete siguiente.
    pub fn join(&mut self, data: &[u8]) -> Result<Option<Vec<u8>>, Error> {
        let parts = parts(data);
        let is_shown = parts.iter().any(|part| header(part).is_none_or(|header| header.is_shown));
        if is_shown && self.held.is_empty() {
            return Ok(Some(data.to_vec()));
        }
        let held = self.held.iter().map(Vec::len).sum::<usize>();
        if self.held.len() + parts.len() > MAX_PARTS || held + data.len() > MAX_HELD {
            self.held.clear();
            return Err(Error::Broken("demasiadas imágenes de VP9 que no se enseñan"));
        }
        self.held.extend(parts.into_iter().map(<[u8]>::to_vec));
        if !is_shown {
            return Ok(None);
        }
        let marker = 0b1101_1000 | (self.held.len() - 1) as u8;
        let index = self.held.iter().flat_map(|part| (part.len() as u32).to_le_bytes());
        let index: Vec<u8> = std::iter::once(marker).chain(index).chain([marker]).collect();
        self.held.push(index);
        Ok(Some(std::mem::take(&mut self.held).concat()))
    }

    pub fn clear(&mut self) {
        self.held.clear();
    }
}

/// El contenido de un `vpcC` que dice lo mismo que la cabecera.
pub fn config(key: &KeyHeader) -> Result<Vec<u8>, Error> {
    let chroma = match key.shrink {
        (true, true) => 1,
        (true, false) => 2,
        (false, false) => 3,
        (false, true) => return Err(Error::Unsupported),
    };
    // El nivel más bajo en el que cabe la imagen.
    let area = u64::from(key.width) * u64::from(key.height);
    let levels = [(36_864, 10), (73_728, 11), (122_880, 20), (245_760, 21), (552_960, 30), (983_040, 31)];
    let more = [(2_228_224, 41), (8_912_896, 51)];
    let level = levels.iter().chain(&more).find(|(most, _)| area <= *most).map_or(61, |(_, level)| *level);
    let matrix = match key.color.matrix {
        Matrix::Bt709 => 1,
        Matrix::Bt601 => 6,
        Matrix::Smpte240 => 7,
        Matrix::Bt2020 => 9,
        Matrix::Unknown => 2,
    };
    // De los colores primarios y del brillo la cabecera no dice nada.
    let packed = key.depth << 4 | chroma << 1 | u8::from(key.color.is_full);
    Ok(vec![1, 0, 0, 0, key.profile, level, packed, 2, 2, matrix, 0, 0])
}

/// Los colores que dice el `vpcC` de la pista.
pub fn config_color(config: &[u8]) -> Option<Color> {
    let [1, 0, 0, 0, _, _, packed, _, _, matrix, ..] = config else { return None };
    Some(Color { matrix: Matrix::from_code(u32::from(*matrix)), is_full: packed & 1 == 1 })
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Imagen clave de perfil 0, BT.709, 352×288.
    const KEY: [u8; 10] = [0b1000_0010, 0x49, 0x83, 0x42, 0x40, 0x15, 0xf0, 0x11, 0xf0, 0];
    /// Imágenes que dependen de otras: una escondida y una que se enseña.
    const HIDDEN: [u8; 3] = [0b1000_0100, 1, 2];
    const SHOWN: [u8; 3] = [0b1000_0110, 3, 4];

    #[test]
    fn lee_la_cabecera_de_una_imagen_clave() {
        let key = key_header(&KEY).unwrap();
        assert_eq!((key.width, key.height, key.profile, key.depth), (352, 288, 0, 8));
        assert_eq!(key.color, Color { matrix: Matrix::Bt709, is_full: false });
        assert_eq!(config(&key).unwrap(), [1, 0, 0, 0, 0, 20, 0x82, 2, 2, 1, 0, 0]);
        assert_eq!(key_header(&SHOWN), None);
        for len in 0..9 {
            assert_eq!(key_header(&KEY[..len]), None);
        }
    }

    #[test]
    fn junta_las_escondidas_con_la_siguiente() {
        let mut joiner = Joiner::default();
        assert_eq!(joiner.join(&SHOWN).unwrap().unwrap(), SHOWN);
        assert_eq!(joiner.join(&HIDDEN).unwrap(), None);
        let joined = joiner.join(&SHOWN).unwrap().unwrap();
        assert_eq!(parts(&joined), [&HIDDEN[..], &SHOWN[..]]);
        // Ya venían juntas: no se toca.
        assert_eq!(joiner.join(&joined).unwrap().unwrap(), joined);
        for _ in 0..8 {
            assert_eq!(joiner.join(&HIDDEN).unwrap(), None);
        }
        assert!(joiner.join(&HIDDEN).is_err());
    }
}
