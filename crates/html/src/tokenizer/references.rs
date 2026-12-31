//! Referencias de carácter: `&eacute;`, `&#233;` y `&#xE9;`.

use super::entities::ENTITIES;
use super::{Progress, Sink, State, Tokenizer};

/// Base de una referencia numérica.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Radix {
    Decimal = 10,
    Hex = 16,
}

/// Lo que valen `&#128;` a `&#159;`: el carácter de windows-1252, porque es lo que querían decir quienes las escribían. Los ceros se
/// quedan como están.
const WINDOWS_1252: [u32; 32] = [
    0x20ac, 0, 0x201a, 0x0192, 0x201e, 0x2026, 0x2020, 0x2021, 0x02c6, 0x2030, 0x0160, 0x2039, 0x0152, 0, 0x017d, 0, 0,
    0x2018, 0x2019, 0x201c, 0x201d, 0x2022, 0x2013, 0x2014, 0x02dc, 0x2122, 0x0161, 0x203a, 0x0153, 0, 0x017e, 0x0178,
];

impl Tokenizer {
    /// `rest` empieza por `&`, en texto o en el valor de un atributo.
    pub(super) fn reference(&mut self, rest: &str, last: bool, sink: &mut impl Sink) -> Progress {
        let bytes = rest.as_bytes();
        match bytes.get(1) {
            Some(b'#') => return self.numeric(bytes, last, sink),
            Some(b) if b.is_ascii_alphanumeric() => {}
            None if !last => return Progress::Short,
            _ => return self.literal("&", sink),
        }
        let found = find_entity(&bytes[1..]);
        if found.may_grow && !last {
            return Progress::Short;
        }
        let Some((name, value)) = found.entity else { return self.literal("&", sink) };
        // `href="?a=1&copy=2"` no lleva un ©: en un atributo, un nombre sin punto y coma solo cuenta si no sigue la palabra.
        let is_attribute = matches!(self.state, State::AttrValue(_));
        let goes_on = bytes.get(1 + name.len()).is_some_and(|&b| b == b'=' || b.is_ascii_alphanumeric());
        if is_attribute && !name.ends_with(';') && goes_on {
            return self.literal(&rest[..1 + name.len()], sink);
        }
        self.output(value, sink);
        Progress::Taken(1 + name.len())
    }

    /// `rest` empieza por `&#`.
    fn numeric(&mut self, bytes: &[u8], last: bool, sink: &mut impl Sink) -> Progress {
        let (radix, start) = match bytes.get(2) {
            Some(b'x' | b'X') => (Radix::Hex, 3),
            _ => (Radix::Decimal, 2),
        };
        match bytes.get(start) {
            Some(&b) if (b as char).is_digit(radix as u32) => {
                (self.back, self.state, self.code) = (self.state, State::Digits(radix), 0);
                Progress::Taken(start)
            }
            None if !last => Progress::Short,
            _ => self.literal("&", sink),
        }
    }

    pub(super) fn digits(&mut self, rest: &str, radix: Radix, sink: &mut impl Sink) -> Progress {
        let mut taken = 0;
        for c in rest.chars() {
            let Some(digit) = c.to_digit(radix as u32) else {
                self.finish_digits(sink);
                return Progress::Taken(taken + usize::from(c == ';'));
            };
            // Por encima del máximo da igual cuánto: se cambia por U+FFFD.
            self.code = self.code.saturating_mul(radix as u32).saturating_add(digit);
            taken += 1;
        }
        Progress::Taken(taken)
    }

    pub(super) fn finish_digits(&mut self, sink: &mut impl Sink) {
        self.state = self.back;
        let code = match self.code {
            0 => 0xfffd,
            code @ 0x80..=0x9f if WINDOWS_1252[code as usize - 0x80] != 0 => WINDOWS_1252[code as usize - 0x80],
            code => code,
        };
        let c = char::from_u32(code).unwrap_or(char::REPLACEMENT_CHARACTER);
        self.output(c.encode_utf8(&mut [0; 4]), sink);
    }

    /// No era una referencia: lo leído se queda como está escrito.
    fn literal(&mut self, text: &str, sink: &mut impl Sink) -> Progress {
        self.output(text, sink);
        Progress::Taken(text.len())
    }

    fn output(&mut self, text: &str, sink: &mut impl Sink) {
        if matches!(self.state, State::AttrValue(_)) {
            self.attr_value.push_str(text);
        } else {
            sink.text(text);
        }
    }
}

pub(crate) struct Found {
    /// Nombre más largo que coincide y lo que vale.
    pub entity: Option<(&'static str, &'static str)>,
    /// Con más texto quizá coincidiría uno más largo.
    pub may_grow: bool,
}

/// Busca el nombre más largo por el que empieza `text`, letra a letra: con cada una se estrecha el tramo de la tabla que aún puede valer.
pub(crate) fn find_entity(text: &[u8]) -> Found {
    let mut candidates: &'static [(&str, &str)] = &ENTITIES;
    let mut entity = None;
    for (i, &b) in text.iter().enumerate() {
        let letter = |entry: &(&str, &str)| entry.0.as_bytes().get(i).copied();
        let start = candidates.partition_point(|entry| letter(entry) < Some(b));
        let end = start + candidates[start..].partition_point(|entry| letter(entry) == Some(b));
        candidates = &candidates[start..end];
        let Some(first) = candidates.first() else { return Found { entity, may_grow: false } };
        // El más corto va el primero.
        if first.0.len() == i + 1 {
            entity = Some(*first);
        }
    }
    let may_grow = candidates.last().is_some_and(|longest| longest.0.len() > text.len());
    Found { entity, may_grow }
}
