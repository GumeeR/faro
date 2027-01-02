//! Colores, degradados y patrones (SVG 2 §13 y §14).

use std::sync::Arc;

use faro_base::{Affine, Color, Point, Rect, Size};
use faro_css::ComputedStyle;
use faro_css::values::Paint;
use faro_dom::{Name, NodeId, names};
use faro_gfx::{Gradient, Interpolation, Spread, Stop};

use crate::build::{Builder, Scope, href, region, to_box};
use crate::drawing::{Group, Ink, Tile};
use crate::file::Fill;
use crate::units::{Axis, fraction, length, percent_base, transform};
use crate::view::{Fit, view_box};

/// Degradados que pueden heredar unos de otros en cadena.
const MAX_CHAIN: usize = 16;

impl<'a> Builder<'a> {
    /// Con qué se rellena o se traza. `None` si con nada.
    pub fn ink(
        &mut self,
        paint: &Paint,
        opacity: f32,
        style: &Arc<ComputedStyle>,
        bounds: Rect,
        scope: &Scope,
    ) -> Option<Ink> {
        match paint {
            Paint::None => None,
            Paint::Color(color) => {
                let color = color.to_srgb(*style.color());
                Some(Ink::Color(Color { a: color.a * opacity, ..color }))
            }
            Paint::ContextFill => scope.context.as_ref()?.0.clone(),
            Paint::ContextStroke => scope.context.as_ref()?.1.clone(),
            Paint::Server(url, fallback) => {
                let fill = Fill { paint, opacity, style, bounds };
                if let Some(lent) = self.in_page(url, |page, b| page.page_ink(b, &fill, scope)) {
                    return lent;
                }
                let server = self.target(url.local_fragment());
                let kind = server.and_then(|n| self.document.element(n)).map(|e| e.local_name().as_str());
                match (kind, server) {
                    (Some("linearGradient" | "radialGradient"), Some(node)) => {
                        self.gradient(node, opacity, bounds, scope.viewport)
                    }
                    (Some("pattern"), Some(node)) => self.enter(node, |b| b.pattern(node, opacity, bounds, scope)),
                    _ => self.ink(fallback.as_deref()?, opacity, style, bounds, scope),
                }
            }
        }
    }

    /// Un elemento y los que le prestan lo que no dice, por orden.
    fn chain(&self, node: NodeId) -> Vec<NodeId> {
        let mut chain = vec![node];
        while let Some(next) = self.document.element(chain[chain.len() - 1]).and_then(href)
            && let Some(next) = self.target(next.strip_prefix('#'))
            && !chain.contains(&next)
            && chain.len() < MAX_CHAIN
        {
            chain.push(next);
        }
        chain
    }

