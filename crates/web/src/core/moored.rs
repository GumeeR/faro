//! Las cajas ancladas a otra (CSS Anchor Positioning 1), de un fotograma al siguiente.
//!
//! Lo que mueve a un ancla sin recolocar nada, como desplazar algo, se nota en lo que va con ella al preparar el siguiente fotograma, y no antes: hasta entonces
//! la página ve la posición de antes, como en Chromium. En ese momento se apunta también en cuál de sus alternativas cabía cada una, y mientras siga cabiendo no
//! cambia a otra.

use std::sync::Arc;

use faro_base::hash::HashMap;
use faro_base::{Lu, Point, Size};
use faro_css::PseudoElement;
use faro_css::properties::Change;
use faro_dom::NodeId;
use faro_layout::{Anchored, BoxId, LayoutTree, Pseudo, Recall, Source, layout_anchored};

use super::{Core, View};

/// Lo que se recuerda de las cajas ancladas.
#[derive(Default)]
pub(super) struct Moorings {
    recalls: HashMap<(NodeId, Option<Pseudo>), Recall>,
    /// El botón que ha abierto cada `popover`.
    openers: HashMap<NodeId, NodeId>,
    /// Puede que toque otro sitio aunque nadie mida otra cosa: hay otras reglas `@position-try`, o algo se transforma de otra manera.
    is_unsettled: bool,
}

impl Moorings {
    /// Olvida los nodos que ya no existen.
    pub(super) fn forget_freed(&mut self, is_alive: impl Fn(&NodeId) -> bool) {
        self.recalls.retain(|(node, _), _| is_alive(node));
        self.openers.retain(|popover, opener| is_alive(popover) && is_alive(opener));
    }

    pub(super) fn recall(&self, source: Source) -> Option<&Recall> {
        self.recalls.get(&key(source)?)
    }

    pub(super) fn opener(&self, popover: NodeId) -> Option<NodeId> {
        self.openers.get(&popover).copied()
    }

    pub(super) fn note_rules(&mut self) {
        self.is_unsettled = true;
    }

    pub(super) fn note_turned(&mut self) {
        self.is_unsettled = true;
    }

    /// Todo lo que había que volver a colocar ya lo está.
    pub(super) fn note_placed(&mut self) {
        self.is_unsettled = false;
    }
}

fn key(source: Source) -> Option<(NodeId, Option<Pseudo>)> {
    match source {
        Source::Element(node) => Some((node, None)),
        Source::Pseudo(node, which) => Some((node, Some(which))),
        _ => None,
    }
}

/// Lo que se ve de una caja anclada.
type Look = (BoxId, Point<Lu>, Size<Lu>, bool, (Point<Lu>, Point<Lu>));

impl Core {
    /// Un `popover` se abre desde un botón, o se cierra.
    pub fn set_opener(&mut self, popover: NodeId, opener: Option<NodeId>) {
        let before = match opener {
            Some(opener) => self.moorings.openers.insert(popover, opener),
            None => self.moorings.openers.remove(&popover),
        };
        if before != opener {
            self.relayout_element(popover);
        }
    }

    /// La página tiene cajas ancladas, o las tenía la última vez que se colocó.
    pub fn has_moorings(&self) -> bool {
        !self.moorings.recalls.is_empty() || self.view.as_ref().is_some_and(|view| !view.tree.anchored().is_empty())
    }

    /// Lleva las cajas ancladas a donde están ahora sus anclas, y apunta cómo han quedado. Va una vez por fotograma, con todo lo demás en su sitio.
    pub fn follow_anchors(&mut self) {
        let Some(view) = self.view.as_ref().filter(|view| !view.tree.anchored().is_empty()) else {
            self.moorings.recalls.clear();
            return;
        };
        let scroll = Arc::new(self.scroll.clone());
        let is_adrift = view.tree.has_adrift_anchors(&scroll);
        let before = is_adrift.then(|| self.looks(&view.tree));
        self.note_places(&scroll);
        let Some(before) = before else { return };
        self.place_anchored();
        self.note_places(&scroll);
        // Lo que solo se ha movido con su ancla ya lo ha movido también la ventana.
        if self.view.as_ref().is_some_and(|view| self.looks(&view.tree) != before) {
            self.stale = self.stale.max(Change::Paint);
        }
    }

