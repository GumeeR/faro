//! Una figura suelta, para lo que pregunta JavaScript: cuánto mide, por dónde pasa y qué puntos cubre.

use faro_base::{FillRule, Path, Point, Size};
use faro_css::ComputedStyle;
use faro_css::values::FillRuleKeyword;
use faro_dom::{Document, NodeId, names};
use faro_gfx::Stroke;

use crate::build::stroke;
use crate::shapes::outline;
use crate::view::view_box;

/// Lo que se separan de la curva las rectas con las que se mide.
const TOLERANCE: f32 = 0.002;

/// El trazado de una figura, en sus propias coordenadas.
pub struct Figure {
    path: Path,
    rule: FillRule,
    stroke: Stroke,
}

impl Figure {
    /// `None` si el elemento no es una figura, o si no tiene nada que dibujar. `viewport` es lo que ocupa el `<svg>`, por si no lleva `viewBox`.
    pub fn new(document: &Document, node: NodeId, style: &ComputedStyle, viewport: Size) -> Option<Figure> {
        let element = document.element(node)?;
        let window = document.ancestors(node).find(|n| document.element(*n).is_some_and(|e| e.is_svg(&names::SVG)));
        let view = window.and_then(|n| view_box(document.attr(n, &names::VIEW_BOX)));
        let viewport = view.map_or(viewport, |view| view.size());
        let path = outline(element, style, viewport)?.path;
        let rule = match style.fill_rule() {
            FillRuleKeyword::Nonzero => FillRule::NonZero,
            FillRuleKeyword::Evenodd => FillRule::EvenOdd,
        };
        Some(Figure { path, rule, stroke: stroke(style, viewport, 1.0) })
    }

    /// Lo que se recorre al seguir toda la línea.
    pub fn length(&self) -> f32 {
        let mut total = 0.0;
        self.path.walk(TOLERANCE, |a, b| total += f64::from((b - a).length()));
        total as f32
    }

    /// Dónde se está después de recorrer esa distancia. Antes del principio y después del final, en los extremos.
    pub fn point_at(&self, distance: f32) -> Point {
        let mut left = f64::from(distance.max(0.0));
        let mut found = None;
        let mut last = self.path.current().unwrap_or_default();
        self.path.walk(TOLERANCE, |a, b| {
            let length = f64::from((b - a).length());
            if found.is_none() && left <= length {
                found = Some(if length > 0.0 { a + (b - a) * (left / length) as f32 } else { a });
            }
            left -= length;
            last = b;
        });
        found.unwrap_or(last)
    }

    /// El relleno cubre ese punto, se pinte o no.
    pub fn fills(&self, at: Point) -> bool {
        self.path.contains(at, self.rule)
    }

    /// El trazo cubre ese punto, se pinte o no.
    pub fn strokes(&self, at: Point) -> bool {
        self.stroke.contains(&self.path, &faro_base::Affine::IDENTITY, at)
    }
}
