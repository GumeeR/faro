//! Lo que se está mirando no se mueve cuando cambia de alto lo que tiene por encima (CSS Scroll Anchoring 1).
//!
//! Antes de recolocar la página se elige en cada caja con barra algo de lo que se ve, su ancla, y después se desplaza la caja lo que se haya movido. Está hecho
//! como en Chromium también en lo que la norma deja abierto: a qué se renuncia, cuándo se olvida un ancla y cuándo se cuenta a la página.

use std::cmp::Reverse;

use faro_base::hash::{HashMap, HashSet};
use faro_base::{Lu, Point, Sides};
use faro_css::ComputedStyle;
use faro_css::properties::{Change, LonghandId};
use faro_css::values::{AutoOr, LengthOrPercentage, OverflowAnchor, PositionScheme};
use faro_dom::{Mutation, NodeId};
use faro_layout::{BoxId, LayoutTree, Source, overflow_source};

use super::Core;

/// Lo que se recuerda de una recolocación a otra.
#[derive(Default)]
pub(super) struct Anchors {
    /// La de cada caja con barra. La de la ventana va con el documento.
    held: HashMap<NodeId, Anchor>,
    /// Elementos que han cambiado de sitio sin que Chromium los vuelva a colocar, y su ancho: mientras no lo haga, ninguna caja se ajusta a través de
    /// ellos.
    shaken: HashMap<NodeId, Lu>,
    /// Los que lo han hecho en esta vuelta.
    light: HashSet<NodeId>,
    /// Lo que se ha quitado o puesto desde que se colocaron las cajas, o genera otra clase de caja. Lo que llevan dentro tampoco vale.
    fresh: HashSet<NodeId>,
    /// Los elementos que han cambiado de sitio o de medidas.
    changed: HashSet<NodeId>,
    /// Por dónde iba cada caja antes de que la moviera una recolocación, hasta que se cuente.
    before: HashMap<NodeId, Point<Lu>>,
    /// Las que hay que contar en el próximo fotograma.
    due: Vec<NodeId>,
}

impl Anchors {
    /// Olvida los nodos que ya no existen.
    pub(super) fn forget_freed(&mut self, is_alive: impl Fn(&NodeId) -> bool) {
        self.held.retain(|node, _| is_alive(node));
        self.shaken.retain(|node, _| is_alive(node));
        self.before.retain(|node, _| is_alive(node));
        self.changed.retain(&is_alive);
        self.due.retain(is_alive);
    }
}

/// Lo que no se tiene que mover. Las cajas son otras después de recolocar, y se busca por su origen.
#[derive(Clone, Copy)]
struct Anchor {
    source: Source,
    /// A qué distancia estaba del borde de arriba de la caja con barra cuando se eligió.
    top: f32,
}

/// Una caja con barra que puede haber que ajustar.
struct Hold {
    scroller: NodeId,
    anchor: Anchor,
    /// Algo entre las dos ha cambiado, y si el ancla se mueve es que se quería mover.
    is_off: bool,
}

/// Las cajas que hay que ajustar cuando esté todo colocado, de dentro afuera.
#[derive(Default)]
pub(super) struct Holds(Vec<Hold>);

/// Lo que le ha pasado a un elemento, visto desde un ancla.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Shake {
    /// Se mueve, pero Chromium no lo vuelve a colocar.
    Light,
    Full,
}

impl Core {
    /// Apunta lo que ha entrado o ha salido del documento.
    pub(super) fn note_fresh(&mut self, mutations: &[Mutation]) {
        if self.scroll.is_empty() {
            return;
        }
        for mutation in mutations {
            if let Mutation::Children { added, removed, .. } = mutation {
                self.anchors.fresh.extend(added.iter().chain(removed));
            }
        }
    }

    /// Mira qué estilos han cambiado desde que se colocaron las cajas. Devuelve si hay que buscar anclas aunque no haya que recolocar nada.
    fn note_shakes(&mut self) -> bool {
        let Some(view) = self.view.as_ref().filter(|_| !self.scroll.is_empty()) else { return false };
        let (tree, document, anchors) = (&view.tree, &self.document, &mut self.anchors);
        let (mut is_full, mut freed) = (false, Vec::new());
        for node in &self.repaint {
            let Some(id) = tree.box_of(*node) else { continue };
            let old = &tree[id].style;
            let Some(new) = self.styles.style(*node).filter(|new| new.display() == old.display()) else {
                anchors.fresh.insert(*node);
                continue;
            };
            if std::sync::Arc::ptr_eq(old, new) {
                continue;
            }
            if old.overflow_anchor() != new.overflow_anchor() {
                freed.extend(document.flat_parent(*node));
            }
            match shake(old, new) {
                Some(Shake::Light) => {
                    anchors.shaken.insert(*node, tree[id].rect.width);
                    anchors.light.insert(*node);
                    continue;
                }
                Some(Shake::Full) => anchors.changed.insert(*node),
                None => continue,
            };
            is_full = true;
            if old.position().is_out_of_flow() != new.position().is_out_of_flow() {
                // Una cabecera que se queda fija ya deja su hueco, o no: lo sabe la página.
                let holder =
                    tree.flow_ancestors(id).find(|a| !tree[*a].is_fragmented() && tree[*a].is_scroll_container());
                anchors.changed.extend(holder.map(|holder| tree.node_of(holder)));
            }
        }
        // Quizá la que había ya no puede serlo, o ahora hay otra antes.
        freed.into_iter().for_each(|outer| self.forget_anchors(outer));
        is_full
    }

