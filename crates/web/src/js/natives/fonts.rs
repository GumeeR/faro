//! `FontFace` y `document.fonts`: el lado de Rust. Cada fuente tiene un número, y los guiones guardan el suyo.

use std::fmt::Write as _;
use std::sync::Arc;

use faro_css::{ComputedStyle, FontDisplay, FontFace, FontFaceRule, FontFaceStyle};

use super::*;
use crate::webfonts::FaceState;

/// Los descriptores que se ven desde un guion, en el orden en que viajan, y lo que valen si no se dice nada.
const SHOWN: [(&str, &str); 13] = [
    ("font-family", ""),
    ("font-style", "normal"),
    ("font-weight", "normal"),
    ("font-stretch", "normal"),
    ("unicode-range", "U+0-10FFFF"),
    ("font-variant", "normal"),
    ("font-feature-settings", "normal"),
    ("font-variation-settings", "normal"),
    ("font-display", "auto"),
    ("ascent-override", "normal"),
    ("descent-override", "normal"),
    ("line-gap-override", "normal"),
    ("size-adjust", "100%"),
];

fn state_name(state: FaceState) -> &'static str {
    match state {
        FaceState::Unloaded => "unloaded",
        FaceState::Loading => "loading",
        FaceState::Loaded => "loaded",
        FaceState::Failed => "error",
    }
}

/// Lo que dice una regla de una hoja de estilos, escrito como lo devuelve `FontFace`.
fn written(face: &FontFace) -> [String; SHOWN.len()] {
    let mut out = SHOWN.map(|(_, default)| default.to_owned());
    let range = |(from, to): (f32, f32), unit: &str| {
        if from == to { format!("{from}{unit}") } else { format!("{from}{unit} {to}{unit}") }
    };
    let percent = |value: Option<f32>| value.map(|v| format!("{}%", v * 100.0));
    out[0] = face.family.as_deref().unwrap_or_default().to_owned();
    match face.style {
        FontFaceStyle::Normal => {}
        FontFaceStyle::Italic => out[1] = "italic".to_owned(),
        FontFaceStyle::Oblique(from, to) => out[1] = format!("oblique {}", range((from, to), "deg")),
    }
    if face.weight != (400.0, 400.0) {
        out[2] = range(face.weight, "");
    }
    if face.stretch != (100.0, 100.0) {
        out[3] = range(face.stretch, "%");
    }
    if !face.unicode_range.is_empty() {
        out[4].clear();
        for (i, (from, to)) in face.unicode_range.iter().enumerate() {
            let _ = write!(out[4], "{}U+{from:X}", if i > 0 { ", " } else { "" });
            if to != from {
                let _ = write!(out[4], "-{to:X}");
            }
        }
    }
    out[8] = match face.display {
        FontDisplay::Auto => "auto",
        FontDisplay::Block => "block",
        FontDisplay::Swap => "swap",
        FontDisplay::Fallback => "fallback",
        FontDisplay::Optional => "optional",
    }
    .to_owned();
    for (place, value) in [(9, face.ascent_override), (10, face.descent_override), (11, face.line_gap_override)] {
        if let Some(value) = percent(value) {
            out[place] = value;
        }
    }
    out[12] = percent(Some(face.size_adjust)).unwrap_or_default();
    out
}

/// Lee los descriptores que manda un guion: parejas de nombre y valor. Devuelve también si se han entendido todos.
fn rule_arg(ctx: &mut Context, value: &Value) -> JsResult<(FontFaceRule, bool)> {
    let css = world(ctx).core.borrow().style_context();
    let (mut rule, mut is_valid) = (FontFaceRule::default(), true);
    for pair in ctx.list_from_iterable(value)? {
        let pair = ctx.list_from_iterable(&pair)?;
        let (name, value) = (text(ctx, &pair, 0)?, text(ctx, &pair, 1)?);
        let is_understood = !value.trim().is_empty() && rule.set_descriptor(&name, &value, &css);
        if name == "font-family" && !is_understood {
            // Un nombre que no vale en CSS se toma tal cual.
            let quoted = value.replace('\\', "\\\\").replace('"', "\\\"").replace('\n', "\\a ");
            rule.set_descriptor(&name, &format!("\"{quoted}\""), &css);
        } else {
            is_valid &= is_understood;
        }
    }
    Ok((rule, is_valid))
}

