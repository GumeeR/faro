//! Nombres antiguos de una sola larga que admiten otras palabras: `page-break-after: always` es `break-after: page`.

use super::{Expansion, LonghandId, Parts, PropertyValue};
use crate::context::ParseContext;
use crate::syntax::Parser;
use crate::values::{
    BackgroundSize, BreakBetween, BreakInside, Layers, Legacy, Parse, Specified, TextCombineUpright, TextOrientation,
    Value, WritingMode,
};

/// Lee una palabra de una tabla de equivalencias y guarda lo que significa.
fn parse_word<T: Value + Copy>(
    p: &mut Parser<'_>,
    out: &mut Expansion,
    ids: &[LonghandId],
    words: &[(&str, T)],
) -> Option<()> {
    let (_, value) = words.iter().find(|(word, _)| p.keyword(word))?;
    out.push(ids[0], PropertyValue::new(*value));
    Some(())
}

/// La palabra antigua que equivale al texto de la larga, si hay alguna.
fn write_word<T: Value>(parts: &Parts, default: &str, words: &[(&str, T)]) -> Option<String> {
    let text = parts.or(0, default);
    words.iter().find(|(_, value)| value.to_css_string() == text).map(|(word, _)| (*word).to_owned())
}

const PAGE_BREAKS: [(&str, BreakBetween); 5] = [
    ("auto", BreakBetween::Auto),
    ("avoid", BreakBetween::Avoid),
    ("left", BreakBetween::Left),
    ("right", BreakBetween::Right),
    ("always", BreakBetween::Page),
];

const COLUMN_BREAKS: [(&str, BreakBetween); 3] =
    [("auto", BreakBetween::Auto), ("avoid", BreakBetween::Avoid), ("always", BreakBetween::Column)];

const BREAKS_INSIDE: [(&str, BreakInside); 2] = [("auto", BreakInside::Auto), ("avoid", BreakInside::Avoid)];

const TEXT_COMBINE: [(&str, TextCombineUpright); 2] =
    [("none", TextCombineUpright::None), ("horizontal", TextCombineUpright::All)];

pub(super) fn parse_page_break(
    p: &mut Parser<'_>,
    _: &ParseContext,
    out: &mut Expansion,
    ids: &[LonghandId],
) -> Option<()> {
    parse_word(p, out, ids, &PAGE_BREAKS)
}

pub(super) fn write_page_break(parts: &Parts) -> Option<String> {
    write_word(parts, "auto", &PAGE_BREAKS)
}

pub(super) fn parse_column_break(
    p: &mut Parser<'_>,
    _: &ParseContext,
    out: &mut Expansion,
    ids: &[LonghandId],
) -> Option<()> {
    parse_word(p, out, ids, &COLUMN_BREAKS)
}

pub(super) fn write_column_break(parts: &Parts) -> Option<String> {
    write_avoid(parts, "avoid-column").or_else(|| write_word(parts, "auto", &COLUMN_BREAKS))
}

pub(super) fn parse_break_inside(
    p: &mut Parser<'_>,
    _: &ParseContext,
    out: &mut Expansion,
    ids: &[LonghandId],
) -> Option<()> {
    parse_word(p, out, ids, &BREAKS_INSIDE)
}

pub(super) fn write_page_break_inside(parts: &Parts) -> Option<String> {
    write_avoid(parts, "avoid-page").or_else(|| write_word(parts, "auto", &BREAKS_INSIDE))
}

pub(super) fn write_column_break_inside(parts: &Parts) -> Option<String> {
    write_avoid(parts, "avoid-column").or_else(|| write_word(parts, "auto", &BREAKS_INSIDE))
}

/// Los nombres de antes solo hablan de una clase de corte, así que `avoid` ya es evitar ese. `getComputedStyle` lo tiene en cuenta; al leer
/// una declaración, no.
fn write_avoid(parts: &Parts, only: &str) -> Option<String> {
    (parts.computed && parts.text(0) == Some(only)).then(|| "avoid".to_owned())
}

pub(super) fn parse_writing_mode(
    p: &mut Parser<'_>,
    _: &ParseContext,
    out: &mut Expansion,
    ids: &[LonghandId],
) -> Option<()> {
    let words = [WritingMode::HorizontalTb, WritingMode::VerticalRl, WritingMode::VerticalLr];
    parse_word(p, out, ids, &words.map(|mode| (mode.as_str(), Legacy::Current(mode))))
}

/// En `-webkit-background-size`, un solo valor es para los dos ejes y no solo para el ancho. Con varias capas, Chromium solo lo hace en la
/// última.
pub(super) fn parse_background_size(
    p: &mut Parser<'_>,
    cx: &ParseContext,
    out: &mut Expansion,
    ids: &[LonghandId],
) -> Option<()> {
    let sizes = p.comma_list(|p| {
        let start = *p;
        let size = BackgroundSize::<Specified>::parse(p, cx)?;
        let mut written = p.since(&start);
        written.next();
        Some(match size {
            BackgroundSize::Size(width, _) if written.is_done() && p.is_done() => {
                BackgroundSize::Size(width.clone(), width)
            }
            size => size,
        })
    })?;
    out.set(ids[0], Layers::from(sizes));
    Some(())
}

/// El texto de la larga tal cual.
pub(super) fn write_single(parts: &Parts) -> Option<String> {
    parts.text(0).map(str::to_owned)
}

const TEXT_ORIENTATIONS: [(&str, TextOrientation); 4] = [
    ("vertical-right", TextOrientation::Mixed),
    ("upright", TextOrientation::Upright),
    ("sideways", TextOrientation::Sideways),
    ("sideways-right", TextOrientation::Sideways),
];

pub(super) fn parse_text_orientation(
    p: &mut Parser<'_>,
    _: &ParseContext,
    out: &mut Expansion,
    ids: &[LonghandId],
) -> Option<()> {
    parse_word(p, out, ids, &TEXT_ORIENTATIONS.map(|(word, value)| (word, Legacy::Current(value))))
}

pub(super) fn write_text_orientation(parts: &Parts) -> Option<String> {
    write_word(parts, "mixed", &TEXT_ORIENTATIONS)
}

pub(super) fn parse_text_combine(
    p: &mut Parser<'_>,
    _: &ParseContext,
    out: &mut Expansion,
    ids: &[LonghandId],
) -> Option<()> {
    parse_word(p, out, ids, &TEXT_COMBINE)
}

pub(super) fn write_text_combine(parts: &Parts) -> Option<String> {
    write_word(parts, "none", &TEXT_COMBINE)
}
