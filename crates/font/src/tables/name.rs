//! `name`: los nombres de la fuente, en todos los idiomas en que venga.

use crate::bytes::{Read, u16s};

/// Qué nombre es cada registro. Los que faltan (licencia, diseñador, muestra…) no le sirven a un navegador.
pub(crate) mod id {
    /// Familia, partida para que ninguna tenga más de cuatro estilos: «Avenir Next Heavy».
    pub const FAMILY: u16 = 1;
    /// Estilo dentro de esa familia.
    pub const STYLE: u16 = 2;
    /// Nombre completo: es el que busca `local()`.
    pub const FULL: u16 = 4;
    /// Nombre PostScript, sin espacios: `HelveticaNeue-Light`.
    pub const POSTSCRIPT: u16 = 6;
    /// Familia de verdad, si la 1 está partida: «Avenir Next».
    pub const TYPOGRAPHIC_FAMILY: u16 = 16;
    /// Estilo dentro de la familia de verdad.
    pub const TYPOGRAPHIC_STYLE: u16 = 17;
}

/// Un nombre en un idioma.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Name {
    pub id: u16,
    pub text: String,
    /// Verdadero si está en inglés, el idioma en que CSS y los programas nombran las fuentes.
    pub english: bool,
}

/// Bytes de texto que se leen de una tabla. La que más tiene de un Mac no llega a 60 KB, pero los nombres pueden
/// solaparse: en un archivo pequeño caben miles de nombres larguísimos.
const MAX_TEXT: usize = 1 << 20;

/// Lee los nombres cuyo identificador acepta `wanted`. Se salta los que están en una codificación que no es Unicode ni
/// Mac Roman.
pub(crate) fn parse(data: &[u8], wanted: impl Fn(u16) -> bool) -> Vec<Name> {
    let mut names = Vec::new();
    let mut room = MAX_TEXT;
    let (Some(count), Some(storage)) = (data.offset16_at(2), data.offset16_at(4)) else { return names };
    for record in data.tail(6).unwrap_or_default().as_chunks::<12>().0.iter().take(count) {
        let field = |i: usize| record.u16_at(i * 2).unwrap_or(0);
        let (platform, encoding, language, id) = (field(0), field(1), field(2), field(3));
        if !wanted(id) {
            continue;
        }
        let Some(bytes) = data.part(storage + usize::from(field(5)), usize::from(field(4))) else { continue };
        let Some(rest) = room.checked_sub(bytes.len()) else { break };
        room = rest;
        let (text, english) = match (platform, encoding) {
            (0, _) => (utf16(bytes), true),
            // El idioma 0x409 es el inglés de Estados Unidos; los demás ingleses comparten el byte bajo.
            (3, 0 | 1 | 10) => (utf16(bytes), language & 0xff == 9),
            (1, 0) => (bytes.iter().map(|b| mac_roman(*b)).collect(), language == 0),
            _ => continue,
        };
        let text = text.trim_matches(['\0', ' ']).to_owned();
        if !text.is_empty() {
            names.push(Name { id, text, english });
        }
    }
    names
}

/// El mejor nombre de un tipo: en inglés si lo hay.
pub(crate) fn best(names: &[Name], id: u16) -> Option<&str> {
    let mut of_kind = names.iter().filter(|n| n.id == id);
    let first = of_kind.clone().next()?;
    Some(&of_kind.find(|n| n.english).unwrap_or(first).text)
}

fn utf16(bytes: &[u8]) -> String {
    char::decode_utf16(u16s(bytes)).map(|c| c.unwrap_or(char::REPLACEMENT_CHARACTER)).collect()
}

/// La codificación de los Mac clásicos, que aún usan los nombres y algunos `cmap`.
pub(crate) fn mac_roman(byte: u8) -> char {
    match byte {
        0..0x80 => byte as char,
        _ => MAC_ROMAN_HIGH[usize::from(byte - 0x80)],
    }
}

