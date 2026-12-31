//! AV1: la cabecera de secuencia, de donde sale su configuración.
//!
//! El `av1C` de la pista puede no llevarla, y puede llegar otra distinta con cualquier imagen clave.

use crate::bits::Bits;
use crate::format::{Color, Matrix};

/// Lo que mide como mucho una cabecera de secuencia. Las de verdad no llegan a cien octetos.
const MAX_LEN: usize = 4096;

/// Lo que interesa de una cabecera de secuencia.
#[derive(Clone, PartialEq, Debug)]
pub struct Sequence {
    pub width: u32,
    pub height: u32,
    pub color: Color,
    /// El `av1C` que dice lo mismo.
    pub config: Vec<u8>,
}

/// Busca la cabecera de secuencia entre las unidades (OBU) de una muestra o de una configuración.
pub fn find_sequence(mut data: &[u8]) -> Option<Sequence> {
    loop {
        let head = *data.first()?;
        let (has_extension, has_size) = (head & 4 != 0, head & 2 != 0);
        let mut rest = data.get(1 + usize::from(has_extension)..)?;
        let mut size = rest.len();
        if has_size {
            size = 0;
            for i in 0..8 {
                let (byte, after) = rest.split_first()?;
                rest = after;
                size |= usize::from(byte & 127) << (7 * i);
                if byte & 128 == 0 {
                    break;
                }
            }
        }
        let (content, after) = rest.split_at_checked(size)?;
        if head >> 3 & 15 == 1 {
            return (content.len() <= MAX_LEN).then(|| read(content))?;
        }
        data = after;
    }
}

/// La que lleva un `av1C`, si la lleva.
pub fn from_config(config: &[u8]) -> Option<Sequence> {
    find_sequence(config.get(4..)?)
}

fn read(content: &[u8]) -> Option<Sequence> {
    let mut bits = Bits::new(content);
    let profile = bits.read(3)?;
    bits.skip(1)?;
    let is_reduced = bits.flag()?;
    let (mut level, mut tier) = (0, 0);
    if is_reduced {
        level = bits.read(5)?;
    } else {
        let mut delay_bits = None;
        if bits.flag()? {
            bits.skip(64)?;
            if bits.flag()? {
                bits.golomb()?;
            }
            if bits.flag()? {
                delay_bits = Some(bits.read(5)? as usize + 1);
                bits.skip(32 + 5 + 5)?;
            }
        }
        let has_display_delay = bits.flag()?;
        for i in 0..=bits.read(5)? {
            bits.skip(12)?;
            let this = bits.read(5)?;
            let this_tier = if this > 7 { bits.read(1)? } else { 0 };
            if i == 0 {
                (level, tier) = (this, this_tier);
            }
            if let Some(size) = delay_bits
                && bits.flag()?
            {
                bits.skip(2 * size + 1)?;
            }
            if has_display_delay && bits.flag()? {
                bits.skip(4)?;
            }
        }
    }
    let (width_bits, height_bits) = (bits.read(4)? + 1, bits.read(4)? + 1);
    let (width, height) = (bits.read(width_bits)? + 1, bits.read(height_bits)? + 1);
    if !is_reduced && bits.flag()? {
        bits.skip(7)?;
    }
    bits.skip(3)?;
    if !is_reduced {
        bits.skip(4)?;
        let has_order = bits.flag()?;
        if has_order {
            bits.skip(2)?;
        }
        let has_screen_tools = bits.flag()? || bits.flag()?;
        if has_screen_tools && !bits.flag()? {
            bits.skip(1)?;
        }
        if has_order {
            bits.skip(3)?;
        }
    }
    bits.skip(3)?;

    let is_deep = bits.flag()?;
    let is_twelve = profile == 2 && is_deep && bits.flag()?;
    let is_gray = profile != 1 && bits.flag()?;
    let [primaries, transfer, matrix] =
        if bits.flag()? { [bits.read(8)?, bits.read(8)?, bits.read(8)?] } else { [2; 3] };
    let (is_full, shrink) = if is_gray {
        (bits.flag()?, (true, true))
    } else if [primaries, transfer, matrix] == [1, 13, 0] {
        (true, (false, false))
    } else {
        let is_full = bits.flag()?;
        let shrink = match profile {
            0 => (true, true),
            1 => (false, false),
            _ if is_twelve => {
                let wide = bits.flag()?;
                (wide, wide && bits.flag()?)
            }
            _ => (true, false),
        };
        (is_full, shrink)
    };
    let position = if !is_gray && shrink == (true, true) { bits.read(2)? } else { 0 };

    let flags = [is_deep, is_twelve, is_gray, shrink.0, shrink.1];
    let flags = flags.iter().fold(tier, |all, flag| all << 1 | u32::from(*flag)) << 2 | position;
    let mut config = vec![0x81, (profile << 5 | level) as u8, flags as u8, 0, 0x0a];
    // Lo que mide, con siete bits en cada octeto.
    let mut size = content.len();
    while size > 127 {
        config.push(size as u8 | 128);
        size >>= 7;
    }
    config.push(size as u8);
    config.extend(content);
    Some(Sequence { width, height, color: Color { matrix: Matrix::from_code(matrix), is_full }, config })
}

#[cfg(test)]
mod tests {
    use super::*;

    /// El `av1C` que escribe SVT-AV1 para 320×180, con su cabecera de secuencia.
    const CONFIG: &[u8] = include_bytes!("../tests/datos/av1c.bin");

    #[test]
    fn rehace_la_configuracion_a_partir_de_la_cabecera() {
        let sequence = from_config(CONFIG).unwrap();
        assert_eq!((sequence.width, sequence.height), (320, 180));
        assert_eq!(sequence.config, CONFIG);
        // Con la marca de principio de imagen delante, como en una muestra.
        let sample = [&[0x12, 0][..], &CONFIG[4..]].concat();
        assert_eq!(find_sequence(&sample).unwrap(), sequence);
        for len in 0..CONFIG.len() {
            let _ = from_config(&CONFIG[..len]);
        }
    }
}
