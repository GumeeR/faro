//! `border` y su familia.

use super::common::{condense, parse_components, write_any_order};
use super::{Expansion, LonghandId, Parts};
use crate::context::ParseContext;
use crate::syntax::Parser;
use crate::values::numeric::LengthPercentage;
use crate::values::{Corners, NonNegative, Pair, Parse, Specified};

/// Lo que se sobreentiende en grosor, estilo y color.
const DEFAULTS: [&str; 3] = ["medium", "none", "currentcolor"];

/// Valores iniciales de las largas de `border-image`.
const IMAGE_DEFAULTS: [&str; 5] = ["none", "100%", "1", "0", "stretch"];

/// Grosor, estilo y color, cada uno para `ids.len() / 3` lados. Lo que falta se guarda con su valor inicial.
pub(super) fn parse_line(p: &mut Parser<'_>, cx: &ParseContext, out: &mut Expansion, ids: &[LonghandId]) -> Option<()> {
    let sides = ids.len() / 3;
    let kinds: Vec<LonghandId> = ids.iter().step_by(sides).copied().collect();
    let found = parse_components(p, cx, &kinds)?;
    for ((ids, value), default) in ids.chunks(sides).zip(found).zip(DEFAULTS) {
        for id in ids {
            match &value {
                Some(value) => out.push(*id, value.clone()),
                None => out.default_text(*id, default),
            }
        }
    }
    Some(())
}

/// Lo que haya que escribir de grosor, estilo y color. Si todo es lo de siempre no se escribe nada, y quien lea el bloque verá
/// las largas: es lo que hace Chromium con `border: none`.
fn write_line(parts: &Parts, line: [&str; 3]) -> Option<String> {
    if parts.computed {
        return Some(line.join(" "));
    }
    let present: Vec<&str> =
        line.iter().zip(DEFAULTS).filter(|(text, default)| *text != default).map(|(t, _)| *t).collect();
    (!present.is_empty()).then(|| present.join(" "))
}

/// Los tres textos de un solo lado.
fn line(parts: &Parts) -> [&str; 3] {
    std::array::from_fn(|i| parts.or(i, DEFAULTS[i]))
}

/// El valor común de varios lados, si es el mismo en todos.
fn common(parts: &Parts, range: std::ops::Range<usize>, default: &'static str) -> Option<String> {
    let first = parts.or(range.start, default).to_owned();
    range.into_iter().all(|i| parts.or(i, default) == first).then_some(first)
}

pub(super) fn write_side(parts: &Parts) -> Option<String> {
    write_line(parts, line(parts))
}

/// Los lados lógicos se comportan como `outline`: se escribe todo lo que no sea `initial`.
pub(super) fn write_logical_side(parts: &Parts) -> Option<String> {
    write_any_order(parts)
}

/// `column-rule`, que cuando todo es lo de siempre deja el grosor.
pub(super) fn write_column_rule(parts: &Parts) -> Option<String> {
    let line = line(parts);
    let present = |i: &usize| line[*i] != if parts.computed && *i == 0 { "" } else { DEFAULTS[*i] };
    let text = (0..3).filter(present).map(|i| line[i]).collect::<Vec<_>>().join(" ");
    Some(if text.is_empty() { DEFAULTS[0].to_owned() } else { text })
}

pub(super) fn write_axis(parts: &Parts) -> Option<String> {
    let width = common(parts, 0..2, DEFAULTS[0])?;
    let style = common(parts, 2..4, DEFAULTS[1])?;
    let color = common(parts, 4..6, DEFAULTS[2])?;
    write_line(parts, [&width, &style, &color])
}

/// `border` también quita la imagen de borde.
pub(super) fn parse_border(
    p: &mut Parser<'_>,
    cx: &ParseContext,
    out: &mut Expansion,
    ids: &[LonghandId],
) -> Option<()> {
    let (lines, image) = ids.split_at(12);
    parse_line(p, cx, out, lines)?;
    for (id, default) in image.iter().zip(IMAGE_DEFAULTS) {
        out.default_text(*id, default);
    }
    Some(())
}

pub(super) fn write_border(parts: &Parts) -> Option<String> {
    let has_image = (12..17).zip(IMAGE_DEFAULTS).any(|(i, default)| parts.or(i, default) != default);
    if has_image && !parts.computed {
        return None;
    }
    let width = common(parts, 0..4, DEFAULTS[0])?;
    let style = common(parts, 4..8, DEFAULTS[1])?;
    let color = common(parts, 8..12, DEFAULTS[2])?;
    write_line(parts, [&width, &style, &color])
}

