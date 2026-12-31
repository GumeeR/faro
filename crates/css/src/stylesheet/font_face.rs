//! `@font-face` (CSS Fonts 4 §11).

use std::fmt::Write;
use std::sync::Arc;

use crate::conditions::{FONT_FORMATS, FONT_TECHNOLOGIES};
use crate::context::{ParseContext, with_absolute_context};
use crate::declarations::DeclarationBlock;
use crate::syntax::{Parser, declarations, split_important, with_parser};
use crate::values::macros::keywords;
use crate::values::numeric::{Angle, Percentage, Range};
use crate::values::{
    FontFamily, Parse, SpecifiedFontStretch, SpecifiedFontWeight, SpecifiedUrl, TagSettings, ToComputed, ToCss, Url,
};

/// De dónde se puede sacar una fuente.
#[derive(Debug, Clone, PartialEq)]
pub enum FontSource {
    /// Una instalada en el sistema, por su nombre completo.
    Local(Arc<str>),
    /// Un archivo.
    Url {
        /// Dirección absoluta.
        url: Url,
        /// Formato que dice tener.
        format: Option<Box<str>>,
    },
}

/// Inclinación de una fuente de `@font-face`.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum FontFaceStyle {
    /// Recta.
    Normal,
    /// Cursiva.
    Italic,
    /// Inclinada entre esos ángulos, en grados.
    Oblique(f32, f32),
}

keywords! {
    /// `font-display`: qué se enseña mientras llega la fuente.
    pub enum FontDisplay {
        Auto = "auto",
        Block = "block",
        Swap = "swap",
        Fallback = "fallback",
        Optional = "optional",
    }
}

/// Lo que dice un `@font-face`, ya interpretado. Lo que no se dice tiene su valor por defecto.
#[derive(Debug, Clone, PartialEq)]
pub struct FontFace {
    /// Nombre con el que la pide `font-family`.
    pub family: Option<Arc<str>>,
    /// Sitios de donde sacarla, por orden de preferencia.
    pub sources: Vec<FontSource>,
    /// Pesos que cubre, de menor a mayor.
    pub weight: (f32, f32),
    /// Anchuras que cubre, en porcentaje.
    pub stretch: (f32, f32),
    /// Inclinación.
    pub style: FontFaceStyle,
    /// Caracteres para los que sirve, en intervalos cerrados. Vacío son todos.
    pub unicode_range: Vec<(u32, u32)>,
    /// Qué se enseña mientras llega.
    pub display: FontDisplay,
    /// Altura sobre la línea base que sustituye a la de la fuente, en fracción del tamaño de letra.
    pub ascent_override: Option<f32>,
    /// Lo mismo por debajo de la línea base.
    pub descent_override: Option<f32>,
    /// Lo mismo con el espacio entre líneas.
    pub line_gap_override: Option<f32>,
    /// Factor por el que se multiplica el tamaño.
    pub size_adjust: f32,
    /// Rasgos de OpenType que se activan siempre.
    pub feature_settings: TagSettings<i32>,
    /// Ejes de variación que se fijan siempre.
    pub variation_settings: TagSettings<f32>,
}

impl Default for FontFace {
    fn default() -> FontFace {
        FontFace {
            family: None,
            sources: Vec::new(),
            weight: (400.0, 400.0),
            stretch: (100.0, 100.0),
            style: FontFaceStyle::Normal,
            unicode_range: Vec::new(),
            display: FontDisplay::Auto,
            ascent_override: None,
            descent_override: None,
            line_gap_override: None,
            size_adjust: 1.0,
            feature_settings: TagSettings(Arc::new([])),
            variation_settings: TagSettings(Arc::new([])),
        }
    }
}

/// La regla: sus descriptores como texto y lo que significan.
#[derive(Debug, Clone, Default)]
pub struct FontFaceRule {
    /// Nombre y valor ya escrito en su forma canónica.
    descriptors: Vec<(&'static str, String)>,
    face: FontFace,
}

const DESCRIPTORS: [&str; 14] = [
    "ascent-override",
    "descent-override",
    "font-display",
    "font-family",
    "font-feature-settings",
    "font-stretch",
    "font-style",
    "font-variant",
    "font-variation-settings",
    "font-weight",
    "line-gap-override",
    "size-adjust",
    "src",
    "unicode-range",
];

impl FontFaceRule {
    pub(super) fn parse(block: Parser<'_>, cx: &ParseContext) -> FontFaceRule {
        let mut rule = FontFaceRule::default();
        for raw in declarations(block).filter(|raw| !raw.important) {
            rule.apply(raw.name, raw.value, cx);
        }
        rule
    }

