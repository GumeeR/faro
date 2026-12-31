//! Fuentes (CSS Fonts 4).

use std::sync::Arc;

use super::generic::{Legacy, LegacyKeywords, NonNegative};
use super::ident::is_global_word;
use super::macros::{keywords, plain, plain_animation};
use super::measures::{Bounded, clamp_length, to_quarter};
use super::numeric::{Angle, LengthPercentage, Number, Percentage, Range, Ranged};
use super::{Animate, Blend, CssWriter, Degrees, Magnify, Parse, Percent100, Px, ToComputed, ToCss};
use crate::context::{ComputeContext, ParseContext};
use crate::syntax::{Parser, Token};

keywords! {
    /// Familias genéricas: no nombran una fuente, sino un estilo de letra.
    pub enum GenericFamily {
        Serif = "serif",
        SansSerif = "sans-serif",
        Monospace = "monospace",
        Cursive = "cursive",
        Fantasy = "fantasy",
        SystemUi = "system-ui",
        Math = "math",
    }
}

/// Un elemento de `font-family`.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub enum FontFamily {
    /// Una fuente concreta.
    Named(Arc<str>),
    /// Una familia genérica.
    Generic(GenericFamily),
}

/// Lista de `font-family`, de la preferida a la última.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct FontFamilies(pub Arc<[FontFamily]>);

impl FontFamilies {
    /// La fuente corriente del navegador.
    pub(crate) fn initial() -> FontFamilies {
        FontFamilies(Arc::new([FontFamily::Named("Times".into())]))
    }

    /// Verdadero si la lista es exactamente `monospace`. Los navegadores hacen entonces la letra algo más pequeña: 13 píxeles
    /// en vez de 16.
    pub(crate) fn is_only_monospace(&self) -> bool {
        *self.0 == [FontFamily::Generic(GenericFamily::Monospace)]
    }
}

impl FontFamily {
    /// El nombre de la fuente, o la palabra de la familia genérica.
    pub fn name(&self) -> &str {
        match self {
            FontFamily::Named(name) => name,
            FontFamily::Generic(generic) => generic.as_str(),
        }
    }

    pub(crate) fn parse_one(p: &mut Parser<'_>) -> Option<FontFamily> {
        if let Some(name) = p.string() {
            return Some(FontFamily::Named(name.into()));
        }
        let words = p.sequence(Parser::ident)?;
        let generic = GenericFamily::from_keyword(words[0]);
        if words.len() == 1 {
            return match generic {
                Some(generic) => Some(FontFamily::Generic(generic)),
                None => (!is_global_word(words[0])).then(|| FontFamily::Named(words[0].into())),
            };
        }
        // `serif foo` no es un nombre: Chromium toma la primera palabra por la familia genérica y ya no espera nada más.
        let stands_alone = generic.is_some() || words[0].eq_ignore_ascii_case("-webkit-body");
        (!stands_alone).then(|| FontFamily::Named(words.join(" ").into()))
    }
}

impl Parse for FontFamilies {
    fn parse(p: &mut Parser<'_>, _: &ParseContext) -> Option<Self> {
        let mut families = vec![FontFamily::parse_one(p)?];
        while p.comma() {
            families.push(FontFamily::parse_one(p)?);
        }
        Some(FontFamilies(families.into()))
    }
}

/// Verdadero si el nombre se puede escribir sin comillas y seguiría significando lo mismo.
fn is_plain_name(name: &str) -> bool {
    let mut chars = name.strip_prefix('-').unwrap_or(name).chars();
    let word = |c: char| c.is_ascii_alphanumeric() || c == '-' || c == '_' || !c.is_ascii();
    chars.next().is_some_and(|c| word(c) && !c.is_ascii_digit() && c != '-')
        && chars.all(word)
        && GenericFamily::from_keyword(name).is_none()
        && !is_global_word(name)
}

impl ToCss for FontFamily {
    fn to_css(&self, w: &mut CssWriter) {
        match self {
            FontFamily::Generic(generic) => generic.to_css(w),
            FontFamily::Named(name) if is_plain_name(name) => w.raw(name),
            FontFamily::Named(name) => w.string(name),
        }
    }
}