    fn inherited(&self, chain: &[NodeId], name: &Name) -> Option<&'a str> {
        let document = self.document;
        chain.iter().find_map(|n| document.attr(*n, name))
    }

    fn gradient(&mut self, node: NodeId, opacity: f32, bounds: Rect, viewport: Size) -> Option<Ink> {
        let chain = self.chain(node);
        let stops = self.stops(&chain);
        let last = stops.last()?.color;
        let solid = Some(Ink::Color(Color { a: last.a * opacity, ..last }));
        if stops.len() == 1 {
            return solid;
        }
        let is_box = self.inherited(&chain, &names::GRADIENT_UNITS) != Some("userSpaceOnUse");
        if is_box && (bounds.width <= 0.0 || bounds.height <= 0.0) {
            return None;
        }
        let style = self.source.style(node)?;
        let get = |name: Name, axis: Axis| {
            let text = self.inherited(&chain, &name);
            if is_box { fraction(text) } else { length(text, percent_base(axis, viewport), &style) }
        };
        let full = |axis: Axis| if is_box { 1.0 } else { percent_base(axis, viewport) };
        let is_linear = self.document.element(node)?.local_name().as_str() == "linearGradient";
        let gradient = if is_linear {
            let from = Point::new(get(names::X1, Axis::X).unwrap_or(0.0), get(names::Y1, Axis::Y).unwrap_or(0.0));
            let to =
                Point::new(get(names::X2, Axis::X).unwrap_or(full(Axis::X)), get(names::Y2, Axis::Y).unwrap_or(0.0));
            if from == to {
                return solid;
            }
            Gradient::linear(from, to, &stops)
        } else {
            let half = |name, axis| get(name, axis).unwrap_or(full(axis) / 2.0);
            let center = Point::new(half(names::CX, Axis::X), half(names::CY, Axis::Y));
            let radius = half(names::R, Axis::Both);
            if radius <= 0.0 {
                return solid;
            }
            let focus =
                Point::new(get(names::FX, Axis::X).unwrap_or(center.x), get(names::FY, Axis::Y).unwrap_or(center.y));
            let inner = get(Name::from("fr"), Axis::Both).unwrap_or(0.0).max(0.0);
            Gradient::radial(focus, inner, center, radius, &stops)
        };
        let own = self.inherited(&chain, &names::GRADIENT_TRANSFORM).and_then(transform).unwrap_or_default();
        let to_user = if is_box { to_box(bounds).then_inner(&own) } else { own };
        let spread = match self.inherited(&chain, &names::SPREAD_METHOD) {
            Some("reflect") => Spread::Reflect,
            Some("repeat") => Spread::Repeat,
            _ => Spread::Pad,
        };
        let gradient = gradient.with_transform(to_user).with_spread(spread).with_interpolation(Interpolation::Straight);
        Some(Ink::Gradient(Arc::new(gradient), opacity))
    }

    /// Las paradas del primero de la cadena que tenga alguna.
    fn stops(&mut self, chain: &[NodeId]) -> Vec<Stop> {
        let document = self.document;
        for node in chain {
            let nodes = document
                .element_children(*node)
                .filter(|n| document.element(*n).is_some_and(|e| e.is_svg(&Name::from("stop"))));
            let mut stops = Vec::new();
            for node in nodes {
                let Some(style) = self.source.style(node) else { continue };
                let offset = fraction(document.attr(node, &names::OFFSET)).unwrap_or(0.0).clamp(0.0, 1.0);
                let color = style.stop_color().to_srgb(*style.color());
                stops.push(Stop::new(offset, Color { a: color.a * style.stop_opacity(), ..color }));
            }
            if !stops.is_empty() {
                return stops;
            }
        }
        Vec::new()
    }

    fn pattern(&mut self, node: NodeId, opacity: f32, bounds: Rect, scope: &Scope) -> Option<Ink> {
        let document = self.document;
        let chain = self.chain(node);
        let style = self.source.style(node)?;
        let is_box = self.inherited(&chain, &names::PATTERN_UNITS) != Some("userSpaceOnUse");
        // Cada medida puede venir de un elemento distinto de la cadena.
        let holder = |name: &Name| chain.iter().find(|n| document.attr(**n, name).is_some());
        let area_of = |name: &Name| {
            let element = document.element(*holder(name)?)?;
            Some(region(element, &style, is_box, bounds, scope.viewport, [0.0; 4]))
        };
        let at = if is_box { bounds.origin() } else { Point::default() };
        let area = Rect::new(
            area_of(&names::X).map_or(at.x, |r| r.x),
            area_of(&names::Y).map_or(at.y, |r| r.y),
            area_of(&names::WIDTH).map_or(0.0, |r| r.width),
            area_of(&names::HEIGHT).map_or(0.0, |r| r.height),
        );
        if !(area.width > 0.0 && area.height > 0.0) {
            return None;
        }
        let source = *chain.iter().find(|n| document.element_children(**n).next().is_some())?;
        let view = view_box(self.inherited(&chain, &names::VIEW_BOX));
        let fit = Fit::parse(self.inherited(&chain, &names::PRESERVE_ASPECT_RATIO));
        let is_content_box = self.inherited(&chain, &names::PATTERN_CONTENT_UNITS) == Some("objectBoundingBox");
        let inner_transform = match view {
            Some(view) => Affine::translate(area.x, area.y).then_inner(&fit.transform(view, area.size())),
            None if is_content_box => to_box(bounds),
            None => Affine::IDENTITY,
        };
        let own = self.inherited(&chain, &names::PATTERN_TRANSFORM).and_then(transform).unwrap_or_default();
        let inner = Scope {
            viewport: view.map_or(scope.viewport, |v| v.size()),
            copied_from: None,
            is_clip: false,
            context: None,
        };
        let content = Group { transform: inner_transform, items: self.children(source, &inner), ..Group::default() };
        Some(Ink::Pattern(Arc::new(Tile { content, area, transform: own }), opacity))
    }
}
