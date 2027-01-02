//! Qué mueve la rueda: las cajas con barra que hay en un punto, de dentro afuera, y cuál de ellas se queda con cada empujón.
//!
//! Se decide como lo hace Chromium. El camino va por la caja que contiene a cada una y no por el documento: algo fijo o absoluto se escapa de las cajas con
//! barra en las que está escrito. Se mueve la primera que pueda hacerlo hacia ahí en alguno de los dos ejes, y lo que le sobre se pierde. Una con
//! `overscroll-behavior` corta el camino aunque no se pueda mover.

use faro_base::{Lu, Point};
use faro_css::values::{Overflow, OverscrollBehavior, PositionScheme};
use faro_dom::{Mutation, Name, NodeId, names};
use faro_layout::{BoxId, LayoutTree, Source};

use super::{Core, View};
use crate::ramp::Urge;

/// Una caja con barra del camino de la rueda. Solo están las que la notan: las que se pueden mover y las que cortan el paso a las de fuera.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(crate) struct Stop {
    id: BoxId,
    /// De quién es. La ventana es la del documento.
    pub node: NodeId,
    /// La puede mover la persona, a lo ancho y a lo alto. Con `overflow: hidden` solo lo hacen los guiones.
    pub is_for_person: [bool; 2],
    /// Se queda con lo que le sobra, a lo ancho y a lo alto.
    pub keeps_rest: [bool; 2],
}

/// Lo que ha pasado con un empujón.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(crate) enum Push {
    /// Se mueve esa caja, y si ya se ha notado: lo que va poco a poco aún no ha empezado, y un panel táctil avanza menos de un píxel por vez.
    Moved(NodeId, bool),
    /// Nada: quien ha oído a la persona la acaba de mandar a otro sitio, y va allí.
    Led,
    /// Nada, y lo de fuera tampoco se puede mover.
    Held,
    /// Nada: aquí no había a dónde ir.
    Nothing,
}

impl Core {
    /// El camino de la rueda en un punto de la ventana. Con `is_locked`, la persona no puede mover la página entera.
    pub fn stops_at(&mut self, at: Point, is_locked: bool) -> Vec<Stop> {
        let touched = self.touched(at).hit.map(|hit| hit.id);
        let Some(view) = &self.view else { return Vec::new() };
        let tree = &view.tree;
        // En el borde de una caja manda la de fuera: lo que se desplaza empieza más adentro.
        let is_inside = |id: BoxId| {
            let Some(local) = tree.from_viewport(id, at, &self.scroll) else { return true };
            // Por píxeles enteros de la pantalla, que es como se dibuja.
            let (area, shift) = (tree[id].padding_box().to_f32(), at - local);
            let snap = |side: f32, shift: f32| ((side + shift) * self.scale).round() / self.scale - shift;
            (snap(area.x, shift.x)..snap(area.right(), shift.x)).contains(&local.x)
                && (snap(area.y, shift.y)..snap(area.bottom(), shift.y)).contains(&local.y)
        };
        let start = touched.and_then(|id| {
            let is_on_edge = !tree[id].is_fragmented() && tree[id].is_scroll_container() && !is_inside(id);
            if is_on_edge { tree.containing_block(id) } else { Some(id) }
        });
        self.stops(view, start, is_locked)
    }

    /// El camino desde un elemento, que es el que sigue el teclado.
    pub fn stops_from(&mut self, element: NodeId, is_locked: bool) -> Vec<Stop> {
        self.update_layout();
        let Some(view) = &self.view else { return Vec::new() };
        let around = std::iter::successors(Some(element), |node| self.document.flat_parent(*node));
        self.stops(view, around.filter_map(|node| view.tree.box_of(node)).next(), is_locked)
    }

    /// Las cajas con barra de un camino que empieza en una caja, o que solo tiene la ventana.
    fn stops(&self, view: &View, start: Option<BoxId>, is_locked: bool) -> Vec<Stop> {
        let tree = &view.tree;
        let start = Some(start.unwrap_or(tree.root()));
        let all = std::iter::successors(start, |id| tree.containing_block(*id));
        let all = all.filter_map(|id| self.stop(tree, id));
        let all = all.map(|stop| match is_locked && stop.id == tree.root() {
            true => Stop { is_for_person: [false; 2], ..stop },
            false => stop,
        });
        // Detrás de una que se queda con todo lo que le sobra no hay nada que se pueda mover.
        let mut is_over = false;
        let is_reached = |stop: &Stop| !std::mem::replace(&mut is_over, stop.keeps_rest == [true; 2]);
        all.filter(|stop| stop.is_felt(tree)).take_while(is_reached).collect()
    }