impl ToCss for FontFamilies {
    fn to_css(&self, w: &mut CssWriter) {
        w.list(self.0.iter(), ", ");
    }
}

impl ToComputed for FontFamilies {
    type Computed = FontFamilies;
    fn to_computed(&self, _: &ComputeContext<'_>) -> FontFamilies {
        // `BlinkMacSystemFont` es el nombre viejo de `system-ui`, y se lee entre comillas como en Chromium.
        let old = |f: &FontFamily| matches!(f, FontFamily::Named(name) if &**name == "BlinkMacSystemFont");
        if !self.0.iter().any(old) {
            return self.clone();
        }
        let rename = |f: &FontFamily| if old(f) { FontFamily::Named("system-ui".into()) } else { f.clone() };
        FontFamilies(self.0.iter().map(rename).collect())
    }
}

plain_animation! { FontFamilies }

keywords! {
    /// Tamaños con nombre.
    pub(crate) enum FontSizeKeyword {
        XxSmall = "xx-small",
        XSmall = "x-small",
        Small = "small",
        Medium = "medium",
        Large = "large",
        XLarge = "x-large",
        XxLarge = "xx-large",
        XxxLarge = "xxx-large",
    }
}

impl LegacyKeywords for FontSizeKeyword {
    const LEGACY: &'static [(&'static str, FontSizeKeyword)] = &[("-webkit-xxx-large", FontSizeKeyword::XxxLarge)];
}

impl FontSizeKeyword {
    /// Píxeles de cada tamaño con nombre, para la letra normal (que parte de 16) y para `monospace` (que parte de 13). Son las
    /// tablas de siempre de los navegadores, no una progresión, y la segunda es otra en modo de compatibilidad.
    pub(crate) fn px(self, monospace: bool, quirks: bool) -> f32 {
        const NORMAL: [f32; 8] = [9.0, 10.0, 13.0, 16.0, 18.0, 24.0, 32.0, 48.0];
        const MONOSPACE: [f32; 8] = [9.0, 10.0, 12.0, 13.0, 16.0, 20.0, 26.0, 39.0];
        const OLD_MONOSPACE: [f32; 8] = [9.0, 9.0, 10.0, 13.0, 16.0, 20.0, 26.0, 40.0];
        let table = match (monospace, quirks) {
            (false, _) => NORMAL,
            (true, false) => MONOSPACE,
            (true, true) => OLD_MONOSPACE,
        };
        table[self as usize]
    }
}

/// `font-size` como se escribió.
#[derive(Debug, Clone, PartialEq)]
pub(crate) enum SpecifiedFontSize {
    Keyword(Legacy<FontSizeKeyword>),
    Larger,
    Smaller,
    Length(LengthPercentage),
}

impl Parse for SpecifiedFontSize {
    fn parse(p: &mut Parser<'_>, cx: &ParseContext) -> Option<Self> {
        if let Some(keyword) = Legacy::parse(p, cx) {
            return Some(SpecifiedFontSize::Keyword(keyword));
        }
        if p.keyword("larger") {
            return Some(SpecifiedFontSize::Larger);
        }
        if p.keyword("smaller") {
            return Some(SpecifiedFontSize::Smaller);
        }
        NonNegative::<LengthPercentage>::parse(p, cx).map(|v| SpecifiedFontSize::Length(v.0))
    }
}

impl ToCss for SpecifiedFontSize {
    fn to_css(&self, w: &mut CssWriter) {
        match self {
            SpecifiedFontSize::Keyword(keyword) => keyword.to_css(w),
            SpecifiedFontSize::Larger => w.raw("larger"),
            SpecifiedFontSize::Smaller => w.raw("smaller"),
            SpecifiedFontSize::Length(length) => length.to_css(w),
        }
    }
}

/// Mayor tamaño de letra que se maneja, como en Chromium.
const MAX_FONT_SIZE: f32 = 10_000.0;

