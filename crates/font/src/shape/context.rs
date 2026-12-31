//! Reglas de contexto, iguales en `GSUB` y en `GPOS`: si los glifos casan con un patrón, se aplican otras reglas
//! dentro.
//!
//! Las hay con contexto solo por dentro (la secuencia misma) y encadenadas (con algo delante y algo detrás). Cada una
//! puede describir los glifos uno a uno, por clases o por coberturas.

use super::apply::Apply;
use crate::bytes::Read;
use crate::tables::otl::{class, coverage};

impl<'a> Apply<'a> {
    /// Secuencia sin contexto alrededor.
    pub fn sequence_context(&mut self, at: usize) -> Option<()> {
        let table: &'a [u8] = self.table.data.tail(at)?;
        let glyph = self.buffer.cur().code as u16;
        match table.u16_at(0)? {
            1 => {
                let index = coverage(table.tail(table.offset16_at(2)?)?, glyph)?;
                self.sequence_rules(table.tail(4)?, index, table, |value, glyph| value == glyph)
            }
            2 => {
                coverage(table.tail(table.offset16_at(2)?)?, glyph)?;
                let classes = table.tail(table.offset16_at(4)?)?;
                let same_class = |value, glyph| value == class(classes, glyph);
                self.sequence_rules(table.tail(6)?, class(classes, glyph), table, same_class)
            }
            3 => {
                let (count, records) = (table.offset16_at(2)?, table.offset16_at(4)?);
                let covers = |i: usize, glyph| is_covered(table, 6 + i * 2, glyph);
                if !covers(0, glyph) {
                    return None;
                }
                let found = self.match_input(count, covers)?;
                self.buffer.unsafe_to_break_around(self.buffer.before_len(), found.end);
                self.apply_nested(found, read_records(table.tail(6 + count * 2)?, records));
                Some(())
            }
            _ => None,
        }
    }

    /// Prueba en orden las reglas del conjunto `index`. `sets` empieza por el número de conjuntos.
    fn sequence_rules(
        &mut self,
        sets: &'a [u8],
        index: u16,
        base: &'a [u8],
        same: impl Fn(u16, u16) -> bool,
    ) -> Option<()> {
        for rule in rules(sets, index, base)? {
            let (Some(count), Some(records)) = (rule.offset16_at(0), rule.offset16_at(2)) else { continue };
            let Some(rest) = count.checked_sub(1) else { continue };
            let (Some(input), Some(list)) = (rule.part(4, rest * 2), rule.tail(4 + rest * 2)) else { continue };
            let Some(found) = self.match_input(count, |i, g| is_value(input, i - 1, g, &same)) else { continue };
            self.buffer.unsafe_to_break_around(self.buffer.before_len(), found.end);
            self.apply_nested(found, read_records(list, records));
            return Some(());
        }
        None
    }

    /// Secuencia con algo delante y algo detrás.
    pub fn chained_context(&mut self, at: usize) -> Option<()> {
        let table: &'a [u8] = self.table.data.tail(at)?;
        let glyph = self.buffer.cur().code as u16;
        match table.u16_at(0)? {
            1 => {
                let index = coverage(table.tail(table.offset16_at(2)?)?, glyph)?;
                let same = |value, glyph| value == glyph;
                self.chained_rules(table.tail(4)?, index, table, [&same, &same, &same])
            }
            2 => {
                coverage(table.tail(table.offset16_at(2)?)?, glyph)?;
                let classes = |field| table.tail(table.offset16_at(field)?);
                let (before, input, after) = (classes(4)?, classes(6)?, classes(8)?);
                let index = class(input, glyph);
                self.chained_rules(
                    table.tail(10)?,
                    index,
                    table,
                    [
                        &|value, glyph| value == class(before, glyph),
                        &|value, glyph| value == class(input, glyph),
                        &|value, glyph| value == class(after, glyph),
                    ],
                )
            }
            3 => {
                let before = table.offset16_at(2)?;
                let input_at = 4 + before * 2;
                let input = table.offset16_at(input_at)?;
                let after_at = input_at + 2 + input * 2;
                let after = table.offset16_at(after_at)?;
                let records_at = after_at + 2 + after * 2;
                if !is_covered(table, input_at + 2, glyph) {
                    return None;
                }
                let found = self.match_input(input, |i, g| is_covered(table, input_at + 2 + i * 2, g))?;
                let end = self.match_lookahead(found.end, after, |i, g| is_covered(table, after_at + 2 + i * 2, g))?;
                let start = self.match_backtrack(before, |i, g| is_covered(table, 4 + i * 2, g))?;
                self.buffer.unsafe_to_break_around(start, end);
                self.apply_nested(found, read_records(table.tail(records_at + 2)?, table.offset16_at(records_at)?));
                Some(())
            }
            _ => None,
        }
    }

