//! Los `<svg>` de la página: se resuelven cuando hacen falta, y contestan qué hay en un punto y dónde está cada una de sus partes.

use std::sync::Arc;

use faro_base::{Affine, Point, Rect};
use faro_css::values::Overflow;
use faro_dom::{Namespace, NodeId};
use faro_layout::{BoxId, BoxKind, NaturalSize, ReplacedKind};
use faro_svg::Figure;

use super::{Core, StyleHost};
use crate::vector::{Vector, VectorSource};

/// Dónde está una parte de un dibujo.
pub(crate) struct Place {
    /// Lo que ocupa en sus propias coordenadas, sin el trazo.
    pub own: Rect,
    /// De sus coordenadas a las del `<svg>` de fuera, en píxeles.
    pub to_drawing: Affine,
    /// De sus coordenadas a las de la ventana.
    pub to_view: Affine,
}

impl Core {
    /// Lo que ocupa un nodo en la ventana.
    pub fn bounding_rect(&mut self, node: NodeId) -> Rect {
        if self.is_part(node) {
            return self.place(node).map(|p| p.to_view.apply_rect(&p.own)).unwrap_or_default();
        }
        self.with_view(|core, view| view.tree.bounding_rect(node, &core.scroll)).unwrap_or_default()
    }

    /// Lo que se ve de algo que está en `rect` de la ventana y es de un nodo: lo que no tapan ni la ventana ni las cajas con barra en las que está.
    pub fn visible_part(&mut self, node: NodeId, rect: Rect) -> Option<Rect> {
        let window = self.styles.device().viewport;
        self.with_view(|core, view| {
            let tree = &view.tree;
            let window = Rect::new(0.0, 0.0, window.width, window.height);
            let around =
                std::iter::successors(tree.containing_block(tree.box_of(node)?), |id| tree.containing_block(*id));
            let cuts = |id: &BoxId| *id != tree.root() && tree[*id].overflow.iter().all(|o| *o != Overflow::Visible);
            let clips = around.filter(cuts).filter_map(|id| {
                let parts = tree.to_viewport(id, tree[id].padding_box(), &core.scroll);
                parts.into_iter().reduce(|a, b| a.union(&b))
            });
            clips.chain([window]).try_fold(rect, |rect, clip| rect.intersect(&clip))
        })?
    }

    /// Cada trozo de un nodo en la ventana.
    pub fn client_rects(&mut self, node: NodeId) -> Vec<Rect> {
        if self.is_part(node) {
            return self.place(node).map(|p| p.to_view.apply_rect(&p.own)).into_iter().collect();
        }
        self.with_view(|core, view| view.tree.client_rects(node, &core.scroll)).unwrap_or_default()
    }

    /// Los elementos que hay en un punto de la ventana, de delante hacia atrás.
    pub fn elements_at(&mut self, point: Point) -> Vec<NodeId> {
        self.update_layout();
        self.compile_vectors();
        let Some(view) = &self.view else { return Vec::new() };
        let document = &self.document;
        let mut out: Vec<NodeId> = Vec::new();
        let mut add = |found: Option<NodeId>| {
            if let Some(element) = found.filter(|e| !out.contains(e)) {
                out.push(element);
            }
        };
        for hit in view.tree.hit_test_drawings(&view.stacking, &self.scroll, point) {
            let node = view.tree.node_of(hit.id);
            if let Some((size, vector)) = self.vectors.get(&node) {
                let corner = view.tree[hit.id].content_box().to_f32().origin();
                add(vector.drawing.hit(hit.local - corner, *size));
            }
            if view.tree.is_touchable(hit.id) {
                let element = document.inclusive_ancestors(node).find(|n| document.element(*n).is_some());
                add(element.or_else(|| document.document_element(document.root())));
            }
        }
        out
    }

    /// Es una parte de un `<svg>`, y no su caja.
    fn is_part(&self, node: NodeId) -> bool {
        let is_svg = |n: NodeId| self.document.element(n).is_some_and(|e| *e.namespace() == Namespace::Svg);
        is_svg(node) && self.document.parent(node).is_some_and(is_svg)
    }

