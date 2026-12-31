//! Texto: alineación, espacios, saltos de línea y dirección de escritura.

use std::sync::Arc;

use super::generic::{LegacyKeywords, NormalOr};
use super::macros::{keywords, plain, staged};
use super::measures::Bounded;
use super::numeric::{Integer, Length, LengthPercentage, Number, Range, Ranged};
use super::{Animate, Blend, CssWriter, LengthOrPercentage, Magnify, Parse, Specified, Stage, ToComputed, ToCss};
use crate::context::{ComputeContext, ParseContext};
use crate::syntax::Parser;

keywords! {
    /// `text-align`.
    pub enum TextAlign {
        Start = "start",
        End = "end",
        Left = "left",
        Right = "right",
        Center = "center",
        Justify = "justify",
        WebkitLeft = "-webkit-left",
        WebkitRight = "-webkit-right",
        WebkitCenter = "-webkit-center",
    }
}

/// `text-align` como se escribió.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) enum SpecifiedTextAlign {
    Value(TextAlign),
    /// `-webkit-auto`: nombre antiguo de `start`.
    Auto,
    /// `-webkit-match-parent`: lo mismo que el padre, y al mismo lado aunque la dirección sea otra.
    MatchParent,
    /// `-internal-center`, solo en la hoja del navegador: centrado, salvo que algún antepasado haya dicho otra cosa. Es lo de los
    /// `<th>`.
    CenterUnlessSet,
}

impl Parse for SpecifiedTextAlign {
    fn parse(p: &mut Parser<'_>, cx: &ParseContext) -> Option<Self> {
        if p.keyword("-webkit-auto") {
            return Some(SpecifiedTextAlign::Auto);
        }
        if p.keyword("-webkit-match-parent") {
            return Some(SpecifiedTextAlign::MatchParent);
        }
        if cx.user_agent && p.keyword("-internal-center") {
            return Some(SpecifiedTextAlign::CenterUnlessSet);
        }
        TextAlign::parse(p, cx).map(SpecifiedTextAlign::Value)
    }
}

impl ToCss for SpecifiedTextAlign {
    fn to_css(&self, w: &mut CssWriter) {
        w.raw(match self {
            SpecifiedTextAlign::Value(value) => value.as_str(),
            SpecifiedTextAlign::Auto => "-webkit-auto",
            SpecifiedTextAlign::MatchParent => "-webkit-match-parent",
            SpecifiedTextAlign::CenterUnlessSet => "-internal-center",
        });
    }
}

impl ToComputed for SpecifiedTextAlign {
    type Computed = TextAlign;
    fn to_computed(&self, cx: &ComputeContext<'_>) -> TextAlign {
        let (inherited, direction) = (*cx.parent.text_align(), *cx.parent.direction());
        match self {
            SpecifiedTextAlign::Value(value) => *value,
            SpecifiedTextAlign::Auto => TextAlign::Start,
            SpecifiedTextAlign::MatchParent if cx.is_root => TextAlign::Start,
            SpecifiedTextAlign::MatchParent => match (inherited, direction) {
                (TextAlign::Start, Direction::Ltr) | (TextAlign::End, Direction::Rtl) => TextAlign::Left,
                (TextAlign::Start, Direction::Rtl) | (TextAlign::End, Direction::Ltr) => TextAlign::Right,
                _ => inherited,
            },
            SpecifiedTextAlign::CenterUnlessSet if inherited == TextAlign::Start => TextAlign::Center,
            SpecifiedTextAlign::CenterUnlessSet => inherited,
        }
    }
}

keywords! {
    /// `text-align-last`.
    pub enum TextAlignLast {
        Auto = "auto",
        Start = "start",
        End = "end",
        Left = "left",
        Right = "right",
        Center = "center",
        Justify = "justify",
    }
}

keywords! {
    /// `text-justify`.
    pub enum TextJustify {
        Auto = "auto",
        None = "none",
        InterWord = "inter-word",
        InterCharacter = "inter-character" | "distribute",
    }
}

keywords! {
    /// `text-transform`.
    pub enum TextTransform {
        None = "none",
        Capitalize = "capitalize",
        Uppercase = "uppercase",
        Lowercase = "lowercase",
        MathAuto = "math-auto",
    }
}

keywords! {
    /// `white-space-collapse`.
    pub enum WhiteSpaceCollapse {
        Collapse = "collapse",
        Preserve = "preserve",
        PreserveBreaks = "preserve-breaks",
        BreakSpaces = "break-spaces",
    }
}

