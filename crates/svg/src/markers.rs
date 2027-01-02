//! Marcadores: las puntas de flecha y los puntos de una línea (SVG 2 §13.7).

use std::sync::Arc;

use faro_base::{Affine, Path, PathCmd, Point, Rect};
use faro_css::ComputedStyle;
use faro_css::values::{NoneOr, Overflow, Url};
use faro_dom::{Name, NodeId, names};

use crate::build::{Builder, Inks, Scope};
use crate::drawing::{Group, Item};
use crate::units::{Axis, length, percent_base};
use crate::view::{Fit, view_box};

/// Un marcador concreto: dónde va y en qué figura.
pub(crate) struct Spot {
    vertex: Vertex,
    is_start: bool,
    stroke_width: f32,
    /// Los colores de la figura.
    inks: Arc<Inks>,
}

/// Un sitio donde va un marcador.
#[derive(Clone, Copy, PartialEq, Debug)]
struct Vertex {
    at: Point,
    /// Hacia dónde va la línea, en radianes.
    angle: f32,
}

impl Builder<'_> {
    /// Los marcadores de una figura. `ends` dice cuántas órdenes del trazado hay hasta cada vértice.
    pub fn markers(
        &mut self,
        node: NodeId,
        style: &Arc<ComputedStyle>,
        scope: &Scope,
        path: &Path,
        ends: &[usize],
        inks: Arc<Inks>,
    ) -> Vec<Item> {
        let kind = self.document.element(node).map_or("", |e| e.local_name().as_str());
        if !matches!(kind, "path" | "line" | "polyline" | "polygon") {
            return Vec::new();
        }
        let urls = [style.marker_start(), style.marker_mid(), style.marker_end()].map(|url| match url {
            NoneOr::Value(url) => Some(url),
            NoneOr::None => None,
        });
        if urls.iter().all(Option::is_none) {
            return Vec::new();
        }
        let vertices = vertices(path, ends);
        let width = style.stroke_width().resolve(percent_base(Axis::Both, scope.viewport));
        let mut out = Vec::new();
        for (i, vertex) in vertices.iter().enumerate() {
            let mut which = Vec::with_capacity(2);
            if i == 0 {
                which.push(0);
            }
            if i > 0 && i + 1 < vertices.len() {
                which.push(1);
            }
            if i + 1 == vertices.len() {
                which.push(2);
            }
            for which in which {
                let Some(url) = urls[which] else { continue };
                let spot = Spot { vertex: *vertex, is_start: which == 0, stroke_width: width, inks: inks.clone() };
                let lent = self.in_page(url, |page, b| page.page_marker(b, url, &spot, scope));
                out.extend(lent.unwrap_or_else(|| self.marker(url, &spot, scope)).map(Item::Group));
            }
        }
        out
    }

    /// El marcador de esa dirección, puesto en su sitio.
    pub fn marker(&mut self, url: &Url, spot: &Spot, scope: &Scope) -> Option<Group> {
        let node = self.target(url.local_fragment())?;
        self.enter(node, |b| b.marker_element(node, spot, scope))
    }

    fn marker_element(&mut self, node: NodeId, spot: &Spot, scope: &Scope) -> Option<Group> {
        let Spot { vertex, is_start, stroke_width, ref inks } = *spot;
        let element = self.document.element(node).filter(|e| e.is_svg(&Name::from("marker")))?;
        let style = self.source.style(node)?;
        let view = view_box(element.attr(&names::VIEW_BOX));
        let get = |name: Name, axis: Axis| length(element.attr(&name), percent_base(axis, scope.viewport), &style);
        let width = get(names::MARKER_WIDTH, Axis::X).unwrap_or(3.0);
        let height = get(names::MARKER_HEIGHT, Axis::Y).unwrap_or(3.0);
        if width <= 0.0 || height <= 0.0 {
            return None;
        }
        let angle = match element.attr(&names::ORIENT).map(str::trim) {
            Some("auto") => vertex.angle,
            Some("auto-start-reverse") if is_start => vertex.angle + std::f32::consts::PI,
            Some("auto-start-reverse") => vertex.angle,
            Some(text) => crate::units::numbers(text).first().map_or(0.0, |a| a.to_radians()),
            None => 0.0,
        };
        let scale = if element.attr(&names::MARKER_UNITS) == Some("userSpaceOnUse") { 1.0 } else { stroke_width };
        let area = Rect::new(0.0, 0.0, width, height);
        let fit = Fit::parse(element.attr(&names::PRESERVE_ASPECT_RATIO));
        let to_area = view.map_or(Affine::IDENTITY, |view| fit.transform(view, area.size()));
        let reference = to_area
            .apply(Point::new(get(names::REF_X, Axis::X).unwrap_or(0.0), get(names::REF_Y, Axis::Y).unwrap_or(0.0)));
        let transform = Affine::translate(vertex.at.x, vertex.at.y)
            .then_inner(&Affine::rotate(angle))
            .then_inner(&Affine::scale(scale, scale))
            .then_inner(&Affine::translate(-reference.x, -reference.y))
            .then_inner(&to_area);
        let clips = *style.overflow_x() != Overflow::Visible;
        let window = to_area.invert().filter(|_| clips).map(|back| back.apply_rect(&area));
        let inner = Scope {
            viewport: view.map_or(area.size(), |v| v.size()),
            copied_from: None,
            is_clip: false,
            context: Some(inks.clone()),
        };
        Some(Group { transform, window, items: self.children(node, &inner), ..Group::default() })
    }
}

