//! Las codificaciones asiáticas, en las que un carácter ocupa entre uno y cuatro bytes.
//!
//! Cada función mira los bytes por los que empieza una secuencia. Cuando no significa nada se da por mala entera, salvo que el último byte sea
//! ASCII: entonces ese se vuelve a leer. Es por seguridad: si se perdiera, unos bytes rotos podrían comerse el `"` que cierra un atributo.

use super::Unit;
use super::tables::{BIG5, EUC_KR, GB18030, GB18030_RANGES, JIS0208, JIS0212};

/// El carácter encontrado en una tabla, o el error que corresponda si no lo hay.
fn found(c: Option<char>, bytes: &[u8]) -> Unit {
    match c {
        Some(c) => Unit::Char(c, bytes.len()),
        None => broken(bytes),
    }
}

fn broken(bytes: &[u8]) -> Unit {
    Unit::Bad(if bytes[bytes.len() - 1].is_ascii() { bytes.len() - 1 } else { bytes.len() })
}

/// Posición de un segundo byte en una fila en la que no se usan los valores entre `0x7e` y `high`.
fn column(byte: u8, high: u8) -> Option<usize> {
    match byte {
        0x40..=0x7e => Some(usize::from(byte - 0x40)),
        _ if byte >= high && byte != 0xff => Some(usize::from(byte - high) + 0x3f),
        _ => None,
    }
}

/// GBK y gb18030 se leen igual.
pub(super) fn gb18030(bytes: &[u8]) -> Unit {
    let first = bytes[0];
    match first {
        0..=0x7f => return Unit::Char(char::from(first), 1),
        0x80 => return Unit::Char('€', 1),
        0xff => return Unit::Bad(1),
        _ => {}
    }
    let Some(&second) = bytes.get(1) else { return Unit::Short };
    let row = usize::from(first - 0x81);
    if !second.is_ascii_digit() {
        return found(column(second, 0x80).and_then(|column| GB18030.get(row * 190 + column)), &bytes[..2]);
    }
    // Cuatro bytes. Si algo falla solo se pierde el primero: los demás pueden ser texto.
    match bytes.get(2) {
        None => return Unit::Short,
        Some(0x81..=0xfe) => {}
        Some(_) => return Unit::Bad(1),
    }
    match bytes.get(3) {
        None => Unit::Short,
        Some(b'0'..=b'9') => {
            let digit = |i: usize| u32::from(bytes[i] - b'0');
            let pointer = (row as u32 * 10 + digit(1)) * 1260 + u32::from(bytes[2] - 0x81) * 10 + digit(3);
            gb18030_range(pointer).map_or(Unit::Bad(4), |c| Unit::Char(c, 4))
        }
        Some(_) => Unit::Bad(1),
    }
}

/// Todo lo que no cabe en dos bytes, por orden de código. La tabla solo dice dónde empieza cada tramo seguido.
fn gb18030_range(pointer: u32) -> Option<char> {
    match pointer {
        7457 => return Some('\u{e7c7}'),
        39_420..=188_999 => return None,
        _ => {}
    }
    let after = GB18030_RANGES.partition_point(|&(start, _)| start <= pointer);
    let (start, code) = GB18030_RANGES[after.checked_sub(1)?];
    char::from_u32(code + pointer - start)
}

pub(super) fn big5(bytes: &[u8]) -> Unit {
    let first = bytes[0];
    match first {
        0..=0x7f => return Unit::Char(char::from(first), 1),
        0x80 | 0xff => return Unit::Bad(1),
        _ => {}
    }
    let Some(&second) = bytes.get(1) else { return Unit::Short };
    let Some(column) = column(second, 0xa1) else { return broken(&bytes[..2]) };
    let pointer = usize::from(first - 0x81) * 157 + column;
    match pointer {
        // Letras de la romanización del cantonés que en Unicode son una letra y un acento.
        1133 => Unit::Pair(['Ê', '\u{304}'], 2),
        1135 => Unit::Pair(['Ê', '\u{30c}'], 2),
        1164 => Unit::Pair(['ê', '\u{304}'], 2),
        1166 => Unit::Pair(['ê', '\u{30c}'], 2),
        _ => found(BIG5.get(pointer), &bytes[..2]),
    }
}

pub(super) fn euc_kr(bytes: &[u8]) -> Unit {
    let first = bytes[0];
    match first {
        0..=0x7f => return Unit::Char(char::from(first), 1),
        0x80 | 0xff => return Unit::Bad(1),
        _ => {}
    }
    let Some(&second) = bytes.get(1) else { return Unit::Short };
    let column = (0x41..=0xfe).contains(&second).then(|| usize::from(second - 0x41));
    found(column.and_then(|column| EUC_KR.get(usize::from(first - 0x81) * 190 + column)), &bytes[..2])
}

