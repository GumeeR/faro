//! Tamaños: `width`, `flex-basis`, `aspect-ratio` y compañía (CSS Sizing 3, 4 y 5).

use std::sync::Arc;

use super::anchor::{AnchorFunction, AnchorUse};
use super::calc::{CalcSyntax, CalcType, Keyword, Node, PercentBasis, parse_sum_inside};
use super::generic::{Legacy, LegacyKeywords, NonNegative, NoneOr};
use super::macros::{keywords, staged};
use super::measures::{Bounded, clamp_length, to_f32};
use super::numeric::{Length, LengthPercentage, Number, Range, Ranged};
use super::units::{Quantity, Unit};
use super::{Animate, Blend, CssWriter, LengthOrPercentage, Magnify, Parse, Px, Specified, Stage, ToComputed, ToCss};
use crate::cascade::{Turn, answer_node};
use crate::context::{ComputeContext, ParseContext};
use crate::syntax::{Parser, Token};

keywords! {
    /// Tamaños que dependen del contenido o del sitio que haya.
    pub enum SizeKeyword {
        Auto = "auto",
        MinContent = "min-content",
        MaxContent = "max-content",
        FitContent = "fit-content",
        Stretch = "stretch",
        Content = "content",
        None = "none",
    }
}

/// Tamaño de una caja. Cada propiedad admite unas palabras u otras: `none` solo está en los máximos y `content`, en `flex-basis`.
#[derive(Debug, Clone, PartialEq)]
pub enum BoxSize {
    /// Una palabra.
    Keyword(SizeKeyword),
    /// Longitud o porcentaje.
    Length(LengthOrPercentage),
    /// `calc-size()`: una cuenta hecha con lo que mida la palabra.
    CalcSize(Arc<CalcSize>),
}

/// Tamaño como se escribió.
#[derive(Debug, Clone, PartialEq)]
pub(crate) enum SpecifiedBoxSize {
    Keyword(Legacy<SizeKeyword>),
    Length(LengthPercentage),
    CalcSize(Arc<SpecifiedCalcSize>),
}

impl LegacyKeywords for SizeKeyword {
    const LEGACY: &'static [(&'static str, SizeKeyword)] = &[
        ("-webkit-fill-available", SizeKeyword::Stretch),
        ("-webkit-min-content", SizeKeyword::MinContent),
        ("-webkit-max-content", SizeKeyword::MaxContent),
        ("-webkit-fit-content", SizeKeyword::FitContent),
    ];
}

/// Base de `calc-size()`.
#[derive(Debug, Clone, PartialEq)]
enum CalcSizeBasis<S> {
    /// `any`: da igual, la cuenta no usa `size`.
    Any,
    Size(S),
}

/// `calc-size()` como se escribió.
#[derive(Debug, Clone, PartialEq)]
pub(crate) struct SpecifiedCalcSize {
    basis: CalcSizeBasis<SpecifiedBoxSize>,
    expression: Node,
}

/// `calc-size()` calculado.
#[derive(Debug, Clone, PartialEq)]
pub struct CalcSize {
    basis: CalcSizeBasis<BoxSize>,
    expression: Node,
}

impl CalcSize {
    /// El tamaño del que parte la cuenta; `None` si es `any`.
    pub fn basis(&self) -> Option<&BoxSize> {
        if let CalcSizeBasis::Size(size) = &self.basis { Some(size) } else { None }
    }

    /// El resultado cuando la base mide `size` y los porcentajes se refieren a `percent_base`.
    pub fn resolve(&self, size: f32, percent_base: f32) -> f32 {
        let node = self.expression.substitute(&|_| Node::Literal(f64::from(size), Unit::Px));
        clamp_length(node.evaluate(f64::from(percent_base))).max(0.0)
    }
}

impl BoxSize {
    /// `auto`.
    pub const AUTO: BoxSize = BoxSize::Keyword(SizeKeyword::Auto);
    /// `none`.
    pub const NONE: BoxSize = BoxSize::Keyword(SizeKeyword::None);
    /// Cero.
    pub const ZERO: BoxSize = BoxSize::Length(LengthOrPercentage::ZERO);

    /// Verdadero si es `auto`.
    pub fn is_auto(&self) -> bool {
        *self == BoxSize::AUTO
    }

