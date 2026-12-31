//! `font`, `font-variant` y `font-synthesis`.

use super::{Expansion, LonghandId, Parts};
use crate::context::ParseContext;
use crate::syntax::Parser;
use crate::values::{
    AlternateGlyphs, AutoNone, FontVariantAlternates, FontVariantCaps, FontVariantEastAsian, FontVariantEmoji,
    FontVariantLigatures, FontVariantNumeric, FontVariantPosition, Parse, SpecifiedFlags, SpecifiedLigatures,
};

/// Fuentes que se piden al sistema por su uso y su tamaño. Todas son la misma, que es lo que hace Chromium sin ventana, cuando
/// no pregunta al sistema.
const SYSTEM_FONTS: [(&str, &str); 9] = [
    ("caption", "16px"),
    ("icon", "16px"),
    ("menu", "16px"),
    ("message-box", "16px"),
    ("small-caption", "16px"),
    ("status-bar", "16px"),
    ("-webkit-control", "13.333333px"),
    ("-webkit-mini-control", "13.333333px"),
    ("-webkit-small-control", "13.333333px"),
];

/// La palabra, si el valor entero es una fuente del sistema. Las largas de `font: menu` se leen vacías, como si llevara una variable: qué
/// fuente es no se sabe hasta que se pregunta.
pub(crate) fn system_font_word(mut p: Parser<'_>) -> Option<&'static str> {
    SYSTEM_FONTS.iter().find(|(word, _)| p.keyword(word)).map(|(word, _)| *word).filter(|_| p.is_done())
}

/// Los valores iniciales de las largas de `font`, en su orden.
const FONT_DEFAULTS: [&str; 18] = [
    "normal", "normal", "normal", "normal", "normal", "normal", "none", "normal", "auto", "auto", "normal", "normal",
    "normal", "normal", "normal", "normal", "medium", "normal",
];

/// Anchos de letra que caben en `font`: solo las palabras.
const STRETCH_WORDS: [&str; 8] = [
    "ultra-condensed",
    "extra-condensed",
    "condensed",
    "semi-condensed",
    "semi-expanded",
    "expanded",
    "extra-expanded",
    "ultra-expanded",
];

/// Puestos de las largas de `font` que se pueden escribir en la abreviada.
const STYLE: usize = 0;
const CAPS: usize = 1;
const WEIGHT: usize = 14;
const STRETCH: usize = 15;
const SIZE: usize = 16;
const LINE_HEIGHT: usize = 17;
const FAMILY: usize = 18;

pub(super) fn parse_font(p: &mut Parser<'_>, cx: &ParseContext, out: &mut Expansion, ids: &[LonghandId]) -> Option<()> {
    let mut found = vec![None; ids.len()];
    if let Some((_, size)) = SYSTEM_FONTS.iter().find(|(word, _)| p.keyword(word)) {
        return system_font(out, ids, size);
    }
    // Hasta cuatro palabras delante del tamaño, en cualquier orden y con `normal` en el lugar de las que falten.
    for _ in 0..4 {
        if p.keyword("normal") {
            continue;
        }
        let stretch = |p: &mut Parser<'_>| {
            let word =
                p.peek().and_then(|t| if let crate::syntax::Token::Ident(word) = t { Some(word) } else { None })?;
            STRETCH_WORDS.iter().any(|known| word.eq_ignore_ascii_case(known)).then_some(())?;
            ids[STRETCH].parse_component(p, cx, false)
        };
        if found[STYLE].is_none()
            && let Some(value) = p.attempt(|p| ids[STYLE].parse_component(p, cx, false))
        {
            found[STYLE] = Some(value);
        } else if found[CAPS].is_none() && p.keyword("small-caps") {
            // De las variantes solo cabe la que ya había en CSS 2.
            found[CAPS] = Some(super::PropertyValue::new(FontVariantCaps::SmallCaps));
        } else if found[WEIGHT].is_none()
            && let Some(value) = p.attempt(|p| ids[WEIGHT].parse_component(p, cx, false))
        {
            found[WEIGHT] = Some(value);
        } else if found[STRETCH].is_none()
            && let Some(value) = p.attempt(stretch)
        {
            found[STRETCH] = Some(value);
        } else {
            break;
        }
    }
    found[SIZE] = Some(ids[SIZE].parse_component(p, cx, false)?);
    if p.delim('/') {
        found[LINE_HEIGHT] = Some(ids[LINE_HEIGHT].parse_component(p, cx, false)?);
    }
    found[FAMILY] = Some(ids[FAMILY].parse_component(p, cx, false)?);
    for (i, (id, value)) in ids.iter().zip(found).enumerate() {
        match value {
            Some(value) => out.push(*id, value),
            None => out.default_text(*id, FONT_DEFAULTS[i]),
        }
    }
    Some(())
}

fn system_font(out: &mut Expansion, ids: &[LonghandId], size: &str) -> Option<()> {
    for (i, id) in ids.iter().enumerate() {
        out.default_text(
            *id,
            match i {
                SIZE => size,
                FAMILY => "Arial",
                i => FONT_DEFAULTS[i],
            },
        );
    }
    Some(())
}

