//! Componer y descomponer acentos según los glifos que tenga la fuente.
//!
//! `é` puede venir como un carácter o como dos, y la fuente puede tener uno, otro o ambos. La norma de Unicode elige
//! siempre lo mismo; aquí se elige lo que la fuente puede dibujar: se descompone solo lo que falta y se vuelve a juntar
//! solo lo que hay.

use std::ops::Range;

use super::buffer::Buffer;
use super::plan::Plan;
use super::props::UnicodeProps;
use super::scripts::Normalization;
use super::{ShapeFont, fallback};
use crate::ucd;

/// Marcas seguidas que se ordenan. Con más no es texto sino un ataque, y ordenar cuesta el cuadrado.
pub(crate) const MAX_MARKS: usize = 32;

struct Normalizer<'a> {
    plan: &'a Plan,
    font: &'a ShapeFont<'a>,
    buffer: &'a mut Buffer,
    /// Verdadero si basta con que la fuente tenga el carácter para dejarlo como está.
    shortest: bool,
}

/// Deja en cada elemento el carácter definitivo y su glifo.
pub(crate) fn normalize(plan: &Plan, font: &ShapeFont, buffer: &mut Buffer) {
    let mode = plan.shaper.normalization();
    let shortest = mode != Normalization::FullyDecomposed;
    let mut n = Normalizer { plan, font, buffer, shortest };
    let has_marks = n.decompose_all(mode == Normalization::None);
    if has_marks {
        n.sort_marks();
    }
    n.reveal_joiners();
    if has_marks && mode != Normalization::None {
        n.recompose();
    }
}

