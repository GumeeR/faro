//! `GSUB`: cambiar unos glifos por otros. Ligaduras, formas árabes, versalitas, fracciones…

use super::apply::{Apply, Match};
use super::props::{Ligature, glyph};
use crate::bytes::{Read, u16s};
use crate::tables::otl::{coverage, glyph_class};

/// Clase y banderas de un glifo según `GDEF`.
pub(crate) fn glyph_props(gdef: &crate::tables::otl::Gdef, code: u16) -> u16 {
    match gdef.glyph_class(code) {
        glyph_class::BASE => glyph::BASE,
        glyph_class::LIGATURE => glyph::LIGATURE,
        glyph_class::MARK => glyph::MARK | gdef.mark_class(code) << 8,
        _ => 0,
    }
}

impl<'a> Apply<'a> {
    /// Aplica una subtabla de sustitución al glifo actual. `None` si no le afecta.
    pub fn substitute(&mut self, kind: u16, at: usize) -> Option<()> {
        match kind {
            1 => self.single_substitution(at),
            2 => self.multiple_substitution(at),
            3 => self.alternate_substitution(at),
            4 => self.ligature_substitution(at),
            5 => self.sequence_context(at),
            6 => self.chained_context(at),
            8 => self.reverse_substitution(at),
            _ => None,
        }
    }

    fn single_substitution(&mut self, at: usize) -> Option<()> {
        let table: &'a [u8] = self.table.data.tail(at)?;
        let code = self.buffer.cur().code as u16;
        let index = coverage(table.tail(table.offset16_at(2)?)?, code)?;
        let new = match table.u16_at(0)? {
            1 => code.wrapping_add(table.u16_at(4)?),
            2 => (index < table.u16_at(4)?).then(|| table.u16_at(6 + usize::from(index) * 2)).flatten()?,
            _ => return None,
        };
        self.replace(new, 0);
        Some(())
    }

    /// Un glifo por varios, o por ninguno.
    fn multiple_substitution(&mut self, at: usize) -> Option<()> {
        let list = self.glyph_list(at)?;
        match u16s(list).len() {
            0 => self.buffer.delete_glyph(),
            // Uno por uno no cuenta como haberlo partido.
            1 => self.replace(list.u16_at(0)?, 0),
            count => {
                if !self.buffer.grow(count) {
                    return None;
                }
                let info = *self.buffer.cur();
                let guess = if info.glyph_props & glyph::LIGATURE != 0 { glyph::BASE } else { 0 };
                for (i, code) in u16s(list).enumerate() {
                    // Si ya iba sobre una letra de una ligadura, sigue sobre ella.
                    if info.ligature.id() == 0 {
                        self.buffer.info[self.buffer.idx].ligature = Ligature::part(0, i);
                    }
                    self.set_class(code, guess, glyph::MULTIPLIED);
                    self.buffer.output_glyph(code.into());
                }
                self.buffer.skip_glyph();
            }
        }
        Some(())
    }

    /// Un glifo por una de sus variantes; el valor de la característica dice cuál, contando desde uno.
    fn alternate_substitution(&mut self, at: usize) -> Option<()> {
        let list = self.glyph_list(at)?;
        let count = u16s(list).len();
        let mut which = ((self.buffer.cur().mask & self.mask) >> self.mask.trailing_zeros()) as usize;
        if self.random && which == RANDOM as usize && count > 0 {
            // `rand` pide una variante cualquiera. Que dependa solo de la posición hace que el texto no baile al
            // repintarse.
            self.buffer.unsafe_to_break(0, self.buffer.len());
            let seed = self.buffer.cur().cluster.wrapping_mul(48271).wrapping_add(self.buffer.cur().code);
            which = seed as usize % count + 1;
        }
        self.replace(list.u16_at(which.checked_sub(1)? * 2)?, 0);
        Some(())
    }