pub(super) fn write_font(parts: &Parts) -> Option<String> {
    // Lo que no cabe en la abreviada tiene que estar en su valor inicial.
    let default = |i: usize| if parts.computed && i == WEIGHT { "400" } else { FONT_DEFAULTS[i] };
    let expressible = [STYLE, CAPS, WEIGHT, STRETCH, SIZE, LINE_HEIGHT];
    let hidden =
        (0..FAMILY).filter(|i| !expressible.contains(i)).any(|i| parts.or(i, FONT_DEFAULTS[i]) != FONT_DEFAULTS[i]);
    let caps = parts.or(CAPS, "normal");
    if hidden || !matches!(caps, "normal" | "small-caps") {
        return None;
    }
    let stretch = match parts.or(STRETCH, "normal") {
        "normal" | "100%" => "normal",
        // Calculado es un porcentaje, y solo se puede escribir si equivale a una palabra.
        percentage if parts.computed => stretch_word(percentage)?,
        word if STRETCH_WORDS.contains(&word) => word,
        _ => return None,
    };
    let mut present: Vec<&str> = Vec::new();
    for i in [STYLE, CAPS, WEIGHT] {
        if parts.or(i, default(i)) != default(i) {
            present.push(parts.or(i, default(i)));
        }
    }
    if stretch != "normal" {
        present.push(stretch);
    }
    present.push(parts.or(SIZE, "medium"));
    if parts.or(LINE_HEIGHT, "normal") != "normal" {
        present.extend(["/", parts.or(LINE_HEIGHT, "normal")]);
    }
    present.push(parts.text(FAMILY)?);
    Some(present.join(" "))
}

fn stretch_word(percentage: &str) -> Option<&'static str> {
    let percentages = ["50%", "62.5%", "75%", "87.5%", "112.5%", "125%", "150%", "200%"];
    percentages.iter().position(|known| *known == percentage).map(|i| STRETCH_WORDS[i])
}

/// `font-variant`: las palabras de sus siete largas, revueltas.
pub(super) fn parse_variant(
    p: &mut Parser<'_>,
    cx: &ParseContext,
    out: &mut Expansion,
    ids: &[LonghandId],
) -> Option<()> {
    let mut ligatures = SpecifiedFlags::<FontVariantLigatures>::normal();
    let mut numeric = SpecifiedFlags::<FontVariantNumeric>::normal();
    let mut east_asian = SpecifiedFlags::<FontVariantEastAsian>::normal();
    let mut alternates: Vec<AlternateGlyphs> = Vec::new();
    let (mut caps, mut position, mut emoji) = (None, None, None);
    let mut only = None;
    if p.keyword("normal") {
        only = Some(SpecifiedLigatures::Flags(SpecifiedFlags::normal()));
    } else if p.keyword("none") {
        only = Some(SpecifiedLigatures::None);
    } else {
        while !p.is_done() {
            if ligatures.parse_word(p) || numeric.parse_word(p) || east_asian.parse_word(p) {
                continue;
            }
            if AlternateGlyphs::parse_into(p, &mut alternates) {
                continue;
            }
            if caps.is_none()
                && let Some(value) =
                    p.attempt(|p| FontVariantCaps::parse(p, cx).filter(|v| *v != FontVariantCaps::Normal))
            {
                caps = Some(value);
            } else if position.is_none()
                && let Some(value) =
                    p.attempt(|p| FontVariantPosition::parse(p, cx).filter(|v| *v != FontVariantPosition::Normal))
            {
                position = Some(value);
            } else if emoji.is_none() {
                emoji = Some(FontVariantEmoji::parse(p, cx).filter(|v| *v != FontVariantEmoji::Normal)?);
            } else {
                return None;
            }
        }
    }
    let [ligatures_id, numeric_id, east_asian_id, caps_id, alternates_id, position_id, emoji_id] = ids[..] else {
        return None;
    };
    let caps = caps.unwrap_or(FontVariantCaps::Normal);
    // Con una sola palabra para todas, quedan en el orden de la norma.
    let is_single = only.is_some();
    out.set(ligatures_id, only.unwrap_or(SpecifiedLigatures::Flags(ligatures)));
    if is_single {
        out.set(caps_id, caps);
    }
    out.set(numeric_id, numeric);
    out.set(east_asian_id, east_asian);
    if !is_single {
        out.set(caps_id, caps);
    }
    out.set(alternates_id, FontVariantAlternates::from_items(alternates));
    out.set(position_id, position.unwrap_or(FontVariantPosition::Normal));
    out.set(emoji_id, emoji.unwrap_or(FontVariantEmoji::Normal));
    Some(())
}

pub(super) fn write_variant(parts: &Parts) -> Option<String> {
    // El orden al escribir no es el de la expansión.
    const ORDER: [usize; 7] = [0, 3, 4, 1, 2, 5, 6];
    let present: Vec<&str> =
        ORDER.into_iter().map(|i| parts.or(i, "normal")).filter(|text| *text != "normal").collect();
    match present[..] {
        [] => Some("normal".to_owned()),
        // `none` no se puede combinar con nada.
        ["none", ..] if present.len() > 1 => None,
        _ => Some(present.join(" ")),
    }
}

/// `font-synthesis`: lo que se nombra se puede imitar y lo demás no.
pub(super) fn parse_synthesis(
    p: &mut Parser<'_>,
    _: &ParseContext,
    out: &mut Expansion,
    ids: &[LonghandId],
) -> Option<()> {
    let mut allowed = [false; 3];
    if !p.keyword("none") {
        while !p.is_done() {
            let i = (0..3).find(|i| !allowed[*i] && p.keyword(SYNTHESIS[*i]))?;
            allowed[i] = true;
        }
        allowed.contains(&true).then_some(())?;
    }
    for (id, allowed) in ids.iter().zip(allowed) {
        out.set(*id, if allowed { AutoNone::Auto } else { AutoNone::None });
    }
    Some(())
}

const SYNTHESIS: [&str; 3] = ["weight", "style", "small-caps"];

pub(super) fn write_synthesis(parts: &Parts) -> Option<String> {
    let present: Vec<&str> = (0..3).filter(|i| parts.or(*i, "auto") == "auto").map(|i| SYNTHESIS[i]).collect();
    Some(if present.is_empty() { "none".to_owned() } else { present.join(" ") })
}
