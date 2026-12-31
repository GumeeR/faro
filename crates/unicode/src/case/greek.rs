//! Mayúsculas griegas: pierden las tildes, pero conservan la diéresis, y a veces la ganan.
//!
//! En `μάιος` la tilde de la alfa avisa de que no forma diptongo con la iota. Al quitarla, ese aviso pasa a la diéresis: `ΜΑΪΟΣ`. La única
//! tilde que se queda es la de la conjunción disyuntiva `ή`, para no confundirla con el artículo.

use super::{Property, has_property, push_upper};
use crate::normalize::decompose;

const ACUTE: char = '\u{301}';
const DIAERESIS: char = '\u{308}';
const CAPITAL_IOTA: char = 'Ι';

/// Una letra griega con sus marcas ya separadas.
#[derive(Default)]
struct Letter {
    has_accent: bool,
    /// Escrita junto a la letra (`ϊ`), o ganada porque la vocal anterior tenía así su tilde.
    has_diaeresis: bool,
    /// Escrita aparte, como marca. Así se queda también en mayúsculas.
    has_loose_diaeresis: bool,
    /// Cuántas iotas suscritas lleva. En mayúsculas se escriben al lado.
    iotas: usize,
}

impl Letter {
    /// Anota una marca. Devuelve `false` si no es de las que usa el griego.
    fn add(&mut self, mark: char) -> bool {
        match mark {
            '\u{300}'..='\u{303}' | '\u{311}' | '\u{342}' => self.has_accent = true,
            DIAERESIS => self.has_loose_diaeresis = true,
            '\u{344}' => (self.has_accent, self.has_loose_diaeresis) = (true, true),
            '\u{345}' => self.iotas += 1,
            // Espíritus y cantidad: se pierden sin más.
            '\u{304}' | '\u{306}' | '\u{313}' | '\u{314}' | '\u{343}' => {}
            _ => return false,
        }
        true
    }
}

/// Qué precede: de que sea una vocal con tilde y sin diéresis depende que haga falta una.
#[derive(Clone, Copy, PartialEq)]
enum Before {
    Nothing,
    /// Con la tilde y la letra en un solo carácter.
    AccentedVowel,
    /// Con la tilde como marca aparte.
    LooselyAccentedVowel,
}

pub(super) fn uppercase(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    let (mut before, mut in_word) = (Before::Nothing, false);
    let mut chars = text.chars();
    while let Some(c) = chars.next() {
        let was_in_word = in_word;
        if !has_property(c, Property::CaseIgnorable) {
            in_word = has_property(c, Property::Cased);
        }
        let mut letter = Letter::default();
        let Some(base) = greek_capital(c, &mut letter) else {
            push_upper(&mut out, c);
            before = Before::Nothing;
            continue;
        };
        // Lo que traía el propio carácter va junto; lo que venga detrás, suelto.
        (letter.has_diaeresis, letter.has_loose_diaeresis) = (letter.has_loose_diaeresis, false);
        let has_joined_accent = letter.has_accent;
        let mut rest = chars.clone();
        while rest.next().is_some_and(|c| letter.add(c)) {
            chars = rest.clone();
        }
        if matches!(base, 'Ι' | 'Υ') {
            letter.has_diaeresis |= before == Before::AccentedVowel;
            letter.has_loose_diaeresis |= before == Before::LooselyAccentedVowel;
            // `Ϊ` y `Ϋ` ya la llevan.
            letter.has_loose_diaeresis &= !letter.has_diaeresis;
        }
        let is_vowel = matches!(base, 'Α' | 'Ε' | 'Η' | 'Ι' | 'Ο' | 'Υ' | 'Ω');
        before = match is_vowel && letter.has_accent && !letter.has_diaeresis {
            true if has_joined_accent => Before::AccentedVowel,
            true => Before::LooselyAccentedVowel,
            false => Before::Nothing,
        };

        let is_alone = !was_in_word && !next_is_cased(chars.as_str());
        let keeps_accent = base == 'Η' && letter.has_accent && letter.iotas == 0 && is_alone;
        match base {
            'Η' if keeps_accent && has_joined_accent => out.push('Ή'),
            'Ι' if letter.has_diaeresis => out.push('Ϊ'),
            'Υ' if letter.has_diaeresis => out.push('Ϋ'),
            _ => out.push(base),
        }
        if letter.has_loose_diaeresis {
            out.push(DIAERESIS);
        }
        if keeps_accent && !has_joined_accent {
            out.push(ACUTE);
        }
        out.extend(std::iter::repeat_n(CAPITAL_IOTA, letter.iotas));
    }
    out
}

/// La mayúscula de una letra griega sin sus marcas, que quedan anotadas en `letter`. `None` si no es griega.
fn greek_capital(c: char, letter: &mut Letter) -> Option<char> {
    if !matches!(c, '\u{370}'..='\u{3ff}' | '\u{1f00}'..='\u{1fff}' | '\u{2126}')
        || !has_property(c, Property::Alphabetic)
    {
        return None;
    }
    let mut base = None;
    let mut only_known_marks = true;
    decompose(c, false, |part| match base {
        None => base = Some(part),
        Some(_) => only_known_marks &= letter.add(part),
    });
    base.filter(|_| only_known_marks).map(super::to_upper)
}

fn next_is_cased(rest: &str) -> bool {
    let next = rest.chars().find(|&c| !has_property(c, Property::CaseIgnorable));
    next.is_some_and(|c| has_property(c, Property::Cased))
}
