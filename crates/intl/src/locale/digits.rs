//! Sistemas de cifras: los que cambian cada cifra latina por otra.

use super::data::{world, world_section};

/// Las diez cifras de un sistema.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct Digits([char; 10]);

impl Digits {
    /// Las de un sistema admitido; con cualquier otro nombre, las latinas.
    pub(crate) fn of(system: &str) -> Digits {
        let mut given = world("digits", system).unwrap_or("0").chars();
        let zero = given.next().unwrap_or('0');
        Digits(std::array::from_fn(|i| match i {
            0 => zero,
            // Si solo se guarda el cero es que las demás lo siguen en Unicode.
            _ => given.next().or_else(|| char::from_u32(zero as u32 + i as u32)).unwrap_or(zero),
        }))
    }

    pub(crate) fn is_latin(&self) -> bool {
        self.0[0] == '0'
    }

    /// Si Unicode las tiene por cifras. Las chinas (`hanidec`) son letras que además nombran números.
    pub(crate) fn are_decimal(&self) -> bool {
        self.0[1] != '一'
    }

    /// La cifra que vale `value`, de 0 a 9.
    pub(crate) fn get(&self, value: u8) -> char {
        self.0[usize::from(value)]
    }

    /// Añade un texto con sus cifras latinas cambiadas.
    pub(crate) fn push_str(&self, out: &mut String, text: &str) {
        if self.is_latin() {
            out.push_str(text);
        } else {
            out.extend(text.chars().map(|c| if c.is_ascii_digit() { self.get(c as u8 - b'0') } else { c }));
        }
    }
}

/// El nombre de un sistema de cifras, si se admite. Los que no son decimales, como el romano, no.
pub(crate) fn numbering_system(name: &str) -> Option<&'static str> {
    world_section("digits").iter().find(|(k, _)| *k == name).map(|(k, _)| *k)
}
