//! Propiedades de SVG (SVG 2 §11 a §13).

use std::sync::Arc;

use super::macros::{keywords, plain, staged};
use super::measures::Bounded;
use super::numeric::{LengthPercentage, Range, Ranged};
use super::{
    Animate, Blend, CssWriter, LengthOrPercentage, Magnify, Parse, Specified, SpecifiedColor, Stage, ToComputed, ToCss,
};
use crate::context::{ComputeContext, ParseContext};
use crate::syntax::Parser;
use crate::values::url::SpecifiedUrl;

keywords! {
    /// Regla para decidir qué está dentro de un trazado.
    pub enum FillRuleKeyword { Nonzero = "nonzero", Evenodd = "evenodd" }
}

keywords! {
    /// `stroke-linecap`.
    pub enum LineCap { Butt = "butt", Round = "round", Square = "square" }
}

keywords! {
    /// `stroke-linejoin`.
    pub enum LineJoin { Miter = "miter", Round = "round", Bevel = "bevel" }
}

keywords! {
    /// `text-anchor`.
    pub enum TextAnchor { Start = "start", Middle = "middle", End = "end" }
}

keywords! {
    /// `color-interpolation` y `color-interpolation-filters`.
    pub enum ColorInterpolation { Auto = "auto", Srgb = "srgb", LinearRgb = "linearrgb" }
}

keywords! {
    /// `shape-rendering`.
    pub enum ShapeRendering {
        Auto = "auto",
        OptimizeSpeed = "optimizespeed",
        CrispEdges = "crispedges",
        GeometricPrecision = "geometricprecision",
    }
}

keywords! {
    /// `color-rendering`.
    pub enum ColorRendering { Auto = "auto", OptimizeSpeed = "optimizespeed", OptimizeQuality = "optimizequality" }
}

keywords! {
    /// `vector-effect`.
    pub enum VectorEffect { None = "none", NonScalingStroke = "non-scaling-stroke" }
}

keywords! {
    /// `mask-type`.
    pub enum MaskType { Luminance = "luminance", Alpha = "alpha" }
}

keywords! {
    /// `dominant-baseline`.
    pub enum DominantBaseline {
        Auto = "auto",
        UseScript = "use-script",
        NoChange = "no-change",
        ResetSize = "reset-size",
        Ideographic = "ideographic",
        Alphabetic = "alphabetic",
        Hanging = "hanging",
        Mathematical = "mathematical",
        Central = "central",
        Middle = "middle",
        TextAfterEdge = "text-after-edge",
        TextBeforeEdge = "text-before-edge",
    }
}

keywords! {
    /// `alignment-baseline`.
    pub enum AlignmentBaseline {
        Auto = "auto",
        Baseline = "baseline",
        Alphabetic = "alphabetic",
        Ideographic = "ideographic",
        Middle = "middle",
        Central = "central",
        Mathematical = "mathematical",
        Hanging = "hanging",
        BeforeEdge = "before-edge",
        TextBeforeEdge = "text-before-edge",
        AfterEdge = "after-edge",
        TextAfterEdge = "text-after-edge",
    }
}

staged! {
    /// Con qué se rellena o se traza una figura.
    pub enum Paint<S> {
        /// Con nada.
        None,
        /// Un color.
        Color(color: S::Color),
        /// Un degradado o un patrón, y con qué seguir si no existe.
        Server(url: S::Url, fallback: Option<Box<Paint<S>>>),
        /// El relleno de la figura que usa el marcador.
        ContextFill,
        /// Su trazo.
        ContextStroke,
    }
}

impl Parse for Paint<Specified> {
    fn parse(p: &mut Parser<'_>, cx: &ParseContext) -> Option<Self> {
        for (word, paint) in
            [("none", Paint::None), ("context-fill", Paint::ContextFill), ("context-stroke", Paint::ContextStroke)]
        {
            if p.keyword(word) {
                return Some(paint);
            }
        }
        if let Some(url) = SpecifiedUrl::parse(p, cx) {
            let fallback =
                if p.keyword("none") { Some(Paint::None) } else { SpecifiedColor::parse(p, cx).map(Paint::Color) };
            return Some(Paint::Server(url, fallback.map(Box::new)));
        }
        SpecifiedColor::parse(p, cx).map(Paint::Color)
    }
}

impl<S: Stage> ToCss for Paint<S> {
    fn to_css(&self, w: &mut CssWriter) {
        match self {
            Paint::None => w.raw("none"),
            Paint::Color(color) => color.to_css(w),
            Paint::Server(url, fallback) => {
                url.to_css(w);
                if let Some(fallback) = fallback {
                    w.char(' ');
                    fallback.to_css(w);
                }
            }
            Paint::ContextFill => w.raw("context-fill"),
            Paint::ContextStroke => w.raw("context-stroke"),
        }
    }
}