    /// Lo que significa.
    pub fn face(&self) -> &FontFace {
        &self.face
    }

    /// El valor de un descriptor; vacío si no está.
    pub fn descriptor(&self, name: &str) -> &str {
        self.descriptors.iter().find(|(known, _)| known.eq_ignore_ascii_case(name)).map_or("", |(_, text)| text)
    }

    /// Nombres de los descriptores que hay, en orden.
    pub fn names(&self) -> impl Iterator<Item = &'static str> {
        self.descriptors.iter().map(|(name, _)| *name)
    }

    /// Cambia un descriptor, o lo quita si el valor está vacío. Devuelve si se entendió.
    pub fn set_descriptor(&mut self, name: &str, value: &str, cx: &ParseContext) -> bool {
        if value.trim().is_empty() {
            self.remove_descriptor(name, cx);
            return true;
        }
        with_parser(value, |p| !split_important(*p).1 && self.apply(name, *p, cx))
    }

    /// Quita un descriptor.
    pub fn remove_descriptor(&mut self, name: &str, cx: &ParseContext) {
        let mut left = std::mem::take(&mut self.descriptors);
        left.retain(|(known, _)| !known.eq_ignore_ascii_case(name));
        self.face = FontFace::default();
        for (name, text) in left {
            with_parser(&text, |p| self.apply(name, *p, cx));
        }
    }

    pub(super) fn descriptors_text(&self) -> String {
        let mut out = String::new();
        for (name, text) in &self.descriptors {
            let _ = write!(out, "{name}: {text}; ");
        }
        out
    }

    fn apply(&mut self, name: &str, value: Parser<'_>, cx: &ParseContext) -> bool {
        let Some(name) = DESCRIPTORS.iter().find(|known| known.eq_ignore_ascii_case(name)) else { return false };
        let Some(text) = self.face.set(name, value, cx) else { return false };
        match self.descriptors.iter_mut().find(|(known, _)| known == name) {
            Some((_, old)) => *old = text,
            None => self.descriptors.push((name, text)),
        }
        true
    }
}

impl FontFace {
    /// Interpreta un descriptor y devuelve cómo se escribe.
    fn set(&mut self, name: &str, value: Parser<'_>, cx: &ParseContext) -> Option<String> {
        let mut p = value;
        let p = &mut p;
        let text = match name {
            "font-family" => {
                let family = FontFamily::parse_one(p)?;
                self.family = Some(family.name().into());
                family.to_css_string()
            }
            "src" => {
                let parts: Vec<_> = p.split_commas().into_iter().filter_map(|part| source(part, cx)).collect();
                // Los que no se entienden se quitan, pero alguno tiene que quedar.
                if parts.is_empty() {
                    return None;
                }
                let (sources, texts): (Vec<FontSource>, Vec<String>) = parts.into_iter().unzip();
                self.sources = sources;
                return Some(texts.join(", "));
            }
            "font-weight" => {
                let (range, text) = self::range(p, |p| {
                    let weight = SpecifiedFontWeight::parse(p, cx)?;
                    let number = with_absolute_context(|cx| weight.to_computed(cx));
                    weight.is_absolute().then(|| (number, weight.to_css_string()))
                })?;
                self.weight = range.unwrap_or((400.0, 400.0));
                text
            }
            "font-stretch" => {
                let (range, text) = self::range(p, |p| {
                    let stretch = SpecifiedFontStretch::parse(p, cx)?;
                    Some((with_absolute_context(|cx| stretch.to_computed(cx)).0, stretch.to_css_string()))
                })?;
                self.stretch = range.unwrap_or((100.0, 100.0));
                text
            }
            "font-style" => {
                let (style, text) = style(p, cx)?;
                self.style = style;
                text
            }
            "unicode-range" => {
                let ranges: Vec<(u32, u32)> = p.text().split(',').map(unicode_range).collect::<Option<_>>()?;
                let texts: Vec<String> = ranges
                    .iter()
                    .map(|(from, to)| if from == to { format!("U+{from:X}") } else { format!("U+{from:X}-{to:X}") })
                    .collect();
                self.unicode_range = ranges;
                return Some(texts.join(", "));
            }
            "font-display" => {
                self.display = FontDisplay::parse(p, cx)?;
                self.display.to_css_string()
            }
            "ascent-override" => metric(p, &mut self.ascent_override)?,
            "descent-override" => metric(p, &mut self.descent_override)?,
            "line-gap-override" => metric(p, &mut self.line_gap_override)?,
            "size-adjust" => {
                let percentage = Percentage::parse_in(p, Range::NON_NEGATIVE)?;
                self.size_adjust = with_absolute_context(|cx| percentage.to_computed(cx)).0 / 100.0;
                percentage.to_css_string()
            }
            "font-feature-settings" => {
                let settings = crate::values::SpecifiedFeatures::parse(p, cx)?;
                self.feature_settings = with_absolute_context(|cx| settings.to_computed(cx)).into_settings();
                settings.to_css_string()
            }
            "font-variation-settings" => {
                let settings = crate::values::SpecifiedVariations::parse(p, cx)?;
                self.variation_settings = with_absolute_context(|cx| settings.to_computed(cx)).into_settings();
                settings.to_css_string()
            }
            // Solo se guarda: elegir variantes es cosa del elemento.
            _ => {
                let mut block = DeclarationBlock::default();
                block.set_property(name, p.text(), false, cx);
                return Some(block.property_value(name)).filter(|text| !text.is_empty());
            }
        };
        p.finish()?;
        Some(text)
    }
}