keywords! {
    /// `text-wrap-mode`.
    pub enum TextWrapMode { Wrap = "wrap", Nowrap = "nowrap" }
}

keywords! {
    /// `text-wrap-style`.
    pub enum TextWrapStyle { Auto = "auto", Balance = "balance", Pretty = "pretty", Stable = "stable" }
}

keywords! {
    /// `word-break`.
    pub enum WordBreak {
        Normal = "normal",
        BreakAll = "break-all",
        KeepAll = "keep-all",
        AutoPhrase = "auto-phrase",
        BreakWord = "break-word",
    }
}

keywords! {
    /// `overflow-wrap`.
    pub enum OverflowWrap { Normal = "normal", BreakWord = "break-word", Anywhere = "anywhere" }
}

keywords! {
    /// `line-break`.
    pub enum LineBreak {
        Auto = "auto",
        Loose = "loose",
        Normal = "normal",
        Strict = "strict",
        Anywhere = "anywhere",
    }
}

keywords! {
    /// `hyphens`.
    pub enum Hyphens { None = "none", Manual = "manual", Auto = "auto" }
}

keywords! {
    /// `direction`.
    pub enum Direction { Ltr = "ltr", Rtl = "rtl" }
}

keywords! {
    /// `unicode-bidi`.
    pub enum UnicodeBidi {
        Normal = "normal",
        Embed = "embed",
        BidiOverride = "bidi-override",
        Isolate = "isolate",
        Plaintext = "plaintext",
        IsolateOverride = "isolate-override",
    }
}

impl LegacyKeywords for UnicodeBidi {
    const LEGACY: &'static [(&'static str, UnicodeBidi)] = &[
        ("-webkit-isolate", UnicodeBidi::Isolate),
        ("-webkit-plaintext", UnicodeBidi::Plaintext),
        ("-webkit-isolate-override", UnicodeBidi::IsolateOverride),
    ];
}

staged! {
    /// Valor de `text-indent`.
    pub struct TextIndent<S> {
        /// Cuánto se mete la línea.
        pub length: S::LengthPercentage,
        /// `hanging`: se meten todas menos las que se meterían.
        pub hanging: bool,
        /// `each-line`: también la que sigue a un salto de línea forzado, y no solo la primera del bloque.
        pub each_line: bool,
    }
}

impl TextIndent {
    /// Sin sangría.
    pub const NONE: TextIndent = TextIndent { length: LengthOrPercentage::ZERO, hanging: false, each_line: false };
}

impl Parse for TextIndent<Specified> {
    fn parse(p: &mut Parser<'_>, cx: &ParseContext) -> Option<Self> {
        let (mut length, mut hanging, mut each_line) = (None, false, false);
        loop {
            if !hanging && p.keyword("hanging") {
                hanging = true;
            } else if !each_line && p.keyword("each-line") {
                each_line = true;
            } else if length.is_none()
                && let Some(value) = LengthPercentage::parse(p, cx)
            {
                length = Some(value);
            } else {
                return length.map(|length| TextIndent { length, hanging, each_line });
            }
        }
    }
}

impl<S: Stage> ToCss for TextIndent<S> {
    fn to_css(&self, w: &mut CssWriter) {
        self.length.to_css(w);
        if self.hanging {
            w.word("hanging");
        }
        if self.each_line {
            w.word("each-line");
        }
    }
}

keywords! {
    /// `writing-mode`.
    pub enum WritingMode {
        HorizontalTb = "horizontal-tb",
        VerticalRl = "vertical-rl",
        VerticalLr = "vertical-lr",
        SidewaysRl = "sideways-rl",
        SidewaysLr = "sideways-lr",
    }
}

impl WritingMode {
    /// Las líneas van de arriba abajo (o de abajo arriba).
    pub const fn is_vertical(self) -> bool {
        !matches!(self, WritingMode::HorizontalTb)
    }
}

/// Los nombres de SVG 1.1.
impl LegacyKeywords for WritingMode {
    const LEGACY: &'static [(&'static str, WritingMode)] = &[
        ("lr", WritingMode::HorizontalTb),
        ("lr-tb", WritingMode::HorizontalTb),
        ("rl", WritingMode::HorizontalTb),
        ("rl-tb", WritingMode::HorizontalTb),
        ("tb", WritingMode::VerticalRl),
        ("tb-rl", WritingMode::VerticalRl),
    ];
}

