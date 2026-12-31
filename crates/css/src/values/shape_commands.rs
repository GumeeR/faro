//! Las órdenes de `shape()` (CSS Shapes 2 §4): un trazado como los de SVG, pero con las unidades de CSS.

use faro_base::{Path, Point, Size};

use super::macros::{keywords, staged};
use super::numeric::{AngleOrZero, LengthPercentage};
use super::path_data::{PathCommand, PathData, PathSegment};
use super::position::SpecifiedPosition;
use super::{
    Animate, Blend, CssWriter, LengthOrPercentage, Magnify, Parse, Position, Specified, Stage, ToComputed, ToCss,
};
use crate::context::{ComputeContext, ParseContext};
use crate::syntax::Parser;

staged! {
    /// Adónde lleva una orden.
    pub enum EndPoint<S> {
        /// `to`: a un punto de la caja.
        To(position: S::Position),
        /// `by`: a esa distancia de donde acabó la anterior.
        By(offset: [S::LengthPercentage; 2]),
    }
}

keywords! {
    /// Desde dónde se mide un punto de control.
    pub enum ControlOrigin { Start = "start", End = "end", Origin = "origin" }
}

staged! {
    /// Punto de control de una curva.
    pub enum ControlPoint<S> {
        /// Un punto de la caja.
        At(position: S::Position),
        /// A esa distancia del principio de la curva, de su final o de la esquina de la caja.
        From(offset: [S::LengthPercentage; 2], origin: ControlOrigin),
    }
}

keywords! {
    /// Lados con nombre en `hline` y `vline`.
    pub enum AxisEdge {
        Left = "left",
        XStart = "x-start",
        Top = "top",
        YStart = "y-start",
        Center = "center",
        Right = "right",
        XEnd = "x-end",
        Bottom = "bottom",
        YEnd = "y-end",
    }
}

/// Adónde lleva una orden que solo se mueve por un eje.
#[derive(Debug, Clone, PartialEq)]
pub enum AxisEnd<S: Stage = super::Computed> {
    /// `to`: a esa coordenada.
    To(S::LengthPercentage),
    /// `to` a un lado con nombre. En lo calculado ya es un porcentaje.
    Edge(AxisEdge),
    /// `by`: a esa distancia.
    By(S::LengthPercentage),
}

staged! {
    /// Forma de la elipse de la que un arco es un trozo.
    pub struct ShapeArc<S> {
        /// Semiejes; con uno solo, es un círculo.
        pub radii: (S::LengthPercentage, Option<S::LengthPercentage>),
        /// Sigue las agujas del reloj.
        pub clockwise: Flag,
        /// De los dos trozos posibles, el grande.
        pub large: Flag,
        /// Giro de la elipse.
        pub rotation: Option<S::Angle>,
    }
}

/// Un sí o un no, que en una animación no tiene término medio.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Flag(pub bool);

super::macros::plain! { Flag }

staged! {
    /// Orden de `shape()`.
    pub enum ShapeCommand<S> {
        /// `move`: levanta el lápiz.
        Move(end: EndPoint<S>),
        /// `line`: recta.
        Line(end: EndPoint<S>),
        /// `hline`: recta horizontal.
        Horizontal(end: AxisEnd<S>),
        /// `vline`: recta vertical.
        Vertical(end: AxisEnd<S>),
        /// `curve`: con uno o dos puntos de control.
        Curve(end: EndPoint<S>, first: ControlPoint<S>, second: Option<ControlPoint<S>>),
        /// `smooth`: curva que sale recta de la anterior.
        Smooth(end: EndPoint<S>, control: Option<ControlPoint<S>>),
        /// `arc`: trozo de elipse.
        Arc(end: EndPoint<S>, arc: ShapeArc<S>),
        /// `close`: vuelve al principio.
        Close,
    }
}

impl<T: ToComputed> ToComputed for (T, Option<T>) {
    type Computed = (T::Computed, Option<T::Computed>);
    fn to_computed(&self, cx: &ComputeContext<'_>) -> Self::Computed {
        (self.0.to_computed(cx), self.1.to_computed(cx))
    }
}

