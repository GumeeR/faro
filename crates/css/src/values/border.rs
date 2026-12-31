//! Bordes y contornos (CSS Backgrounds 3 §4 y 5, CSS UI 4 §3).

use super::generic::{NonNegative, Pair};
use super::macros::{keywords, staged};
use super::measures::{Bounded, clamp_length, to_f32};
use super::numeric::{Length, LengthPercentage, Number, NumberOrPercentage, Range, Ranged};
use super::shape::{one_to_four, write_sides};
use super::{
    Animate, Blend, Color, CssWriter, Magnify, Parse, Px, Specified, SpecifiedColor, Stage, SystemColor, ToComputed,
    ToCss,
};
use crate::context::{ComputeContext, ParseContext};
use crate::syntax::Parser;

keywords! {
    /// `border-style`. El orden es el de prioridad al fundir bordes de una tabla.
    pub enum BorderStyle {
        None = "none",
        Hidden = "hidden",
        Inset = "inset",
        Groove = "groove",
        Outset = "outset",
        Ridge = "ridge",
        Dotted = "dotted",
        Dashed = "dashed",
        Solid = "solid",
        Double = "double",
    }
}

impl BorderStyle {
    /// No hay borde, y su grosor cuenta como cero.
    pub const fn is_none(self) -> bool {
        matches!(self, BorderStyle::None | BorderStyle::Hidden)
    }
}

keywords! {
    /// `outline-style`.
    pub enum OutlineStyle {
        None = "none",
        Auto = "auto",
        Inset = "inset",
        Groove = "groove",
        Outset = "outset",
        Ridge = "ridge",
        Dotted = "dotted",
        Dashed = "dashed",
        Solid = "solid",
        Double = "double",
    }
}

/// `outline-color` como se escribió. Es el único sitio donde una página puede usar el color del anillo de foco.
#[derive(Debug, Clone, PartialEq)]
pub(crate) struct OutlineColor(SpecifiedColor);

impl Parse for OutlineColor {
    fn parse(p: &mut Parser<'_>, cx: &ParseContext) -> Option<Self> {
        let ring = SystemColor::WebkitFocusRingColor;
        if p.keyword(ring.name()) {
            return Some(OutlineColor(SpecifiedColor::System(ring)));
        }
        SpecifiedColor::parse(p, cx).map(OutlineColor)
    }
}

impl ToCss for OutlineColor {
    fn to_css(&self, w: &mut CssWriter) {
        self.0.to_css(w);
    }
}

impl ToComputed for OutlineColor {
    type Computed = Color;
    fn to_computed(&self, cx: &ComputeContext<'_>) -> Color {
        self.0.to_computed(cx)
    }
}

/// Grosor de una línea como se escribió.
#[derive(Debug, Clone, PartialEq)]
pub(crate) enum LineWidth {
    Thin,
    Medium,
    Thick,
    Length(Length),
}

impl LineWidth {
    fn px(&self, cx: &ComputeContext<'_>) -> f32 {
        match self {
            LineWidth::Thin => 1.0,
            LineWidth::Medium => 3.0,
            LineWidth::Thick => 5.0,
            LineWidth::Length(length) => length.to_computed(cx).0,
        }
    }
}

impl Parse for LineWidth {
    fn parse(p: &mut Parser<'_>, cx: &ParseContext) -> Option<Self> {
        for (word, width) in [("thin", LineWidth::Thin), ("medium", LineWidth::Medium), ("thick", LineWidth::Thick)] {
            if p.keyword(word) {
                return Some(width);
            }
        }
        NonNegative::<Length>::parse(p, cx).map(|v| LineWidth::Length(v.0))
    }
}

impl ToCss for LineWidth {
    fn to_css(&self, w: &mut CssWriter) {
        match self {
            LineWidth::Thin => w.raw("thin"),
            LineWidth::Medium => w.raw("medium"),
            LineWidth::Thick => w.raw("thick"),
            LineWidth::Length(length) => length.to_css(w),
        }
    }
}

impl ToComputed for LineWidth {
    type Computed = Px;
    /// Se redondea hacia abajo a píxeles del dispositivo, pero lo que no es cero mide al menos uno.
    fn to_computed(&self, cx: &ComputeContext<'_>) -> Px {
        LineWidth::limit(Px(self.px(cx)), cx)
    }

