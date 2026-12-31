//! `white-space`, `text-wrap`, `text-box` y `text-decoration`.

use super::{Expansion, LonghandId, Parts};
use crate::context::ParseContext;
use crate::syntax::Parser;
use crate::values::{AutoOr, Parse, TextBoxEdge, TextBoxTrim, TextWrapMode, TextWrapStyle, WhiteSpaceCollapse};

/// Los valores de siempre de `white-space` y lo que significan.
const WHITE_SPACE: [(&str, WhiteSpaceCollapse, TextWrapMode); 6] = [
    ("normal", WhiteSpaceCollapse::Collapse, TextWrapMode::Wrap),
    ("nowrap", WhiteSpaceCollapse::Collapse, TextWrapMode::Nowrap),
    ("pre", WhiteSpaceCollapse::Preserve, TextWrapMode::Nowrap),
    ("pre-wrap", WhiteSpaceCollapse::Preserve, TextWrapMode::Wrap),
    ("pre-line", WhiteSpaceCollapse::PreserveBreaks, TextWrapMode::Wrap),
    ("break-spaces", WhiteSpaceCollapse::BreakSpaces, TextWrapMode::Wrap),
];

pub(super) fn parse_white_space(
    p: &mut Parser<'_>,
    cx: &ParseContext,
    out: &mut Expansion,
    ids: &[LonghandId],
) -> Option<()> {
    for (word, collapse, wrap) in WHITE_SPACE {
        let mut ahead = *p;
        // `nowrap` y `break-spaces` también pueden ser uno de los dos componentes nuevos.
        if ahead.keyword(word) && ahead.is_done() {
            *p = ahead;
            out.set(ids[0], collapse);
            out.set(ids[1], wrap);
            return Some(());
        }
    }
    let (mut collapse, mut wrap) = (None, None);
    while !p.is_done() {
        if collapse.is_none()
            && let Some(value) = p.attempt(|p| WhiteSpaceCollapse::parse(p, cx))
        {
            collapse = Some(value);
        } else if wrap.is_none() {
            wrap = Some(TextWrapMode::parse(p, cx)?);
        } else {
            return None;
        }
    }
    match (collapse, wrap) {
        (None, None) => return None,
        (Some(collapse), None) => {
            out.set(ids[0], collapse);
            out.omit(ids[1]);
        }
        (None, Some(wrap)) => {
            out.omit(ids[0]);
            out.set(ids[1], wrap);
        }
        (Some(collapse), Some(wrap)) => {
            out.set(ids[0], collapse);
            out.set(ids[1], wrap);
        }
    }
    Some(())
}

pub(super) fn write_white_space(parts: &Parts) -> Option<String> {
    let (collapse, wrap) = (parts.or(0, "collapse"), parts.or(1, "wrap"));
    let known = WHITE_SPACE.iter().find(|(_, c, w)| c.as_str() == collapse && w.as_str() == wrap);
    Some(known.map_or_else(|| format!("{collapse} {wrap}"), |(word, ..)| (*word).to_owned()))
}

pub(super) fn parse_text_wrap(
    p: &mut Parser<'_>,
    cx: &ParseContext,
    out: &mut Expansion,
    ids: &[LonghandId],
) -> Option<()> {
    let (mut mode, mut style) = (None, None);
    while !p.is_done() {
        if mode.is_none()
            && let Some(value) = p.attempt(|p| TextWrapMode::parse(p, cx))
        {
            mode = Some(value);
        } else if style.is_none() {
            style = Some(TextWrapStyle::parse(p, cx)?);
        } else {
            return None;
        }
    }
    if mode.is_none() && style.is_none() {
        return None;
    }
    match mode {
        Some(mode) => out.set(ids[0], mode),
        None => out.omit(ids[0]),
    }
    match style {
        Some(style) => out.set(ids[1], style),
        None => out.omit(ids[1]),
    }
    Some(())
}

pub(super) fn write_text_wrap(parts: &Parts) -> Option<String> {
    Some(match (parts.or(0, "wrap"), parts.or(1, "auto")) {
        (mode, "auto") => mode.to_owned(),
        ("wrap", style) => style.to_owned(),
        (mode, style) => format!("{mode} {style}"),
    })
}

/// `text-box: normal | <recorte> || <borde>`. Con decir el borde ya se recorta por los dos lados.
pub(super) fn parse_text_box(
    p: &mut Parser<'_>,
    cx: &ParseContext,
    out: &mut Expansion,
    ids: &[LonghandId],
) -> Option<()> {
    let (mut trim, mut edge) = (None, None);
    if p.keyword("normal") {
        trim = Some(TextBoxTrim::None);
    }
    while !p.is_done() {
        if trim.is_none()
            && let Some(value) = p.attempt(|p| TextBoxTrim::parse(p, cx))
        {
            trim = Some(value);
        } else if edge.is_none() {
            edge = Some(AutoOr::<TextBoxEdge>::parse(p, cx)?);
        } else {
            return None;
        }
    }
    if trim.is_none() && edge.is_none() {
        return None;
    }
    out.set(ids[0], trim.unwrap_or(TextBoxTrim::TrimBoth));
    out.set(ids[1], edge.unwrap_or(AutoOr::Auto));
    Some(())
}

pub(super) fn write_text_box(parts: &Parts) -> Option<String> {
    Some(match (parts.or(0, "none"), parts.or(1, "auto")) {
        ("none", "auto") => "normal".to_owned(),
        (trim, "auto") => trim.to_owned(),
        ("trim-both", edge) => edge.to_owned(),
        (trim, edge) => format!("{trim} {edge}"),
    })
}

/// Lo que no es lo de siempre: línea, grosor, estilo y color.
pub(super) fn write_text_decoration(parts: &Parts) -> Option<String> {
    let defaults = ["none", "auto", "solid", "currentcolor"];
    // Un `currentcolor` calculado llega ya escrito como el color que es.
    let is_default = |i: usize| parts.or(i, defaults[i]) == defaults[i] || (i == 3 && parts.is_current_color(i));
    let present: Vec<&str> = (0..4).filter(|i| !is_default(*i)).map(|i| parts.or(i, "")).collect();
    Some(if present.is_empty() { "none".to_owned() } else { present.join(" ") })
}
