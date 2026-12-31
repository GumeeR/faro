//! Birmano, y las lenguas de Birmania que usan su escritura.
//!
//! La sílaba tiene una sola letra principal, la primera. Delante de ella se dibujan la vocal `ေ` y la `r` intermedia,
//! que la abraza; y si empieza por el
//! *kinzi*, una nasal pequeña que se escribe primero, esta va encima.

use std::sync::OnceLock;

use super::grammar::Grammar;
use super::syllables::{self, Class, Place, class_and_place, insert_circles, kind, mark_all_syllables, syllables};
use crate::shape::ShapeFont;
use crate::shape::buffer::Buffer;
use crate::shape::plan::{Builder, Plan, usage};

/// Tipos de sílaba. Su número es el lugar que ocupan aquí.
const KINDS: &[&str] = &["consonant_syllable", "lone_sign", "broken", "any"];
const CONSONANT: u8 = 0;
const BROKEN: u8 = 2;

const DEFINITIONS: &[(&str, &str)] = &[
    ("joiner", "ZWJ | ZWNJ"),
    ("kinzi", "Ra As H"),
    ("dot", "(N As?)?"),
    ("medials", "MY? As? MR? ((MW MH? ML? | MH ML? | ML) As?)?"),
    ("main_vowels", "(VPre VS?)* VAbv* VBlw* A* dot"),
    ("after_vowels", "VPst MH? ML? As* VAbv* A* dot"),
    ("tone", "SM | SMPst | PT A* N? As?"),
    ("complex_tail", "As* medials main_vowels after_vowels* tone* joiner?"),
    ("tail", "(H (C | Ra | V) VS?)* (H | complex_tail)"),
    ("consonant_syllable", "(kinzi | CS)? (C | Ra | V | Placeholder | Circle) VS? tail"),
    ("lone_sign", "joiner | SMPst"),
    ("broken", "kinzi? VS? tail"),
];

const CONSONANTS: u64 = Class::set(&[Class::C, Class::CS, Class::Ra, Class::V, Class::Placeholder, Class::Circle]);

/// A partir de esta longitud una sílaba no es texto, y se ordena sin mirar qué letras se cruzan.
const LONG_SYLLABLE: usize = 127;

pub(super) fn collect_features(b: &mut Builder) {
    b.pause(Some(find_syllables));
    b.enable(b"locl", usage::PER_SYLLABLE);
    b.enable(b"ccmp", usage::PER_SYLLABLE);
    b.pause(Some(reorder));
    for tag in [b"rphf", b"pref", b"blwf", b"pstf"] {
        b.enable(tag, usage::PER_SYLLABLE | usage::MANUAL_ZWJ);
        b.pause(None);
    }
    b.pause(Some(syllables::clear_syllables));
    for tag in [b"pres", b"abvs", b"blws", b"psts"] {
        b.enable(tag, usage::MANUAL_ZWJ);
    }
}

/// Apunta la clase de cada carácter, antes de que pasen a ser glifos.
pub(super) fn classify(buffer: &mut Buffer) {
    buffer.info.iter_mut().for_each(|info| info.category = class_and_place(info.code).0 as u8);
}

fn find_syllables(_: &Plan, _: &ShapeFont, buffer: &mut Buffer) {
    static GRAMMAR: OnceLock<Grammar> = OnceLock::new();
    mark_all_syllables(buffer, GRAMMAR.get_or_init(|| Grammar::new(Class::NAMES, DEFINITIONS, KINDS)));
}

fn reorder(_: &Plan, font: &ShapeFont, buffer: &mut Buffer) {
    insert_circles(font, buffer, BROKEN, (Class::Circle as u8, Place::End), None);
    for syllable in syllables(buffer) {
        if matches!(kind(&buffer.info[syllable.start]), CONSONANT | BROKEN) {
            reorder_syllable(buffer, syllable.start, syllable.end);
        }
    }
}

fn reorder_syllable(buffer: &mut Buffer, start: usize, end: usize) {
    assign_places(buffer, start, end);
    if end - start > LONG_SYLLABLE {
        buffer.merge_clusters(start, end);
        buffer.info[start..end].sort_by_key(|info| info.position);
    } else {
        buffer.sort_by(start..end, |info| info.position);
    }
    // Varias vocales izquierdas seguidas se dibujan al revés de como se escriben, cada una con su selector detrás.
    let count = buffer.info[start..end].iter().take_while(|info| info.position == Place::LeftVowel as u8).count();
    buffer.info[start..start + count].reverse();
    let mut from = start;
    for i in start..start + count {
        if buffer.info[i].category == Class::VPre as u8 {
            buffer.info[from..=i].reverse();
            from = i + 1;
        }
    }
}

/// Decide el sitio de cada elemento.
fn assign_places(buffer: &mut Buffer, start: usize, end: usize) {
    let info = &mut buffer.info[start..end];
    let is = |i: usize, class: Class| info.get(i).is_some_and(|info| info.category == class as u8);
    let kinzi = if is(0, Class::Ra) && is(1, Class::As) && is(2, Class::H) { 3 } else { 0 };
    let is_consonant = |i: &usize| CONSONANTS >> info[*i].category & 1 != 0;
    let base = (kinzi..info.len()).find(is_consonant).unwrap_or(kinzi);

    info[..kinzi].iter_mut().for_each(|info| info.position = Place::AfterMain as u8);
    info[kinzi..base].iter_mut().for_each(|info| info.position = Place::BeforeBase as u8);
    if let Some(info) = info.get_mut(base) {
        info.position = Place::Base as u8;
    }
    // Las vocales de debajo parten en dos lo que va detrás: el punto que las sigue se dibuja antes que ellas.
    let mut place = Place::AfterMain;
    for i in base + 1..info.len() {
        let category = info[i].category;
        let is_a = |class: Class| category == class as u8;
        info[i].position = if is_a(Class::MR) {
            Place::BeforeBase as u8
        } else if is_a(Class::VPre) {
            Place::LeftVowel as u8
        } else if is_a(Class::VS) {
            info[i - 1].position
        } else if place == Place::Below && is_a(Class::A) {
            Place::BeforeBelow as u8
        } else {
            place = match place {
                Place::AfterMain if is_a(Class::VBlw) => Place::Below,
                Place::Below if !is_a(Class::VBlw) => Place::AfterBelow,
                place => place,
            };
            place as u8
        };
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn silabas() {
        let grammar = Grammar::new(Class::NAMES, DEFINITIONS, KINDS);
        let first = |text: &str| {
            let (kind, count) = grammar.longest(text.chars().map(|c| class_and_place(c.into()).0 as u8)).unwrap();
            (KINDS[usize::from(kind)], count)
        };
        assert_eq!(first("မြန်မာ"), ("consonant_syllable", 2));
        assert_eq!(first("အင်္ဂလိပ်"), ("consonant_syllable", 1));
        assert_eq!(first("င်္ဂလိပ်"), ("consonant_syllable", 4), "el kinzi va con la letra que lo sigue");
        assert_eq!(first("ေက"), ("broken", 1));
        assert_eq!(first("\u{200d}"), ("lone_sign", 1));
    }
}
