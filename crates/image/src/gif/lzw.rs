//! La compresión de GIF: LZW con códigos de 3 a 12 bits.

use crate::{Error, Result};

const MAX_CODES: usize = 4096;

/// Descomprime en `out` y dice cuántos índices ha escrito. Si los datos se cortan o se estropean, los que hubiera hasta ahí.
pub(super) fn decode(data: &[u8], min_code_size: u8, out: &mut [u8]) -> Result<usize> {
    if !(1..=11).contains(&min_code_size) {
        return Err(Error::Invalid("tamaño de código de GIF"));
    }
    let clear = 1usize << min_code_size;
    let end = clear + 1;
    // Cada código es otro más un índice: se guardan los dos, su longitud y su primer índice.
    let mut prefix = [0u16; MAX_CODES];
    let mut suffix = [0u8; MAX_CODES];
    let mut length = [0u16; MAX_CODES];
    let mut first = [0u8; MAX_CODES];
    for i in 0..clear {
        (suffix[i], length[i], first[i]) = (i as u8, 1, i as u8);
    }

    let (mut bits, mut count) = (0u32, 0u32);
    let mut width = u32::from(min_code_size) + 1;
    let mut next = end + 1;
    let mut previous: Option<usize> = None;
    let mut pos = 0;
    let mut input = data.iter();
    while pos < out.len() {
        while count < width {
            let Some(&byte) = input.next() else { return Ok(pos) };
            bits |= u32::from(byte) << count;
            count += 8;
        }
        let code = (bits & ((1 << width) - 1)) as usize;
        bits >>= width;
        count -= width;
        if code == clear {
            width = u32::from(min_code_size) + 1;
            next = end + 1;
            previous = None;
            continue;
        }
        if code == end {
            break;
        }
        let known = code < next && length[code] > 0 && code != end;
        let Some(before) = previous else {
            // Tras borrar la tabla solo valen los códigos de un índice.
            if code >= clear {
                break;
            }
            out[pos] = code as u8;
            pos += 1;
            previous = Some(code);
            continue;
        };
        // El único código que puede llegar antes de existir es el que se crea ahora mismo: el anterior y su primer índice.
        if !known && code != next {
            break;
        }
        if next < MAX_CODES {
            prefix[next] = before as u16;
            suffix[next] = if known { first[code] } else { first[before] };
            length[next] = length[before] + 1;
            first[next] = first[before];
            next += 1;
            if next == 1 << width && width < 12 {
                width += 1;
            }
        } else if !known {
            break;
        }
        // La cadena sale del revés: se escribe desde el final.
        let len = usize::from(length[code]);
        let stop = (pos + len).min(out.len());
        let mut at = code;
        for i in (pos..pos + len).rev() {
            if i < stop {
                out[i] = suffix[at];
            }
            at = usize::from(prefix[at]);
        }
        pos = stop;
        previous = Some(code);
    }
    Ok(pos)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Escribe códigos con el ancho que toca, sin comprimir nada: borra la tabla cada pocos índices.
    fn pack(codes: &[(u32, u32)]) -> Vec<u8> {
        let (mut out, mut bits, mut count) = (Vec::new(), 0u64, 0);
        for &(code, width) in codes {
            bits |= u64::from(code) << count;
            count += width;
            while count >= 8 {
                out.push(bits as u8);
                bits >>= 8;
                count -= 8;
            }
        }
        out.push(bits as u8);
        out
    }

    #[test]
    fn el_codigo_que_se_crea_al_usarlo() {
        // 1, y luego 6 = «1 1», que todavía no existe.
        let data = pack(&[(4, 3), (1, 3), (6, 3), (5, 3)]);
        let mut out = [9; 5];
        assert_eq!(decode(&data, 2, &mut out), Ok(3));
        assert_eq!(out, [1, 1, 1, 9, 9]);
    }

    #[test]
    fn codigos_imposibles() {
        let mut out = [9; 5];
        assert_eq!(decode(&pack(&[(4, 3), (6, 3)]), 2, &mut out), Ok(0), "tras borrar no hay cadenas");
        assert_eq!(decode(&pack(&[(4, 3), (1, 3), (7, 3)]), 2, &mut out), Ok(1), "se salta uno");
        assert_eq!(decode(&[], 2, &mut out), Ok(0));
        assert!(decode(&[0], 12, &mut out).is_err());
        assert!(decode(&[0], 0, &mut out).is_err());
    }
}
