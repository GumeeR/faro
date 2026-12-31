//! Lo que se dibuja junto a las letras (CSS Text Decoration 4): subrayados y marcas de énfasis.

use std::sync::Arc;

use super::macros::{keywords, plain, plain_animation, staged};
use super::numeric::LengthPercentage;
use super::{CssWriter, Parse, Specified, Stage, ToComputed, ToCss};
use crate::context::{ComputeContext, ParseContext};
use crate::syntax::Parser;

keywords! {
    /// `text-decoration-skip-ink`.
    pub enum TextDecorationSkipInk { Auto = "auto", None = "none", All = "all" }
}

keywords! {
    /// `text-decoration-style`.
    pub enum TextDecorationStyle {
        Solid = "solid",
        Double = "double",
        Dotted = "dotted",
        Dashed = "dashed",
        Wavy = "wavy",
    }
}

/// Valor de `text-decoration-line`: un conjunto de líneas.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct TextDecorationLine(u8);

impl TextDecorationLine {
    /// `none`.
    pub const NONE: TextDecorationLine = TextDecorationLine(0);
    /// `underline`.
    pub const UNDERLINE: TextDecorationLine = TextDecorationLine(1);
    /// `overline`.
    pub const OVERLINE: TextDecorationLine = TextDecorationLine(2);
    /// `line-through`.
    pub const LINE_THROUGH: TextDecorationLine = TextDecorationLine(4);
    /// `blink`, que ya nadie hace parpadear.
    pub const BLINK: TextDecorationLine = TextDecorationLine(8);
    /// `spelling-error`.
    pub const SPELLING_ERROR: TextDecorationLine = TextDecorationLine(16);
    /// `grammar-error`.
    pub const GRAMMAR_ERROR: TextDecorationLine = TextDecorationLine(32);

    const WORDS: [(TextDecorationLine, &'static str); 6] = [
        (TextDecorationLine::UNDERLINE, "underline"),
        (TextDecorationLine::OVERLINE, "overline"),
        (TextDecorationLine::LINE_THROUGH, "line-through"),
        (TextDecorationLine::BLINK, "blink"),
        (TextDecorationLine::SPELLING_ERROR, "spelling-error"),
        (TextDecorationLine::GRAMMAR_ERROR, "grammar-error"),
    ];

    /// Verdadero si incluye esa línea.
    pub const fn contains(self, other: TextDecorationLine) -> bool {
        self.0 & other.0 == other.0
    }
}

impl Parse for TextDecorationLine {
    fn parse(p: &mut Parser<'_>, _: &ParseContext) -> Option<Self> {
        if p.keyword("none") {
            return Some(TextDecorationLine::NONE);
        }
        let mut out = TextDecorationLine::NONE;
        while let Some((line, _)) =
            TextDecorationLine::WORDS.iter().find(|(line, word)| !out.contains(*line) && p.keyword(word))
        {
            out.0 |= line.0;
        }
        // Las de los correctores no se combinan con ninguna.
        let errors = out.0 & (TextDecorationLine::SPELLING_ERROR.0 | TextDecorationLine::GRAMMAR_ERROR.0);
        (out.0 != 0 && (errors == 0 || out.0.is_power_of_two())).then_some(out)
    }
}

impl ToCss for TextDecorationLine {
    fn to_css(&self, w: &mut CssWriter) {
        if self.0 == 0 {
            return w.raw("none");
        }
        for (line, word) in TextDecorationLine::WORDS {
            if self.contains(line) {
                w.word(word);
            }
        }
    }
}

plain! { TextDecorationLine }

staged! {
    /// Valor de `text-decoration-thickness`.
    pub enum TextDecorationThickness<S> {
        /// El que elija el navegador.
        Auto,
        /// El que diga la fuente.
        FromFont,
        /// Uno concreto; los porcentajes son del tamaño de letra.
        Length(length: S::LengthPercentage),
    }
}

impl Parse for TextDecorationThickness<Specified> {
    fn parse(p: &mut Parser<'_>, cx: &ParseContext) -> Option<Self> {
        if p.keyword("auto") {
            return Some(TextDecorationThickness::Auto);
        }
        if p.keyword("from-font") {
            return Some(TextDecorationThickness::FromFont);
        }
        LengthPercentage::parse(p, cx).map(TextDecorationThickness::Length)
    }
}

impl<S: Stage> ToCss for TextDecorationThickness<S> {
    fn to_css(&self, w: &mut CssWriter) {
        match self {
            TextDecorationThickness::Auto => w.raw("auto"),
            TextDecorationThickness::FromFont => w.raw("from-font"),
            TextDecorationThickness::Length(length) => length.to_css(w),
        }
    }
}

/// Valor de `text-underline-position`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct TextUnderlinePosition {
    /// `under`: por debajo de los rasgos que descienden.
    pub under: bool,
    /// `from-font`: donde diga la fuente.
    pub from_font: bool,
    /// En vertical, a qué lado va: falso para la izquierda y verdadero para la derecha.
    pub side: Option<bool>,
}

impl TextUnderlinePosition {
    /// `auto`.
    pub const AUTO: TextUnderlinePosition = TextUnderlinePosition { under: false, from_font: false, side: None };
}

impl Parse for TextUnderlinePosition {
    fn parse(p: &mut Parser<'_>, _: &ParseContext) -> Option<Self> {
        let mut out = TextUnderlinePosition::default();
        if p.keyword("auto") {
            return Some(out);
        }
        loop {
            let free = !out.under && !out.from_font;
            if free && p.keyword("under") {
                out.under = true;
            } else if free && p.keyword("from-font") {
                out.from_font = true;
            } else if out.side.is_none() && p.keyword("left") {
                out.side = Some(false);
            } else if out.side.is_none() && p.keyword("right") {
                out.side = Some(true);
            } else {
                break;
            }
        }
        (out != TextUnderlinePosition::default()).then_some(out)
    }
}