keywords! {
    /// `text-orientation`.
    pub enum TextOrientation { Mixed = "mixed", Upright = "upright", Sideways = "sideways" }
}

impl LegacyKeywords for TextOrientation {
    const LEGACY: &'static [(&'static str, TextOrientation)] = &[("sideways-right", TextOrientation::Sideways)];
}

keywords! {
    /// `text-combine-upright`.
    pub enum TextCombineUpright { None = "none", All = "all" }
}

keywords! {
    /// `text-spacing-trim`.
    pub enum TextSpacingTrim {
        Normal = "normal",
        SpaceAll = "space-all",
        SpaceFirst = "space-first",
        TrimStart = "trim-start",
    }
}

keywords! {
    /// `text-autospace`.
    pub enum TextAutospace { Normal = "normal", NoAutospace = "no-autospace" }
}

keywords! {
    /// `-webkit-text-security`.
    pub enum TextSecurity { None = "none", Disc = "disc", Circle = "circle", Square = "square" }
}

keywords! {
    /// `ruby-position`.
    pub enum RubyPosition { Over = "over", Under = "under" }
}

keywords! {
    /// `ruby-align`.
    pub enum RubyAlign {
        SpaceAround = "space-around",
        Start = "start",
        Center = "center",
        SpaceBetween = "space-between",
    }
}

/// Valor de `text-overflow`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum TextOverflow {
    /// Se corta sin más.
    Clip,
    /// Puntos suspensivos.
    Ellipsis,
    /// Un texto del autor.
    Text(Arc<str>),
}

impl Parse for TextOverflow {
    fn parse(p: &mut Parser<'_>, _: &ParseContext) -> Option<Self> {
        if p.keyword("clip") {
            return Some(TextOverflow::Clip);
        }
        if p.keyword("ellipsis") {
            return Some(TextOverflow::Ellipsis);
        }
        p.string().map(|text| TextOverflow::Text(text.into()))
    }
}

impl ToCss for TextOverflow {
    fn to_css(&self, w: &mut CssWriter) {
        match self {
            TextOverflow::Clip => w.raw("clip"),
            TextOverflow::Ellipsis => w.raw("ellipsis"),
            TextOverflow::Text(text) => w.string(text),
        }
    }
}

plain! { TextOverflow }

/// Cadena de texto que elige el autor, como la de `hyphenate-character`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CssString(pub Arc<str>);

impl Parse for CssString {
    fn parse(p: &mut Parser<'_>, _: &ParseContext) -> Option<Self> {
        p.string().map(|text| CssString(text.into()))
    }
}

impl ToCss for CssString {
    fn to_css(&self, w: &mut CssWriter) {
        w.string(&self.0);
    }
}

plain! { CssString }

staged! {
    /// Valor de `tab-size`.
    pub enum TabSize<S> {
        /// Anchos de espacio.
        Number(spaces: S::Number),
        /// Medida fija.
        Length(length: S::Length),
    }
}

impl Ranged for TabSize<Specified> {
    fn parse_ranged(p: &mut Parser<'_>, cx: &ParseContext, range: Range) -> Option<Self> {
        Number::parse_ranged(p, cx, range)
            .map(TabSize::Number)
            .or_else(|| Length::parse_ranged(p, cx, range).map(TabSize::Length))
    }
}

impl Bounded for TabSize {
    fn bounded(self, range: Range) -> Self {
        match self {
            TabSize::Number(spaces) => TabSize::Number(spaces.bounded(range)),
            TabSize::Length(length) => TabSize::Length(length.bounded(range)),
        }
    }
}

impl<S: Stage> ToCss for TabSize<S> {
    fn to_css(&self, w: &mut CssWriter) {
        match self {
            TabSize::Number(spaces) => spaces.to_css(w),
            TabSize::Length(length) => length.to_css(w),
        }
    }
}

staged! {
    /// Valor de `hyphenate-limit-chars`. `None` es `auto`, que lo decide quien parte las palabras.
    pub struct HyphenateLimitChars<S> {
        /// Letras que tiene que tener una palabra para partirla.
        pub total: Option<S::Integer>,
        /// Letras antes del guion.
        pub before: Option<S::Integer>,
        /// Letras después; `None`, las mismas que antes.
        pub after: Option<S::Integer>,
        /// Cuántos valores se escribieron.
        written: Count,
    }
}

/// Número de valores escritos; solo importa al serializar.
#[derive(Debug, Clone, Copy)]
pub struct Count(u8);

