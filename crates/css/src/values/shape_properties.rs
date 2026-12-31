//! Las propiedades que llevan una forma: `clip-path`, `shape-outside` y la `d` de SVG.

use super::macros::keywords;
use super::path_data::PathData;
use super::shape::{BasicShape, SpecifiedShape};
use super::url::{SpecifiedUrl, Url};
use super::{Animate, Blend, CssWriter, Image, Magnify, Parse, Specified, ToComputed, ToCss};
use crate::context::{ComputeContext, ParseContext};
use crate::syntax::{Parser, Token};

keywords! {
    /// Caja de un elemento a la que se refiere una forma.
    pub enum GeometryBox {
        BorderBox = "border-box",
        PaddingBox = "padding-box",
        ContentBox = "content-box",
        MarginBox = "margin-box",
        FillBox = "fill-box",
        StrokeBox = "stroke-box",
        ViewBox = "view-box",
    }
}

/// Valor de `clip-path` como se escribió.
#[derive(Debug, Clone, PartialEq)]
pub(crate) enum SpecifiedClipPath {
    None,
    Url(SpecifiedUrl),
    Shape(Option<Box<SpecifiedShape>>, GeometryBox),
}

/// Valor de `clip-path`.
#[derive(Debug, Clone, PartialEq)]
pub enum ClipPath {
    /// Sin recorte.
    None,
    /// Un `<clipPath>` de SVG.
    Url(Url),
    /// Una forma sobre una caja, o la caja sola con sus esquinas redondeadas.
    Shape(Option<Box<BasicShape>>, GeometryBox),
}

/// Lee una forma y una caja en cualquier orden, pudiendo faltar una de las dos.
fn shape_and_box(p: &mut Parser<'_>, cx: &ParseContext) -> Option<(Option<SpecifiedShape>, Option<GeometryBox>)> {
    let mut reference = GeometryBox::parse(p, cx);
    let shape = SpecifiedShape::parse(p, cx);
    if reference.is_none() {
        reference = GeometryBox::parse(p, cx);
    }
    (shape.is_some() || reference.is_some()).then_some((shape, reference))
}

impl Parse for SpecifiedClipPath {
    fn parse(p: &mut Parser<'_>, cx: &ParseContext) -> Option<Self> {
        if p.keyword("none") {
            return Some(SpecifiedClipPath::None);
        }
        if let Some(url) = SpecifiedUrl::parse(p, cx) {
            return Some(SpecifiedClipPath::Url(url));
        }
        let (shape, reference) = shape_and_box(p, cx)?;
        Some(SpecifiedClipPath::Shape(shape.map(Box::new), reference.unwrap_or(GeometryBox::BorderBox)))
    }
}

fn write_shape(w: &mut CssWriter, shape: Option<&impl ToCss>, reference: GeometryBox, default: GeometryBox) {
    if let Some(shape) = shape {
        shape.to_css(w);
    }
    if shape.is_none() || reference != default {
        w.part(&reference);
    }
}

impl ToCss for SpecifiedClipPath {
    fn to_css(&self, w: &mut CssWriter) {
        match self {
            SpecifiedClipPath::None => w.raw("none"),
            SpecifiedClipPath::Url(url) => url.to_css(w),
            SpecifiedClipPath::Shape(shape, reference) => {
                write_shape(w, shape.as_ref(), *reference, GeometryBox::BorderBox);
            }
        }
    }
}

impl ToCss for ClipPath {
    fn to_css(&self, w: &mut CssWriter) {
        match self {
            ClipPath::None => w.raw("none"),
            ClipPath::Url(url) => url.to_css(w),
            ClipPath::Shape(shape, reference) => write_shape(w, shape.as_ref(), *reference, GeometryBox::BorderBox),
        }
    }
}

impl ToComputed for SpecifiedClipPath {
    type Computed = ClipPath;
    fn to_computed(&self, cx: &ComputeContext<'_>) -> ClipPath {
        match self {
            SpecifiedClipPath::None => ClipPath::None,
            SpecifiedClipPath::Url(url) => ClipPath::Url(url.computed()),
            SpecifiedClipPath::Shape(shape, reference) => ClipPath::Shape(shape.to_computed(cx), *reference),
        }
    }
}

impl Magnify for ClipPath {
    fn magnify(&mut self, factor: f32) {
        if let ClipPath::Shape(shape, _) = self {
            shape.magnify(factor);
        }
    }
}

impl Animate for ClipPath {
    fn animate(&self, to: &ClipPath, blend: Blend) -> Option<ClipPath> {
        match (self, to) {
            (ClipPath::Shape(Some(a), ra), ClipPath::Shape(Some(b), rb)) if ra == rb => {
                a.animate(b, blend).map(|shape| ClipPath::Shape(Some(shape), *ra))
            }
            _ => (self == to).then(|| self.clone()),
        }
    }
}

/// Valor de `shape-outside` como se escribió.
#[derive(Debug, Clone, PartialEq)]
pub(crate) enum SpecifiedShapeOutside {
    None,
    Image(Image<Specified>),
    Shape(Option<Box<SpecifiedShape>>, GeometryBox),
}