    fn limit(value: Px, cx: &ComputeContext<'_>) -> Px {
        value.bounded(Range::NON_NEGATIVE).snapped(cx.device_pixel_ratio)
    }
}

/// Separación del contorno, que se redondea como su grosor y puede ser negativa.
#[derive(Debug, Clone, PartialEq)]
pub(crate) struct OutlineGap(Length);

impl Parse for OutlineGap {
    fn parse(p: &mut Parser<'_>, cx: &ParseContext) -> Option<Self> {
        Length::parse(p, cx).map(OutlineGap)
    }
}

impl ToCss for OutlineGap {
    fn to_css(&self, w: &mut CssWriter) {
        self.0.to_css(w);
    }
}

impl ToComputed for OutlineGap {
    type Computed = Px;
    fn to_computed(&self, cx: &ComputeContext<'_>) -> Px {
        OutlineGap::limit(self.0.to_computed(cx), cx)
    }

    fn limit(value: Px, cx: &ComputeContext<'_>) -> Px {
        value.snapped(cx.device_pixel_ratio)
    }
}

/// Espacio entre celdas en un eje: `border-spacing`.
#[derive(Debug, Clone, PartialEq)]
pub(crate) struct CellGap(NonNegative<Length>);

impl Parse for CellGap {
    fn parse(p: &mut Parser<'_>, cx: &ParseContext) -> Option<Self> {
        NonNegative::parse(p, cx).map(CellGap)
    }
}

impl ToCss for CellGap {
    fn to_css(&self, w: &mut CssWriter) {
        self.0.to_css(w);
    }
}

impl ToComputed for CellGap {
    type Computed = Px;
    fn to_computed(&self, cx: &ComputeContext<'_>) -> Px {
        self.0.to_computed(cx).to_layout_unit()
    }

    fn limit(value: Px, cx: &ComputeContext<'_>) -> Px {
        NonNegative::<Length>::limit(value, cx).to_layout_unit()
    }
}

/// `-webkit-text-stroke-width` como se escribió. No se redondea: las letras se trazan con su grosor exacto.
#[derive(Debug, Clone, PartialEq)]
pub(crate) struct TextStrokeWidth(LineWidth);

impl Parse for TextStrokeWidth {
    fn parse(p: &mut Parser<'_>, cx: &ParseContext) -> Option<Self> {
        LineWidth::parse(p, cx).map(TextStrokeWidth)
    }
}

impl ToCss for TextStrokeWidth {
    fn to_css(&self, w: &mut CssWriter) {
        self.0.to_css(w);
    }
}

impl ToComputed for TextStrokeWidth {
    type Computed = Px;
    /// `thin`, `medium` y `thick` son 1, 3 y 5 cuarentaiochoavos del tamaño de letra.
    fn to_computed(&self, cx: &ComputeContext<'_>) -> Px {
        let px = self.0.px(cx);
        Px(if matches!(self.0, LineWidth::Length(_)) { px } else { px * cx.font.size / 48.0 })
    }
}

keywords! {
    /// Cómo se rellena un lado con un trozo de imagen.
    pub enum BorderImageFill { Stretch = "stretch", Repeat = "repeat", Round = "round", Space = "space" }
}

/// Valor de `border-image-repeat`: horizontal y vertical.
pub type BorderImageRepeat = Pair<BorderImageFill>;

/// Un valor por lado, que se escribe con los que hagan falta.
#[derive(Debug, Clone, PartialEq)]
pub struct FourSides<T>(pub [T; 4]);

impl<T: Clone> FourSides<T> {
    /// El mismo en los cuatro.
    pub fn all(value: T) -> FourSides<T> {
        FourSides(std::array::from_fn(|_| value.clone()))
    }
}

impl<T: Parse + Clone> Parse for FourSides<T> {
    fn parse(p: &mut Parser<'_>, cx: &ParseContext) -> Option<Self> {
        one_to_four(p, |p| T::parse(p, cx)).map(FourSides)
    }
}

impl<T: ToCss + PartialEq> ToCss for FourSides<T> {
    fn to_css(&self, w: &mut CssWriter) {
        write_sides(w, self.0.each_ref());
    }
}