/// Dos valores escritos con más o menos detalle son el mismo.
impl PartialEq for Count {
    fn eq(&self, _: &Count) -> bool {
        true
    }
}

plain! { Count }

impl Parse for HyphenateLimitChars<Specified> {
    fn parse(p: &mut Parser<'_>, cx: &ParseContext) -> Option<Self> {
        let mut item =
            || if p.keyword("auto") { Some(None) } else { Integer::parse_ranged(p, cx, Range::AT_LEAST_ONE).map(Some) };
        let total = item()?;
        let before = item();
        let after = if before.is_some() { item() } else { None };
        let written = Count(1 + u8::from(before.is_some()) + u8::from(after.is_some()));
        Some(HyphenateLimitChars { total, before: before.flatten(), after: after.flatten(), written })
    }
}

impl ToCss for HyphenateLimitChars<Specified> {
    fn to_css(&self, w: &mut CssWriter) {
        for value in [&self.total, &self.before, &self.after].into_iter().take(self.written.0.into()) {
            match value {
                Some(n) => w.part(n),
                None => w.word("auto"),
            }
        }
    }
}

impl ToCss for HyphenateLimitChars {
    fn to_css(&self, w: &mut CssWriter) {
        let values = [&self.total, &self.before, &self.after];
        let last = values.iter().rposition(|value| value.is_some()).unwrap_or(0);
        for value in &values[..=last] {
            match value {
                Some(n) => w.part(n),
                None => w.word("auto"),
            }
        }
    }
}

impl HyphenateLimitChars {
    /// `auto`.
    pub const AUTO: HyphenateLimitChars =
        HyphenateLimitChars { total: None, before: None, after: None, written: Count(1) };
}

/// `letter-spacing` como se escribió.
#[derive(Debug, Clone, PartialEq)]
pub(crate) struct SpecifiedSpacing(NormalOr<LengthPercentage>);

impl Parse for SpecifiedSpacing {
    fn parse(p: &mut Parser<'_>, cx: &ParseContext) -> Option<Self> {
        NormalOr::parse(p, cx).map(SpecifiedSpacing)
    }
}

impl ToCss for SpecifiedSpacing {
    fn to_css(&self, w: &mut CssWriter) {
        self.0.to_css(w);
    }
}

impl SpecifiedSpacing {
    fn compute(&self, cx: &ComputeContext<'_>) -> LengthOrPercentage {
        self.0.value().map_or(LengthOrPercentage::ZERO, |v| v.to_computed(cx))
    }
}

/// `word-spacing` como se escribió: `normal` y cero son lo mismo.
#[derive(Debug, Clone, PartialEq)]
pub(crate) struct SpecifiedWordSpacing(SpecifiedSpacing);

impl Parse for SpecifiedWordSpacing {
    fn parse(p: &mut Parser<'_>, cx: &ParseContext) -> Option<Self> {
        SpecifiedSpacing::parse(p, cx).map(SpecifiedWordSpacing)
    }
}

impl ToCss for SpecifiedWordSpacing {
    fn to_css(&self, w: &mut CssWriter) {
        self.0.to_css(w);
    }
}

impl ToComputed for SpecifiedWordSpacing {
    type Computed = LengthOrPercentage;
    fn to_computed(&self, cx: &ComputeContext<'_>) -> LengthOrPercentage {
        self.0.compute(cx)
    }
}

/// Valor de `letter-spacing`. El cero se escribe `normal`.
#[derive(Debug, Clone, PartialEq)]
pub struct LetterSpacing(pub LengthOrPercentage);

impl ToComputed for SpecifiedSpacing {
    type Computed = LetterSpacing;
    fn to_computed(&self, cx: &ComputeContext<'_>) -> LetterSpacing {
        LetterSpacing(self.compute(cx))
    }
}

impl ToCss for LetterSpacing {
    fn to_css(&self, w: &mut CssWriter) {
        if self.0 == LengthOrPercentage::ZERO { w.raw("normal") } else { self.0.to_css(w) }
    }
}

impl Magnify for LetterSpacing {
    fn magnify(&mut self, factor: f32) {
        self.0.magnify(factor);
    }
}

impl Animate for LetterSpacing {
    fn animate(&self, to: &Self, blend: Blend) -> Option<Self> {
        self.0.animate(&to.0, blend).map(LetterSpacing)
    }
}