/// El código Mac Roman de un carácter, si lo tiene.
pub(crate) fn to_mac_roman(c: char) -> Option<u8> {
    if c.is_ascii() {
        return Some(c as u8);
    }
    MAC_ROMAN_HIGH.iter().position(|m| *m == c).map(|i| i as u8 + 0x80)
}

const MAC_ROMAN_HIGH: [char; 128] = [
    'Ä', 'Å', 'Ç', 'É', 'Ñ', 'Ö', 'Ü', 'á', 'à', 'â', 'ä', 'ã', 'å', 'ç', 'é', 'è', 'ê', 'ë', 'í', 'ì', 'î', 'ï', 'ñ',
    'ó', 'ò', 'ô', 'ö', 'õ', 'ú', 'ù', 'û', 'ü', '†', '°', '¢', '£', '§', '•', '¶', 'ß', '®', '©', '™', '´', '¨', '≠',
    'Æ', 'Ø', '∞', '±', '≤', '≥', '¥', 'µ', '∂', '∑', '∏', 'π', '∫', 'ª', 'º', 'Ω', 'æ', 'ø', '¿', '¡', '¬', '√', 'ƒ',
    '≈', '∆', '«', '»', '…', '\u{a0}', 'À', 'Ã', 'Õ', 'Œ', 'œ', '–', '—', '“', '”', '‘', '’', '÷', '◊', 'ÿ', 'Ÿ', '⁄',
    '€', '‹', '›', 'ﬁ', 'ﬂ', '‡', '·', '‚', '„', '‰', 'Â', 'Ê', 'Á', 'Ë', 'È', 'Í', 'Î', 'Ï', 'Ì', 'Ó', 'Ô',
    '\u{f8ff}', 'Ò', 'Ú', 'Û', 'Ù', 'ı', 'ˆ', '˜', '¯', '˘', '˙', '˚', '¸', '˝', '˛', 'ˇ',
];

#[cfg(test)]
mod tests {
    use super::*;

    fn table(records: &[(u16, u16, u16, u16, &[u8])]) -> Vec<u8> {
        let mut out = vec![0, 0];
        out.extend((records.len() as u16).to_be_bytes());
        out.extend((6 + records.len() as u16 * 12).to_be_bytes());
        let mut strings = Vec::new();
        for (platform, encoding, language, id, text) in records {
            for v in [*platform, *encoding, *language, *id, text.len() as u16, strings.len() as u16] {
                out.extend(v.to_be_bytes());
            }
            strings.extend_from_slice(text);
        }
        out.extend(strings);
        out
    }

    #[test]
    fn prefiere_el_ingles() {
        let data = table(&[
            (3, 1, 0x0411, 1, b"\x30\xd2\x30\xe9"),
            (1, 0, 0, 1, b"Hiragino\x8e"),
            (3, 1, 0x0409, 6, b"\0H\0i"),
            (2, 0, 0, 1, b"ISO"),
        ]);
        let names = parse(&data, |_| true);
        assert_eq!(best(&names, id::FAMILY), Some("Hiraginoé"));
        assert_eq!(names[0], Name { id: 1, text: "ヒラ".into(), english: false });
        assert_eq!(best(&names, id::POSTSCRIPT), Some("Hi"));
        assert_eq!(best(&names, id::FULL), None);
        assert_eq!(names.len(), 3);
    }

    #[test]
    fn desplazamientos_falsos() {
        let mut data = table(&[(3, 1, 0x0409, 1, b"\0A")]);
        let last = data.len() - 3;
        data[last] = 200;
        assert!(parse(&data, |_| true).is_empty());
        assert!(parse(&data[..5], |_| true).is_empty());
    }

    #[test]
    fn mac_roman_va_y_vuelve() {
        for byte in 0..=255 {
            assert_eq!(to_mac_roman(mac_roman(byte)), Some(byte));
        }
        assert_eq!(to_mac_roman('漢'), None);
    }
}
