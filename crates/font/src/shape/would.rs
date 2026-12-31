//! Preguntar a la fuente si cambiaría unos glifos, sin cambiar nada.
//!
//! Las escrituras de la India lo necesitan: qué consonante es la principal de una sílaba depende de cuáles de las otras
//! tienen forma pequeña, y eso solo lo sabe la fuente.

use super::context::{ChainedRule, is_covered, is_value, rules};
use crate::bytes::Read;
use crate::tables::otl::{GSUB_EXTENSION, LayoutTable, class, coverage};

/// Verdadero si alguna de las reglas cambiaría exactamente esos glifos. Con `alone`, las que miran lo que hay alrededor
/// no cuentan.
pub(super) fn would_substitute(table: &LayoutTable, lookups: &[u16], glyphs: &[u16], alone: bool) -> bool {
    let Some(first) = glyphs.first().map(|glyph| u32::from(*glyph)) else { return false };
    lookups.iter().filter_map(|index| table.lookup(*index, GSUB_EXTENSION)).any(|lookup| {
        let mut subtables = lookup.subtables.iter().filter(|subtable| subtable.digest.may_contain(first));
        subtables.any(|subtable| {
            table.data.tail(subtable.offset).and_then(|data| applies(lookup.kind, data, glyphs, alone)) == Some(true)
        })
    })
}

fn applies(kind: u16, table: &[u8], glyphs: &[u16], alone: bool) -> Option<bool> {
    let format = table.u16_at(0)?;
    let first = glyphs[0];
    // Dónde está la cobertura del primer glifo.
    let covers_at = match (kind, format) {
        (5, 3) => 6,
        (6, 3) => 6 + table.offset16_at(2)? * 2,
        _ => 2,
    };
    let Some(index) = coverage(table.tail(table.offset16_at(covers_at)?)?, first) else { return Some(false) };
    let is_alone = |rule: &ChainedRule| !alone || rule.before.is_empty() && rule.after.is_empty();
    // Compara la lista de una regla, que no trae el primer glifo.
    let matches = |list: &[u8], same: &dyn Fn(u16, u16) -> bool| {
        list.len() / 2 + 1 == glyphs.len() && (1..glyphs.len()).all(|i| is_value(list, i - 1, glyphs[i], same))
    };
    let equal = |value, glyph| value == glyph;
    Some(match (kind, format) {
        (1..=3 | 8, _) => glyphs.len() == 1,
        (4, _) => rules(table.tail(4)?, index, table)?.any(|ligature| {
            let list = ligature.offset16_at(2).and_then(|count| ligature.part(4, count.checked_sub(1)? * 2));
            list.is_some_and(|list| matches(list, &equal))
        }),
        (5, 1 | 2) => {
            let classes = if format == 2 { table.tail(table.offset16_at(4)?)? } else { &[] };
            let same = |value, glyph| value == if format == 2 { class(classes, glyph) } else { glyph };
            let index = if format == 2 { class(classes, first) } else { index };
            rules(table.tail(if format == 2 { 6 } else { 4 })?, index, table)?.any(|rule| {
                let list = rule.offset16_at(0).and_then(|count| rule.part(4, count.checked_sub(1)? * 2));
                list.is_some_and(|list| matches(list, &same))
            })
        }
        (5, 3) => {
            table.offset16_at(2)? == glyphs.len() && (1..glyphs.len()).all(|i| is_covered(table, 6 + i * 2, glyphs[i]))
        }
        (6, 1) => rules(table.tail(4)?, index, table)?
            .filter_map(ChainedRule::read)
            .any(|rule| is_alone(&rule) && matches(rule.input, &equal)),
        (6, 2) => {
            let classes = table.tail(table.offset16_at(6)?)?;
            let same = |value, glyph| value == class(classes, glyph);
            rules(table.tail(10)?, class(classes, first), table)?
                .filter_map(ChainedRule::read)
                .any(|rule| is_alone(&rule) && matches(rule.input, &same))
        }
        (6, 3) => {
            let before = table.offset16_at(2)?;
            let input = 4 + before * 2;
            let count = table.offset16_at(input)?;
            let after = table.offset16_at(input + 2 + count * 2)?;
            (!alone || before == 0 && after == 0)
                && count == glyphs.len()
                && (1..count).all(|i| is_covered(table, input + 2 + i * 2, glyphs[i]))
        }
        _ => false,
    })
}