    /// La longitud o el porcentaje, si es una de las dos cosas.
    pub fn as_length(&self) -> Option<&LengthOrPercentage> {
        if let BoxSize::Length(length) = self { Some(length) } else { None }
    }

    /// Verdadero si pregunta por la medida de un ancla.
    pub(crate) fn asks_anchors(&self) -> bool {
        match self {
            BoxSize::Keyword(_) => false,
            BoxSize::Length(length) => length.asks_anchors(),
            BoxSize::CalcSize(calc) => {
                calc.expression.any(&|n| matches!(n, Node::Anchor(_)))
                    || calc.basis().is_some_and(BoxSize::asks_anchors)
            }
        }
    }

    /// Con las respuestas puestas. `None` si alguna falta y no tiene reserva.
    pub(crate) fn answered(&self, answer: &mut dyn FnMut(&AnchorFunction) -> Option<f32>) -> Option<BoxSize> {
        Some(match self {
            BoxSize::Keyword(_) => self.clone(),
            BoxSize::Length(length) => BoxSize::Length(length.answered(answer)?),
            BoxSize::CalcSize(calc) => BoxSize::CalcSize(Arc::new(CalcSize {
                basis: match &calc.basis {
                    CalcSizeBasis::Any => CalcSizeBasis::Any,
                    CalcSizeBasis::Size(size) => CalcSizeBasis::Size(size.answered(answer)?),
                },
                expression: answer_node(&calc.expression, answer)?,
            })),
        })
    }

    /// Lo que queda después de una vuelta. `horizontal` es el eje de la propiedad en la que está.
    pub(crate) fn turned(&self, turn: &Turn, horizontal: bool) -> BoxSize {
        match self {
            BoxSize::Keyword(_) => self.clone(),
            BoxSize::Length(length) => BoxSize::Length(length.turned(turn, horizontal)),
            BoxSize::CalcSize(calc) => BoxSize::CalcSize(Arc::new(CalcSize {
                basis: match &calc.basis {
                    CalcSizeBasis::Any => CalcSizeBasis::Any,
                    CalcSizeBasis::Size(size) => CalcSizeBasis::Size(size.turned(turn, horizontal)),
                },
                expression: turn.node(&calc.expression, horizontal),
            })),
        }
    }

    /// Verdadero si hay un porcentaje por medio.
    pub fn has_percentage(&self) -> bool {
        match self {
            BoxSize::Keyword(_) => false,
            BoxSize::Length(length) => length.has_percentage(),
            BoxSize::CalcSize(calc) => {
                calc.expression.any(&|n| matches!(n, Node::Literal(_, Unit::Percent)))
                    || calc.basis().is_some_and(BoxSize::has_percentage)
            }
        }
    }
}

/// Palabras que admite cada propiedad además de las comunes.
#[derive(Clone, Copy, PartialEq)]
enum Allowed {
    /// `auto`.
    Auto,
    /// `auto` y `content`.
    AutoContent,
    /// `none`.
    None,
}

impl Allowed {
    /// Lo que mide un ancla no sirve para `flex-basis`: lo anclado no está en ninguna caja flex.
    fn anchors(self) -> AnchorUse {
        if self == Allowed::AutoContent { AnchorUse::Nothing } else { AnchorUse::Size }
    }
}

impl SpecifiedBoxSize {
    fn parse_with(p: &mut Parser<'_>, cx: &ParseContext, allowed: Allowed) -> Option<Self> {
        if let Some(keyword) = p.attempt(|p| {
            Legacy::<SizeKeyword>::parse(p, cx).filter(|k| match k.get() {
                SizeKeyword::Auto => allowed != Allowed::None,
                SizeKeyword::Content => allowed == Allowed::AutoContent,
                SizeKeyword::None => allowed == Allowed::None,
                _ => true,
            })
        }) {
            return Some(SpecifiedBoxSize::Keyword(keyword));
        }
        if let Some(mut args) = p.function_named("calc-size") {
            let calc = SpecifiedCalcSize::parse(&mut args, cx, allowed)?;
            args.finish()?;
            return Some(SpecifiedBoxSize::CalcSize(Arc::new(calc)));
        }
        LengthPercentage::parse_anchored(p, cx, Range::NON_NEGATIVE, allowed.anchors()).map(SpecifiedBoxSize::Length)
    }
}