impl<T: Magnify> Magnify for (T, Option<T>) {
    fn magnify(&mut self, factor: f32) {
        self.0.magnify(factor);
        self.1.magnify(factor);
    }
}

impl<T: Animate> Animate for (T, Option<T>) {
    fn animate(&self, to: &Self, blend: Blend) -> Option<Self> {
        Some((self.0.animate(&to.0, blend)?, self.1.animate(&to.1, blend)?))
    }
}

impl ToComputed for AxisEnd<Specified> {
    type Computed = AxisEnd;
    fn to_computed(&self, cx: &ComputeContext<'_>) -> AxisEnd {
        match self {
            AxisEnd::To(position) => AxisEnd::To(position.to_computed(cx)),
            AxisEnd::By(offset) => AxisEnd::By(offset.to_computed(cx)),
            AxisEnd::Edge(edge) => AxisEnd::To(LengthOrPercentage::Percentage(match edge {
                AxisEdge::Left | AxisEdge::XStart | AxisEdge::Top | AxisEdge::YStart => 0.0,
                AxisEdge::Center => 50.0,
                AxisEdge::Right | AxisEdge::XEnd | AxisEdge::Bottom | AxisEdge::YEnd => 100.0,
            })),
        }
    }
}

impl Magnify for AxisEnd {
    fn magnify(&mut self, factor: f32) {
        match self {
            AxisEnd::To(length) | AxisEnd::By(length) => length.magnify(factor),
            AxisEnd::Edge(_) => {}
        }
    }
}

impl Animate for AxisEnd {
    fn animate(&self, to: &Self, blend: Blend) -> Option<Self> {
        match (self, to) {
            (AxisEnd::To(a), AxisEnd::To(b)) => a.animate(b, blend).map(AxisEnd::To),
            (AxisEnd::By(a), AxisEnd::By(b)) => a.animate(b, blend).map(AxisEnd::By),
            _ => None,
        }
    }
}

fn pair(p: &mut Parser<'_>, cx: &ParseContext) -> Option<[LengthPercentage; 2]> {
    p.attempt(|p| Some([LengthPercentage::parse(p, cx)?, LengthPercentage::parse(p, cx)?]))
}

impl Parse for EndPoint<Specified> {
    fn parse(p: &mut Parser<'_>, cx: &ParseContext) -> Option<Self> {
        if p.keyword("to") {
            return SpecifiedPosition::parse(p, cx).map(EndPoint::To);
        }
        p.keyword("by").then(|| pair(p, cx))?.map(EndPoint::By)
    }
}

impl ControlPoint<Specified> {
    /// Tras `by`, los puntos de control tampoco pueden ser posiciones de la caja y se miden, si no se dice otra cosa, desde el principio.
    fn parse(p: &mut Parser<'_>, cx: &ParseContext, relative: bool) -> Option<Self> {
        let measured = p.attempt(|p| {
            let offset = pair(p, cx)?;
            p.keyword("from").then(|| ControlOrigin::parse(p, cx))?.map(|origin| ControlPoint::From(offset, origin))
        });
        if measured.is_some() {
            return measured;
        }
        if relative {
            return pair(p, cx).map(|offset| ControlPoint::From(offset, ControlOrigin::Start));
        }
        SpecifiedPosition::parse(p, cx).map(ControlPoint::At)
    }
}

impl AxisEnd<Specified> {
    fn parse(p: &mut Parser<'_>, cx: &ParseContext, vertical: bool) -> Option<Self> {
        if p.keyword("by") {
            return LengthPercentage::parse(p, cx).map(AxisEnd::By);
        }
        p.keyword("to").then_some(())?;
        if let Some(edge) = AxisEdge::parse(p, cx) {
            let own = match edge {
                AxisEdge::Left | AxisEdge::Right | AxisEdge::XStart | AxisEdge::XEnd => !vertical,
                AxisEdge::Top | AxisEdge::Bottom | AxisEdge::YStart | AxisEdge::YEnd => vertical,
                AxisEdge::Center => true,
            };
            return own.then_some(AxisEnd::Edge(edge));
        }
        LengthPercentage::parse(p, cx).map(AxisEnd::To)
    }
}

