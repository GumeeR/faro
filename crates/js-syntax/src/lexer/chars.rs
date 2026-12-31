//! Clases de caracteres.

use super::identifiers::{ID_CONTINUE, ID_START};

/// El byte puede ir en un identificador (cifras incluidas).
const WORD: u8 = 1;
/// El byte puede empezar un identificador.
const WORD_START: u8 = 2;

/// Clase de cada byte de ASCII. Los de 0x80 en adelante no tienen ninguna: hay que mirar el carácter entero.
static CLASSES: [u8; 256] = {
    let mut classes = [0; 256];
    let mut byte = 0;
    while byte < 128 {
        let c = byte as u8;
        classes[byte] = match c {
            b'a'..=b'z' | b'A'..=b'Z' | b'$' | b'_' => WORD | WORD_START,
            b'0'..=b'9' => WORD,
            _ => 0,
        };
        byte += 1;
    }
    classes
};

/// Byte de ASCII que puede ir en un identificador.
#[inline]
pub(super) fn is_word_byte(byte: u8) -> bool {
    CLASSES[byte as usize] & WORD != 0
}

/// Byte de ASCII que puede empezar un identificador.
#[inline]
pub(super) fn is_word_start_byte(byte: u8) -> bool {
    CLASSES[byte as usize] & WORD_START != 0
}

/// `IdentifierStartChar`
pub(super) fn is_identifier_start(c: char) -> bool {
    if c.is_ascii() { is_word_start_byte(c as u8) } else { contains(&ID_START, c) }
}

/// `IdentifierPartChar`. Los dos últimos unen o separan letras sin dibujarse, y hay idiomas que los necesitan.
pub(super) fn is_identifier_part(c: char) -> bool {
    if c.is_ascii() { is_word_byte(c as u8) } else { contains(&ID_CONTINUE, c) || matches!(c, '\u{200c}' | '\u{200d}') }
}

/// Espacio de fuera de ASCII: `WhiteSpace` menos el tabulador, el espacio y compañía.
pub(super) fn is_wide_space(c: char) -> bool {
    matches!(c, '\u{a0}' | '\u{feff}' | '\u{1680}' | '\u{2000}'..='\u{200a}' | '\u{202f}' | '\u{205f}' | '\u{3000}')
}

/// `LineTerminator`
pub(super) fn is_line_end(c: char) -> bool {
    matches!(c, '\n' | '\r' | '\u{2028}' | '\u{2029}')
}

fn contains(ranges: &[(u32, u32)], c: char) -> bool {
    let c = c as u32;
    let after = ranges.partition_point(|&(first, _)| first <= c);
    after > 0 && c <= ranges[after - 1].1
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn identificadores() {
        for c in ['a', 'Z', '$', '_', 'ñ', 'π', '中', '𝒳', 'ª', '℮'] {
            assert!(is_identifier_start(c) && is_identifier_part(c), "{c}");
        }
        for c in ['0', '٣', '\u{301}', '\u{200c}', '\u{200d}', '‿', '·'] {
            assert!(!is_identifier_start(c) && is_identifier_part(c), "{c}");
        }
        for c in ['-', ' ', '@', '😀', '×', '\u{a0}', '\u{2028}', '\u{feff}', '\u{10ffff}'] {
            assert!(!is_identifier_start(c) && !is_identifier_part(c), "{c:?}");
        }
    }
}