fn texts(ctx: &mut Context, list: impl IntoIterator<Item = String>) -> Value {
    let list = list.into_iter().map(|text| Value::from(text.as_str())).collect();
    ctx.new_array(list).into()
}

fn shown(rule: &FontFaceRule) -> Vec<String> {
    let value = |(name, default): (&str, &str)| match rule.descriptor(name) {
        "" => default.to_owned(),
        text => text.to_owned(),
    };
    SHOWN.map(value).into()
}

/// Avisa a `document.fonts` de las fuentes que han empezado a llegar o han terminado.
pub(crate) fn finish_fonts(ctx: &mut Context) {
    let world = world(ctx);
    let news = world.core.borrow_mut().take_font_news();
    if news.is_empty() {
        return;
    }
    let mut list = Vec::with_capacity(news.len() * 2);
    for (key, state) in news {
        list.extend([Value::from(key), state_name(state).into()]);
    }
    let list = ctx.new_array(list).into();
    world.run(ctx, |ctx| world.hook(ctx, "fontNews", &[list]));
}

pub(super) const FONTS: &[(&str, NativeFn)] = &[
    // Crea una fuente a partir de sus descriptores y, si ya se tiene, de su contenido. Devuelve su número, cómo va y lo que dice.
    ("fontNew", |ctx, _, args| {
        let (rule, is_valid) = rule_arg(ctx, args.arg(0))?;
        let data = if args.arg(1).is_nullish() { None } else { Some(bytes_arg(ctx, args, 1)?) };
        let made = is_valid.then(|| {
            let world = world(ctx);
            world.core.borrow_mut().web_fonts().create(rule.face().clone(), data)
        });
        let (key, state) = made.flatten().unwrap_or((0, FaceState::Failed));
        let shown = texts(ctx, shown(&rule));
        Ok(ctx.new_array(vec![key.into(), state_name(state).into(), shown]).into())
    }),
    // Cambia lo que dice. Devuelve lo que ha quedado, o nada si no se entiende.
    ("fontDescribe", |ctx, _, args| {
        let key = args.arg(0).to_uint32(ctx)?;
        let (rule, is_valid) = rule_arg(ctx, args.arg(1))?;
        if !is_valid {
            return Ok(Value::Null);
        }
        world(ctx).core.borrow_mut().change_fonts(|web, fonts| web.describe(key, rule.face().clone(), fonts));
        Ok(texts(ctx, shown(&rule)))
    }),
    ("fontOffer", |ctx, _, args| {
        let (key, is_offered) = (args.arg(0).to_uint32(ctx)?, args.arg(1).to_boolean());
        world(ctx).core.borrow_mut().change_fonts(|web, fonts| web.offer(key, is_offered, fonts));
        Ok(Value::Undefined)
    }),
    ("fontLoad", |ctx, _, args| {
        let key = args.arg(0).to_uint32(ctx)?;
        world(ctx).core.borrow_mut().load_font(key);
        Ok(Value::Undefined)
    }),
    // Las de las hojas de estilos: número, cómo va y lo que dice cada una.
    ("fontsOfSheets", |ctx, _, _| {
        let world = world(ctx);
        let all: Vec<_> = {
            let mut core = world.core.borrow_mut();
            core.web_fonts().of_sheets().map(|(key, face, state)| (key, state, written(face))).collect()
        };
        let mut list = Vec::with_capacity(all.len());
        for (key, state, says) in all {
            let says = texts(ctx, says);
            list.push(ctx.new_array(vec![key.into(), state_name(state).into(), says]).into());
        }
        Ok(ctx.new_array(list).into())
    }),
    // Las que se usarían para un texto con un valor de `font`. Nada si el valor no se entiende.
    ("fontsFor", |ctx, _, args| {
        let (font, letters) = (text(ctx, args, 0)?, text(ctx, args, 1)?);
        let world = world(ctx);
        let keys = {
            let mut core = world.core.borrow_mut();
            let root = core.document.document_element(core.document.root()).unwrap_or(core.document.root());
            let parent = core.style_of(root).unwrap_or_else(|| Arc::new(ComputedStyle::initial().clone()));
            let fonts = core.fonts.clone();
            let Some(font) = core.probe().font(&fonts, &parent, &font) else { return Ok(Value::Null) };
            let letters: Vec<char> = letters.chars().collect();
            core.web_fonts().matching(&font.request, &letters)
        };
        let list = keys.into_iter().map(Value::from).collect();
        Ok(ctx.new_array(list).into())
    }),
];