/// Tamaño de letra calculado.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct FontSize {
    /// Píxeles que mide un `em`. Las letras pueden dibujarse mayores: véase [`drawn_px`](Self::drawn_px).
    pub px: f32,
    /// Tamaño con nombre del que procede, aunque sea a través de un padre. Al heredarlo en un elemento `monospace` hay que
    /// volver a mirar la tabla.
    keyword: Option<FontSizeKeyword>,
    /// Lo escribió alguien sabiendo cuánto medía: no se toca al pasar a `monospace` ni por ser pequeño.
    absolute: bool,
}

impl FontSize {
    /// `medium`.
    pub const MEDIUM: FontSize = FontSize { px: 16.0, keyword: Some(FontSizeKeyword::Medium), absolute: false };

    /// Un tamaño fijo.
    pub const fn from_px(px: f32) -> FontSize {
        FontSize { px, keyword: None, absolute: true }
    }

    /// Píxeles con los que se dibujan las letras, que son los que enseña `getComputedStyle`. A fuerza de porcentajes se puede llegar a un
    /// tamaño que nadie ha elegido, y los navegadores no dejan que baje de seis píxeles. Un cero sí es adrede: se usa para esconder un
    /// texto.
    pub fn drawn_px(self) -> f32 {
        const SMALLEST: f32 = 6.0;
        if self.absolute || self.px < f32::EPSILON { self.px } else { self.px.max(SMALLEST) }
    }

    /// Ajusta un tamaño heredado cuando la familia pasa a ser `monospace` a secas, o deja de serlo.
    #[must_use]
    pub(crate) fn adjust_for_monospace(self, monospace: bool, quirks: bool) -> FontSize {
        let px = match self.keyword {
            Some(keyword) => keyword.px(monospace, quirks),
            None if self.absolute => self.px,
            None => self.px * if monospace { 13.0 / 16.0 } else { 16.0 / 13.0 },
        };
        FontSize { px, ..self }
    }
}

impl SpecifiedFontSize {
    fn compute(&self, cx: &ComputeContext<'_>, parent: FontSize) -> FontSize {
        let relative = |px: f32| FontSize { px: px.min(MAX_FONT_SIZE), keyword: None, absolute: parent.absolute };
        match self {
            SpecifiedFontSize::Keyword(keyword) => {
                let px = keyword.get().px(cx.monospace, cx.quirks);
                FontSize { px, keyword: Some(keyword.get()), absolute: false }
            }
            SpecifiedFontSize::Larger => relative(parent.px * 1.2),
            SpecifiedFontSize::Smaller => relative(parent.px / 1.2),
            SpecifiedFontSize::Length(length) => {
                let computed = length.to_computed(cx);
                let px = computed.resolve(parent.px).clamp(0.0, MAX_FONT_SIZE);
                let absolute = parent.absolute || !length.is_font_scaled();
                FontSize { px, keyword: None, absolute }
            }
        }
    }
}

impl ToComputed for SpecifiedFontSize {
    type Computed = FontSize;
    fn to_computed(&self, cx: &ComputeContext<'_>) -> FontSize {
        let size = self.compute(cx, *cx.parent.font_size());
        // `1em` es el tamaño del padre, y también cambia al pasar a `monospace`.
        let relative = size.keyword.is_none() && cx.monospace != cx.parent.font_family().is_only_monospace();
        if relative { size.adjust_for_monospace(cx.monospace, cx.quirks) } else { size }
    }
}

impl ToCss for FontSize {
    fn to_css(&self, w: &mut CssWriter) {
        Px(self.drawn_px()).to_css(w);
    }
}

impl Magnify for FontSize {
    fn magnify(&mut self, factor: f32) {
        self.px = (self.px * factor).min(MAX_FONT_SIZE);
    }
}

impl Animate for FontSize {
    fn animate(&self, to: &Self, blend: Blend) -> Option<Self> {
        self.px.animate(&to.px, blend).map(|px| FontSize::from_px(px.clamp(0.0, MAX_FONT_SIZE)))
    }
}