keywords! {
    /// Alineaciones verticales con nombre.
    pub enum VerticalAlignKeyword {
        Baseline = "baseline",
        Sub = "sub",
        Super = "super",
        TextTop = "text-top",
        TextBottom = "text-bottom",
        Middle = "middle",
        Top = "top",
        Bottom = "bottom",
        BaselineMiddle = "-webkit-baseline-middle",
    }
}

staged! {
    /// Valor de `vertical-align`.
    pub enum VerticalAlign<S> {
        /// Una de las palabras.
        Keyword(keyword: VerticalAlignKeyword),
        /// Cuánto sube la línea base; los porcentajes son del alto de línea.
        Length(length: S::LengthPercentage),
    }
}

impl Parse for VerticalAlign<Specified> {
    fn parse(p: &mut Parser<'_>, cx: &ParseContext) -> Option<Self> {
        VerticalAlignKeyword::parse(p, cx)
            .map(VerticalAlign::Keyword)
            .or_else(|| LengthPercentage::parse(p, cx).map(VerticalAlign::Length))
    }
}

impl<S: Stage> ToCss for VerticalAlign<S> {
    fn to_css(&self, w: &mut CssWriter) {
        match self {
            VerticalAlign::Keyword(keyword) => keyword.to_css(w),
            VerticalAlign::Length(length) => length.to_css(w),
        }
    }
}

/// Valor de `quotes`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Quotes {
    /// Las del idioma del texto.
    Auto,
    /// Ninguna.
    None,
    /// Una pareja de apertura y cierre por nivel de anidamiento.
    Pairs(Arc<[[Arc<str>; 2]]>),
}

impl Parse for Quotes {
    fn parse(p: &mut Parser<'_>, _: &ParseContext) -> Option<Self> {
        if p.keyword("auto") {
            return Some(Quotes::Auto);
        }
        if p.keyword("none") {
            return Some(Quotes::None);
        }
        let mut pairs = Vec::new();
        while let Some(open) = p.string() {
            pairs.push([open.into(), p.string()?.into()]);
        }
        (!pairs.is_empty()).then(|| Quotes::Pairs(pairs.into()))
    }
}

impl ToCss for Quotes {
    fn to_css(&self, w: &mut CssWriter) {
        match self {
            Quotes::Auto => w.raw("auto"),
            Quotes::None => w.raw("none"),
            Quotes::Pairs(pairs) => {
                for text in pairs.iter().flatten() {
                    w.space();
                    w.string(text);
                }
            }
        }
    }
}

plain! { Quotes }

keywords! {
    /// `-webkit-line-break`.
    pub enum WebkitLineBreak {
        Auto = "auto",
        Loose = "loose",
        Normal = "normal",
        Strict = "strict",
        AfterWhiteSpace = "after-white-space",
    }
}

keywords! {
    /// `-webkit-rtl-ordering`.
    pub enum RtlOrdering { Logical = "logical", Visual = "visual" }
}

keywords! {
    /// `text-box-trim`.
    pub enum TextBoxTrim {
        None = "none",
        TrimStart = "trim-start",
        TrimEnd = "trim-end",
        TrimBoth = "trim-both",
    }
}

keywords! {
    /// Borde superior de `text-box-edge`.
    pub enum TextEdgeOver { Text = "text", Cap = "cap", Ex = "ex" }
}

keywords! {
    /// Borde inferior de `text-box-edge`.
    pub enum TextEdgeUnder { Text = "text", Alphabetic = "alphabetic" }
}

/// Valor de `text-box-edge` cuando no es `auto`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct TextBoxEdge {
    /// Por arriba.
    pub over: TextEdgeOver,
    /// Por abajo.
    pub under: TextEdgeUnder,
}

impl Parse for TextBoxEdge {
    fn parse(p: &mut Parser<'_>, cx: &ParseContext) -> Option<Self> {
        let over = TextEdgeOver::parse(p, cx)?;
        match TextEdgeUnder::parse(p, cx) {
            Some(under) => Some(TextBoxEdge { over, under }),
            // Una sola palabra vale si sirve para los dos lados, y solo `text` lo hace.
            None => (over == TextEdgeOver::Text).then_some(TextBoxEdge { over, under: TextEdgeUnder::Text }),
        }
    }
}

impl ToCss for TextBoxEdge {
    fn to_css(&self, w: &mut CssWriter) {
        self.over.to_css(w);
        if (self.over, self.under) != (TextEdgeOver::Text, TextEdgeUnder::Text) {
            w.part(&self.under);
        }
    }
}

plain! { TextBoxEdge }