impl Parse for ShapeArc<Specified> {
    /// `of <radios>`, el sentido, el tamaño y el giro, en cualquier orden.
    fn parse(p: &mut Parser<'_>, cx: &ParseContext) -> Option<Self> {
        let (mut radii, mut clockwise, mut large, mut rotation) = (None, None, None, None);
        let words = |p: &mut Parser<'_>, slot: &mut Option<Flag>, [no, yes]: [&str; 2]| {
            if slot.is_none() {
                *slot = if p.keyword(yes) { Some(Flag(true)) } else { p.keyword(no).then_some(Flag(false)) };
                return slot.is_some();
            }
            false
        };
        while !p.is_done() && p.peek() != Some(&crate::syntax::Token::Comma) {
            if radii.is_none() && p.keyword("of") {
                radii = Some((LengthPercentage::parse(p, cx)?, LengthPercentage::parse(p, cx)));
            } else if rotation.is_none() && p.keyword("rotate") {
                rotation = Some(AngleOrZero::parse(p, cx)?);
            } else if !words(p, &mut clockwise, ["ccw", "cw"]) && !words(p, &mut large, ["small", "large"]) {
                return None;
            }
        }
        let rotation = rotation.filter(|angle| angle.to_absolute() != Some(0.0));
        let flag = |flag: Option<Flag>| flag.unwrap_or(Flag(false));
        Some(ShapeArc { radii: radii?, clockwise: flag(clockwise), large: flag(large), rotation })
    }
}

impl Parse for ShapeCommand<Specified> {
    fn parse(p: &mut Parser<'_>, cx: &ParseContext) -> Option<Self> {
        let name = p.ident()?.to_ascii_lowercase();
        let end = |p: &mut Parser<'_>| EndPoint::parse(p, cx);
        Some(match &*name {
            "move" => ShapeCommand::Move(end(p)?),
            "line" => ShapeCommand::Line(end(p)?),
            "hline" => ShapeCommand::Horizontal(AxisEnd::parse(p, cx, false)?),
            "vline" => ShapeCommand::Vertical(AxisEnd::parse(p, cx, true)?),
            "curve" => {
                let end = end(p)?;
                let relative = matches!(end, EndPoint::By(_));
                p.keyword("with").then_some(())?;
                let first = ControlPoint::parse(p, cx, relative)?;
                let second = if p.delim('/') { Some(ControlPoint::parse(p, cx, relative)?) } else { None };
                ShapeCommand::Curve(end, first, second)
            }
            "smooth" => {
                let end = end(p)?;
                let relative = matches!(end, EndPoint::By(_));
                let control = if p.keyword("with") { Some(ControlPoint::parse(p, cx, relative)?) } else { None };
                ShapeCommand::Smooth(end, control)
            }
            "arc" => ShapeCommand::Arc(end(p)?, ShapeArc::parse(p, cx)?),
            "close" => ShapeCommand::Close,
            _ => return None,
        })
    }
}

impl<S: Stage> ToCss for EndPoint<S> {
    fn to_css(&self, w: &mut CssWriter) {
        match self {
            EndPoint::To(position) => {
                w.word("to");
                w.part(position);
            }
            EndPoint::By(offset) => {
                w.word("by");
                offset.iter().for_each(|value| w.part(value));
            }
        }
    }
}

impl<S: Stage> ToCss for AxisEnd<S> {
    fn to_css(&self, w: &mut CssWriter) {
        w.word(if matches!(self, AxisEnd::By(_)) { "by" } else { "to" });
        match self {
            AxisEnd::To(value) | AxisEnd::By(value) => w.part(value),
            AxisEnd::Edge(edge) => w.part(edge),
        }
    }
}

impl<S: Stage> ControlPoint<S> {
    /// `usual` es el origen que no hace falta escribir.
    fn write(&self, w: &mut CssWriter, usual: ControlOrigin) {
        match self {
            ControlPoint::At(position) => w.part(position),
            ControlPoint::From(offset, origin) => {
                offset.iter().for_each(|value| w.part(value));
                if *origin != usual {
                    w.word("from");
                    w.part(origin);
                }
            }
        }
    }
}

