//! Dónde probar. Lo que más rinde de todo el motor es no empezar donde se ve de antemano que no puede haber nada.

use super::Machine;
use crate::error::MatchError;
use crate::input::Text;
use crate::program::Search;

impl<T: Text> Machine<'_, T> {
    pub(super) fn search(&mut self, from: usize, sticky: bool) -> Result<bool, MatchError> {
        if from > self.text.len() {
            return Ok(false);
        }
        // En modo Unicode, empezar en medio de un carácter es empezar en él.
        let mut at = if self.is_inside_item(from) { from - 1 } else { from };
        if sticky {
            return self.match_at(at);
        }
        let program = self.program;
        if matches!(program.search, Search::Start) {
            return if at == 0 { self.match_at(0) } else { Ok(false) };
        }
        while let Some(candidate) = self.candidate(&program.search, at) {
            self.spend((candidate - at) as u64)?;
            if !self.is_inside_item(candidate) && self.match_at(candidate)? {
                return Ok(true);
            }
            at = candidate + 1;
        }
        Ok(false)
    }

    /// El primer sitio a partir de `at` donde podría haber una coincidencia.
    fn candidate(&self, search: &Search, mut at: usize) -> Option<usize> {
        let text = self.text;
        match search {
            Search::Anywhere | Search::Start => (at <= text.len()).then_some(at),
            Search::First(first) => (at..text.len()).find(|&at| first.contains(text.unit(at))),
            Search::Literal(literal) => loop {
                at = text.find(literal[0], at)?;
                if text.has(literal, at) {
                    return Some(at);
                }
                at += 1;
            },
        }
    }
}
