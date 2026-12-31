//! Jemer.
//!
//! Se parece a las [escrituras índicas](super::indic), pero más sencillo: la letra principal es siempre la primera, las
//! consonantes que la siguen van debajo y se anuncian con un signo, el *coeng*. Solo hay dos cosas que mover: la `r` de
//! debajo, que se dibuja a la izquierda de todo, y la parte izquierda de las vocales.

use std::sync::OnceLock;

use super::grammar::Grammar;
use super::syllables::{self, Class, Place, class_and_place, insert_circles, kind, mark_all_syllables, syllables};
use crate::shape::ShapeFont;
use crate::shape::buffer::Buffer;
use crate::shape::plan::{Builder, Plan, usage};
use crate::ucd;

/// Tipos de sílaba. Su número es el lugar que ocupan aquí.
const KINDS: &[&str] = &["consonant_syllable", "broken", "any"];
const BROKEN: u8 = 1;

const DEFINITIONS: &[(&str, &str)] = &[
    ("joiner", "ZWJ | ZWNJ"),
    ("cn", "(C | Ra | V) (joiner? Robatic)?"),
    ("above", "(joiner* Xgroup)*"),
    ("vowel", "VPre? above VBlw? above (joiner? VAbv)? above VPst?"),
    ("tail", "above vowel above (H (C | Ra | V))? Ygroup*"),
    ("broken", "Robatic? (H cn)* (H | tail)"),
    ("consonant_syllable", "(cn | Placeholder | Circle) broken"),
];

pub(super) fn collect_features(b: &mut Builder) {
    b.pause(Some(find_syllables));
    b.pause(Some(reorder));
    b.enable(b"locl", usage::PER_SYLLABLE);
    b.enable(b"ccmp", usage::PER_SYLLABLE);
    for tag in [b"pref", b"blwf", b"abvf", b"pstf", b"cfar"] {
        b.reserve(tag, usage::PER_SYLLABLE | usage::MANUAL_JOINERS);
    }
    b.pause(Some(syllables::clear_syllables));
    for tag in [b"pres", b"abvs", b"blws", b"psts"] {
        b.enable(tag, usage::MANUAL_JOINERS);
    }
}

pub(super) fn override_features(b: &mut Builder) {
    // La norma jemer cuenta con las ligaduras contextuales: aquí la página no puede apagarlas.
    b.enable(b"clig", 0);
    b.disable(b"liga");
}

pub(crate) struct KhmerPlan {
    pref: u32,
    /// Lo que se activa en todo lo que sigue a la letra: `blwf`, `abvf` y `pstf`.
    after: u32,
    cfar: u32,
}

impl KhmerPlan {
    pub fn new(plan: &Plan) -> KhmerPlan {
        let after = [b"blwf", b"abvf", b"pstf"].iter().fold(0, |all, tag| all | plan.one_mask(tag));
        KhmerPlan { pref: plan.one_mask(b"pref"), after, cfar: plan.one_mask(b"cfar") }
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

fn reorder(plan: &Plan, font: &ShapeFont, buffer: &mut Buffer) {
    let super::Data::Khmer(data) = &plan.script_data else { return };
    insert_circles(font, buffer, BROKEN, (Class::Circle as u8, Place::End), None);
    for syllable in syllables(buffer) {
        if kind(&buffer.info[syllable.start]) <= BROKEN {
            reorder_syllable(data, buffer, syllable.start, syllable.end);
        }
    }
}

fn reorder_syllable(data: &KhmerPlan, buffer: &mut Buffer, start: usize, end: usize) {
    buffer.info[start + 1..end].iter_mut().for_each(|info| info.mask |= data.after);
    let is_a = |buffer: &Buffer, i: usize, class: Class| buffer.info[i].category == class as u8;
    let mut coengs = 0;
    for i in start + 1..end {
        if is_a(buffer, i, Class::H) && coengs <= 2 && i + 1 < end {
            coengs += 1;
            if is_a(buffer, i + 1, Class::Ra) {
                buffer.info[i..i + 2].iter_mut().for_each(|info| info.mask |= data.pref);
                buffer.merge_clusters(start, i + 2);
                buffer.info[start..i + 2].rotate_right(2);
                // Las consonantes que van detrás de la `r` tienen otra forma, para no chocar con ella.
                buffer.info[i + 2..end].iter_mut().for_each(|info| info.mask |= data.cfar);
                coengs = 2;
            }
        } else if is_a(buffer, i, Class::VPre) {
            buffer.merge_clusters(start, i + 1);
            buffer.info[start..=i].rotate_right(1);
        }
    }
}

/// Las vocales que se dibujan a los dos lados se parten: la izquierda es siempre la `េ`, y la otra mitad la pone el
/// mismo carácter.
pub(super) fn decompose(c: u32) -> Option<(u32, Option<u32>)> {
    match c {
        0x17be | 0x17bf | 0x17c0 | 0x17c4 | 0x17c5 => Some((0x17c1, Some(c))),
        _ => ucd::decompose(c),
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
        assert_eq!(first("ខ្មែរ"), ("consonant_syllable", 4), "la segunda consonante va debajo de la primera");
        assert_eq!(first("ស្ត្រី"), ("consonant_syllable", 6));
        assert_eq!(first("េក"), ("broken", 1));
        assert_eq!(first("a"), ("any", 1));
    }

    #[test]
    fn vocales_partidas() {
        assert_eq!(decompose(0x17c4), Some((0x17c1, Some(0x17c4))));
        assert_eq!(decompose(0x17c1), None);
    }
}
