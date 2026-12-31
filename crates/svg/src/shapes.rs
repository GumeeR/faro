//! De las figuras básicas a trazados (SVG 2 §10).

use faro_base::{Path, Point, Rect, Size};
use faro_css::ComputedStyle;
use faro_css::values::{AutoOr, BoxSize, LengthOrPercentage, NoneOr, PathData};
use faro_dom::{Element, names};

use crate::units::{Axis, length, numbers, percent_base};

/// Un trazado, con las órdenes que hay hasta cada vértice que puede llevar un marcador.
pub(crate) struct Outline {
    pub path: Path,
    pub ends: Vec<usize>,
}

/// El trazado de una figura. `None` si el elemento no es una figura o no se dibuja.
pub(crate) fn outline(element: &Element, style: &ComputedStyle, viewport: Size) -> Option<Outline> {
    let px = |v: &LengthOrPercentage, axis: Axis| v.resolve(percent_base(axis, viewport));
    let attr = |name: &str, axis: Axis| {
        let text = element.attrs().iter().find(|a| a.local_name().as_str() == name).map(|a| a.value());
        length(text, percent_base(axis, viewport), style).unwrap_or(0.0)
    };
    let mut path = Path::new();
    match element.local_name().as_str() {
        "path" => {
            let (path, ends) = match style.d() {
                NoneOr::Value(own) => own.0.to_path_with_ends(),
                NoneOr::None => PathData::parse(element.attr(&names::D)?).0.to_path_with_ends(),
            };
            return (!path.is_empty()).then_some(Outline { path, ends });
        }
        "rect" => {
            let r = rect(style, viewport);
            if r.width <= 0.0 || r.height <= 0.0 {
                return None;
            }
            let (rx, ry) = radii(style, viewport);
            let (rx, ry) = (rx.min(r.width / 2.0), ry.min(r.height / 2.0));
            path = if rx > 0.0 && ry > 0.0 { Path::elliptical_rect(r, [(rx, ry); 4]) } else { Path::rect(r) };
        }
        "circle" | "ellipse" => {
            let (rx, ry) = if element.local_name().as_str() == "circle" {
                let r = px(style.r(), Axis::Both);
                (r, r)
            } else {
                radii(style, viewport)
            };
            if rx <= 0.0 || ry <= 0.0 {
                return None;
            }
            let center = Point::new(px(style.cx(), Axis::X), px(style.cy(), Axis::Y));
            path = Path::ellipse(center, rx, ry);
        }
        "line" => {
            path.move_to(Point::new(attr("x1", Axis::X), attr("y1", Axis::Y)));
            path.line_to(Point::new(attr("x2", Axis::X), attr("y2", Axis::Y)));
        }
        "polyline" | "polygon" => {
            let list = numbers(element.attr(&names::POINTS)?);
            let mut points = list.as_chunks().0.iter().map(|[x, y]| Point::new(*x, *y));
            path.move_to(points.next()?);
            points.for_each(|p| path.line_to(p));
            if element.local_name().as_str() == "polygon" {
                path.close();
            }
        }
        _ => return None,
    }
    let ends = (1..=path.cmds().len()).collect();
    Some(Outline { path, ends })
}

/// El rectángulo que dicen `x`, `y`, `width` y `height`. Lo que falta vale cero.
pub(crate) fn rect(style: &ComputedStyle, viewport: Size) -> Rect {
    let px = |v: &LengthOrPercentage, axis: Axis| v.resolve(percent_base(axis, viewport));
    let (width, height) = size(style, viewport);
    Rect::new(px(style.x(), Axis::X), px(style.y(), Axis::Y), width.unwrap_or(0.0), height.unwrap_or(0.0))
}

/// `width` y `height`, si no son automáticos.
pub(crate) fn size(style: &ComputedStyle, viewport: Size) -> (Option<f32>, Option<f32>) {
    let px = |v: &BoxSize, base: f32| match v {
        BoxSize::Length(length) => Some(length.resolve(base).max(0.0)),
        _ => None,
    };
    (px(style.width(), viewport.width), px(style.height(), viewport.height))
}

/// Los dos radios. El que es automático vale lo que el otro.
fn radii(style: &ComputedStyle, viewport: Size) -> (f32, f32) {
    let px = |v: &AutoOr<LengthOrPercentage>, axis: Axis| match v {
        AutoOr::Auto => None,
        AutoOr::Value(v) => Some(v.resolve(percent_base(axis, viewport))),
    };
    let (rx, ry) = (px(style.rx(), Axis::X), px(style.ry(), Axis::Y));
    (rx.or(ry).unwrap_or(0.0), ry.or(rx).unwrap_or(0.0))
}