/// Pesos que existen.
const FONT_WEIGHTS: Range = Range { min: 1.0, max: 1000.0 };

/// `font-weight` como se escribió.
#[derive(Debug, Clone, PartialEq)]
pub(crate) enum SpecifiedFontWeight {
    Normal,
    Bold,
    Bolder,
    Lighter,
    Number(Number),
}

impl Parse for SpecifiedFontWeight {
    fn parse(p: &mut Parser<'_>, cx: &ParseContext) -> Option<Self> {
        for (word, weight) in [
            ("normal", SpecifiedFontWeight::Normal),
            ("bold", SpecifiedFontWeight::Bold),
            ("bolder", SpecifiedFontWeight::Bolder),
            ("lighter", SpecifiedFontWeight::Lighter),
        ] {
            if p.keyword(word) {
                return Some(weight);
            }
        }
        Number::parse_ranged(p, cx, FONT_WEIGHTS).map(SpecifiedFontWeight::Number)
    }
}

impl ToCss for SpecifiedFontWeight {
    fn to_css(&self, w: &mut CssWriter) {
        match self {
            SpecifiedFontWeight::Normal => w.raw("normal"),
            SpecifiedFontWeight::Bold => w.raw("bold"),
            SpecifiedFontWeight::Bolder => w.raw("bolder"),
            SpecifiedFontWeight::Lighter => w.raw("lighter"),
            SpecifiedFontWeight::Number(number) => number.to_css(w),
        }
    }
}

impl SpecifiedFontWeight {
    /// Verdadero si no depende del peso del padre.
    pub fn is_absolute(&self) -> bool {
        !matches!(self, SpecifiedFontWeight::Bolder | SpecifiedFontWeight::Lighter)
    }

    /// `bolder` y `lighter` saltan de escalón a partir del peso del padre (CSS Fonts 4 §2.2.1).
    fn compute(&self, cx: &ComputeContext<'_>, parent: f32) -> f32 {
        match self {
            SpecifiedFontWeight::Normal => 400.0,
            SpecifiedFontWeight::Bold => 700.0,
            SpecifiedFontWeight::Bolder => match parent {
                p if p < 350.0 => 400.0,
                p if p < 550.0 => 700.0,
                p if p < 900.0 => 900.0,
                p => p,
            },
            SpecifiedFontWeight::Lighter => match parent {
                p if p < 100.0 => p,
                p if p < 550.0 => 100.0,
                p if p < 750.0 => 400.0,
                _ => 700.0,
            },
            SpecifiedFontWeight::Number(number) => number.to_computed(cx),
        }
    }
}

impl ToComputed for SpecifiedFontWeight {
    type Computed = f32;
    fn to_computed(&self, cx: &ComputeContext<'_>) -> f32 {
        to_quarter(self.compute(cx, *cx.parent.font_weight()))
    }

    fn limit(value: f32, _: &ComputeContext<'_>) -> f32 {
        to_quarter(value.bounded(FONT_WEIGHTS))
    }
}

keywords! {
    /// Anchuras con nombre.
    pub(crate) enum StretchKeyword {
        Normal = "normal",
        UltraCondensed = "ultra-condensed",
        ExtraCondensed = "extra-condensed",
        Condensed = "condensed",
        SemiCondensed = "semi-condensed",
        SemiExpanded = "semi-expanded",
        Expanded = "expanded",
        ExtraExpanded = "extra-expanded",
        UltraExpanded = "ultra-expanded",
    }
}

/// `font-stretch` como se escribió.
#[derive(Debug, Clone, PartialEq)]
pub(crate) enum SpecifiedFontStretch {
    Keyword(StretchKeyword),
    Percentage(Percentage),
}

impl Parse for SpecifiedFontStretch {
    fn parse(p: &mut Parser<'_>, cx: &ParseContext) -> Option<Self> {
        StretchKeyword::parse(p, cx)
            .map(SpecifiedFontStretch::Keyword)
            .or_else(|| NonNegative::<Percentage>::parse(p, cx).map(|v| SpecifiedFontStretch::Percentage(v.0)))
    }
}