/// Los vértices de un trazado, con la dirección que lleva la línea en cada uno.
fn vertices(path: &Path, ends: &[usize]) -> Vec<Vertex> {
    // De cada orden: dónde acaba, con qué dirección sale y con cuál llega.
    struct Step {
        end: Point,
        leaving: Point,
        arriving: Point,
        starts: bool,
        closes: Option<usize>,
    }
    let mut steps: Vec<Step> = Vec::with_capacity(path.cmds().len());
    let (mut at, mut start, mut first) = (Point::default(), Point::default(), 0);
    let direction = |points: &[Point]| {
        let from = points[0];
        points[1..].iter().map(|p| *p - from).find(|d| d.length() > 1e-6).unwrap_or_default()
    };
    for (i, cmd) in path.cmds().iter().enumerate() {
        let mut step =
            Step { end: at, leaving: Point::default(), arriving: Point::default(), starts: false, closes: None };
        let points = match *cmd {
            PathCmd::MoveTo(p) => {
                (start, first) = (p, i);
                step.starts = true;
                vec![p]
            }
            PathCmd::LineTo(p) => vec![at, p],
            PathCmd::QuadTo(c, p) => vec![at, c, p],
            PathCmd::CubicTo(a, b, p) => vec![at, a, b, p],
            PathCmd::Close => {
                step.closes = Some(first);
                vec![at, start]
            }
        };
        step.leaving = direction(&points);
        let back: Vec<Point> = points.iter().rev().copied().collect();
        step.arriving = -direction(&back);
        at = back[0];
        step.end = at;
        steps.push(step);
    }
    let mut out = Vec::with_capacity(ends.len());
    for end in ends.iter().filter(|end| (1..=steps.len()).contains(*end)) {
        let i = end - 1;
        let step = &steps[i];
        let mut arriving = step.arriving;
        let mut leaving = steps.get(i + 1).filter(|s| !s.starts).map_or(Point::default(), |s| s.leaving);
        if step.starts {
            // El primer punto de una figura cerrada también es donde acaba.
            let close = steps.iter().find(|s| s.closes == Some(i));
            arriving = close.map_or(Point::default(), |s| s.arriving);
        }
        if let Some(first) = step.closes {
            leaving = steps.get(first + 1).map_or(Point::default(), |s| s.leaving);
        }
        let unit = |p: Point| if p.length() > 0.0 { p * (1.0 / p.length()) } else { p };
        let (a, b) = (unit(arriving), unit(leaving));
        let sum = a + b;
        // Si da media vuelta, la bisectriz queda de lado.
        let heading = if sum.length() > 1e-4 { sum } else { Point::new(-a.y, a.x) };
        out.push(Vertex { at: step.end, angle: heading.y.atan2(heading.x) });
    }
    out
}

#[cfg(test)]
mod tests {
    use faro_css::values::PathData;

    use super::*;

    fn angles(d: &str) -> Vec<(f32, f32, i32)> {
        let (path, ends) = PathData::parse(d).0.to_path_with_ends();
        let round = |v: Vertex| (v.at.x.round(), v.at.y.round(), v.angle.to_degrees().round() as i32);
        vertices(&path, &ends).into_iter().map(round).collect()
    }

    #[test]
    fn la_direccion_es_la_bisectriz() {
        assert_eq!(angles("M0 0 H10 V10"), [(0.0, 0.0, 0), (10.0, 0.0, 45), (10.0, 10.0, 90)]);
    }

    #[test]
    fn un_arco_tiene_un_solo_vertice() {
        assert_eq!(angles("M0 0 A10 10 0 0 1 20 0"), [(0.0, 0.0, -90), (20.0, 0.0, 90)]);
    }

    #[test]
    fn una_figura_cerrada_une_principio_y_final() {
        let list = angles("M0 0 H10 V10 H0 Z");
        assert_eq!(list[0], (0.0, 0.0, -45));
        assert_eq!(list[4], (0.0, 0.0, -45));
    }
}