/// Longitud de SVG como se escribió: los números sueltos son unidades de usuario, y así se vuelven a escribir.
#[derive(Debug, Clone, PartialEq)]
pub(crate) struct SvgLength(LengthPercentage);

impl Ranged for SvgLength {
    fn parse_ranged(p: &mut Parser<'_>, _: &ParseContext, range: Range) -> Option<Self> {
        LengthPercentage::parse_svg(p, range).map(SvgLength)
    }
}

impl Parse for SvgLength {
    fn parse(p: &mut Parser<'_>, cx: &ParseContext) -> Option<Self> {
        SvgLength::parse_ranged(p, cx, Range::ALL)
    }
}

impl ToCss for SvgLength {
    fn to_css(&self, w: &mut CssWriter) {
        self.0.to_css(w);
    }
}

/// Coordenada de una figura (`cx`, `r`, `x`…). Se distingue de las medidas del trazo en que un cero suelto se lee `0px`.
#[derive(Debug, Clone, PartialEq)]
pub(crate) struct SvgCoordinate(SvgLength);

impl Ranged for SvgCoordinate {
    fn parse_ranged(p: &mut Parser<'_>, _: &ParseContext, range: Range) -> Option<Self> {
        let length = LengthPercentage::parse_in(p, range).or_else(|| LengthPercentage::parse_svg(p, range))?;
        Some(SvgCoordinate(SvgLength(length)))
    }
}

impl Parse for SvgCoordinate {
    fn parse(p: &mut Parser<'_>, cx: &ParseContext) -> Option<Self> {
        SvgCoordinate::parse_ranged(p, cx, Range::ALL)
    }
}

impl ToCss for SvgCoordinate {
    fn to_css(&self, w: &mut CssWriter) {
        self.0.to_css(w);
    }
}

impl ToComputed for SvgCoordinate {
    type Computed = LengthOrPercentage;
    fn to_computed(&self, cx: &ComputeContext<'_>) -> LengthOrPercentage {
        self.0.to_computed(cx)
    }
}

impl ToComputed for SvgLength {
    type Computed = LengthOrPercentage;
    fn to_computed(&self, cx: &ComputeContext<'_>) -> LengthOrPercentage {
        self.0.to_computed(cx)
    }
}

/// `stroke-dasharray` como se escribió.
#[derive(Debug, Clone, PartialEq)]
pub(crate) struct SpecifiedDashArray(Vec<SvgLength>);

/// Valor de `stroke-dasharray`: raya, hueco, raya… Vacío es `none`.
#[derive(Debug, Clone, PartialEq)]
pub struct DashArray(pub Arc<[LengthOrPercentage]>);

impl DashArray {
    /// Trazo continuo.
    pub fn none() -> DashArray {
        DashArray(Arc::new([]))
    }
}

impl Parse for SpecifiedDashArray {
    fn parse(p: &mut Parser<'_>, cx: &ParseContext) -> Option<Self> {
        if p.keyword("none") {
            return Some(SpecifiedDashArray(Vec::new()));
        }
        // Separados por espacios o por comas, sin orden ni concierto.
        let mut dashes = vec![SvgLength::parse_ranged(p, cx, Range::NON_NEGATIVE)?];
        while !p.is_done() {
            p.comma();
            dashes.push(SvgLength::parse_ranged(p, cx, Range::NON_NEGATIVE)?);
        }
        Some(SpecifiedDashArray(dashes))
    }
}

impl ToCss for SpecifiedDashArray {
    fn to_css(&self, w: &mut CssWriter) {
        if self.0.is_empty() { w.raw("none") } else { w.list(&self.0, ", ") }
    }
}

impl ToCss for DashArray {
    fn to_css(&self, w: &mut CssWriter) {
        if self.0.is_empty() { w.raw("none") } else { w.list(self.0.iter(), ", ") }
    }
}

impl ToComputed for SpecifiedDashArray {
    type Computed = DashArray;
    fn to_computed(&self, cx: &ComputeContext<'_>) -> DashArray {
        DashArray(self.0.iter().map(|d| d.to_computed(cx)).collect())
    }

    fn limit(value: DashArray, _: &ComputeContext<'_>) -> DashArray {
        DashArray(value.0.iter().map(|d| d.clone().bounded(Range::NON_NEGATIVE)).collect())
    }
}

impl Magnify for DashArray {
    fn magnify(&mut self, factor: f32) {
        std::sync::Arc::make_mut(&mut self.0).iter_mut().for_each(|dash| dash.magnify(factor));
    }
}