impl ToCss for TextUnderlinePosition {
    fn to_css(&self, w: &mut CssWriter) {
        if *self == TextUnderlinePosition::default() {
            return w.raw("auto");
        }
        if self.under {
            w.word("under");
        }
        if self.from_font {
            w.word("from-font");
        }
        if let Some(right) = self.side {
            w.word(if right { "right" } else { "left" });
        }
    }
}

plain! { TextUnderlinePosition }

keywords! {
    /// Marcas de énfasis con nombre.
    pub enum EmphasisShape {
        Dot = "dot",
        Circle = "circle",
        DoubleCircle = "double-circle",
        Triangle = "triangle",
        Sesame = "sesame",
    }
}

/// `text-emphasis-style` como se escribió, cuando no es `none`.
#[derive(Debug, Clone, PartialEq)]
pub(crate) enum SpecifiedEmphasisStyle {
    /// `open` es verdadero, `filled` falso; puede faltar una de las dos partes.
    Mark(Option<bool>, Option<EmphasisShape>),
    Text(Arc<str>),
}

/// Valor de `text-emphasis-style` cuando no es `none`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum TextEmphasisStyle {
    /// Marca con nombre, hueca o rellena.
    Mark {
        /// Solo el contorno.
        open: bool,
        /// Forma.
        shape: EmphasisShape,
    },
    /// Un carácter elegido por el autor.
    Text(Arc<str>),
}

impl Parse for SpecifiedEmphasisStyle {
    fn parse(p: &mut Parser<'_>, cx: &ParseContext) -> Option<Self> {
        if let Some(text) = p.string() {
            return Some(SpecifiedEmphasisStyle::Text(text.into()));
        }
        let fill =
            |p: &mut Parser<'_>| if p.keyword("filled") { Some(false) } else { p.keyword("open").then_some(true) };
        let mut open = fill(p);
        let shape = EmphasisShape::parse(p, cx);
        if open.is_none() {
            open = fill(p);
        }
        (open.is_some() || shape.is_some()).then_some(SpecifiedEmphasisStyle::Mark(open, shape))
    }
}

impl ToCss for SpecifiedEmphasisStyle {
    fn to_css(&self, w: &mut CssWriter) {
        match self {
            SpecifiedEmphasisStyle::Text(text) => w.string(text),
            SpecifiedEmphasisStyle::Mark(open, shape) => {
                if let Some(open) = open {
                    w.word(if *open { "open" } else { "filled" });
                }
                shape.iter().for_each(|s| w.part(s));
            }
        }
    }
}

impl ToCss for TextEmphasisStyle {
    fn to_css(&self, w: &mut CssWriter) {
        match self {
            TextEmphasisStyle::Text(text) => w.string(text),
            TextEmphasisStyle::Mark { open, shape } => {
                if *open {
                    w.word("open");
                }
                w.part(shape);
            }
        }
    }
}

impl ToComputed for SpecifiedEmphasisStyle {
    type Computed = TextEmphasisStyle;
    fn to_computed(&self, cx: &ComputeContext<'_>) -> TextEmphasisStyle {
        match self {
            // Solo se usa el primer carácter, pero se conserva el texto entero.
            SpecifiedEmphasisStyle::Text(text) => TextEmphasisStyle::Text(text.clone()),
            SpecifiedEmphasisStyle::Mark(open, shape) => {
                let default = if cx.vertical { EmphasisShape::Sesame } else { EmphasisShape::Dot };
                TextEmphasisStyle::Mark { open: *open == Some(true), shape: shape.unwrap_or(default) }
            }
        }
    }
}

plain_animation! { TextEmphasisStyle }

/// `text-emphasis-position` como se escribió.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct SpecifiedEmphasisPosition {
    under: bool,
    left: Option<bool>,
}

/// Valor de `text-emphasis-position`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct TextEmphasisPosition {
    /// En horizontal, por debajo del texto.
    pub under: bool,
    /// En vertical, a la izquierda.
    pub left: bool,
}

impl TextEmphasisPosition {
    /// `over`.
    pub const OVER: TextEmphasisPosition = TextEmphasisPosition { under: false, left: false };
}

impl Parse for SpecifiedEmphasisPosition {
    fn parse(p: &mut Parser<'_>, _: &ParseContext) -> Option<Self> {
        let side =
            |p: &mut Parser<'_>| if p.keyword("right") { Some(false) } else { p.keyword("left").then_some(true) };
        let mut left = side(p);
        let under = if p.keyword("over") { false } else { p.keyword("under").then_some(true)? };
        if left.is_none() {
            left = side(p);
        }
        Some(SpecifiedEmphasisPosition { under, left })
    }
}

impl ToCss for SpecifiedEmphasisPosition {
    fn to_css(&self, w: &mut CssWriter) {
        w.raw(if self.under { "under" } else { "over" });
        if let Some(left) = self.left {
            w.word(if left { "left" } else { "right" });
        }
    }
}

impl ToCss for TextEmphasisPosition {
    fn to_css(&self, w: &mut CssWriter) {
        w.raw(if self.under { "under" } else { "over" });
        if self.left {
            w.word("left");
        }
    }
}

impl ToComputed for SpecifiedEmphasisPosition {
    type Computed = TextEmphasisPosition;
    fn to_computed(&self, _: &ComputeContext<'_>) -> TextEmphasisPosition {
        TextEmphasisPosition { under: self.under, left: self.left == Some(true) }
    }
}

plain_animation! { TextEmphasisPosition }
