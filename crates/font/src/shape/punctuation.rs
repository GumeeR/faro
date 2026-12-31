//! Signos de puntuación chinos y japoneses seguidos: el `text-spacing-trim` de CSS.
//!
//! Cada uno ocupa un cuadrado entero, aunque su dibujo llene solo la mitad. Entre dos seguidos, como en `」「`, queda un
//! hueco demasiado grande, así que Chromium le quita a uno de ellos la mitad vacía con la característica `halt` de la
//! fuente. Aquí se hace lo mismo.

use std::ops::Range;

use super::buffer::{Buffer, GlyphInfo, glyph_flag};
use super::plan::Plan;
use super::{ShapeFont, shape_all};
use crate::ucd::{self, Delimiter};

/// Qué hueco deja un signo.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Sign {
    /// Ninguno, o no es un signo.
    Other,
    /// Abre, y deja vacía su mitad izquierda.
    Open,
    /// Cierra o separa, y deja vacía la derecha.
    Close,
    /// Está en el centro.
    Middle,
    /// Como los dos primeros, pero ya son estrechos: no se les quita nada.
    NarrowOpen,
    NarrowClose,
}

/// Los signos que dependen de la fuente. En la China continental y en Japón la coma va en una esquina del cuadrado; en
/// Taiwán, en el centro.
#[derive(Debug, PartialEq, Eq)]
pub(crate) struct Signs {
    comma: Sign,
    colon: Sign,
    semicolon: Sign,
    /// Las comillas `“”` tienen el mismo código aquí y allí: solo son anchas en las fuentes chinas.
    has_wide_quotes: bool,
}

impl Signs {
    /// Mira dónde dibuja la fuente cada signo.
    fn measure(plan: &Plan, font: &ShapeFont) -> Signs {
        const SAMPLE: [char; 10] = ['、', '。', '，', '．', '：', '；', '‘', '’', '“', '”'];
        let info = |(i, c): (usize, &char)| GlyphInfo { code: (*c).into(), cluster: i as u32, ..GlyphInfo::default() };
        let mut buffer = Buffer::new(false, SAMPLE.iter().enumerate().map(info).collect());
        // Se componen, y no se miran sin más, porque en algunas fuentes su dibujo depende del idioma.
        shape_all(plan, font, &mut buffer, "", "");
        if buffer.info.len() != SAMPLE.len() {
            return Signs { comma: Sign::Other, colon: Sign::Other, semicolon: Sign::Other, has_wide_quotes: false };
        }
        let em = font.em();
        let is_wide = |i: usize| buffer.pos[i].advance == em;
        let sign = |i: usize| {
            let [left, _, right, _] = font.bounds(buffer.info[i].code as u16);
            match is_wide(i) {
                true if right <= em / 2.0 => Sign::Close,
                true if right - left <= em / 2.0 && left >= em / 4.0 => Sign::Middle,
                _ => Sign::Other,
            }
        };
        // Los que faltan no cuentan, y los demás tienen que estar de acuerdo.
        let present = |range: Range<usize>| range.filter(|i| buffer.info[*i].code != 0);
        let agreed = |range: Range<usize>| {
            let mut signs = present(range).map(sign);
            let first = signs.next().unwrap_or(Sign::Other);
            if signs.all(|sign| sign == first) { first } else { Sign::Other }
        };
        Signs {
            comma: agreed(0..4),
            colon: agreed(4..5),
            semicolon: agreed(5..6),
            has_wide_quotes: present(6..10).all(is_wide),
        }
    }

    fn of(&self, c: u32) -> Sign {
        let delimiter = |closes, is_wide| match (closes, is_wide) {
            (false, true) => Sign::Open,
            (true, true) => Sign::Close,
            (false, false) => Sign::NarrowOpen,
            (true, false) => Sign::NarrowClose,
        };
        match c {
            0x3001 | 0x3002 | 0xff0c | 0xff0e => self.comma,
            0xff1a => self.colon,
            0xff1b => self.semicolon,
            0x2018 | 0x201c => delimiter(false, self.has_wide_quotes),
            0x2019 | 0x201d => delimiter(true, self.has_wide_quotes),
            0xb7 | 0x2027 | 0x3000 | 0x30fb => Sign::Middle,
            _ => ucd::delimiter(c).map_or(Sign::Other, |Delimiter { closes, is_wide }| delimiter(closes, is_wide)),
        }
    }
}

/// Los que pueden quedarse en la mitad, según la fuente.
fn can_shrink(c: u32) -> bool {
    matches!(c, 0x2018 | 0x2019 | 0x201c | 0x201d | 0x3001 | 0x3002 | 0xff0c | 0xff0e | 0xff1a | 0xff1b)
        || c >= 0x3000 && ucd::delimiter(c).is_some_and(|delimiter| delimiter.is_wide)
}

/// Verdadero si dos caracteres seguidos podrían tener que juntarse. No hace falta saber en qué fuente.
pub(crate) fn may_meet(a: char, b: char) -> bool {
    let is_sign = |c: char| {
        can_shrink(c.into()) || matches!(c, '·' | '‧' | '\u{3000}' | '・') || ucd::delimiter(c.into()).is_some()
    };
    can_shrink(a.into()) && is_sign(b) || can_shrink(b.into()) && is_sign(a)
}

/// Marca los signos a los que hay que quitar la mitad vacía. El texto tiene que estar en orden de lectura; `before` y
/// `after` son lo que lo rodea.
pub(super) fn trim(plan: &Plan, font: &ShapeFont, buffer: &mut Buffer, before: &str, after: &str) {
    if plan.halt_mask == 0 || !buffer.info.iter().any(|i| can_shrink(i.code)) {
        return;
    }
    let signs = plan.signs.get_or_init(|| Signs::measure(plan, font));
    let outside = |c: Option<char>| c.map_or(Sign::Other, |c| signs.of(c.into()));
    let mut last = outside(before.chars().next_back());
    for i in 0..=buffer.len() {
        let sign = buffer.info.get(i).map_or_else(|| outside(after.chars().next()), |info| signs.of(info.code));
        let shrunk = match (last, sign) {
            (Sign::Close, Sign::Close | Sign::Middle | Sign::NarrowClose) => i.checked_sub(1),
            (Sign::Open | Sign::Close | Sign::Middle | Sign::NarrowOpen, Sign::Open) => Some(i),
            _ => None,
        };
        if let Some(info) = shrunk.and_then(|i| buffer.info.get_mut(i)) {
            info.mask |= plan.halt_mask;
        }
        // Si la línea se corta aquí, ya no hay dos seguidos.
        if let Some(info) = buffer.info.get_mut(i).filter(|_| shrunk.is_some()) {
            info.mask |= glyph_flag::UNSAFE_TO_BREAK;
        }
        last = sign;
    }
}