impl<S: Stage> ToCss for ShapeArc<S> {
    fn to_css(&self, w: &mut CssWriter) {
        w.word("of");
        w.part(&self.radii.0);
        self.radii.1.iter().for_each(|radius| w.part(radius));
        if self.clockwise.0 {
            w.word("cw");
        }
        if self.large.0 {
            w.word("large");
        }
        if let Some(rotation) = &self.rotation {
            w.word("rotate");
            w.part(rotation);
        }
    }
}

impl<S: Stage> ToCss for ShapeCommand<S> {
    fn to_css(&self, w: &mut CssWriter) {
        let usual = |end: &EndPoint<S>| {
            if matches!(end, EndPoint::By(_)) { ControlOrigin::Start } else { ControlOrigin::Origin }
        };
        match self {
            ShapeCommand::Move(end) => {
                w.raw("move");
                w.part(end);
            }
            ShapeCommand::Line(end) => {
                w.raw("line");
                w.part(end);
            }
            ShapeCommand::Horizontal(end) => {
                w.raw("hline");
                w.part(end);
            }
            ShapeCommand::Vertical(end) => {
                w.raw("vline");
                w.part(end);
            }
            ShapeCommand::Curve(end, first, second) => {
                w.raw("curve");
                w.part(end);
                w.word("with");
                first.write(w, usual(end));
                if let Some(second) = second {
                    w.raw(" /");
                    second.write(w, usual(end));
                }
            }
            ShapeCommand::Smooth(end, control) => {
                w.raw("smooth");
                w.part(end);
                if let Some(control) = control {
                    w.word("with");
                    control.write(w, usual(end));
                }
            }
            ShapeCommand::Arc(end, arc) => {
                w.raw("arc");
                w.part(end);
                w.part(arc);
            }
            ShapeCommand::Close => w.raw("close"),
        }
    }
}

/// El trazado de unas órdenes sobre una caja de ese tamaño, con el origen en su esquina.
pub(super) fn to_path(from: &Position, commands: &[ShapeCommand], size: Size) -> Path {
    let place = |position: &Position| Point::new(position.x.resolve(size.width), position.y.resolve(size.height));
    let offset = |[x, y]: &[LengthOrPercentage; 2]| Point::new(x.resolve(size.width), y.resolve(size.height));
    let mut start = place(from);
    let mut at = start;
    let mut segments = vec![PathSegment::absolute(PathCommand::MoveTo, &[start.x, start.y])];
    for command in commands {
        let end = |end: &EndPoint| match end {
            EndPoint::To(position) => place(position),
            EndPoint::By(by) => at + offset(by),
        };
        let along = |end: &AxisEnd, at: f32, length: f32| match end {
            AxisEnd::To(position) => position.resolve(length),
            AxisEnd::By(by) => at + by.resolve(length),
            AxisEnd::Edge(_) => at,
        };
        let control = |point: &ControlPoint, end: Point| match point {
            ControlPoint::At(position) => place(position),
            ControlPoint::From(from, ControlOrigin::Start) => at + offset(from),
            ControlPoint::From(from, ControlOrigin::End) => end + offset(from),
            ControlPoint::From(from, ControlOrigin::Origin) => offset(from),
        };
        let segment = match command {
            ShapeCommand::Move(to) => {
                start = end(to);
                PathSegment::absolute(PathCommand::MoveTo, &[start.x, start.y])
            }
            ShapeCommand::Line(to) => PathSegment::absolute(PathCommand::LineTo, &[end(to).x, end(to).y]),
            ShapeCommand::Horizontal(to) => {
                PathSegment::absolute(PathCommand::LineTo, &[along(to, at.x, size.width), at.y])
            }
            ShapeCommand::Vertical(to) => {
                PathSegment::absolute(PathCommand::LineTo, &[at.x, along(to, at.y, size.height)])
            }
            ShapeCommand::Curve(to, first, second) => {
                let to = end(to);
                let first = control(first, to);
                match second.as_ref().map(|second| control(second, to)) {
                    Some(second) => {
                        PathSegment::absolute(PathCommand::Cubic, &[first.x, first.y, second.x, second.y, to.x, to.y])
                    }
                    None => PathSegment::absolute(PathCommand::Quadratic, &[first.x, first.y, to.x, to.y]),
                }
            }
            ShapeCommand::Smooth(to, through) => {
                let to = end(to);
                match through.as_ref().map(|point| control(point, to)) {
                    Some(point) => PathSegment::absolute(PathCommand::SmoothCubic, &[point.x, point.y, to.x, to.y]),
                    None => PathSegment::absolute(PathCommand::SmoothQuadratic, &[to.x, to.y]),
                }
            }
            ShapeCommand::Arc(to, arc) => {
                let to = end(to);
                let diagonal = (size.width.powi(2) + size.height.powi(2)).sqrt() / std::f32::consts::SQRT_2;
                let (rx, ry) = match &arc.radii {
                    (radius, None) => (radius.resolve(diagonal), radius.resolve(diagonal)),
                    (rx, Some(ry)) => (rx.resolve(size.width), ry.resolve(size.height)),
                };
                let flag = |flag: Flag| f32::from(u8::from(flag.0));
                let rotation = arc.rotation.map_or(0.0, |angle| angle.0);
                PathSegment::absolute(
                    PathCommand::Arc,
                    &[rx, ry, rotation, flag(arc.large), flag(arc.clockwise), to.x, to.y],
                )
            }
            ShapeCommand::Close => PathSegment::absolute(PathCommand::Close, &[]),
        };
        at = match segment.args() {
            [.., x, y] => Point::new(*x, *y),
            _ => start,
        };
        segments.push(segment);
    }
    PathData::from_segments(segments).to_path()
}