impl ToCss for SpecifiedFontStretch {
    fn to_css(&self, w: &mut CssWriter) {
        match self {
            SpecifiedFontStretch::Keyword(keyword) => keyword.to_css(w),
            SpecifiedFontStretch::Percentage(percentage) => percentage.to_css(w),
        }
    }
}

impl ToComputed for SpecifiedFontStretch {
    type Computed = Percent100;
    fn to_computed(&self, cx: &ComputeContext<'_>) -> Percent100 {
        match self {
            SpecifiedFontStretch::Percentage(percentage) => Percent100(to_quarter(percentage.to_computed(cx).0)),
            SpecifiedFontStretch::Keyword(keyword) => Percent100(match keyword {
                StretchKeyword::UltraCondensed => 50.0,
                StretchKeyword::ExtraCondensed => 62.5,
                StretchKeyword::Condensed => 75.0,
                StretchKeyword::SemiCondensed => 87.5,
                StretchKeyword::Normal => 100.0,
                StretchKeyword::SemiExpanded => 112.5,
                StretchKeyword::Expanded => 125.0,
                StretchKeyword::ExtraExpanded => 150.0,
                StretchKeyword::UltraExpanded => 200.0,
            }),
        }
    }

    fn limit(value: Percent100, _: &ComputeContext<'_>) -> Percent100 {
        Percent100(to_quarter(value.0.max(0.0)))
    }
}

/// `font-style` como se escribió.
#[derive(Debug, Clone, PartialEq)]
pub(crate) enum SpecifiedFontStyle {
    Normal,
    Italic,
    Oblique(Option<Angle>),
}

/// Valor de `font-style`.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum FontStyle {
    /// Recta.
    Normal,
    /// Cursiva: un dibujo distinto.
    Italic,
    /// La misma letra inclinada. Sin ángulo son 14 grados.
    Oblique(Option<Degrees>),
}

impl FontStyle {
    /// Grados que hay que inclinar la letra recta: ninguno en la cursiva, que es otro dibujo.
    pub fn degrees(self) -> f32 {
        match self {
            FontStyle::Normal | FontStyle::Italic => 0.0,
            FontStyle::Oblique(angle) => angle.map_or(DEFAULT_OBLIQUE, |angle| angle.0),
        }
    }
}

/// Inclinación de `oblique` sin ángulo.
const DEFAULT_OBLIQUE: f32 = 14.0;

impl Parse for SpecifiedFontStyle {
    fn parse(p: &mut Parser<'_>, cx: &ParseContext) -> Option<Self> {
        if p.keyword("normal") {
            return Some(SpecifiedFontStyle::Normal);
        }
        if p.keyword("italic") {
            return Some(SpecifiedFontStyle::Italic);
        }
        p.keyword("oblique").then_some(())?;
        let mut ahead = *p;
        let Some(angle) = Angle::parse(&mut ahead, cx) else { return Some(SpecifiedFontStyle::Oblique(None)) };
        let absolute = angle.to_absolute();
        if absolute.is_some_and(|degrees| !(-90.0..=90.0).contains(&degrees)) {
            return None;
        }
        *p = ahead;
        // Inclinada cero grados es recta.
        Some(if absolute == Some(0.0) { SpecifiedFontStyle::Normal } else { SpecifiedFontStyle::Oblique(Some(angle)) })
    }
}

impl ToCss for SpecifiedFontStyle {
    fn to_css(&self, w: &mut CssWriter) {
        match self {
            SpecifiedFontStyle::Normal => w.raw("normal"),
            SpecifiedFontStyle::Italic => w.raw("italic"),
            SpecifiedFontStyle::Oblique(angle) => {
                w.raw("oblique");
                angle.iter().for_each(|a| w.part(a));
            }
        }
    }
}