    /// Lo que va antes de cada recolocación: elige las anclas que falten y mira cuáles no valen. `is_placed` si no hay que recolocar nada.
    pub(super) fn hold_anchors(&mut self, holds: &mut Option<Holds>, is_placed: bool) {
        let is_full = self.note_shakes();
        let Some(view) = self.view.as_ref().filter(|_| !self.scroll.is_empty()) else { return };
        if is_placed && !is_full {
            return;
        }
        let tree = &view.tree;
        if let Some(Holds(known)) = holds {
            // Otra vuelta por los contenedores de consultas. Las anclas son las mismas.
            for hold in known {
                hold.is_off |= self.is_shaken(tree, hold.scroller, hold.anchor);
            }
        } else {
            let mut found: Vec<(BoxId, NodeId)> =
                self.scroll.nodes().filter_map(|n| Some((self.scroller(tree, n)?, n))).collect();
            // Un padre va siempre antes que sus hijos.
            found.sort_by_key(|(id, _)| Reverse(*id));
            let held = std::mem::take(&mut self.anchors.held);
            let mut all = Vec::new();
            for (id, scroller) in found {
                let Some((anchor, is_used)) = self.hold(tree, id, scroller, held.get(&scroller)) else { continue };
                self.anchors.held.insert(scroller, anchor);
                if is_used {
                    let is_off = self.is_shaken(tree, scroller, anchor);
                    all.push(Hold { scroller, anchor, is_off });
                }
            }
            *holds = Some(Holds(all));
        }
        self.calm_down();
    }

    /// La caja con barra de un nodo en el que hay algo desplazado.
    fn scroller(&self, tree: &LayoutTree, node: NodeId) -> Option<BoxId> {
        if node == self.document.root() {
            return Some(tree.root());
        }
        tree.box_of(node).filter(|id| !tree[*id].is_fragmented() && tree[*id].is_scroll_container())
    }

    /// El ancla de una caja con barra, y si ahora se usa. Ninguna si no está desplazada a lo alto o si no se ve nada que lo pueda ser.
    fn hold(&self, tree: &LayoutTree, id: BoxId, scroller: NodeId, known: Option<&Anchor>) -> Option<(Anchor, bool)> {
        if tree.scroll_offset(id, &self.scroll).y == Lu::ZERO || self.is_fresh(scroller) {
            return None;
        }
        let known =
            known.filter(|anchor| !self.is_fresh(node_of(anchor.source)) && find(tree, anchor.source).is_some());
        let (html, root) = (self.document.document_element(self.document.root()), id == tree.root());
        let ruler = if root { overflow_source(&self.document, &self.styles, html?) } else { Some(scroller) };
        let style = self.styles.style(ruler?)?;
        if *style.overflow_anchor() == OverflowAnchor::None {
            // La que tuviera se queda como estaba.
            return known.map(|anchor| (*anchor, false));
        }
        let anchor = known.copied().or_else(|| {
            // El hueco de la ventana lo dice siempre `<html>`.
            let margin = scroll_padding(if root { self.styles.style(html?)? } else { style }, tree, id);
            let found = tree.find_anchor(id, margin, &self.scroll, &self.styles, &|node| self.is_fresh(node))?;
            Some(Anchor { source: tree[found].source, top: tree.anchor_area(found, id, &self.scroll)?.y })
        })?;
        Some((anchor, true))
    }

    /// Ha cambiado algo entre un ancla y su caja con barra, las dos incluidas.
    fn is_shaken(&self, tree: &LayoutTree, scroller: NodeId, anchor: Anchor) -> bool {
        let Anchors { shaken, changed, .. } = &self.anchors;
        if shaken.is_empty() && changed.is_empty() {
            return false;
        }
        let is_shaken = |node: NodeId| shaken.contains_key(&node) || changed.contains(&node);
        let around =
            find(tree, anchor.source).into_iter().flat_map(|id| std::iter::once(id).chain(tree.flow_ancestors(id)));
        let mut nodes = around.filter_map(|id| match tree[id].source {
            Source::Element(node) | Source::Viewport(node) => Some(node),
            _ => None,
        });
        is_shaken(scroller) || nodes.by_ref().take_while(|node| *node != scroller).any(is_shaken)
    }