    /// El `<svg>` de fuera del todo.
    fn drawing_of(&self, node: NodeId) -> Option<NodeId> {
        let document = &self.document;
        let around = document.inclusive_ancestors(node);
        around.take_while(|n| document.element(*n).is_some_and(|e| *e.namespace() == Namespace::Svg)).last()
    }

    /// Dónde está una parte de un dibujo, o el dibujo entero. `None` si no se dibuja.
    pub fn place(&mut self, node: NodeId) -> Option<Place> {
        let outer = self.drawing_of(node)?;
        self.update_layout();
        self.compile_vectors();
        let (size, vector) = self.vectors.get(&outer)?;
        let (own, to_drawing) = vector.drawing.bounds(node, *size)?;
        let view = self.view.as_ref()?;
        let id = view.tree.box_of(outer)?;
        let seen = *view.tree.to_viewport(id, view.tree[id].content_box(), &self.scroll).first()?;
        let ratio = |seen: f32, own: f32| if own > 0.0 { seen / own } else { 1.0 };
        let scale = Affine::scale(ratio(seen.width, size.width), ratio(seen.height, size.height));
        let to_view = Affine::translate(seen.x, seen.y).then_inner(&scale).then_inner(&to_drawing);
        Some(Place { own, to_drawing, to_view })
    }

    /// El trazado de una figura, esté o no en el documento.
    pub fn figure(&mut self, node: NodeId) -> Option<Figure> {
        self.note_changes();
        self.update_styles();
        let size = self.drawing_of(node).and_then(|outer| self.vectors.get(&outer)).map(|(size, _)| *size);
        let host = StyleHost {
            fonts: &self.fonts,
            containers: Some(&self.containers),
            fields: Some(&self.fields),
            states: Some(&self.states),
        };
        let style = self.styles.compute_for(&self.document, &host, node, None)?;
        Figure::new(&self.document, node, &style, size.unwrap_or(self.styles.device().viewport))
    }

    /// Resuelve los `<svg>` que hayan cambiado.
    pub(super) fn compile_vectors(&mut self) {
        let Some(view) = &self.view else { return };
        let mut wanted = Vec::new();
        for id in view.tree.ids() {
            let b = &view.tree[id];
            if let BoxKind::Replaced(replaced) = &b.kind
                && replaced.kind == ReplacedKind::Svg
                && let faro_layout::Source::Element(node) = b.source
            {
                let size = b.content_box().size().to_f32();
                if self.vectors.get(&node).is_none_or(|(known, _)| *known != size) {
                    wanted.push((node, size));
                }
            }
        }
        let borrows = |id: &faro_layout::BoxId| faro_svg::Effects::are_needed(&view.tree[*id].style);
        let borrowers: Vec<_> =
            if self.effects.is_none() { view.tree.ids().filter(borrows).collect() } else { Vec::new() };
        let mut effects = self.effects.take().unwrap_or_default();
        if wanted.is_empty() && borrowers.is_empty() {
            self.effects = Some(effects);
            return;
        }
        let viewport = self.styles.device().viewport;
        let base = self.base();
        let host = StyleHost {
            fonts: &self.fonts,
            containers: Some(&self.containers),
            fields: Some(&self.fields),
            states: Some(&self.states),
        };
        let find = |href: &str| self.images.still(&base.join(href).ok()?.href());
        let mut source = VectorSource {
            document: &self.document,
            styles: &mut self.styles,
            host: &host,
            fonts: &self.fonts,
            find: &find,
        };
        for (node, size) in wanted {
            if let Some(drawing) = faro_svg::compile(&self.document, node, size, &mut source) {
                let vector = Vector { drawing: Arc::new(drawing), natural: NaturalSize::default() };
                self.vectors.insert(node, (size, vector));
            }
        }
        for id in borrowers {
            let resolved = faro_paint::resolve_effects(&self.document, &view.tree, id, viewport, &mut source);
            effects.extend(resolved.map(|(node, found)| (node, Arc::new(found))));
        }
        self.effects = Some(effects);
    }
}