/// `<origen> || <corte> [/ <ancho>? [/ <saliente>]?]? || <repetición>`.
pub(super) fn parse_image(
    p: &mut Parser<'_>,
    cx: &ParseContext,
    out: &mut Expansion,
    ids: &[LonghandId],
) -> Option<()> {
    let [source, slice, width, outset, repeat] = ids[..] else { return None };
    let mut found = [None, None, None, None, None];
    while !p.is_done() {
        if found[1].is_none()
            && let Some(value) = p.attempt(|p| slice.parse_component(p, cx, false))
        {
            found[1] = Some(value);
            if p.delim('/') {
                found[2] = p.attempt(|p| width.parse_component(p, cx, false));
                if p.delim('/') {
                    found[3] = Some(outset.parse_component(p, cx, false)?);
                } else if found[2].is_none() {
                    return None;
                }
            }
        } else if found[0].is_none()
            && let Some(value) = p.attempt(|p| source.parse_component(p, cx, false))
        {
            found[0] = Some(value);
        } else if found[4].is_none() {
            found[4] = Some(repeat.parse_component(p, cx, false)?);
        } else {
            return None;
        }
    }
    if found.iter().all(Option::is_none) {
        return None;
    }
    for ((id, value), default) in ids.iter().zip(found).zip(IMAGE_DEFAULTS) {
        match value {
            Some(value) => out.push(*id, value),
            None => out.default_text(*id, default),
        }
    }
    Some(())
}

pub(super) fn write_image(parts: &Parts) -> Option<String> {
    let texts: Vec<&str> = (0..5).zip(IMAGE_DEFAULTS).map(|(i, default)| parts.or(i, default)).collect();
    let [source, slice, width, outset, repeat] = texts[..] else { return None };
    // Sin imagen, en un estilo calculado lo demás da igual.
    if (parts.computed && source == "none") || texts == IMAGE_DEFAULTS {
        return Some("none".to_owned());
    }
    if !parts.computed && texts[1..] == IMAGE_DEFAULTS[1..] {
        return Some(source.to_owned());
    }
    Some(format!("{source} {slice} / {width} / {outset} {repeat}"))
}

/// `border-radius: <radios horizontales> [/ <verticales>]?`.
pub(super) fn parse_radius(
    p: &mut Parser<'_>,
    cx: &ParseContext,
    out: &mut Expansion,
    ids: &[LonghandId],
) -> Option<()> {
    // En `-webkit-border-radius: 10px 20px`, el segundo es el radio vertical.
    let old = |p: &mut Parser<'_>| {
        let radius = Pair::<NonNegative<LengthPercentage>>::parse(p, cx)?;
        p.is_done().then_some(radius)
    };
    if cx.prefixed
        && let Some(radius) = p.attempt(old)
    {
        ids.iter().for_each(|id| out.set(*id, radius.clone()));
        return Some(());
    }
    let Corners { top_left, top_right, bottom_right, bottom_left } = Corners::<Specified>::parse(p, cx)?;
    for (id, Pair { first, second }) in ids.iter().zip([top_left, top_right, bottom_right, bottom_left]) {
        let radius: Pair<NonNegative<LengthPercentage>> =
            Pair { first: NonNegative(first), second: NonNegative(second) };
        out.set(*id, radius);
    }
    Some(())
}

pub(super) fn write_radius(parts: &Parts) -> Option<String> {
    // Cada esquina son uno o dos valores.
    let corners: Vec<(&str, &str)> =
        parts.all()?.into_iter().map(|corner| split_outside_parens(corner).unwrap_or((corner, corner))).collect();
    let horizontal = condense(corners.iter().map(|corner| corner.0).collect());
    let vertical = condense(corners.iter().map(|corner| corner.1).collect());
    Some(if horizontal == vertical { horizontal } else { format!("{horizontal} / {vertical}") })
}

/// Parte por el primer espacio que no está dentro de una función.
fn split_outside_parens(text: &str) -> Option<(&str, &str)> {
    let mut depth = 0_usize;
    for (i, c) in text.char_indices() {
        match c {
            '(' => depth += 1,
            ')' => depth = depth.saturating_sub(1),
            ' ' if depth == 0 => return Some((&text[..i], &text[i + 1..])),
            _ => {}
        }
    }
    None
}