    /// Como [`sequence_rules`](Self::sequence_rules), con comparaciones para lo de delante, lo de dentro y lo de
    /// detrás.
    fn chained_rules(
        &mut self,
        sets: &'a [u8],
        index: u16,
        base: &'a [u8],
        [before_same, input_same, after_same]: [&dyn Fn(u16, u16) -> bool; 3],
    ) -> Option<()> {
        for rule in rules(sets, index, base)? {
            let Some(rule) = ChainedRule::read(rule) else { continue };
            let Some(found) =
                self.match_input(rule.input.len() / 2 + 1, |i, g| is_value(rule.input, i - 1, g, input_same))
            else {
                continue;
            };
            let after = |i, g| is_value(rule.after, i, g, after_same);
            let Some(end) = self.match_lookahead(found.end, rule.after.len() / 2, after) else { continue };
            let before = |i, g| is_value(rule.before, i, g, before_same);
            let Some(start) = self.match_backtrack(rule.before.len() / 2, before) else { continue };
            self.buffer.unsafe_to_break_around(start, end);
            self.apply_nested(found, read_records(rule.records, rule.record_count));
            return Some(());
        }
        None
    }
}

/// Las tres listas de una regla encadenada y lo que hay que aplicar.
pub(super) struct ChainedRule<'a> {
    pub before: &'a [u8],
    /// Sin el primer glifo, que ya se ha comprobado al elegir el conjunto.
    pub input: &'a [u8],
    pub after: &'a [u8],
    records: &'a [u8],
    record_count: usize,
}

impl<'a> ChainedRule<'a> {
    pub fn read(rule: &'a [u8]) -> Option<ChainedRule<'a>> {
        let list = |at: usize, missing: usize| {
            let size = rule.offset16_at(at)?.checked_sub(missing)? * 2;
            Some((rule.part(at + 2, size)?, at + 2 + size))
        };
        let (before, at) = list(0, 0)?;
        let (input, at) = list(at, 1)?;
        let (after, at) = list(at, 0)?;
        Some(ChainedRule { before, input, after, record_count: rule.offset16_at(at)?, records: rule.tail(at + 2)? })
    }
}

/// Las reglas de un conjunto. `sets` es `cuántos, desplazamiento…`, respecto a `base`.
pub(super) fn rules<'a>(sets: &'a [u8], index: u16, base: &'a [u8]) -> Option<impl Iterator<Item = &'a [u8]>> {
    if index >= sets.u16_at(0)? {
        return None;
    }
    let set = base.tail(sets.offset16_at(2 + usize::from(index) * 2).filter(|o| *o != 0)?)?;
    let count = set.offset16_at(0)?;
    Some((0..count).map_while(move |i| set.offset16_at(2 + i * 2)).filter_map(|offset| set.tail(offset)))
}

/// Pares (número de glifo, regla).
fn read_records(list: &[u8], count: usize) -> impl Iterator<Item = (usize, u16)> {
    (0..count).map_while(|i| Some((list.offset16_at(i * 4)?, list.u16_at(i * 4 + 2)?)))
}

pub(super) fn is_value(list: &[u8], i: usize, glyph: u16, same: impl Fn(u16, u16) -> bool) -> bool {
    list.u16_at(i * 2).is_some_and(|value| same(value, glyph))
}

/// Verdadero si la cobertura cuyo desplazamiento está en `at` contiene el glifo.
pub(super) fn is_covered(table: &[u8], at: usize, glyph: u16) -> bool {
    table.offset16_at(at).and_then(|offset| table.tail(offset)).is_some_and(|c| coverage(c, glyph).is_some())
}