    fn note_places(&mut self, scroll: &Arc<faro_layout::ScrollOffsets>) {
        let Some(view) = &self.view else { return };
        let known = std::mem::take(&mut self.moorings.recalls);
        let all = view.tree.anchored().iter().filter_map(|own| {
            let key = key(view.tree[own.id()].source)?;
            Some((key, own.recall(scroll, known.get(&key))))
        });
        self.moorings.recalls = all.collect();
    }

    /// Cómo se ve ahora cada caja anclada, si la ventana la lleva con su ancla.
    fn looks(&self, tree: &LayoutTree) -> Vec<Look> {
        let look = |own: &Anchored| {
            let (id, rect) = (own.id(), tree[own.id()].rect);
            // La ventana solo lleva las que se mueven lo mismo que su ancla.
            let is_carried = tree.pull(id).is_some_and(|pull| pull.is_plain);
            let drift = if is_carried { tree.anchor_drift(id, &self.scroll) } else { Point::default() };
            let at = rect.origin() + drift;
            // También puede alargar lo que se recorre de la caja con barra en la que está.
            let range = tree.containing_block(id).map(|container| tree[container].scroll_range()).unwrap_or_default();
            (id, at, rect.size(), tree.is_withheld(id), range)
        };
        tree.anchored().iter().map(look).collect()
    }

    /// Vuelve a colocar las cajas ancladas, y nada más.
    fn place_anchored(&mut self) {
        let Some(mut view) = self.view.take() else { return };
        // Pueden medir otra cosa, y están en otro sitio aunque nadie haya desplazado nada de lo que las contiene.
        (self.stirs, self.layouts) = (self.stirs + 1, self.layouts + 1);
        let mut memory = std::mem::take(&mut self.text_memory);
        let contents = self.contents();
        layout_anchored(&mut view.tree, &self.document, &self.styles, &contents, &self.fonts, &mut memory);
        self.text_memory = memory;
        #[cfg(debug_assertions)]
        self.check_layout(&view.tree);
        self.view = Some(View::new(view.tree));
        self.moorings.note_placed();
        self.forget_look();
    }

    /// Coloca las cajas ancladas si lo que ha cambiado solo les importa a ellas.
    pub(super) fn apply_placements(&mut self) {
        let has_any = self.view.as_ref().is_some_and(|view| !view.tree.anchored().is_empty());
        if std::mem::take(&mut self.moorings.is_unsettled) && has_any {
            self.place_anchored();
            self.stale = self.stale.max(Change::Paint);
        }
    }

    /// Lo que dice `getComputedStyle` de esa propiedad puede depender de dónde se coloque la caja, aunque en las demás no.
    pub(super) fn may_be_worn(&self, node: NodeId, pseudo: Option<&PseudoElement>, name: &str) -> bool {
        let is_placing =
            matches!(name, "position-area" | "align-self" | "justify-self" | "place-self" | "position-anchor");
        let is_limit = name.starts_with("min-") || name.starts_with("max-");
        (is_placing || is_limit) && {
            let style = self.styles.style(node).filter(|_| pseudo.is_none());
            // Los de un pseudoelemento no se guardan: con que haya alguna caja anclada, se mira.
            style.map_or(self.has_moorings(), |s| s.asks_anchors() || !s.position_try_fallbacks().is_empty())
        }
    }

    /// Una caja anclada, que lleva puesto un estilo que no es exactamente el de sus reglas.
    pub(super) fn anchored(&self, node: NodeId, pseudo: Option<&PseudoElement>) -> Option<(&LayoutTree, &Anchored)> {
        let tree = &self.view.as_ref()?.tree;
        let is_it = |own: &&Anchored| match tree[own.id()].source {
            Source::Element(known) => known == node && pseudo.is_none(),
            Source::Pseudo(known, which) => known == node && pseudo == Some(&PseudoElement::from(which)),
            _ => false,
        };
        Some((tree, tree.anchored().iter().find(is_it)?))
    }
}
