//! Análisis de colores.

use super::mix::{HueMethod, Mix};
use super::named::named_color;
use super::space::ColorSpace;
use super::{AbsoluteColor, ColorFunction, Component, MISSING_ALPHA, SpecifiedColor, SystemColor};
use crate::context::ParseContext;
use crate::syntax::{NumberToken, Parser, Token, with_parser};
use crate::values::Parse;
use crate::values::calc::{CalcSyntax, CalcType, Keyword, PercentBasis, parse_math};
use crate::values::numeric::{Percentage, Range};
use crate::values::units::{Quantity, Unit};

impl Parse for SpecifiedColor {
    fn parse(p: &mut Parser<'_>, cx: &ParseContext) -> Option<SpecifiedColor> {
        if !cx.lenient {
            return parse_color(p, cx);
        }
        // La licencia es solo para el valor entero: `color-mix(in srgb, ff0000, blue)` sigue sin valer.
        let strict = ParseContext { lenient: false, ..cx.clone() };
        parse_color(p, &strict).or_else(|| parse_hashless(p).map(SpecifiedColor::Absolute))
    }
}

fn parse_color(p: &mut Parser<'_>, cx: &ParseContext) -> Option<SpecifiedColor> {
    p.attempt(|p| match p.peek()? {
        Token::Hash(hex) | Token::IdHash(hex) => {
            p.next();
            parse_hex(hex).map(SpecifiedColor::Absolute)
        }
        Token::Ident(name) => {
            p.next();
            if name.eq_ignore_ascii_case("currentcolor") {
                return Some(SpecifiedColor::CurrentColor);
            }
            if name.eq_ignore_ascii_case("transparent") {
                return Some(SpecifiedColor::Named("transparent", 0));
            }
            if let Some((name, rgb)) = named_color(name) {
                return Some(SpecifiedColor::Named(name, rgb));
            }
            let system = SystemColor::from_name(name)?;
            (system != SystemColor::WebkitFocusRingColor || cx.user_agent).then_some(SpecifiedColor::System(system))
        }
        Token::Function(_) => {
            let (name, mut args) = p.function()?;
            let color = parse_function(name, &mut args, cx)?;
            args.finish()?;
            Some(color)
        }
        _ => None,
    })
}

/// `ff0000` sin almohadilla, como en el modo de compatibilidad (Quirks Mode §3.1).
fn parse_hashless(p: &mut Parser<'_>) -> Option<AbsoluteColor> {
    p.attempt(|p| {
        // Unas veces es un identificador (`ff0000`), otras un número (`000000`) y otras una dimensión (`00ff00`). De los números se
        // han perdido los ceros de delante, y se reponen hasta seis cifras: `123` es `000123`.
        let digits = |n: &NumberToken| (n.integer && n.value >= 0.0).then_some(n.value as u64);
        let hex = match p.next()? {
            Token::Ident(name) => name.to_string(),
            Token::Number(n) => format!("{:06}", digits(n)?),
            Token::Dimension(n, unit) => format!("{:0>6}", format!("{}{unit}", digits(n)?)),
            _ => return None,
        };
        matches!(hex.len(), 3 | 6).then(|| parse_hex(&hex)).flatten()
    })
}

fn parse_hex(hex: &str) -> Option<AbsoluteColor> {
    if !hex.bytes().all(|b| b.is_ascii_hexdigit()) {
        return None;
    }
    let value = u32::from_str_radix(hex, 16).ok()?;
    // Con una cifra por canal, cada una se repite: 0xf08 es 0xff0088.
    let double = |v: u32| (0..4).fold(0, |out, i| out | ((v >> (12 - 4 * i) & 15) * 17) << (24 - 8 * i));
    Some(AbsoluteColor::from_rgba32(match hex.len() {
        3 => double(value << 4 | 15),
        4 => double(value),
        6 => value << 8 | 255,
        8 => value,
        _ => return None,
    }))
}

fn parse_function(name: &str, args: &mut Parser<'_>, cx: &ParseContext) -> Option<SpecifiedColor> {
    let lower = name.to_ascii_lowercase();
    match &*lower {
        "rgb" | "rgba" => components(args, cx, ColorSpace::Rgb),
        "hsl" | "hsla" => components(args, cx, ColorSpace::Hsl),
        "hwb" => components(args, cx, ColorSpace::Hwb),
        "lab" => components(args, cx, ColorSpace::Lab),
        "lch" => components(args, cx, ColorSpace::Lch),
        "oklab" => components(args, cx, ColorSpace::Oklab),
        "oklch" => components(args, cx, ColorSpace::Oklch),
        "color" => color(args, cx),
        "color-mix" => mix(args, cx).map(|m| SpecifiedColor::Mix(Box::new(m))),
        "light-dark" => {
            let light = SpecifiedColor::parse(args, cx)?;
            args.comma().then_some(())?;
            Some(SpecifiedColor::LightDark(Box::new([light, SpecifiedColor::parse(args, cx)?])))
        }
        "contrast-color" => Some(SpecifiedColor::Contrast(Box::new(SpecifiedColor::parse(args, cx)?))),
        "alpha" => {
            let origin = origin(args, cx)??;
            let alpha = slash_alpha(args, &[ALPHA_KEYWORD])?;
            Some(SpecifiedColor::Function(Box::new(ColorFunction {
                space: ColorSpace::Srgb,
                origin: Some(origin),
                components: None,
                alpha,
            })))
        }
        _ => None,
    }
}