impl<T: ToComputed> ToComputed for FourSides<T> {
    type Computed = FourSides<T::Computed>;
    fn to_computed(&self, cx: &ComputeContext<'_>) -> Self::Computed {
        FourSides(self.0.to_computed(cx))
    }

    fn limit(value: Self::Computed, cx: &ComputeContext<'_>) -> Self::Computed {
        FourSides(<[T; 4]>::limit(value.0, cx))
    }
}

impl<T: Magnify> Magnify for FourSides<T> {
    fn magnify(&mut self, factor: f32) {
        self.0.magnify(factor);
    }
}

impl<T: Animate> Animate for FourSides<T> {
    fn animate(&self, to: &Self, blend: Blend) -> Option<Self> {
        self.0.animate(&to.0, blend).map(FourSides)
    }
}

staged! {
    /// Valor de `border-image-width` en un lado.
    pub enum BorderImageWidth<S> {
        /// El tamaño natural del trozo.
        Auto,
        /// Múltiplo del grosor del borde.
        Number(factor: S::Number),
        /// Medida; los porcentajes son de la caja de la imagen.
        Length(length: S::LengthPercentage),
    }
}

impl Ranged for BorderImageWidth<Specified> {
    fn parse_ranged(p: &mut Parser<'_>, cx: &ParseContext, range: Range) -> Option<Self> {
        if p.keyword("auto") {
            return Some(BorderImageWidth::Auto);
        }
        Number::parse_ranged(p, cx, range)
            .map(BorderImageWidth::Number)
            .or_else(|| LengthPercentage::parse_ranged(p, cx, range).map(BorderImageWidth::Length))
    }
}

impl Bounded for BorderImageWidth {
    fn bounded(self, range: Range) -> Self {
        match self {
            BorderImageWidth::Auto => BorderImageWidth::Auto,
            BorderImageWidth::Number(factor) => BorderImageWidth::Number(factor.bounded(range)),
            BorderImageWidth::Length(length) => BorderImageWidth::Length(length.bounded(range)),
        }
    }
}

impl<S: Stage> ToCss for BorderImageWidth<S> {
    fn to_css(&self, w: &mut CssWriter) {
        match self {
            BorderImageWidth::Auto => w.raw("auto"),
            BorderImageWidth::Number(factor) => factor.to_css(w),
            BorderImageWidth::Length(length) => length.to_css(w),
        }
    }
}

staged! {
    /// Valor de `border-image-outset` en un lado.
    pub enum BorderImageOutset<S> {
        /// Múltiplo del grosor del borde.
        Number(factor: S::Number),
        /// Medida fija.
        Length(length: S::Length),
    }
}

impl Ranged for BorderImageOutset<Specified> {
    fn parse_ranged(p: &mut Parser<'_>, cx: &ParseContext, range: Range) -> Option<Self> {
        Number::parse_ranged(p, cx, range)
            .map(BorderImageOutset::Number)
            .or_else(|| Length::parse_ranged(p, cx, range).map(BorderImageOutset::Length))
    }
}

impl Bounded for BorderImageOutset {
    fn bounded(self, range: Range) -> Self {
        match self {
            BorderImageOutset::Number(factor) => BorderImageOutset::Number(factor.bounded(range)),
            BorderImageOutset::Length(length) => BorderImageOutset::Length(length.bounded(range)),
        }
    }
}

impl<S: Stage> ToCss for BorderImageOutset<S> {
    fn to_css(&self, w: &mut CssWriter) {
        match self {
            BorderImageOutset::Number(factor) => factor.to_css(w),
            BorderImageOutset::Length(length) => length.to_css(w),
        }
    }
}

/// Número, o porcentaje que no se convierte en él: `border-image-slice` los distingue.
#[derive(Debug, Clone, PartialEq)]
pub(crate) struct SpecifiedSlice(NumberOrPercentage);

/// Corte de `border-image-slice` en un lado.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum SliceEdge {
    /// Píxeles de la imagen.
    Number(f32),
    /// Porcentaje de la imagen.
    Percentage(f32),
}

impl SliceEdge {
    /// Píxeles de la imagen, que mide `length` en ese eje.
    pub fn resolve(self, length: f32) -> f32 {
        match self {
            SliceEdge::Number(px) => px,
            SliceEdge::Percentage(percentage) => clamp_length(f64::from(length) * f64::from(percentage) / 100.0),
        }
    }
}