    fn stop(&self, tree: &LayoutTree, id: BoxId) -> Option<Stop> {
        let b = &tree[id];
        // Lo que se ha desplazado se apunta por nodo, y el de un `::before` ya es el de su elemento.
        if b.is_fragmented()
            || !b.is_scroll_container()
            || !matches!(b.source, Source::Element(_) | Source::Viewport(_))
        {
            return None;
        }
        // El `overflow` de `<body>` puede pasar a la ventana; su `overscroll-behavior`, no: el de la ventana es siempre el de `<html>`.
        let style = if id == tree.root() {
            self.document.document_element(self.document.root()).and_then(|html| self.styles.style(html))
        } else {
            Some(&b.style)
        };
        let keeps = |how: &OverscrollBehavior| matches!(how, OverscrollBehavior::Contain | OverscrollBehavior::None);
        Some(Stop {
            id,
            node: tree.node_of(id),
            is_for_person: b.overflow.map(|how| matches!(how, Overflow::Auto | Overflow::Scroll)),
            keeps_rest: style.map_or([false; 2], |s| [s.overscroll_behavior_x(), s.overscroll_behavior_y()].map(keeps)),
        })
    }

    /// En algún sitio del documento hay algo que nota la rueda.
    pub fn has_stops(&self, is_locked: bool) -> bool {
        let Some(view) = &self.view else { return false };
        let tree = &view.tree;
        let is_felt = |id: BoxId| self.stop(tree, id).is_some_and(|stop| stop.is_felt(tree));
        !self.stops(view, None, is_locked).is_empty()
            || *view.has_stops.get_or_init(|| tree.ids().filter(|id| *id != tree.root()).any(is_felt))
    }