impl SpecifiedCalcSize {
    fn parse(p: &mut Parser<'_>, cx: &ParseContext, allowed: Allowed) -> Option<Self> {
        let length = CalcType::of(Quantity::Length);
        let basis = if p.keyword("any") {
            CalcSizeBasis::Any
        } else {
            let size = SpecifiedBoxSize::parse_with(p, cx, allowed)?;
            if size == SpecifiedBoxSize::Keyword(Legacy::Current(SizeKeyword::None)) {
                return None;
            }
            CalcSizeBasis::Size(size)
        };
        p.comma().then_some(())?;
        let size = [("size", Keyword::Size, length)];
        let keywords = if matches!(basis, CalcSizeBasis::Any) { &[][..] } else { &size[..] };
        let (percent, anchors) = (PercentBasis::Resolved(Quantity::Length), allowed.anchors());
        let (expression, ty) = parse_sum_inside(p, &CalcSyntax { percent, keywords, anchors })?;
        (ty == length).then_some(SpecifiedCalcSize { basis, expression })
    }
}

macro_rules! box_sizes {
    ($($(#[$doc:meta])* $Name:ident $allowed:ident;)+) => {
        $(
            $(#[$doc])*
            #[derive(Debug, Clone, PartialEq)]
            pub(crate) struct $Name(pub SpecifiedBoxSize);

            impl Parse for $Name {
                fn parse(p: &mut Parser<'_>, cx: &ParseContext) -> Option<Self> {
                    SpecifiedBoxSize::parse_with(p, cx, Allowed::$allowed).map($Name)
                }
            }

            impl ToCss for $Name {
                fn to_css(&self, w: &mut CssWriter) {
                    self.0.to_css(w);
                }
            }

            impl ToComputed for $Name {
                type Computed = BoxSize;
                fn to_computed(&self, cx: &ComputeContext<'_>) -> BoxSize {
                    self.0.to_computed(cx)
                }
            }
        )+
    };
}

box_sizes! {
    /// `width`, `height`, `min-width` y `min-height` como se escribieron.
    MainSize Auto;
    /// `max-width` y `max-height` como se escribieron.
    MaxSize None;
    /// `flex-basis` como se escribió.
    FlexBasis AutoContent;
}

fn write_calc_size<S: ToCss>(w: &mut CssWriter, basis: &CalcSizeBasis<S>, expression: &Node) {
    w.raw("calc-size(");
    match basis {
        CalcSizeBasis::Any => w.raw("any"),
        CalcSizeBasis::Size(size) => size.to_css(w),
    }
    w.raw(", ");
    expression.write_inner(w);
    w.char(')');
}

impl ToCss for SpecifiedBoxSize {
    fn to_css(&self, w: &mut CssWriter) {
        match self {
            SpecifiedBoxSize::Keyword(keyword) => keyword.to_css(w),
            SpecifiedBoxSize::Length(length) => length.to_css(w),
            SpecifiedBoxSize::CalcSize(calc) => write_calc_size(w, &calc.basis, &calc.expression),
        }
    }
}

impl ToCss for BoxSize {
    fn to_css(&self, w: &mut CssWriter) {
        match self {
            BoxSize::Keyword(keyword) => keyword.to_css(w),
            BoxSize::Length(length) => length.to_css(w),
            BoxSize::CalcSize(calc) => write_calc_size(w, &calc.basis, &calc.expression),
        }
    }
}

impl ToComputed for SpecifiedBoxSize {
    type Computed = BoxSize;
    fn to_computed(&self, cx: &ComputeContext<'_>) -> BoxSize {
        match self {
            SpecifiedBoxSize::Keyword(keyword) => BoxSize::Keyword(keyword.get()),
            SpecifiedBoxSize::Length(length) => BoxSize::Length(length.to_computed(cx)),
            SpecifiedBoxSize::CalcSize(calc) => BoxSize::CalcSize(Arc::new(CalcSize {
                basis: match &calc.basis {
                    CalcSizeBasis::Any => CalcSizeBasis::Any,
                    CalcSizeBasis::Size(size) => CalcSizeBasis::Size(size.to_computed(cx)),
                },
                expression: calc.expression.compute(cx),
            })),
        }
    }
}

impl Magnify for BoxSize {
    fn magnify(&mut self, factor: f32) {
        match self {
            BoxSize::Keyword(_) => {}
            BoxSize::Length(length) => length.magnify(factor),
            BoxSize::CalcSize(calc) => {
                let calc = Arc::make_mut(calc);
                if let CalcSizeBasis::Size(size) = &mut calc.basis {
                    size.magnify(factor);
                }
                calc.expression.magnify(factor);
            }
        }
    }
}

impl Animate for BoxSize {
    fn animate(&self, to: &Self, blend: Blend) -> Option<Self> {
        match (self, to) {
            (BoxSize::Length(a), BoxSize::Length(b)) => {
                a.animate(b, blend).map(|v| BoxSize::Length(v.bounded(Range::NON_NEGATIVE)))
            }
            (BoxSize::Keyword(a), BoxSize::Keyword(b)) if a == b => Some(self.clone()),
            _ => {
                // Dos `calc-size()` de la misma base se interpolan mezclando sus cuentas; una longitud cuenta como `any`.
                let parts = |size: &BoxSize| match size {
                    BoxSize::Keyword(_) => None,
                    BoxSize::Length(length) => Some((CalcSizeBasis::Any, length.to_node())),
                    BoxSize::CalcSize(calc) => Some((calc.basis.clone(), calc.expression.clone())),
                };
                let ((a, from), (b, end)) = (parts(self)?, parts(to)?);
                let basis = match (a, b) {
                    (CalcSizeBasis::Any, other) | (other, CalcSizeBasis::Any) => other,
                    (a, b) => (a == b).then_some(a)?,
                };
                let (own, other) = blend.weights();
                let expression = Node::sum(from.scaled(own), end.scaled(other), false);
                Some(BoxSize::CalcSize(Arc::new(CalcSize { basis, expression })))
            }
        }
    }
}

staged! {
    animated by hand;
    /// Valor de `aspect-ratio`.
    pub struct AspectRatio<S> {
        /// Los elementos con proporción propia, como las imágenes, usan la suya.
        pub auto: bool,
        /// Ancho y alto.
        pub ratio: Option<[S::Number; 2]>,
    }
}

impl Animate for AspectRatio {
    /// En escala logarítmica: a mitad de camino entre `1 / 2` y `2 / 1` está el cuadrado (CSS Values 4 §8.2).
    fn animate(&self, to: &Self, blend: Blend) -> Option<Self> {
        if self.auto != to.auto {
            return None;
        }
        let logarithm = |ratio: &AspectRatio| ratio.value().map(|r| f64::from(r).ln());
        let middle = logarithm(self)?.animate(&logarithm(to)?, blend)?;
        Some(AspectRatio { auto: self.auto, ratio: Some([to_f32(middle.exp()), 1.0]) })
    }
}

impl AspectRatio {
    /// `auto`.
    pub const AUTO: AspectRatio = AspectRatio { auto: true, ratio: None };

    /// Ancho entre alto. `None` si no hay proporción o es degenerada, como `0 / 1`, que cuenta como `auto`.
    pub fn value(&self) -> Option<f32> {
        let [width, height] = self.ratio?;
        Some(width / height).filter(|r| r.is_finite() && *r > 0.0)
    }
}

/// `<ratio>`: un número, o dos separados por `/`.
pub(crate) fn parse_ratio(p: &mut Parser<'_>, cx: &ParseContext) -> Option<[Number; 2]> {
    let width = Number::parse_ranged(p, cx, Range::NON_NEGATIVE)?;
    let height = if p.delim('/') { Number::parse_ranged(p, cx, Range::NON_NEGATIVE)? } else { Number::literal(1.0) };
    Some([width, height])
}

impl Parse for AspectRatio<Specified> {
    fn parse(p: &mut Parser<'_>, cx: &ParseContext) -> Option<Self> {
        let mut auto = p.keyword("auto");
        let ratio = p.attempt(|p| parse_ratio(p, cx));
        if !auto {
            auto = p.keyword("auto");
        }
        (auto || ratio.is_some()).then_some(AspectRatio { auto, ratio })
    }
}

impl<S: Stage> ToCss for AspectRatio<S> {
    fn to_css(&self, w: &mut CssWriter) {
        if self.auto {
            w.word("auto");
        }
        if let Some(ratio) = &self.ratio {
            w.space();
            w.list(ratio, " / ");
        }
    }
}

staged! {
    /// Valor de `contain-intrinsic-width` y `contain-intrinsic-height`.
    pub struct IntrinsicSize<S> {
        /// Recuerda el último tamaño que tuvo de verdad.
        pub auto: bool,
        /// Tamaño que se finge.
        pub length: NoneOr<S::Length>,
    }
}

impl IntrinsicSize {
    /// `none`.
    pub const NONE: IntrinsicSize = IntrinsicSize { auto: false, length: NoneOr::None };
}

impl Parse for IntrinsicSize<Specified> {
    fn parse(p: &mut Parser<'_>, cx: &ParseContext) -> Option<Self> {
        let auto = p.keyword("auto");
        let length = NoneOr::<NonNegative<Length>>::parse(p, cx)?;
        let length = match length {
            NoneOr::None => NoneOr::None,
            NoneOr::Value(NonNegative(length)) => NoneOr::Value(length),
        };
        Some(IntrinsicSize { auto, length })
    }
}

impl<S: Stage> ToCss for IntrinsicSize<S> {
    fn to_css(&self, w: &mut CssWriter) {
        if self.auto {
            w.word("auto");
        }
        w.part(&self.length);
    }
}

/// Valor de `overflow-clip-margin` como se escribió.
#[derive(Debug, Clone, PartialEq)]
pub(crate) struct SpecifiedClipMargin {
    reference: ClipMarginBox,
    length: Length,
}

keywords! {
    /// Caja desde la que se mide `overflow-clip-margin`.
    pub enum ClipMarginBox { ContentBox = "content-box", PaddingBox = "padding-box", BorderBox = "border-box" }
}

/// Valor de `overflow-clip-margin`: cuánto puede asomar el contenido por fuera de una caja.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct ClipMargin {
    /// Caja desde la que se mide.
    pub reference: ClipMarginBox,
    /// Distancia.
    pub length: Px,
}

impl ClipMargin {
    /// Nada por fuera del relleno.
    pub const NONE: ClipMargin = ClipMargin { reference: ClipMarginBox::PaddingBox, length: Px(0.0) };
}

impl Parse for SpecifiedClipMargin {
    fn parse(p: &mut Parser<'_>, cx: &ParseContext) -> Option<Self> {
        let mut reference = ClipMarginBox::parse(p, cx);
        // Si no va detrás de la caja, Chromium no admite ni un cero sin unidad ni una expresión, aunque la norma sí.
        let plain = matches!(p.peek(), Some(Token::Dimension(..)));
        let length = if plain || reference.is_some() { Length::parse(p, cx) } else { None };
        if reference.is_none() {
            reference = ClipMarginBox::parse(p, cx);
        }
        (reference.is_some() || length.is_some()).then(|| SpecifiedClipMargin {
            reference: reference.unwrap_or(ClipMarginBox::PaddingBox),
            length: length.unwrap_or_else(|| Length::px(0.0)),
        })
    }
}

fn write_clip_margin(w: &mut CssWriter, reference: ClipMarginBox, length: &impl ToCss, is_zero: bool) {
    let plain = reference == ClipMarginBox::PaddingBox;
    if !plain {
        reference.to_css(w);
    }
    if plain || !is_zero {
        w.part(length);
    }
}

impl ToCss for SpecifiedClipMargin {
    fn to_css(&self, w: &mut CssWriter) {
        write_clip_margin(w, self.reference, &self.length, self.length == Length::px(0.0));
    }
}

impl ToCss for ClipMargin {
    fn to_css(&self, w: &mut CssWriter) {
        write_clip_margin(w, self.reference, &self.length, self.length == Px(0.0));
    }
}

impl ToComputed for SpecifiedClipMargin {
    type Computed = ClipMargin;
    fn to_computed(&self, cx: &ComputeContext<'_>) -> ClipMargin {
        ClipMargin { reference: self.reference, length: self.length.to_computed(cx).to_layout_unit() }
    }
}

impl Magnify for ClipMargin {
    fn magnify(&mut self, factor: f32) {
        self.length.magnify(factor);
    }
}

impl Animate for ClipMargin {
    fn animate(&self, to: &Self, blend: Blend) -> Option<Self> {
        (self.reference == to.reference).then_some(())?;
        Some(ClipMargin { reference: self.reference, length: self.length.animate(&to.length, blend)? })
    }
}