impl Animate for DashArray {
    /// Las dos listas se repiten hasta que midan lo mismo.
    fn animate(&self, to: &Self, blend: Blend) -> Option<Self> {
        if self.0.is_empty() || to.0.is_empty() {
            return (self == to).then(|| self.clone());
        }
        let layers = |dashes: &DashArray| super::Layers::from(dashes.0.to_vec());
        layers(self).animate(&layers(to), blend).map(|list| DashArray(list.to_vec().into()))
    }
}

keywords! {
    /// Lo que se pinta de una figura.
    pub enum PaintLayer { Fill = "fill", Stroke = "stroke", Markers = "markers" }
}

/// Valor de `paint-order` cuando no es `normal`: siempre los tres, de abajo arriba.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct PaintOrder(pub [PaintLayer; 3]);

impl PaintOrder {
    /// El de siempre, que es lo que significa `normal`.
    pub const NORMAL: PaintOrder = PaintOrder([PaintLayer::Fill, PaintLayer::Stroke, PaintLayer::Markers]);
}

impl Parse for PaintOrder {
    fn parse(p: &mut Parser<'_>, cx: &ParseContext) -> Option<Self> {
        let mut order = Vec::with_capacity(3);
        while let Some(layer) = p.attempt(|p| PaintLayer::parse(p, cx).filter(|l| !order.contains(l))) {
            order.push(layer);
        }
        if order.is_empty() {
            return None;
        }
        // Las que no se nombran van detrás, en el orden de siempre.
        for layer in PaintOrder::NORMAL.0 {
            if !order.contains(&layer) {
                order.push(layer);
            }
        }
        order.try_into().ok().map(PaintOrder)
    }
}

impl ToCss for PaintOrder {
    fn to_css(&self, w: &mut CssWriter) {
        // Solo se escribe lo que hace falta para deducir el resto.
        let [first, second, _] = self.0;
        let implied = PaintOrder::NORMAL.0.into_iter().find(|l| *l != first);
        first.to_css(w);
        if implied != Some(second) {
            w.part(&second);
        }
    }
}

plain! { PaintOrder }

/// Valor de `baseline-shift`.
#[derive(Debug, Clone, PartialEq)]
pub enum BaselineShift {
    /// `sub`.
    Sub,
    /// `super`.
    Super,
    /// Cuánto sube.
    Length(LengthOrPercentage),
}

/// `baseline-shift` como se escribió. `baseline` se calcula como cero.
#[derive(Debug, Clone, PartialEq)]
pub(crate) enum SpecifiedBaselineShift {
    Baseline,
    Sub,
    Super,
    Length(SvgLength),
}

impl Parse for SpecifiedBaselineShift {
    fn parse(p: &mut Parser<'_>, cx: &ParseContext) -> Option<Self> {
        if p.keyword("baseline") {
            return Some(SpecifiedBaselineShift::Baseline);
        }
        if p.keyword("sub") {
            return Some(SpecifiedBaselineShift::Sub);
        }
        if p.keyword("super") {
            return Some(SpecifiedBaselineShift::Super);
        }
        SvgLength::parse(p, cx).map(SpecifiedBaselineShift::Length)
    }
}

impl ToCss for SpecifiedBaselineShift {
    fn to_css(&self, w: &mut CssWriter) {
        match self {
            SpecifiedBaselineShift::Baseline => w.raw("baseline"),
            SpecifiedBaselineShift::Sub => w.raw("sub"),
            SpecifiedBaselineShift::Super => w.raw("super"),
            SpecifiedBaselineShift::Length(length) => length.to_css(w),
        }
    }
}

impl ToCss for BaselineShift {
    fn to_css(&self, w: &mut CssWriter) {
        match self {
            BaselineShift::Sub => w.raw("sub"),
            BaselineShift::Super => w.raw("super"),
            BaselineShift::Length(length) => length.to_css(w),
        }
    }
}

impl ToComputed for SpecifiedBaselineShift {
    type Computed = BaselineShift;
    fn to_computed(&self, cx: &ComputeContext<'_>) -> BaselineShift {
        match self {
            SpecifiedBaselineShift::Baseline => BaselineShift::Length(LengthOrPercentage::ZERO),
            SpecifiedBaselineShift::Sub => BaselineShift::Sub,
            SpecifiedBaselineShift::Super => BaselineShift::Super,
            SpecifiedBaselineShift::Length(length) => BaselineShift::Length(length.to_computed(cx)),
        }
    }
}

impl Magnify for BaselineShift {
    fn magnify(&mut self, factor: f32) {
        if let BaselineShift::Length(length) = self {
            length.magnify(factor);
        }
    }
}

impl Animate for BaselineShift {
    fn animate(&self, to: &Self, blend: Blend) -> Option<Self> {
        match (self, to) {
            (BaselineShift::Length(a), BaselineShift::Length(b)) => a.animate(b, blend).map(BaselineShift::Length),
            _ => (self == to).then(|| self.clone()),
        }
    }
}