type Channels = [(&'static str, Keyword, CalcType)];

const ALPHA_KEYWORD: (&str, Keyword, CalcType) = ("alpha", Keyword::Channel(3, "alpha"), CalcType::NUMBER);

fn channel_names(space: ColorSpace) -> [&'static str; 3] {
    match space {
        ColorSpace::Hsl => ["h", "s", "l"],
        ColorSpace::Hwb => ["h", "w", "b"],
        ColorSpace::Lab | ColorSpace::Oklab => ["l", "a", "b"],
        ColorSpace::Lch | ColorSpace::Oklch => ["l", "c", "h"],
        ColorSpace::XyzD50 | ColorSpace::XyzD65 => ["x", "y", "z"],
        _ => ["r", "g", "b"],
    }
}

fn channel_keywords(space: ColorSpace) -> [(&'static str, Keyword, CalcType); 4] {
    let [a, b, c] = channel_names(space);
    let channel = |i, name| (name, Keyword::Channel(i, name), CalcType::NUMBER);
    [channel(0, a), channel(1, b), channel(2, c), ALPHA_KEYWORD]
}

/// `from <color>`, si está.
#[expect(clippy::option_option, reason = "distingue «no hay origen» de «el origen está mal»")]
fn origin(args: &mut Parser<'_>, cx: &ParseContext) -> Option<Option<SpecifiedColor>> {
    if !args.keyword("from") {
        return Some(None);
    }
    SpecifiedColor::parse(args, cx).map(Some)
}

/// Un componente: número, porcentaje, ángulo si es el tono, `none` o un canal del origen.
fn component(p: &mut Parser<'_>, hue: bool, channels: &Channels) -> Option<Component> {
    if p.keyword("none") {
        return Some(Component::Missing);
    }
    let channel = p.attempt(|p| {
        let name = p.ident()?;
        channels.iter().find_map(|(word, keyword, _)| match keyword {
            Keyword::Channel(i, _) if name.eq_ignore_ascii_case(word) => Some(Component::Channel(*i, word)),
            _ => None,
        })
    });
    if channel.is_some() {
        return channel;
    }
    if let Some(Token::Function(_)) = p.peek() {
        let syntax = CalcSyntax { keywords: channels, ..CalcSyntax::new(PercentBasis::Itself) };
        let (node, ty) = parse_math(p, &syntax)?;
        let angle = hue && ty == CalcType::of(Quantity::Angle);
        let valid = ty == CalcType::NUMBER || angle || (!hue && ty == CalcType::of(Quantity::Percent));
        return valid.then_some(Component::Calc(node));
    }
    p.attempt(|p| match p.next()? {
        Token::Number(n) => Some(Component::Number(n.value)),
        Token::Percentage(n) if !hue => Some(Component::Percentage(n.value)),
        Token::Dimension(n, unit) if hue => {
            let unit = Unit::from_name(unit).filter(|u| u.quantity() == Some(Quantity::Angle))?;
            unit.to_canonical(n.value).map(Component::Angle)
        }
        _ => None,
    })
}

/// `/ alfa`, si está.
#[expect(clippy::option_option, reason = "distingue «no hay alfa» de «el alfa está mal»")]
fn slash_alpha(args: &mut Parser<'_>, channels: &Channels) -> Option<Option<Component>> {
    if !args.delim('/') {
        return Some(None);
    }
    component(args, false, channels).map(Some)
}

/// Las funciones que no son `color()`: con comas a la antigua o con espacios.
fn components(args: &mut Parser<'_>, cx: &ParseContext, space: ColorSpace) -> Option<SpecifiedColor> {
    let origin = origin(args, cx)?;
    let names = channel_keywords(space);
    let channels: &Channels = if origin.is_some() { &names } else { &[] };
    let is_hue = |i| space.hue_index() == Some(i);
    let first = component(args, is_hue(0), channels)?;
    if origin.is_none() && matches!(space, ColorSpace::Rgb | ColorSpace::Hsl) && args.comma() {
        return legacy(args, space, first);
    }
    let second = component(args, is_hue(1), channels)?;
    let third = component(args, is_hue(2), channels)?;
    let alpha = slash_alpha(args, channels)?;
    Some(finish(ColorFunction { space, origin, components: Some([first, second, third]), alpha }))
}

/// El resto de `rgb(1, 2, 3, .5)` tras la primera coma. Sin `none`, y sin mezclar números con porcentajes.
fn legacy(args: &mut Parser<'_>, space: ColorSpace, first: Component) -> Option<SpecifiedColor> {
    let second = component(args, false, &[])?;
    args.comma().then_some(())?;
    let third = component(args, false, &[])?;
    let alpha = if args.comma() { Some(component(args, false, &[])?) } else { None };
    let is_percent = |c: &Component| match c {
        Component::Percentage(_) => Some(true),
        Component::Calc(node) => Some(node.any(&|n| matches!(n, crate::values::calc::Node::Literal(_, Unit::Percent)))),
        Component::Number(_) => Some(false),
        _ => None,
    };
    let kinds = (is_percent(&second)?, is_percent(&third)?);
    let valid = match space {
        ColorSpace::Hsl => first != Component::Missing && kinds == (true, true),
        _ => is_percent(&first)? == kinds.0 && kinds.0 == kinds.1,
    };
    if !valid || alpha == Some(Component::Missing) {
        return None;
    }
    let mut out = finish(ColorFunction { space, origin: None, components: Some([first, second, third]), alpha });
    if let (ColorSpace::Rgb, SpecifiedColor::Absolute(color)) = (space, &mut out) {
        // La opacidad de estos cabe en un byte, como si se hubieran escrito en hexadecimal: `rgba(0, 0, 0, .5)` es `#00000080`. Los
        // de `hsl()` y los que van con espacios la guardan tal cual.
        color.alpha = (color.alpha * 255.0).round() / 255.0;
    }
    Some(out)
}

/// Evalúa ya la función si no depende de nada.
fn finish(f: ColorFunction) -> SpecifiedColor {
    let legacy = matches!(f.space, ColorSpace::Rgb | ColorSpace::Hsl | ColorSpace::Hwb);
    let known = |c: &Component| match c {
        // En las funciones modernas, `calc()` se conserva al serializar aunque ya se sepa cuánto vale.
        Component::Calc(node) => legacy && matches!(node, crate::values::calc::Node::Literal(..)),
        _ => true,
    };
    let resolvable = f.origin.is_none() && f.components.iter().flatten().chain(&f.alpha).all(known);
    if !resolvable {
        return SpecifiedColor::Function(Box::new(f));
    }
    let resolve = |c: Component| if let Component::Calc(node) = c { Component::from_node(node) } else { c };
    let f = ColorFunction { components: f.components.map(|c| c.map(resolve)), alpha: f.alpha.map(resolve), ..f };
    let mut color = f.evaluate(AbsoluteColor::BLACK);
    if color.missing == MISSING_ALPHA && color.space == ColorSpace::Rgb {
        color.space = ColorSpace::Srgb;
    }
    SpecifiedColor::Absolute(color)
}

fn color(args: &mut Parser<'_>, cx: &ParseContext) -> Option<SpecifiedColor> {
    let origin = origin(args, cx)?;
    let space = ColorSpace::from_name(args.ident()?).filter(|s| s.uses_color_function())?;
    let names = channel_keywords(space);
    let channels: &Channels = if origin.is_some() { &names } else { &[] };
    let mut next = || component(args, false, channels);
    let components = Some([next()?, next()?, next()?]);
    let alpha = slash_alpha(args, channels)?;
    Some(finish(ColorFunction { space, origin, components, alpha }))
}

/// `in <espacio> [<camino> hue]?`, que comparten `color-mix()` y los degradados.
pub(crate) fn parse_interpolation(p: &mut Parser<'_>) -> Option<(ColorSpace, HueMethod)> {
    p.keyword("in").then_some(())?;
    let space = ColorSpace::from_name(p.ident()?)?;
    let hue = p.attempt(|p| {
        let name = p.ident()?;
        let method = [HueMethod::Shorter, HueMethod::Longer, HueMethod::Increasing, HueMethod::Decreasing]
            .into_iter()
            .find(|m| name.eq_ignore_ascii_case(m.name()))?;
        p.keyword("hue").then_some(method)
    });
    if hue.is_some() && space.hue_index().is_none() {
        return None;
    }
    Some((space, hue.unwrap_or(HueMethod::Shorter)))
}

fn mix(args: &mut Parser<'_>, cx: &ParseContext) -> Option<Mix> {
    let (space, hue) = if args.peek().is_some_and(|t| matches!(t, Token::Ident(n) if n.eq_ignore_ascii_case("in"))) {
        let found = parse_interpolation(args)?;
        args.comma().then_some(())?;
        found
    } else {
        (ColorSpace::Oklab, HueMethod::Shorter)
    };
    let side = |p: &mut Parser<'_>| {
        let percent = |p: &mut Parser<'_>| Percentage::parse_in(p, Range { min: 0.0, max: 100.0 });
        let before = percent(p);
        let color = SpecifiedColor::parse(p, cx)?;
        Some((color, before.or_else(|| percent(p))))
    };
    let (left, left_percent) = side(args)?;
    args.comma().then_some(())?;
    let (right, right_percent) = side(args)?;
    Some(Mix { space, hue, left, right, left_percent, right_percent })
}

/// Un color de CSS que no depende de dónde se use, como los que admite `<input type=color>`. `None` si no se entiende o si hay que saber algo
/// más para calcularlo, como con `currentcolor`.
///
/// ```
/// use faro_css::parse_absolute_color;
/// use faro_css::values::ToCss;
///
/// let text = |value| parse_absolute_color(value).map(|color| color.to_css_string());
/// assert_eq!(text(" Red ").as_deref(), Some("rgb(255, 0, 0)"));
/// assert_eq!(text("#abc").as_deref(), Some("rgb(170, 187, 204)"));
/// assert_eq!(text("currentcolor"), None);
/// assert_eq!(text("red blue"), None);
/// ```
pub fn parse_absolute_color(value: &str) -> Option<AbsoluteColor> {
    with_parser(value, |p| {
        let color = SpecifiedColor::parse(p, &ParseContext::default())?;
        p.finish()?;
        match color {
            SpecifiedColor::Absolute(color) => Some(color),
            SpecifiedColor::Named(_, rgb) => Some(AbsoluteColor::from_rgba32(rgb << 8 | 0xff)),
            _ => None,
        }
    })
}

/// Color de un atributo viejo de HTML, como `bgcolor`: cualquier texto vale, y `chucknorris` es un rojo oscuro. `None` solo si está vacío o
/// es `transparent`. Son las «rules for parsing a legacy color value» de HTML §2.3.6.
///
/// ```
/// use faro_css::parse_legacy_color;
/// use faro_css::values::ToCss;
///
/// let text = |value| parse_legacy_color(value).map(|color| color.to_css_string());
/// assert_eq!(text("chucknorris").as_deref(), Some("rgb(192, 0, 0)"));
/// assert_eq!(text("DarkOrange").as_deref(), Some("rgb(255, 140, 0)"));
/// assert_eq!(text(""), None);
/// ```
pub fn parse_legacy_color(value: &str) -> Option<AbsoluteColor> {
    if value.is_empty() {
        return None;
    }
    let value = value.trim_ascii();
    if value.eq_ignore_ascii_case("transparent") {
        return None;
    }
    if let Some((_, rgb)) = named_color(value) {
        return Some(AbsoluteColor::from_rgba32(rgb << 8 | 0xff));
    }
    if let Some(color) = value.strip_prefix('#').filter(|digits| digits.len() == 3).and_then(parse_hex) {
        return Some(color);
    }
    // Lo que no es una cifra se vuelve un cero, o dos si en UTF-16 ocupa dos unidades. De lo que pasa de 128 no se mira nada.
    const MAX_DIGITS: usize = 128;
    let zeros = |c: char| std::iter::repeat_n(if c.is_ascii() { c as u8 } else { b'0' }, c.len_utf16());
    let mut digits: Vec<u8> = value.chars().flat_map(zeros).take(MAX_DIGITS).collect();
    if digits.first() == Some(&b'#') {
        digits.remove(0);
    }
    for digit in digits.iter_mut().filter(|digit| !digit.is_ascii_hexdigit()) {
        *digit = b'0';
    }
    while digits.is_empty() || !digits.len().is_multiple_of(3) {
        digits.push(b'0');
    }
    // Un tercio para cada canal, y de cada tercio, las dos cifras que más pesan entre las ocho últimas.
    let length = digits.len() / 3;
    let mut channels: Vec<&[u8]> = digits.chunks(length).map(|channel| &channel[length.saturating_sub(8)..]).collect();
    while channels[0].len() > 2 && channels.iter().all(|channel| channel[0] == b'0') {
        channels.iter_mut().for_each(|channel| *channel = &channel[1..]);
    }
    let byte = |channel: &[u8]| {
        channel.iter().take(2).fold(0, |n, digit| n * 16 + char::from(*digit).to_digit(16).unwrap_or(0))
    };
    let rgb = channels.iter().fold(0, |rgb, channel| rgb << 8 | byte(channel));
    Some(AbsoluteColor::from_rgba32(rgb << 8 | 0xff))
}
