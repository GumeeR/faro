//! Coreano: sílabas hechas de dos o tres letras.
//!
//! Una sílaba puede venir como un carácter, como sus letras sueltas o a medias. Si la fuente tiene la sílaba entera se
//! usa esa; si no, se separa en letras y las características `ljmo`, `vjmo` y `tjmo` les dan la forma que encaja.

use crate::shape::ShapeFont;
use crate::shape::buffer::Buffer;
use crate::shape::plan::{Builder, Plan, usage};
use crate::shape::props::UnicodeProps;
use crate::ucd::{self, hangul};

/// Qué letra de la sílaba es cada elemento. Se guarda en `category`.
mod part {
    pub const NONE: u8 = 0;
    pub const LEADING: u8 = 1;
    pub const VOWEL: u8 = 2;
    pub const TRAILING: u8 = 3;
}

pub(crate) struct HangulPlan {
    masks: [u32; 4],
}

pub(super) fn collect_features(b: &mut Builder) {
    for tag in [b"ljmo", b"vjmo", b"tjmo"] {
        b.reserve(tag, 0);
    }
}

/// Varias fuentes ponen en `calt` las mismas reglas que en las otras tres, y aplicarlas dos veces las estropea: no se
/// aplica a las letras sueltas.
pub(super) fn override_features(b: &mut Builder) {
    b.reserve(b"calt", usage::NONE);
}

impl HangulPlan {
    pub fn new(plan: &Plan) -> HangulPlan {
        HangulPlan { masks: [b"calt", b"ljmo", b"vjmo", b"tjmo"].map(|tag| plan.one_mask(tag)) }
    }

    pub fn setup_masks(&self, buffer: &mut Buffer) {
        for info in &mut buffer.info {
            info.mask |= self.masks[usize::from(info.category)];
        }
    }
}

fn is_leading(c: u32) -> bool {
    matches!(c, 0x1100..=0x115f | 0xa960..=0xa97c)
}

fn is_vowel(c: u32) -> bool {
    matches!(c, 0x1160..=0x11a7 | 0xd7b0..=0xd7c6)
}

fn is_trailing(c: u32) -> bool {
    matches!(c, 0x11a8..=0x11ff | 0xd7cb..=0xd7fb)
}

/// Marcas de tono del coreano antiguo: se escriben detrás de la sílaba y se dibujan delante.
fn is_tone(c: u32) -> bool {
    matches!(c, 0x302e | 0x302f)
}

pub(super) fn preprocess(font: &ShapeFont, buffer: &mut Buffer) {
    const DOTTED_CIRCLE: u32 = 0x25cc;
    if !buffer.info.iter().any(|i| is_leading(i.code) || is_tone(i.code) || is_syllable(i.code)) {
        return;
    }
    let is_zero_width = |c| font.glyph(c).is_some_and(|g| font.advance(g) == 0.0);
    buffer.begin_output();
    // Tramo del resultado que ocupa la última sílaba, para saber dónde va el tono.
    let mut syllable = 0..0;
    while buffer.idx < buffer.len() {
        let c = buffer.cur().code;
        let start = buffer.before_len();
        if is_tone(c) {
            if !syllable.is_empty() && syllable.end == start {
                buffer.unsafe_to_break_around(syllable.start, buffer.idx + 1);
                buffer.next_glyph();
                if !is_zero_width(c) {
                    buffer.merge_out_clusters(syllable.start, start + 1);
                    buffer.rotate_written(syllable.start..start + 1);
                }
            } else if font.has_glyph(DOTTED_CIRCLE) {
                // Sin sílaba, va sobre un círculo de puntos.
                let pair = if is_zero_width(c) { [DOTTED_CIRCLE, c] } else { [c, DOTTED_CIRCLE] };
                buffer.replace_glyphs(1, &pair);
            } else {
                buffer.next_glyph();
            }
            syllable = 0..0;
            continue;
        }
        syllable = match write_syllable(font, buffer) {
            Some(len) => start..start + len,
            None => {
                buffer.next_glyph();
                0..0
            }
        };
    }
    buffer.end_output();
}

fn is_syllable(c: u32) -> bool {
    (hangul::S..hangul::S + hangul::S_COUNT).contains(&c)
}

/// Escribe la sílaba que empieza en el cursor de la mejor manera que permita la fuente. Devuelve cuántos elementos
/// ocupa.
fn write_syllable(font: &ShapeFont, buffer: &mut Buffer) -> Option<usize> {
    let peek = |steps: usize| buffer.info.get(buffer.idx + steps).map(|i| i.code);
    let first = buffer.cur().code;
    let (letters, read) = if is_leading(first) {
        let vowel = peek(1).filter(|c| is_vowel(*c))?;
        let trailing = peek(2).filter(|c| is_trailing(*c));
        (vec![Some(first), Some(vowel), trailing], if trailing.is_some() { 3 } else { 2 })
    } else if is_syllable(first) {
        let whole = first - hangul::S;
        let (lv, t) = (whole / hangul::T_COUNT, whole % hangul::T_COUNT);
        let (l, v) = (lv / hangul::V_COUNT, lv % hangul::V_COUNT);
        // A una sílaba sin consonante final le puede seguir una suelta.
        let extra = if t == 0 { peek(1).filter(|c| is_trailing(*c)) } else { None };
        let trailing = if t == 0 { extra } else { Some(hangul::T + t) };
        (vec![Some(hangul::L + l), Some(hangul::V + v), trailing], if extra.is_some() { 2 } else { 1 })
    } else {
        return None;
    };
    let letters: Vec<u32> = letters.into_iter().flatten().collect();
    if read > 1 {
        buffer.unsafe_to_break(buffer.idx, buffer.idx + read);
    }
    let whole = ucd::compose(letters[0], letters[1])
        .and_then(|lv| letters.get(2).map_or(Some(lv), |t| ucd::compose(lv, *t)))
        .filter(|c| font.has_glyph(*c));
    let start = buffer.before_len();
    if let Some(whole) = whole {
        if read > 1 {
            buffer.replace_glyphs(read, &[whole]);
        } else {
            buffer.next_glyph();
        }
        return Some(1);
    }
    // Si venía ya compuesta y la fuente no tiene todas las letras, se queda como está.
    if is_syllable(first) && !letters.iter().take(if read == 2 { 2 } else { 3 }).all(|c| font.has_glyph(*c)) {
        return None;
    }
    buffer.replace_glyphs(read, &letters);
    for (i, kind) in (start..).zip([part::LEADING, part::VOWEL, part::TRAILING]).take(letters.len()) {
        if let Some(info) = buffer.written(i) {
            info.category = kind;
            info.unicode = UnicodeProps::new(info.code);
        }
    }
    Some(letters.len())
}

const _: () = assert!(part::NONE == 0, "los elementos empiezan sin letra asignada");