impl ToCss for FontStyle {
    fn to_css(&self, w: &mut CssWriter) {
        match self {
            FontStyle::Normal => w.raw("normal"),
            FontStyle::Italic => w.raw("italic"),
            FontStyle::Oblique(Some(Degrees(0.0))) => w.raw("normal"),
            FontStyle::Oblique(angle) => {
                w.raw("oblique");
                angle.iter().for_each(|angle| w.part(angle));
            }
        }
    }
}

impl ToComputed for SpecifiedFontStyle {
    type Computed = FontStyle;
    fn to_computed(&self, cx: &ComputeContext<'_>) -> FontStyle {
        match self {
            SpecifiedFontStyle::Normal => FontStyle::Normal,
            SpecifiedFontStyle::Italic => FontStyle::Italic,
            SpecifiedFontStyle::Oblique(angle) => {
                let degrees = angle.as_ref().map(|angle| angle.to_computed(cx));
                SpecifiedFontStyle::limit(FontStyle::Oblique(degrees), cx)
            }
        }
    }

    fn limit(value: FontStyle, _: &ComputeContext<'_>) -> FontStyle {
        match value {
            FontStyle::Oblique(Some(angle)) => {
                FontStyle::Oblique(Some(Degrees(to_quarter(angle.0.clamp(-90.0, 90.0)))))
            }
            other => other,
        }
    }
}

impl Magnify for FontStyle {}

impl Animate for FontStyle {
    fn animate(&self, to: &Self, blend: Blend) -> Option<Self> {
        if *self == FontStyle::Italic || *to == FontStyle::Italic {
            return (self == to).then_some(*self);
        }
        // `normal` es `oblique 0deg`.
        let angle = self.degrees().animate(&to.degrees(), blend)?;
        Some(FontStyle::Oblique(Some(Degrees(angle))))
    }
}

/// `line-height` como se escribió.
#[derive(Debug, Clone, PartialEq)]
pub(crate) enum SpecifiedLineHeight {
    Normal,
    Number(Number),
    Length(LengthPercentage),
}

/// Valor de `line-height`.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum LineHeight {
    /// El que pida la fuente.
    Normal,
    /// Múltiplo del tamaño de letra. Al heredarse se vuelve a multiplicar por el del hijo.
    Number(f32),
    /// Píxeles fijos.
    Length(Px),
}

impl LineHeight {
    /// Píxeles, salvo con `normal`, que depende de la fuente.
    pub fn to_px(self, font_size: f32) -> Option<f32> {
        match self {
            LineHeight::Normal => None,
            LineHeight::Number(factor) => Some(clamp_length(f64::from(factor) * f64::from(font_size))),
            LineHeight::Length(px) => Some(px.0),
        }
    }
}

impl Parse for SpecifiedLineHeight {
    fn parse(p: &mut Parser<'_>, cx: &ParseContext) -> Option<Self> {
        if p.keyword("normal") {
            return Some(SpecifiedLineHeight::Normal);
        }
        if let Some(NonNegative(number)) = NonNegative::<Number>::parse(p, cx) {
            return Some(SpecifiedLineHeight::Number(number));
        }
        NonNegative::<LengthPercentage>::parse(p, cx).map(|v| SpecifiedLineHeight::Length(v.0))
    }
}

impl ToCss for SpecifiedLineHeight {
    fn to_css(&self, w: &mut CssWriter) {
        match self {
            SpecifiedLineHeight::Normal => w.raw("normal"),
            SpecifiedLineHeight::Number(number) => number.to_css(w),
            SpecifiedLineHeight::Length(length) => length.to_css(w),
        }
    }
}

impl ToCss for LineHeight {
    fn to_css(&self, w: &mut CssWriter) {
        match self {
            LineHeight::Normal => w.raw("normal"),
            LineHeight::Number(factor) => factor.to_css(w),
            LineHeight::Length(px) => px.to_css(w),
        }
    }
}