    /// Un nodo, o algo que lo contiene, se ha quitado o puesto después de colocar las cajas.
    fn is_fresh(&self, node: NodeId) -> bool {
        let fresh = &self.anchors.fresh;
        !fresh.is_empty()
            && std::iter::successors(Some(node), |n| self.document.flat_parent(*n)).any(|n| fresh.contains(&n))
    }

    /// Lo que Chromium va a recolocar en esta vuelta deja de estorbar en la siguiente: los elementos en los que ha cambiado algo y los que los contienen.
    fn calm_down(&mut self) {
        let Anchors { shaken, changed, light, .. } = &mut self.anchors;
        changed.clear();
        let light = std::mem::take(light);
        if shaken.is_empty() {
            return;
        }
        let Some(nodes) = self.changes.nodes() else { return shaken.clear() };
        let mut seen: HashSet<NodeId> = HashSet::default();
        for node in nodes.filter(|node| !light.contains(node)) {
            let mut at = Some(node);
            while let Some(node) = at.filter(|node| seen.insert(*node)) {
                at = self.document.flat_parent(node);
            }
        }
        shaken.retain(|node, _| !seen.contains(node));
    }

    /// Lo que va después de recolocar: nadie se queda más allá de lo que hay, y lo que se miraba vuelve a donde estaba.
    pub(super) fn adjust_to_anchors(&mut self, holds: Option<Holds>) {
        self.anchors.fresh.clear();
        let Some(Holds(holds)) = holds else { return };
        let Some(view) = self.view.take() else { return };
        let tree = &view.tree;
        // Con otro ancho hay que volver a colocarlo todo.
        self.anchors.shaken.retain(|node, width| tree.box_of(*node).is_some_and(|id| tree[id].rect.width == *width));
        for node in self.scroll.nodes().collect::<Vec<_>>() {
            if let Some(id) = self.scroller(tree, node) {
                self.carry(node, tree.scroll_offset(id, &self.scroll));
            } else if !self.document.is_alive(node) {
                self.scroll.set(node, Point::default());
            }
        }
        for Hold { scroller, anchor, is_off } in holds {
            let place = self.scroller(tree, scroller).zip(find(tree, anchor.source));
            let area = place.and_then(|(id, at)| tree.anchor_area(at, id, &self.scroll));
            let (Some((id, _)), Some(area)) = (place, area) else {
                self.anchors.held.remove(&scroller);
                continue;
            };
            // Lo que se ve moverse son píxeles enteros.
            let snap = |y: f32| (y * self.scale).round() / self.scale;
            let by = Lu::from_f32_round(snap(area.y) - snap(anchor.top));
            if by == Lu::ZERO {
                continue;
            }
            if is_off {
                self.anchors.held.remove(&scroller);
                continue;
            }
            let (now, (min, max)) = (tree.scroll_offset(id, &self.scroll), tree.scroll_range(id));
            self.carry(scroller, Point::new(now.x, (now.y + by).max(min.y).min(max.y)));
        }
        self.view = Some(view);
    }

    /// Lleva una caja con barra a donde la deja una recolocación. No es que alguien la desplace: se queda con su ancla.
    fn carry(&mut self, node: NodeId, to: Point<Lu>) {
        let from = self.scroll.get(node);
        if from != to {
            self.anchors.before.entry(node).or_insert(from);
            self.scroll.set(node, to);
            self.forget_look();
            self.note_shift(node);
        }
    }

    /// Alguien desplaza una caja con barra: lo que se mira en ella es otra cosa, y también en las que la contienen.
    pub(super) fn forget_anchors(&mut self, node: NodeId) {
        let held = &mut self.anchors.held;
        if !held.is_empty() {
            held.remove(&self.document.root());
            for node in std::iter::successors(Some(node), |n| self.document.flat_parent(*n)) {
                held.remove(&node);
            }
        }
    }

    // ------------------------------------------------------------------ contarlo

    /// Hace falta un fotograma para saber si las recolocaciones han movido alguna caja con barra, o para contarlo.
    pub fn owes_shifts(&self) -> bool {
        let Anchors { before, due, .. } = &self.anchors;
        !before.is_empty() || !due.is_empty() || !self.scroll.is_empty() && self.is_unsettled()
    }