#[cfg(test)]
mod tests {
    use super::super::shape::SpecifiedShape;
    use super::*;
    use crate::context::with_absolute_context;
    use crate::syntax::with_parser;
    use faro_base::Rect;

    /// El trazado de una forma sobre una caja de 200 por 100 con la esquina en (10, 20).
    fn path(text: &str) -> String {
        let shape = with_parser(text, |p| SpecifiedShape::parse(p, &ParseContext::default())).expect("es válida");
        let shape = with_absolute_context(|cx| shape.to_computed(cx));
        let (path, _) = shape.to_path(Rect::new(10.0, 20.0, 200.0, 100.0));
        PathData::from(&path).to_css_string()
    }

    #[test]
    fn rectas() {
        assert_eq!(
            path(
                "shape(from 0 0, line to 100% 0, vline by 10px, hline to center, vline to bottom, move by 5px 5px, line by -5px 0, close)"
            ),
            "\"M 10 20 L 210 20 L 210 30 L 110 30 L 110 120 M 115 125 L 110 125 Z\""
        );
        // Tras `close` se sigue desde donde empezó ese trozo.
        assert_eq!(path("shape(from 5px 5px, line by 5px 0, close, line by 0 5px)"), "\"M 15 25 L 20 25 Z L 15 30\"");
    }

    #[test]
    fn curvas() {
        assert_eq!(
            path(
                "shape(from 10px 10px, curve by 20px 0 with 5px 5px / 5px 5px from end, smooth by 20px 0 with 1px 1px from origin)"
            ),
            "\"M 20 30 C 25 35 45 35 40 30 C 35 25 11 21 60 30\""
        );
        assert_eq!(
            path("shape(from 0 0, curve to 20px 0 with 10px 10px, smooth to 40px 0)"),
            "\"M 10 20 Q 20 30 30 20 Q 40 10 50 20\""
        );
    }

    #[test]
    fn esquinas_redondeadas() {
        // Con radio cero, o mayor de lo que cabe, no se rompe.
        assert_eq!(path("polygon(round 0px, 0 0, 10px 0, 10px 10px)"), "\"M 10 20 L 20 20 L 20 30 Z\"");
        let square = path("polygon(round 50px, 0 0, 20px 0, 20px 20px, 0 20px)");
        assert!(square.starts_with("\"M 10 30 C") && square.contains("20 20"), "{square}");
        assert_eq!(path("polygon(round 5px, 0 0, 0 0, 0 0)"), "\"M 10 20 L 10 20 L 10 20 Z\"");
    }
}