/// Valor de `shape-outside`.
#[derive(Debug, Clone, PartialEq)]
pub enum ShapeOutside {
    /// El texto rodea la caja de márgenes.
    None,
    /// Rodea la parte opaca de una imagen.
    Image(Image),
    /// Rodea una forma sobre una caja.
    Shape(Option<Box<BasicShape>>, GeometryBox),
}

impl Parse for SpecifiedShapeOutside {
    fn parse(p: &mut Parser<'_>, cx: &ParseContext) -> Option<Self> {
        if p.keyword("none") {
            return Some(SpecifiedShapeOutside::None);
        }
        // `url()` es una función que no nombra ninguna forma, así que el orden no importa.
        if let Some((shape, reference)) = p.attempt(|p| shape_and_box(p, cx)) {
            use GeometryBox::{FillBox, StrokeBox, ViewBox};
            if matches!(reference, Some(FillBox | StrokeBox | ViewBox)) {
                return None;
            }
            return Some(SpecifiedShapeOutside::Shape(
                shape.map(Box::new),
                reference.unwrap_or(GeometryBox::MarginBox),
            ));
        }
        matches!(p.peek(), Some(Token::Function(_) | Token::Url(_))).then_some(())?;
        Image::parse(p, cx).map(SpecifiedShapeOutside::Image)
    }
}

impl ToCss for SpecifiedShapeOutside {
    fn to_css(&self, w: &mut CssWriter) {
        match self {
            SpecifiedShapeOutside::None => w.raw("none"),
            SpecifiedShapeOutside::Image(image) => image.to_css(w),
            SpecifiedShapeOutside::Shape(shape, reference) => {
                write_shape(w, shape.as_ref(), *reference, GeometryBox::MarginBox);
            }
        }
    }
}

impl ToCss for ShapeOutside {
    fn to_css(&self, w: &mut CssWriter) {
        match self {
            ShapeOutside::None => w.raw("none"),
            ShapeOutside::Image(image) => image.to_css(w),
            ShapeOutside::Shape(shape, reference) => write_shape(w, shape.as_ref(), *reference, GeometryBox::MarginBox),
        }
    }
}

impl ToComputed for SpecifiedShapeOutside {
    type Computed = ShapeOutside;
    fn to_computed(&self, cx: &ComputeContext<'_>) -> ShapeOutside {
        match self {
            SpecifiedShapeOutside::None => ShapeOutside::None,
            SpecifiedShapeOutside::Image(image) => ShapeOutside::Image(image.to_computed(cx)),
            SpecifiedShapeOutside::Shape(shape, reference) => ShapeOutside::Shape(shape.to_computed(cx), *reference),
        }
    }
}

impl Magnify for ShapeOutside {
    fn magnify(&mut self, factor: f32) {
        match self {
            ShapeOutside::None => {}
            ShapeOutside::Image(image) => image.magnify(factor),
            ShapeOutside::Shape(shape, _) => shape.magnify(factor),
        }
    }
}

impl Animate for ShapeOutside {
    fn animate(&self, to: &ShapeOutside, blend: Blend) -> Option<ShapeOutside> {
        match (self, to) {
            (ShapeOutside::Shape(Some(a), ra), ShapeOutside::Shape(Some(b), rb)) if ra == rb => {
                a.animate(b, blend).map(|shape| ShapeOutside::Shape(Some(shape), *ra))
            }
            _ => (self == to).then(|| self.clone()),
        }
    }
}

/// `path()` de la propiedad `d` como se escribió.
#[derive(Debug, Clone, PartialEq)]
pub(crate) struct SpecifiedPathFunction(PathFunction);

/// El trazado de la propiedad `d`. No lleva regla de relleno: de eso se encarga `fill-rule`.
#[derive(Debug, Clone, PartialEq)]
pub struct PathFunction(pub PathData);

impl Parse for SpecifiedPathFunction {
    fn parse(p: &mut Parser<'_>, _: &ParseContext) -> Option<Self> {
        let mut args = p.function_named("path")?;
        let (data, valid) = PathData::parse(args.string()?);
        args.finish().filter(|()| valid)?;
        Some(SpecifiedPathFunction(PathFunction(data)))
    }
}

impl ToCss for SpecifiedPathFunction {
    fn to_css(&self, w: &mut CssWriter) {
        self.0.to_css(w);
    }
}

impl ToCss for PathFunction {
    fn to_css(&self, w: &mut CssWriter) {
        w.raw("path(");
        self.0.to_css(w);
        w.char(')');
    }
}

impl ToComputed for SpecifiedPathFunction {
    type Computed = PathFunction;
    fn to_computed(&self, _: &ComputeContext<'_>) -> PathFunction {
        PathFunction(self.0.0.to_absolute())
    }
}

impl Magnify for PathFunction {
    fn magnify(&mut self, factor: f32) {
        self.0.magnify(factor);
    }
}

impl Animate for PathFunction {
    fn animate(&self, to: &PathFunction, blend: Blend) -> Option<PathFunction> {
        self.0.animate(&to.0, blend).map(PathFunction)
    }
}
