//! Qué hay en un punto de la ventana.
//!
//! Con cada movimiento del ratón y cada paso de la rueda se pregunta lo mismo varias veces: a quién avisar, qué forma tiene el puntero, qué se movería. Se
//! busca una vez y se recuerda mientras no cambie nada de lo que se ve.

use faro_base::Point;
use faro_css::properties::Change;
use faro_dom::{NodeId, names};
use faro_layout::Hit;

use super::Core;

/// Lo que había en un punto.
pub(super) struct Look {
    at: Point,
    /// Las cajas, de delante hacia atrás.
    hits: Vec<Hit>,
    /// Los elementos, en el mismo orden, y por cuál de las cajas está ahí cada uno.
    elements: Vec<(NodeId, usize)>,
}

/// A quién le toca lo que haga la persona en un punto.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Touched {
    /// El elemento. Si ahí no hay ninguno que se pueda tocar, el diálogo que los tapa a todos o, sin él, el de la página.
    pub element: Option<NodeId>,
    /// La caja suya que está ahí, si hay alguna.
    pub hit: Option<Hit>,
}

impl Core {
    /// Los elementos que hay en un punto de la ventana, de delante hacia atrás.
    pub fn elements_at(&mut self, at: Point) -> Vec<NodeId> {
        self.look_at(at).map_or_else(Vec::new, |look| look.elements.iter().map(|(element, _)| *element).collect())
    }

    /// Lo primero que atrapa el ratón en un punto.
    pub fn first_hit(&mut self, at: Point) -> Option<Hit> {
        self.look_at(at);
        let (view, look) = (self.view.as_ref()?, self.look.as_ref()?);
        look.hits.iter().copied().find(|hit| view.tree.is_touchable(hit.id))
    }

    /// Lo primero que puede tocar la persona en un punto.
    pub fn touched(&mut self, at: Point) -> Touched {
        self.look_at(at);
        let (document, modal) = (&self.document, self.modal());
        let found = self.look.as_ref().and_then(|look| {
            let (element, hit) = look.elements.iter().find(|(element, _)| !self.is_inert(*element, modal))?;
            Some((*element, look.hits[*hit]))
        });
        let element = found.map(|(element, _)| element).or(modal);
        Touched {
            element: element.or_else(|| document.document_element(document.root())),
            hit: found.map(|(_, hit)| hit),
        }
    }

    /// Lo que se ve ya no está donde estaba.
    pub(super) fn forget_look(&mut self) {
        self.look = None;
        self.moves += 1;
    }

    /// Cuántas veces ha podido cambiar dónde está algo.
    pub(crate) fn moves(&self) -> u64 {
        self.moves
    }

    /// Cuántas veces ha podido cambiar dónde está algo por otra cosa que no sea desplazar una caja con barra.
    pub(crate) fn stirs(&self) -> u64 {
        self.stirs
    }

    /// Cuántas veces ha podido cambiar lo que mide algo.
    pub(crate) fn layouts(&self) -> u64 {
        self.layouts
    }

    /// Queda algo sin colocar, que al ponerse al día puede mover cosas.
    pub(crate) fn is_unsettled(&self) -> bool {
        !self.document.mutations().is_empty()
            || self.styles.is_dirty()
            || self.view.is_none()
            || self.stale > Change::Paint
    }

    fn look_at(&mut self, at: Point) -> Option<&Look> {
        self.catch_up_now();
        self.update_layout();
        self.compile_vectors();
        if self.look.as_ref().is_none_or(|look| look.at != at) {
            self.look = self.search(at);
        }
        #[cfg(debug_assertions)]
        self.check_look(at);
        self.look.as_ref()
    }

    /// En las pruebas, lo que se recuerda tiene que ser lo que saldría al buscarlo otra vez.
    #[cfg(debug_assertions)]
    fn check_look(&self, at: Point) {
        let boxes = |look: &Look| look.hits.iter().map(|hit| hit.id).collect::<Vec<_>>();
        let (Some(view), Some(look), Some(now)) = (&self.view, &self.look, self.search(at)) else { return };
        assert_eq!(boxes(look), boxes(&now), "en {at:?} había otra cosa");
        assert_eq!(look.elements, now.elements, "en {at:?} había otros elementos");
        let first = look.hits.iter().find(|hit| view.tree.is_touchable(hit.id));
        assert_eq!(first.map(|hit| hit.id), view.tree.hit_test(view.stacking(), &self.scroll, at).map(|hit| hit.id));
    }

    fn search(&self, at: Point) -> Option<Look> {
        let (view, document) = (self.view.as_ref()?, &self.document);
        let hits = view.tree.hit_test_drawings(view.stacking(), &self.scroll, at);
        let mut elements: Vec<(NodeId, usize)> = Vec::new();
        for (i, hit) in hits.iter().enumerate() {
            let mut add = |found: Option<NodeId>| {
                if let Some(element) = found.filter(|found| elements.iter().all(|(known, _)| known != found)) {
                    elements.push((element, i));
                }
            };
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
        Some(Look { at, hits, elements })
    }

    /// El diálogo que no deja tocar nada más, si hay alguno abierto.
    pub(super) fn modal(&self) -> Option<NodeId> {
        self.top_layer.iter().rev().copied().find(|node| self.document.is_html(*node, &names::DIALOG))
    }

    /// No se puede tocar: está en algo `inert`, o fuera del diálogo.
    fn is_inert(&self, element: NodeId, modal: Option<NodeId>) -> bool {
        for node in std::iter::successors(Some(element), |node| self.document.flat_parent(*node)) {
            if self.document.attr(node, &names::INERT).is_some() {
                return true;
            }
            if modal == Some(node) {
                return false;
            }
        }
        modal.is_some()
    }
}