impl ToComputed for SpecifiedLineHeight {
    type Computed = LineHeight;
    fn to_computed(&self, cx: &ComputeContext<'_>) -> LineHeight {
        match self {
            SpecifiedLineHeight::Normal => LineHeight::Normal,
            SpecifiedLineHeight::Number(number) => LineHeight::Number(number.to_computed(cx)),
            SpecifiedLineHeight::Length(length) => {
                LineHeight::Length(Px(length.to_computed(cx).resolve(cx.font.size).max(0.0)))
            }
        }
    }
}

impl Magnify for LineHeight {
    fn magnify(&mut self, factor: f32) {
        if let LineHeight::Length(length) = self {
            length.magnify(factor);
        }
    }
}

impl Animate for LineHeight {
    fn animate(&self, to: &Self, blend: Blend) -> Option<Self> {
        match (self, to) {
            (LineHeight::Number(a), LineHeight::Number(b)) => {
                a.animate(b, blend).map(|v| LineHeight::Number(v.max(0.0)))
            }
            (LineHeight::Length(a), LineHeight::Length(b)) => {
                a.animate(b, blend).map(|v| LineHeight::Length(Px(v.0.max(0.0))))
            }
            _ => (self == to).then_some(*self),
        }
    }
}

keywords! {
    /// Medida de la fuente que `font-size-adjust` mantiene constante.
    pub enum FontAdjustMetric {
        ExHeight = "ex-height",
        CapHeight = "cap-height",
        ChWidth = "ch-width",
        IcWidth = "ic-width",
        IcHeight = "ic-height",
    }
}

/// `font-size-adjust` como se escribió, cuando no es `none`. Sin número es `from-font`.
#[derive(Debug, Clone, PartialEq)]
pub(crate) struct SpecifiedSizeAdjust(FontAdjustMetric, Option<Number>);

/// Valor de `font-size-adjust` cuando no es `none`: qué medida se fija y cuánto vale respecto al tamaño de letra.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct FontSizeAdjust(pub FontAdjustMetric, pub f32);

impl Parse for SpecifiedSizeAdjust {
    fn parse(p: &mut Parser<'_>, cx: &ParseContext) -> Option<Self> {
        let metric = FontAdjustMetric::parse(p, cx).unwrap_or(FontAdjustMetric::ExHeight);
        if p.keyword("from-font") {
            return Some(SpecifiedSizeAdjust(metric, None));
        }
        NonNegative::<Number>::parse(p, cx).map(|v| SpecifiedSizeAdjust(metric, Some(v.0)))
    }
}

fn write_metric(w: &mut CssWriter, metric: FontAdjustMetric) {
    if metric != FontAdjustMetric::ExHeight {
        metric.to_css(w);
    }
}

impl ToCss for SpecifiedSizeAdjust {
    fn to_css(&self, w: &mut CssWriter) {
        write_metric(w, self.0);
        match &self.1 {
            Some(number) => w.part(number),
            None => w.word("from-font"),
        }
    }
}

impl ToCss for FontSizeAdjust {
    fn to_css(&self, w: &mut CssWriter) {
        write_metric(w, self.0);
        w.part(&self.1);
    }
}

impl ToComputed for SpecifiedSizeAdjust {
    type Computed = FontSizeAdjust;
    fn to_computed(&self, cx: &ComputeContext<'_>) -> FontSizeAdjust {
        let value = match &self.1 {
            Some(number) => number.to_computed(cx),
            None => {
                let metrics = cx.font.load_metrics(cx);
                let measure = match self.0 {
                    FontAdjustMetric::ExHeight => metrics.x_height,
                    FontAdjustMetric::CapHeight => metrics.cap_height,
                    FontAdjustMetric::ChWidth => metrics.zero_advance,
                    FontAdjustMetric::IcWidth | FontAdjustMetric::IcHeight => metrics.ideograph_advance,
                };
                if cx.font.size > 0.0 { measure / cx.font.size } else { 0.0 }
            }
        };
        FontSizeAdjust(self.0, value)
    }

    fn limit(value: FontSizeAdjust, _: &ComputeContext<'_>) -> FontSizeAdjust {
        FontSizeAdjust(value.0, value.1.max(0.0))
    }
}

impl Magnify for FontSizeAdjust {}