impl Parse for SpecifiedSlice {
    fn parse(p: &mut Parser<'_>, cx: &ParseContext) -> Option<Self> {
        NonNegative::<NumberOrPercentage>::parse(p, cx).map(|v| SpecifiedSlice(v.0))
    }
}

impl ToCss for SpecifiedSlice {
    fn to_css(&self, w: &mut CssWriter) {
        self.0.to_css(w);
    }
}

impl ToCss for SliceEdge {
    fn to_css(&self, w: &mut CssWriter) {
        match self {
            SliceEdge::Number(px) => px.to_css(w),
            SliceEdge::Percentage(percentage) => {
                percentage.to_css(w);
                w.char('%');
            }
        }
    }
}

impl ToComputed for SpecifiedSlice {
    type Computed = SliceEdge;
    fn to_computed(&self, cx: &ComputeContext<'_>) -> SliceEdge {
        let value = self.0.to_computed(cx);
        if self.0.is_percentage() {
            SliceEdge::Percentage(to_f32(f64::from(value) * 100.0))
        } else {
            // La imagen se corta por píxeles enteros.
            SliceEdge::Number(value.round())
        }
    }

    fn limit(value: SliceEdge, _: &ComputeContext<'_>) -> SliceEdge {
        match value {
            SliceEdge::Number(px) => SliceEdge::Number(px.max(0.0)),
            SliceEdge::Percentage(percentage) => SliceEdge::Percentage(percentage.max(0.0)),
        }
    }
}

impl Animate for SliceEdge {
    fn animate(&self, to: &Self, blend: Blend) -> Option<Self> {
        match (self, to) {
            (SliceEdge::Number(a), SliceEdge::Number(b)) => a.animate(b, blend).map(SliceEdge::Number),
            (SliceEdge::Percentage(a), SliceEdge::Percentage(b)) => a.animate(b, blend).map(SliceEdge::Percentage),
            _ => None,
        }
    }
}

/// Valor de `border-image-slice`.
#[derive(Debug, Clone, PartialEq)]
pub struct BorderImageSlice<E = SliceEdge> {
    /// Cortes de cada lado.
    pub edges: FourSides<E>,
    /// El trozo del centro también se pinta.
    pub fill: bool,
}

impl BorderImageSlice {
    /// `100%`.
    pub(crate) const INITIAL: BorderImageSlice =
        BorderImageSlice { edges: FourSides([SliceEdge::Percentage(100.0); 4]), fill: false };
}

impl Parse for BorderImageSlice<SpecifiedSlice> {
    fn parse(p: &mut Parser<'_>, cx: &ParseContext) -> Option<Self> {
        let mut fill = p.keyword("fill");
        let edges = FourSides::parse(p, cx)?;
        if !fill {
            fill = p.keyword("fill");
        }
        // `-webkit-border-image` siempre pintaba el centro.
        Some(BorderImageSlice { edges, fill: fill || cx.prefixed })
    }
}

impl<E: ToCss + PartialEq> ToCss for BorderImageSlice<E> {
    fn to_css(&self, w: &mut CssWriter) {
        self.edges.to_css(w);
        if self.fill {
            w.word("fill");
        }
    }
}

impl ToComputed for BorderImageSlice<SpecifiedSlice> {
    type Computed = BorderImageSlice;
    fn to_computed(&self, cx: &ComputeContext<'_>) -> BorderImageSlice {
        BorderImageSlice { edges: self.edges.to_computed(cx), fill: self.fill }
    }

    fn limit(value: BorderImageSlice, cx: &ComputeContext<'_>) -> BorderImageSlice {
        BorderImageSlice { edges: FourSides::<SpecifiedSlice>::limit(value.edges, cx), fill: value.fill }
    }
}

/// Los cortes son píxeles de la imagen, y esa no cambia.
impl Magnify for BorderImageSlice {}

impl Animate for BorderImageSlice {
    fn animate(&self, to: &Self, blend: Blend) -> Option<Self> {
        (self.fill == to.fill).then_some(())?;
        Some(BorderImageSlice { edges: self.edges.animate(&to.edges, blend)?, fill: self.fill })
    }
}