    /// Se acaba un fotograma. Las cajas que no están donde estaban al acabar el anterior se cuentan en el siguiente; una que ha ido y ha vuelto, no.
    pub fn settle_shifts(&mut self) {
        for (node, from) in std::mem::take(&mut self.anchors.before) {
            if self.scroll.get(node) != from && !self.anchors.due.contains(&node) {
                self.anchors.due.push(node);
            }
        }
        // La ventana, la primera.
        self.anchors.due.sort_unstable_by_key(|node| node.index());
    }

    /// Las cajas que han movido las recolocaciones, para contarlo.
    pub fn take_shifts(&mut self) -> Vec<NodeId> {
        std::mem::take(&mut self.anchors.due)
    }

    /// Alguien ha desplazado una caja y ya se cuenta por eso. Devuelve si con ello ha vuelto a donde estaba antes de que la moviera una recolocación.
    pub fn is_back(&mut self, node: NodeId) -> bool {
        self.anchors.before.remove(&node).is_some_and(|from| from == self.scroll.get(node))
    }
}

/// El nodo del que sale un ancla.
fn node_of(source: Source) -> NodeId {
    match source {
        Source::Viewport(node)
        | Source::Element(node)
        | Source::Pseudo(node, _)
        | Source::Text(node)
        | Source::Generated(node) => node,
        Source::Anonymous => unreachable!("lo anónimo no puede ser un ancla"),
    }
}

/// La caja que sale de ahí.
fn find(tree: &LayoutTree, source: Source) -> Option<BoxId> {
    let id = tree.box_of(node_of(source))?;
    let Source::Pseudo(..) = source else { return Some(id) };
    // Está dentro de la de su elemento, suelta o en una caja anónima.
    let mut pending = vec![id];
    while let Some(id) = pending.pop() {
        for child in tree[id].children() {
            match tree[*child].source {
                own if own == source => return Some(*child),
                Source::Anonymous => pending.push(*child),
                _ => {}
            }
        }
    }
    None
}

/// Lo que tapa por cada lado `scroll-padding`.
pub(super) fn scroll_padding(style: &ComputedStyle, tree: &LayoutTree, scroller: BoxId) -> Sides<Lu> {
    let view = tree[scroller].padding_box().to_f32();
    let side = |v: &AutoOr<LengthOrPercentage>, whole: f32| Lu::from_f32(v.value().map_or(0.0, |v| v.resolve(whole)));
    Sides::new(
        side(style.scroll_padding_top(), view.height),
        side(style.scroll_padding_right(), view.width),
        side(style.scroll_padding_bottom(), view.height),
        side(style.scroll_padding_left(), view.width),
    )
}

/// Lo que dice de un elemento su cambio de estilo. `None` si no estorba a ningún ancla.
fn shake(old: &ComputedStyle, new: &ComputedStyle) -> Option<Shake> {
    use LonghandId as L;
    const SIZES: [L; 14] = [
        L::Width,
        L::MinWidth,
        L::MaxWidth,
        L::Height,
        L::MinHeight,
        L::MaxHeight,
        L::MarginTop,
        L::MarginRight,
        L::MarginBottom,
        L::MarginLeft,
        L::PaddingTop,
        L::PaddingRight,
        L::PaddingBottom,
        L::PaddingLeft,
    ];
    const INSETS: [L; 4] = [L::Top, L::Right, L::Left, L::Bottom];
    const TRANSFORMS: [L; 8] = [
        L::Transform,
        L::Translate,
        L::Rotate,
        L::Scale,
        L::Perspective,
        L::PerspectiveOrigin,
        L::TransformOrigin,
        L::TransformBox,
    ];
    let has = |list: &[L]| list.iter().any(|id| !old.same(new, *id));
    if old.position() != new.position() || old.effective_zoom() != new.effective_zoom() || has(&SIZES) {
        return Some(Shake::Full);
    }
    let (is_moved, is_transformed) = (has(&INSETS), has(&TRANSFORMS));
    if !is_moved && !is_transformed {
        return None;
    }
    let is_placed_again = match new.position() {
        PositionScheme::Sticky => is_moved,
        // De abajo depende cuánto mide; de los demás lados, solo dónde está.
        PositionScheme::Absolute | PositionScheme::Fixed if !old.same(new, L::Bottom) => true,
        // Empieza a contener lo fijo que lleve dentro, o deja de hacerlo.
        _ => is_transformed && old.contains_fixed() != new.contains_fixed(),
    };
    let moves = |id: &L| id.change() > Change::Paint && !INSETS.contains(id) && !old.same(new, *id);
    let is_full = is_placed_again || L::ALL.iter().filter(|id| !id.is_logical()).any(moves);
    Some(if is_full { Shake::Full } else { Shake::Light })
}