pub(super) fn euc_jp(bytes: &[u8]) -> Unit {
    let is_kanji = |b: u8| (0xa1..=0xfe).contains(&b);
    let pointer = |row: u8, column: u8| usize::from(row - 0xa1) * 94 + usize::from(column - 0xa1);
    let first = bytes[0];
    if first.is_ascii() {
        return Unit::Char(char::from(first), 1);
    }
    if !is_kanji(first) && !matches!(first, 0x8e | 0x8f) {
        return Unit::Bad(1);
    }
    let Some(&second) = bytes.get(1) else { return Unit::Short };
    match first {
        0x8e => found(half_width_kana(second), &bytes[..2]),
        // Los kanji menos frecuentes, con un byte más.
        0x8f if is_kanji(second) => match bytes.get(2) {
            None => Unit::Short,
            Some(&third) if is_kanji(third) => found(JIS0212.get(pointer(second, third)), &bytes[..3]),
            Some(_) => broken(&bytes[..3]),
        },
        _ if is_kanji(first) && is_kanji(second) => found(JIS0208.get(pointer(first, second)), &bytes[..2]),
        _ => broken(&bytes[..2]),
    }
}

fn half_width_kana(byte: u8) -> Option<char> {
    let offset = u32::from(byte.checked_sub(0xa1).filter(|&offset| offset <= 0x3e)?);
    char::from_u32(0xff61 + offset)
}

pub(super) fn shift_jis(bytes: &[u8]) -> Unit {
    let first = bytes[0];
    let row = match first {
        0..=0x80 => return Unit::Char(char::from(first), 1),
        0x81..=0x9f => first - 0x81,
        0xa1..=0xdf => return found(half_width_kana(first), &bytes[..1]),
        0xe0..=0xfc => first - 0xc1,
        _ => return Unit::Bad(1),
    };
    let Some(&second) = bytes.get(1) else { return Unit::Short };
    let pointer = column(second, 0x80).filter(|_| second <= 0xfc).map(|column| usize::from(row) * 188 + column);
    let c = pointer.and_then(|pointer| match pointer {
        // Zona para los caracteres propios de cada uno, que en Unicode es la de uso privado.
        8836..=10715 => char::from_u32(0xe000 + pointer as u32 - 8836),
        _ => JIS0208.get(pointer),
    });
    found(c, &bytes[..2])
}

/// A qué se refieren los bytes de ISO-2022-JP: lo cambian las secuencias de escape.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
enum JisSet {
    #[default]
    Ascii,
    /// Como ASCII, pero con el yen en lugar de la barra invertida.
    Roman,
    Katakana,
    Kanji,
}

/// Lo que ISO-2022-JP recuerda de un carácter al siguiente.
#[derive(Debug, Clone, Default)]
pub(super) struct JisState {
    set: JisSet,
    /// Lo último ha sido una secuencia de escape. Dos seguidas son un error: servirían para esconder texto a un filtro.
    after_escape: bool,
}

impl JisState {
    pub fn next(&mut self, bytes: &[u8], last: bool) -> Unit {
        if bytes[0] == 0x1b {
            return self.escape(bytes, last);
        }
        self.after_escape = false;
        let first = bytes[0];
        match self.set {
            JisSet::Kanji => {
                if !(0x21..=0x7e).contains(&first) {
                    return Unit::Bad(1);
                }
                match bytes.get(1) {
                    None => Unit::Short,
                    Some(0x1b) => Unit::Bad(1),
                    Some(&second @ 0x21..=0x7e) => {
                        let pointer = usize::from(first - 0x21) * 94 + usize::from(second - 0x21);
                        JIS0208.get(pointer).map_or(Unit::Bad(2), |c| Unit::Char(c, 2))
                    }
                    Some(_) => Unit::Bad(2),
                }
            }
            JisSet::Katakana if (0x21..=0x5f).contains(&first) => found(half_width_kana(first + 0x80), &bytes[..1]),
            JisSet::Katakana => Unit::Bad(1),
            JisSet::Roman if first == 0x5c => Unit::Char('¥', 1),
            JisSet::Roman if first == 0x7e => Unit::Char('‾', 1),
            _ if first.is_ascii() && !matches!(first, 0x0e | 0x0f) => Unit::Char(char::from(first), 1),
            _ => Unit::Bad(1),
        }
    }

    fn escape(&mut self, bytes: &[u8], last: bool) -> Unit {
        let set = match bytes[1..] {
            [b'(', b'B', ..] => Some(JisSet::Ascii),
            [b'(', b'J', ..] => Some(JisSet::Roman),
            [b'(', b'I', ..] => Some(JisSet::Katakana),
            [b'$', b'@' | b'B', ..] => Some(JisSet::Kanji),
            [] | [b'(' | b'$'] if !last => return Unit::Short,
            _ => None,
        };
        let repeated = std::mem::replace(&mut self.after_escape, set.is_some());
        match set {
            Some(set) => {
                self.set = set;
                if repeated { Unit::Bad(3) } else { Unit::Skip(3) }
            }
            None => Unit::Bad(1),
        }
    }
}