impl Normalizer<'_> {
    /// Primera pasada. Devuelve si hay alguna marca.
    fn decompose_all(&mut self, always_shortest: bool) -> bool {
        self.buffer.begin_output();
        let mut has_marks = false;
        while self.buffer.idx < self.buffer.len() {
            let rest = &self.buffer.info[self.buffer.idx + 1..];
            // Lo que va delante de una letra con marcas es texto corriente. La letra se trata junto con ellas.
            let simple = rest.iter().position(|i| i.unicode.is_mark());
            let end = self.buffer.idx + simple.unwrap_or(rest.len() + 1);
            while self.buffer.idx < end {
                self.decompose_one(self.shortest);
            }
            if simple.is_none() {
                break;
            }
            has_marks = true;
            let marks = self.buffer.info[end + 1..].iter().take_while(|i| i.unicode.is_mark()).count();
            let end = end + 1 + marks;
            if self.buffer.info[self.buffer.idx..end].iter().any(|i| ucd::is_variation_selector(i.code)) {
                self.apply_selectors(end);
            }
            while self.buffer.idx < end {
                self.decompose_one(always_shortest);
            }
        }
        self.buffer.end_output();
        has_marks
    }

    fn write_current(&mut self, glyph: u16) {
        let idx = self.buffer.idx;
        self.buffer.info[idx].glyph = glyph;
        self.buffer.next_glyph();
    }

    fn write(&mut self, c: u32, glyph: u16) {
        self.buffer.output_glyph(c);
        if let Some(info) = self.buffer.last_written() {
            info.glyph = glyph;
            info.unicode = UnicodeProps::new(c);
        }
    }

    fn decompose_one(&mut self, shortest: bool) {
        let c = self.buffer.cur().code;
        let glyph = self.font.glyph(c);
        if let Some(glyph) = glyph.filter(|_| shortest) {
            return self.write_current(glyph);
        }
        if self.decompose(c, shortest) {
            return self.buffer.skip_glyph();
        }
        if let Some(glyph) = glyph {
            return self.write_current(glyph);
        }
        // La fuente no lo tiene, pero un espacio especial se dibuja como uno normal y U+2011, como un guion.
        let idx = self.buffer.idx;
        let space = fallback::space_kind(c).and_then(|kind| Some((kind, self.font.glyph(0x20)?)));
        let glyph = match space {
            Some((kind, glyph)) => {
                self.buffer.info[idx].unicode.set_substitute_space(kind);
                Some(glyph)
            }
            None => self.font.glyph(0x2010).filter(|_| c == 0x2011),
        };
        self.write_current(glyph.unwrap_or(0));
    }

    /// Escribe las partes de un carácter, si la fuente las tiene.
    fn decompose(&mut self, c: u32, shortest: bool) -> bool {
        let Some((first, second)) = self.plan.shaper.decompose(c) else { return false };
        let second = second.map(|c| (c, self.font.glyph(c)));
        let first_glyph = self.font.glyph(first);
        if matches!(second, Some((_, None))) {
            return false;
        }
        // La primera parte puede ser a su vez compuesta: `ǖ` es `ü` y una raya, y `ü`, `u` y dos puntos.
        if !(shortest && first_glyph.is_some()) && self.decompose(first, shortest) {
        } else if let Some(glyph) = first_glyph {
            self.write(first, glyph);
        } else {
            return false;
        }
        if let Some((c, Some(glyph))) = second {
            self.write(c, glyph);
        }
        true
    }

    /// Un carácter seguido de un selector de variante puede ser un solo glifo. Con selectores no se descompone nada.
    fn apply_selectors(&mut self, end: usize) {
        while self.buffer.idx < end {
            let c = self.buffer.cur().code;
            let selector = self.buffer.info[self.buffer.idx + 1..end].first().map(|n| n.code);
            let selector = selector.filter(|s| ucd::is_variation_selector(*s));
            let glyph = self.font.glyph(c).unwrap_or(0);
            let Some(selector) = selector else {
                self.write_current(glyph);
                continue;
            };
            match self.font.variant(c, selector) {
                Some(glyph) => {
                    self.buffer.replace_glyphs(2, &[c]);
                    if let Some(info) = self.buffer.last_written() {
                        info.glyph = glyph;
                    }
                }
                // Se deja el selector por si lo entiende `GSUB`.
                None => {
                    self.write_current(glyph);
                    self.write_current(self.font.glyph(selector).unwrap_or(0));
                }
            }
            // Un segundo selector no significa nada.
            while self.buffer.idx < end && ucd::is_variation_selector(self.buffer.cur().code) {
                let glyph = self.font.glyph(self.buffer.cur().code).unwrap_or(0);
                self.write_current(glyph);
            }
        }
    }

    /// Segunda pasada: las marcas de cada letra, en el orden que esperan las fuentes.
    fn sort_marks(&mut self) {
        for marks in mark_groups(self.buffer) {
            if marks.len() > MAX_MARKS {
                continue;
            }
            self.buffer.sort_by(marks.clone(), |mark| mark.unicode.combining_class());
            self.plan.shaper.reorder_marks(self.buffer, marks);
        }
    }

    /// U+034F impide reordenar las marcas de sus lados. Si no ha impedido nada, las reglas de la fuente se lo pueden
    /// saltar.
    fn reveal_joiners(&mut self) {
        const COMBINING_GRAPHEME_JOINER: u32 = 0x34f;
        let info = &mut self.buffer.info;
        for i in 1..info.len().saturating_sub(1) {
            if info[i].code != COMBINING_GRAPHEME_JOINER {
                continue;
            }
            let (before, after) = (info[i - 1].unicode.combining_class(), info[i + 1].unicode.combining_class());
            if after == 0 || before <= after {
                info[i].unicode.unhide();
            }
        }
    }

    /// Tercera pasada: junta cada letra con sus marcas mientras haya un glifo para el conjunto.
    fn recompose(&mut self) {
        self.buffer.begin_output();
        let mut starter = 0;
        self.buffer.next_glyph();
        while self.buffer.idx < self.buffer.len() {
            let current = *self.buffer.cur();
            let previous = self.buffer.before_len() - 1;
            // Solo se junta una marca: ni dos letras seguidas ni una marca que tenga otra igual delante.
            let is_free = previous == starter
                || self.buffer.before()[previous].unicode.combining_class() < current.unicode.combining_class();
            let composed = (current.unicode.is_mark() && is_free)
                .then(|| self.plan.shaper.compose(self.plan, self.buffer.before()[starter].code, current.code))
                .flatten()
                .and_then(|c| Some((c, self.font.glyph(c)?)));
            if let Some((c, glyph)) = composed {
                self.buffer.next_glyph();
                let len = self.buffer.before_len();
                self.buffer.merge_out_clusters(starter, len);
                self.buffer.drop_last_written();
                if let Some(info) = self.buffer.written(starter) {
                    (info.code, info.glyph, info.unicode) = (c, glyph, UnicodeProps::new(c));
                }
                continue;
            }
            self.buffer.next_glyph();
            if current.unicode.combining_class() == 0 {
                starter = self.buffer.before_len() - 1;
            }
        }
        self.buffer.end_output();
    }
}

/// Tramos de marcas que se pueden reordenar entre sí.
fn mark_groups(buffer: &Buffer) -> Vec<Range<usize>> {
    let mut out = Vec::new();
    let mut start = None;
    for (i, info) in buffer.info.iter().enumerate() {
        match (info.unicode.combining_class(), start) {
            (0, Some(s)) => {
                out.push(s..i);
                start = None;
            }
            (1.., None) => start = Some(i),
            _ => {}
        }
    }
    out.extend(start.map(|s| s..buffer.len()));
    out
}