/// Uno o dos valores, o `auto`. Dos valores al revés se ordenan.
fn range(
    p: &mut Parser<'_>,
    mut one: impl FnMut(&mut Parser<'_>) -> Option<(f32, String)>,
) -> Option<(Option<(f32, f32)>, String)> {
    if p.keyword("auto") {
        return Some((None, "auto".to_owned()));
    }
    let (from, mut text) = one(p)?;
    if p.is_done() {
        return Some((Some((from, from)), text));
    }
    let (to, second) = one(p)?;
    let _ = write!(text, " {second}");
    Some((Some((from.min(to), from.max(to))), text))
}

fn style(p: &mut Parser<'_>, cx: &ParseContext) -> Option<(FontFaceStyle, String)> {
    for (word, style) in [
        ("auto", FontFaceStyle::Normal),
        ("normal", FontFaceStyle::Normal),
        ("italic", FontFaceStyle::Italic),
        // Sin ángulo, el de siempre (CSS Fonts 4 §2.4).
        ("oblique", FontFaceStyle::Oblique(14.0, 14.0)),
    ] {
        if !p.keyword(word) {
            continue;
        }
        if word != "oblique" || p.is_done() {
            return Some((style, word.to_owned()));
        }
        let (range, text) = range(p, |p| {
            let angle = Angle::parse(p, cx)?;
            let degrees = with_absolute_context(|cx| angle.to_computed(cx)).0;
            (-90.0..=90.0).contains(&degrees).then(|| (degrees, angle.to_css_string()))
        })?;
        let (from, to) = range?;
        return Some((FontFaceStyle::Oblique(from, to), format!("oblique {text}")));
    }
    None
}

/// `normal` o un porcentaje.
fn metric(p: &mut Parser<'_>, out: &mut Option<f32>) -> Option<String> {
    if p.keyword("normal") {
        *out = None;
        return Some("normal".to_owned());
    }
    let percentage = Percentage::parse_in(p, Range::NON_NEGATIVE)?;
    *out = Some(with_absolute_context(|cx| percentage.to_computed(cx)).0 / 100.0);
    Some(percentage.to_css_string())
}

/// `local(…)`, o `url(…)` con su formato y sus técnicas.
fn source(mut p: Parser<'_>, cx: &ParseContext) -> Option<(FontSource, String)> {
    if let Some(mut args) = p.function_named("local") {
        let name = match args.string() {
            Some(name) => name.to_owned(),
            None => args.sequence(|p| p.ident().map(str::to_owned))?.join(" "),
        };
        args.finish()?;
        p.finish()?;
        let mut text = "local(".to_owned();
        crate::values::serialize_string(&mut text, &name);
        text.push(')');
        return Some((FontSource::Local(name.into()), text));
    }
    let url = SpecifiedUrl::parse(&mut p, cx)?;
    let mut text = url.to_css_string();
    let mut format = None;
    if let Some(mut args) = p.function_named("format") {
        let quoted = args.string();
        let name = quoted.or_else(|| args.ident())?.to_ascii_lowercase();
        args.finish()?;
        // La forma antigua de decir que la fuente es variable.
        let base = name.strip_suffix("-variations").unwrap_or(&name);
        if !FONT_FORMATS.contains(&base) {
            return None;
        }
        let _ = write!(text, " format(\"{}\")", quoted.unwrap_or(&name));
        format = Some(base.into());
    }
    if let Some(mut args) = p.function_named("tech") {
        let names = args.comma_list(|p| p.ident().map(str::to_ascii_lowercase))?;
        if !names.iter().all(|name| FONT_TECHNOLOGIES.contains(&&**name)) {
            return None;
        }
        let _ = write!(text, " tech({})", names.join(", "));
    }
    p.finish()?;
    Some((FontSource::Url { url: url.computed(), format }, text))
}

/// `U+26`, `U+0-7F` o `U+4??`. No hay un token para esto: se lee del texto.
fn unicode_range(text: &str) -> Option<(u32, u32)> {
    let digits = text.trim().strip_prefix(['u', 'U'])?.strip_prefix('+')?;
    let number = |digits: &str| {
        let valid = (1..=6).contains(&digits.len()) && digits.bytes().all(|b| b.is_ascii_hexdigit());
        valid.then(|| u32::from_str_radix(digits, 16).ok()).flatten()
    };
    let (from, to) = if let Some((from, to)) = digits.split_once('-') {
        (number(from)?, number(to)?)
    } else if let Some(known) = digits.find('?') {
        if !digits[known..].bytes().all(|b| b == b'?') || digits.len() > 6 {
            return None;
        }
        (number(&digits.replace('?', "0"))?, number(&digits.replace('?', "F"))?)
    } else {
        (number(digits)?, number(digits)?)
    };
    (from <= to && to <= u32::from(char::MAX)).then_some((from, to))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn intervalos_de_caracteres() {
        assert_eq!(unicode_range("U+0025-00FF"), Some((0x25, 0xff)));
        assert_eq!(unicode_range(" u+4?? "), Some((0x400, 0x4ff)));
        assert_eq!(unicode_range("U+26"), Some((0x26, 0x26)));
        for wrong in ["U+", "26", "U+1234567", "U+?1", "U+100-10", "U+0-110000", "U+??????", "U+1?-2", "U +1"] {
            assert_eq!(unicode_range(wrong), None, "{wrong}");
        }
    }

    #[test]
    fn lo_que_significa() {
        let text = "font-family: 'Mi fuente'; src: local(Una), url(a.eot) format('embedded-opentype'), url(a.woff2) format(woff2);
            font-weight: 900 100; font-style: oblique; font-stretch: condensed; size-adjust: 90%; ascent-override: 80%;
            font-variation-settings: 'wght' 300; unicode-range: U+0-7F, U+20AC";
        let rule = with_parser(text, |p| FontFaceRule::parse(*p, &ParseContext::default()));
        let face = rule.face();
        assert_eq!(face.family.as_deref(), Some("Mi fuente"));
        let [FontSource::Local(name), FontSource::Url { url, format }] = &face.sources[..] else { panic!("{face:?}") };
        assert_eq!((&**name, url.as_str(), format.as_deref()), ("Una", "a.woff2", Some("woff2")));
        assert_eq!(
            (face.weight, face.stretch, face.style),
            ((100.0, 900.0), (75.0, 75.0), FontFaceStyle::Oblique(14.0, 14.0))
        );
        assert_eq!((face.size_adjust, face.ascent_override, face.descent_override), (0.9, Some(0.8), None));
        assert_eq!(face.unicode_range, [(0, 0x7f), (0x20ac, 0x20ac)]);
        assert_eq!(face.variation_settings.0.len(), 1);
    }

    #[test]
    fn cambiar_descriptores() {
        let cx = ParseContext::default();
        let mut rule = FontFaceRule::default();
        assert!(rule.set_descriptor("font-family", "x", &cx));
        assert!(rule.set_descriptor("FONT-WEIGHT", "bold", &cx));
        assert!(!rule.set_descriptor("font-weight", "bolder", &cx));
        assert!(!rule.set_descriptor("color", "red", &cx));
        assert_eq!(rule.descriptors_text(), "font-family: x; font-weight: bold; ");
        assert_eq!(rule.face().weight, (700.0, 700.0));
        rule.remove_descriptor("font-weight", &cx);
        assert_eq!((rule.descriptor("font-weight"), rule.face().weight), ("", (400.0, 400.0)));
    }
}