impl Animate for FontSizeAdjust {
    fn animate(&self, to: &Self, blend: Blend) -> Option<Self> {
        (self.0 == to.0).then_some(())?;
        self.1.animate(&to.1, blend).map(|v| FontSizeAdjust(self.0, v))
    }
}

keywords! {
    /// `text-rendering`.
    pub enum TextRendering {
        Auto = "auto",
        OptimizeSpeed = "optimizespeed",
        OptimizeLegibility = "optimizelegibility",
        GeometricPrecision = "geometricprecision",
    }
}

keywords! {
    /// `-webkit-font-smoothing`.
    pub enum FontSmoothing {
        Auto = "auto",
        None = "none",
        Antialiased = "antialiased",
        SubpixelAntialiased = "subpixel-antialiased",
    }
}

/// `text-size-adjust` como se escribió.
#[derive(Debug, Clone, PartialEq)]
pub(crate) enum SpecifiedTextSizeAdjust {
    Auto,
    None,
    Percentage(Percentage),
}

/// Valor de `text-size-adjust`, que solo tiene efecto en pantallas de móvil.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum TextSizeAdjust {
    /// El navegador puede agrandar la letra.
    Auto,
    /// La multiplica por ese porcentaje. `none` es 100.
    Percentage(Percent100),
}

impl Parse for SpecifiedTextSizeAdjust {
    fn parse(p: &mut Parser<'_>, cx: &ParseContext) -> Option<Self> {
        if p.keyword("auto") {
            return Some(SpecifiedTextSizeAdjust::Auto);
        }
        if p.keyword("none") {
            return Some(SpecifiedTextSizeAdjust::None);
        }
        NonNegative::<Percentage>::parse(p, cx).map(|v| SpecifiedTextSizeAdjust::Percentage(v.0))
    }
}

impl ToCss for SpecifiedTextSizeAdjust {
    fn to_css(&self, w: &mut CssWriter) {
        match self {
            SpecifiedTextSizeAdjust::Auto => w.raw("auto"),
            SpecifiedTextSizeAdjust::None => w.raw("none"),
            SpecifiedTextSizeAdjust::Percentage(percentage) => percentage.to_css(w),
        }
    }
}

impl ToCss for TextSizeAdjust {
    fn to_css(&self, w: &mut CssWriter) {
        match self {
            TextSizeAdjust::Auto => w.raw("auto"),
            TextSizeAdjust::Percentage(percentage) => percentage.to_css(w),
        }
    }
}

impl ToComputed for SpecifiedTextSizeAdjust {
    type Computed = TextSizeAdjust;
    fn to_computed(&self, cx: &ComputeContext<'_>) -> TextSizeAdjust {
        match self {
            SpecifiedTextSizeAdjust::Auto => TextSizeAdjust::Auto,
            SpecifiedTextSizeAdjust::None => TextSizeAdjust::Percentage(Percent100(100.0)),
            SpecifiedTextSizeAdjust::Percentage(p) => TextSizeAdjust::Percentage(p.to_computed(cx)),
        }
    }
}

impl Magnify for TextSizeAdjust {}

impl Animate for TextSizeAdjust {
    fn animate(&self, to: &Self, blend: Blend) -> Option<Self> {
        match (self, to) {
            (TextSizeAdjust::Percentage(a), TextSizeAdjust::Percentage(b)) => {
                a.animate(b, blend).map(TextSizeAdjust::Percentage)
            }
            _ => (self == to).then_some(*self),
        }
    }
}

/// `-webkit-locale`: el idioma del texto, que el navegador saca del atributo `lang`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Locale(pub Arc<str>);

impl Parse for Locale {
    fn parse(p: &mut Parser<'_>, _: &ParseContext) -> Option<Self> {
        match p.next()? {
            Token::String(text) => Some(Locale((&**text).into())),
            _ => None,
        }
    }
}

impl ToCss for Locale {
    fn to_css(&self, w: &mut CssWriter) {
        w.string(&self.0);
    }
}

plain! { Locale }