    /// La lista de glifos que le toca al actual en los tipos 2 y 3, que tienen la misma forma.
    fn glyph_list(&self, at: usize) -> Option<&'a [u8]> {
        let table: &'a [u8] = self.table.data.tail(at)?;
        let index = coverage(table.tail(table.offset16_at(2)?)?, self.buffer.cur().code as u16)?;
        if table.u16_at(0)? != 1 || index >= table.u16_at(4)? {
            return None;
        }
        let list = table.tail(table.offset16_at(6 + usize::from(index) * 2)?)?;
        list.part(2, list.offset16_at(0)? * 2)
    }

    /// Varios glifos por uno.
    fn ligature_substitution(&mut self, at: usize) -> Option<()> {
        let table: &'a [u8] = self.table.data.tail(at)?;
        let index = coverage(table.tail(table.offset16_at(2)?)?, self.buffer.cur().code as u16)?;
        if table.u16_at(0)? != 1 || index >= table.u16_at(4)? {
            return None;
        }
        let set = table.tail(table.offset16_at(6 + usize::from(index) * 2)?)?;
        for i in 0..set.offset16_at(0)? {
            let ligature = set.tail(set.offset16_at(2 + i * 2)?)?;
            let (new, count) = (ligature.u16_at(0)?, ligature.offset16_at(2)?);
            if count == 0 {
                continue;
            }
            if count == 1 {
                self.replace(new, 0);
                return Some(());
            }
            let rest = ligature.part(4, (count - 1) * 2)?;
            if let Some(found) = self.match_input(count, |i, code| rest.u16_at((i - 1) * 2) == Some(code)) {
                self.ligate(&found, new);
                return Some(());
            }
        }
        None
    }

    /// Junta los glifos casados en uno y apunta las marcas que había entre medias a la letra que les toca de la
    /// ligadura.
    fn ligate(&mut self, found: &Match, new: u16) {
        let buffer = &mut *self.buffer;
        buffer.merge_clusters(buffer.idx, found.end);
        let positions = &found.positions[..found.count];
        let is_mark = |i: &usize| buffer.info[*i].glyph_props & glyph::MARK != 0;
        let all_marks = positions.iter().all(is_mark);
        // Una letra con sus marcas sigue siendo una letra: las marcas que vengan después se enganchan a ella sin más.
        let letter_and_marks =
            buffer.info[positions[0]].glyph_props & glyph::BASE != 0 && positions[1..].iter().all(is_mark);
        // Si son todo marcas, conservan la letra sobre la que iban.
        let is_ligature = !all_marks && !letter_and_marks;
        let id = if is_ligature { buffer.next_ligature() } else { 0 };

        let first = buffer.idx;
        let mut last_id = buffer.info[first].ligature.id();
        let mut last_count = usize::from(buffer.info[first].ligature.component_count(buffer.info[first].glyph_props));
        let mut so_far = last_count;
        if is_ligature {
            buffer.info[first].ligature = Ligature::whole(id, found.components);
            buffer.info[first].unicode.set_letter();
        }
        self.set_class(new, if is_ligature { glyph::LIGATURE } else { 0 }, glyph::LIGATED);
        self.buffer.replace_glyph(new.into());

        let renumber = |ligature: Ligature, so_far: usize, last_count: usize| {
            let part = match usize::from(ligature.component()) {
                0 => last_count,
                part => part.min(last_count),
            };
            Ligature::part(id, so_far - last_count + part)
        };
        let buffer = &mut *self.buffer;
        for &position in &positions[1..] {
            while buffer.idx < position {
                if is_ligature {
                    let info = &mut buffer.info[buffer.idx];
                    info.ligature = renumber(info.ligature, so_far, last_count);
                }
                buffer.next_glyph();
            }
            let info = buffer.cur();
            last_id = info.ligature.id();
            last_count = usize::from(info.ligature.component_count(info.glyph_props));
            so_far += last_count;
            buffer.skip_glyph();
        }
        if !all_marks && last_id != 0 {
            // Las marcas que siguen a la última letra, si esta ya era una ligadura, también cambian de número.
            let idx = buffer.idx;
            for info in &mut buffer.info[idx..] {
                if info.ligature.id() != last_id || info.ligature.component() == 0 {
                    break;
                }
                info.ligature = renumber(info.ligature, so_far, last_count);
            }
        }
    }

    /// Sustitución que se aplica del final al principio, para las escrituras en que cada letra depende de la siguiente.
    fn reverse_substitution(&mut self, at: usize) -> Option<()> {
        // Solo tiene sentido como regla suelta, porque el recorrido al revés lo hace quien la llama.
        if self.nesting > 0 {
            return None;
        }
        let table: &'a [u8] = self.table.data.tail(at)?;
        let index = coverage(table.tail(table.offset16_at(2)?)?, self.buffer.cur().code as u16)?;
        let before = table.offset16_at(4)?;
        let after_at = 6 + before * 2;
        let after = table.offset16_at(after_at)?;
        let new_at = after_at + 2 + after * 2;
        if table.u16_at(0)? != 1 || index >= table.u16_at(new_at)? {
            return None;
        }
        let covers = |at: usize, code| {
            table.offset16_at(at).and_then(|o| table.tail(o)).is_some_and(|c| coverage(c, code).is_some())
        };
        let new = table.u16_at(new_at + 2 + usize::from(index) * 2)?;
        let idx = self.buffer.idx;
        let start = self.match_backtrack(before, |i, code| covers(6 + i * 2, code))?;
        let end = self.match_lookahead(idx + 1, after, |i, code| covers(after_at + 2 + i * 2, code))?;
        self.buffer.unsafe_to_break(start, end);
        self.set_class(new, 0, 0);
        // No avanza: lo hace el recorrido.
        self.buffer.info[idx].code = new.into();
        Some(())
    }

    fn replace(&mut self, new: u16, guess: u16) {
        self.set_class(new, guess, 0);
        self.buffer.replace_glyph(new.into());
    }

    /// Actualiza la clase del glifo actual, que va a pasar a ser `new`. `guess` vale si la fuente no dice las clases.
    fn set_class(&mut self, new: u16, guess: u16, what: u16) {
        self.buffer.digest.insert(new.into());
        let info = &mut self.buffer.info[self.buffer.idx];
        let mut props = info.glyph_props | glyph::SUBSTITUTED | what;
        // Ligar perdona haber partido antes.
        if what == glyph::LIGATED {
            props &= !glyph::MULTIPLIED;
        }
        info.glyph_props = match self.gdef.filter(|g| g.has_classes()) {
            Some(gdef) => props & glyph::PRESERVE | glyph_props(gdef, new),
            None if guess != 0 => props & glyph::PRESERVE | guess,
            None => props,
        };
    }
}

/// Valor de una característica que pide una variante al azar.
pub(crate) const RANDOM: u32 = 255;