    /// Los elementos en los que se ha escrito alguna vez una función para la rueda, y que siguen en la página.
    pub fn wheel_attributes(&self) -> impl Iterator<Item = NodeId> + '_ {
        self.wheel_attributes.iter().copied().filter(|node| self.document.is_connected(*node))
    }

    /// Mira si un cambio del documento trae algún `onwheel`.
    pub(super) fn note_wheel_attributes(&mut self, mutations: &[Mutation]) {
        for mutation in mutations {
            match mutation {
                Mutation::Children { added, .. } => self.find_wheel_attributes(added),
                Mutation::Attribute { element, name, .. } if is_for_wheel(name) => {
                    self.wheel_attributes.insert(*element);
                }
                _ => {}
            }
        }
    }

    /// Busca los que haya en unos árboles, también dentro de los de sombra.
    pub(super) fn find_wheel_attributes(&mut self, tops: &[NodeId]) {
        let mut pending = tops.to_vec();
        while let Some(top) = pending.pop() {
            for node in self.document.inclusive_descendants(top) {
                let Some(element) = self.document.element(node) else { continue };
                pending.extend(element.shadow_root());
                if element.attrs().iter().any(|attr| is_for_wheel(attr.local_name())) {
                    self.wheel_attributes.insert(node);
                }
            }
        }
        // Los que ya no están en ningún sitio se quitan cada vez que se dobla la lista.
        if self.wheel_attributes.len().is_power_of_two() {
            self.wheel_attributes.retain(|node| self.document.is_alive(*node));
        }
    }

    /// Empuja la primera caja de un camino que se pueda mover hacia ahí, y solo esa. Con un [`Urge`], poco a poco.
    pub fn push(&mut self, stops: &[Stop], by: Point, urge: Option<Urge>) -> Push {
        for stop in stops {
            let Some(view) = &self.view else { break };
            let mut now = view.tree.exact_offset(stop.id, &self.scroll);
            if urge.is_some() {
                now = now + self.left_to_ride(stop.node);
            }
            let (min, max) = view.tree.scroll_range(stop.id);
            let to = |now: Lu, by: f32, min: Lu, max: Lu, can: bool| {
                if can { (now + Lu::from_f32(by)).max(min).min(max) } else { now }
            };
            let [across, down] = stop.is_for_person;
            let to = Point::new(to(now.x, by.x, min.x, max.x, across), to(now.y, by.y, min.y, max.y, down));
            if to != now {
                if self.is_starting(stop.node) {
                    return Push::Led;
                }
                self.stop_glide(stop.node);
                let is_moved = match urge {
                    Some(urge) => {
                        self.ride(stop.node, to - now, urge);
                        false
                    }
                    None => {
                        self.stop_ride(stop.node);
                        self.lead(stop.node, to)
                    }
                };
                return Push::Moved(stop.node, is_moved);
            }
            if by.x != 0.0 && stop.keeps_rest[0] || by.y != 0.0 && stop.keeps_rest[1] {
                return Push::Held;
            }
        }
        Push::Nothing
    }

    /// La persona mueve justo eso la caja con barra de un nodo, y lo que se estuviera moviendo solo se para. Devuelve si se ha notado. Con `is_start` es el
    /// principio de algo que llegará poco a poco, y se suma a lo que ya hubiera pedido ella.
    pub fn shift(&mut self, node: NodeId, by: Point<Lu>, is_start: bool) -> bool {
        let nudged = self.nudge(node, by);
        if nudged.is_some() || is_start {
            self.stop_glide(node);
        }
        if nudged.is_some() && !is_start {
            self.stop_ride(node);
        }
        nudged == Some(true)
    }

    /// Lo mismo con un paso de los que da la ventana después de una muesca, salvo que la página la esté llevando ya a otro sitio.
    pub fn follow(&mut self, node: NodeId, by: Point<Lu>) -> bool {
        !self.is_gliding(node) && self.nudge(node, by) == Some(true)
    }

    /// La persona mueve una caja con barra, sin salirse de lo que hay. `None` si hacia ahí ya no queda nada; si no, si se ha notado.
    pub(super) fn nudge(&mut self, node: NodeId, by: Point<Lu>) -> Option<bool> {
        self.update_layout();
        let tree = &self.view.as_ref()?.tree;
        let is_root = node == self.document.root();
        let id = if is_root { tree.root() } else { tree.box_of(node).filter(|id| tree[*id].can_scroll())? };
        let (now, (min, max)) = (tree.exact_offset(id, &self.scroll), tree.scroll_range(id));
        let to = Point::new((now.x + by.x).max(min.x).min(max.x), (now.y + by.y).max(min.y).min(max.y));
        (to != now).then(|| self.lead(node, to))
    }

    /// La persona lleva una caja con barra hasta ahí. Devuelve si se nota.
    fn lead(&mut self, node: NodeId, to: Point<Lu>) -> bool {
        let is_moved = self.scroll.lead(node, to, self.scale);
        if is_moved {
            self.note_scrolled(node);
        }
        is_moved
    }

    /// Apunta por dónde va una caja con barra, que es un píxel entero. Devuelve si no iba ya por ahí.
    pub(crate) fn put(&mut self, node: NodeId, to: Point<Lu>) -> bool {
        let is_moved = self.scroll.get(node) != to;
        if is_moved || self.scroll.exact(node) != to {
            self.scroll.set(node, to);
        }
        if is_moved {
            self.note_scrolled(node);
        }
        is_moved
    }

    fn note_scrolled(&mut self, node: NodeId) {
        self.forget_anchors(node);
        self.forget_look();
        self.note_shift(node);
    }

    /// La caja con barra más interior con la que se mueve lo que hay en la caja de un nodo. Ninguna si al desplazar la página se queda donde está, o se
    /// mueve de otra manera.
    pub(crate) fn carrier(&self, node: NodeId) -> Option<NodeId> {
        let tree = &self.view.as_ref()?.tree;
        let mut at = tree.box_of(node)?;
        loop {
            let b = &tree[at];
            let (min, max) = tree.scroll_range(at);
            if at == tree.root() || !b.is_fragmented() && b.is_scroll_container() && min != max {
                return Some(tree.node_of(at));
            }
            let is_sticky = |id: &BoxId| tree[*id].position() == PositionScheme::Sticky;
            let mut inlines = tree.flow_ancestors(at).take_while(|id| tree[*id].is_fragmented());
            let is_held = tree.is_fixed_to_viewport(at) || tree.pull(at).is_some();
            if is_held || is_sticky(&at) || inlines.any(|id| is_sticky(&id)) {
                return None;
            }
            at = tree.containing_block(at)?;
        }
    }
}

/// Un atributo con una función para la rueda.
fn is_for_wheel(name: &Name) -> bool {
    *name == names::ONWHEEL || *name == names::ONMOUSEWHEEL
}

impl Stop {
    /// Se puede mover o corta el paso.
    fn is_felt(&self, tree: &LayoutTree) -> bool {
        let (min, max) = tree.scroll_range(self.id);
        let [across, down] = self.is_for_person;
        across && min.x != max.x || down && min.y != max.y || self.keeps_rest != [false; 2]
    }
}
