//! El espacio que se añade entre las letras (`letter-spacing`, `word-spacing` y la justificación).

use std::ops::Range;

use faro_unicode::{Script, script, script_extensions};

use crate::tree::GlyphRun;

/// Caracteres que no se ven: tampoco se les pone espacio detrás con `letter-spacing`. Los de control sí lo llevan.
pub(super) fn has_no_width(c: char) -> bool {
    matches!(c, '\u{ad}' | '\u{34f}' | '\u{61c}' | '\u{115f}' | '\u{1160}' | '\u{17b4}' | '\u{17b5}' | '\u{180b}'..='\u{180f}'
        | '\u{200b}'..='\u{200f}' | '\u{202a}'..='\u{202e}' | '\u{2060}'..='\u{206f}' | '\u{3164}' | '\u{fe00}'..='\u{fe0f}'
        | '\u{feff}' | '\u{ffa0}' | '\u{fffc}')
}

/// Escrituras en las que las letras van unidas: separarlas las rompería, así que `letter-spacing` no hace nada en ellas (CSS Text 4 §8.2.1).
const JOINED: [Script; 7] = [
    Script::Arabic,
    Script::HanifiRohingya,
    Script::Mandaic,
    Script::Mongolian,
    Script::Nko,
    Script::PhagsPa,
    Script::Syriac,
];

/// Caracteres que se miran delante de un trozo para saber en qué escritura está si no empieza por una letra.
const CONTEXT: usize = 200;

/// Qué partes de un texto están en una de esas escrituras.
pub(super) struct Cursive(Vec<(u32, bool)>);

impl Cursive {
    pub fn new(text: &str, range: Range<u32>) -> Cursive {
        let (from, to) = (range.start as usize, range.end as usize);
        let before = || text[..from].chars().rev().take(CONTEXT);
        let after = || text[from..].chars().take(CONTEXT);
        // Casi ningún texto lleva ninguna: la primera es U+0600.
        if text[from..to].bytes().all(|b| b < 0xd8) && before().chain(after()).all(|c| c < '\u{600}') {
            return Cursive(Vec::new());
        }
        let is_shared = |s: Script| matches!(s, Script::Common | Script::Inherited);
        // La escritura de un carácter que puede ser de varias, si en la que se estaba no vale.
        let own = |c: char, now: Option<Script>| match script(c) {
            s if !is_shared(s) => Some(s),
            _ => {
                let all = script_extensions(c);
                let arabic = all.iter().find(|s| **s == Script::Arabic);
                let first = arabic.or(all.first()).copied().filter(|s| !is_shared(*s))?;
                now.filter(|now| all.contains(now)).or(Some(first))
            }
        };
        let mut now = before().find_map(|c| own(c, None));
        // Los signos del principio son de la escritura de lo que sigue.
        now = now.or_else(|| after().find_map(|c| own(c, None)));
        let mut parts: Vec<(u32, bool)> = Vec::new();
        for (i, c) in text[from..to].char_indices() {
            now = own(c, now).or(now);
            let joined = now.is_some_and(|s| JOINED.contains(&s));
            if parts.last().is_none_or(|last| last.1 != joined) {
                parts.push((range.start + i as u32, joined));
            }
        }
        Cursive(parts)
    }

    /// Verdadero si la letra que empieza ahí es de una de ellas.
    pub fn contains(&self, at: u32) -> bool {
        self.0.partition_point(|(from, _)| *from <= at).checked_sub(1).is_some_and(|i| self.0[i].1)
    }
}

/// Añade espacio detrás de cada grupo de letras, en el orden en que se leen: a la derecha, o a la izquierda si el texto va al revés.
pub(super) fn space_out(runs: &mut [GlyphRun], rtl: bool, extra: impl Fn(u32) -> f32) {
    let mut next: Option<u32> = None;
    if rtl {
        // La izquierda de un grupo es su primer glifo.
        for glyph in runs.iter_mut().flat_map(|r| &mut r.glyphs) {
            if next != Some(glyph.cluster) {
                let space = extra(glyph.cluster);
                glyph.x += space;
                glyph.advance += space;
            }
            next = Some(glyph.cluster);
        }
    } else {
        for glyph in runs.iter_mut().rev().flat_map(|r| r.glyphs.iter_mut().rev()) {
            if next != Some(glyph.cluster) {
                glyph.advance += extra(glyph.cluster);
            }
            next = Some(glyph.cluster);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Las letras de un texto a las que no se les pone espacio detrás.
    fn joined(text: &str, range: Range<u32>) -> String {
        let parts = Cursive::new(text, range.clone());
        let inside = &text[range.start as usize..range.end as usize];
        inside.char_indices().filter(|(i, _)| parts.contains(range.start + *i as u32)).map(|(_, c)| c).collect()
    }

    #[test]
    fn las_escrituras_unidas_no_se_separan() {
        let whole = |text: &str| joined(text, 0..text.len() as u32);
        assert_eq!(whole("hola, abc"), "");
        assert_eq!(whole("سلام"), "سلام");
        assert_eq!(whole("aسلb"), "سل");
        assert_eq!(whole("(سل)!"), "(سل)!", "los signos son de la escritura en la que están");
        assert_eq!(whole("a،b"), "،", "una coma árabe no es latina ni entre letras latinas");
        assert_eq!(whole("ـــ"), "ـــ");
        assert_eq!(whole("אב ހށ 𞤀𞤁"), "", "estas no van en la lista aunque se escriban al revés");
        // Las cifras van en otro sentido, así que se componen aparte, pero siguen siendo de un texto árabe.
        assert_eq!(joined("سل12سل", 4..6), "12");
    }

    #[test]
    fn lo_que_no_se_ve_no_lleva_espacio() {
        assert!(['\u{2060}', '\u{ad}', '\u{61c}', '\u{2066}', '\u{180e}', '\u{feff}'].into_iter().all(has_no_width));
        assert!(!['a', ' ', '\u{1}', '\u{85}'].into_iter().any(has_no_width));
    }
}
