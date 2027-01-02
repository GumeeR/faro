//! Lo que se mueve sin la página: lo que lleva dentro cada caja con barra, las cajas `sticky` y las que están ancladas a otra.
//!
//! Se escribe en coordenadas propias, y al desplazar algo solo cambia cómo se pasa de unas a otras. Cuando moverlo no es solo trasladarlo, se escribe donde
//! está y se apunta que esa caja con barra no se puede mover sola.
//!
//! Lo que se anima con transformaciones u opacidad, lo mismo, pero según la hora.

use std::sync::Arc;

use faro_base::{Lu, Point, Size};
use faro_css::values::{BackfaceVisibility, Matrix4, Overflow, OverscrollBehavior};
use faro_layout::{BoxId, Source};

use super::effects::border_box;
use super::{Painter, Place, Plane};
use crate::list::SpaceId;
use crate::moves::{Motion, Moving};
use crate::roll::Scroller;
use crate::sheet::Pegged;

/// Lo que se sabe de una caja que se puede desplazar.
#[derive(Clone, Copy)]
pub(super) struct Bar {
    /// Su puesto en el rollo. `None` si no hace falta que esté: no hay a dónde ir.
    index: Option<usize>,
    /// Lo que lleva dentro va en coordenadas propias.
    has_content: bool,
    /// Lo que se resta al sitio de lo que lleva dentro.
    by: Point<Lu>,
    /// Las últimas coordenadas en las que se ha visto, y las de lo que lleva dentro: casi siempre son las mismas.
    last: Option<(SpaceId, SpaceId)>,
}

impl Painter<'_> {
    /// Apunta la ventana, que va siempre la primera.
    pub(super) fn add_window(&mut self) {
        let root = self.tree.root();
        if let Some(place) = self.places(root).first().copied() {
            self.inside(root, &place);
        }
    }

    /// Lleva `inner`, un sitio de dentro de una caja con barra, a donde está lo que contiene. `place` es el de la caja.
    pub(super) fn scrolled(&mut self, id: BoxId, place: &Place, inner: &mut Place) {
        let bar = match self.bars.get(&id) {
            Some(bar) => *bar,
            None => {
                let bar = self.bar(id, place, inner);
                self.bars.insert(id, bar);
                bar
            }
        };
        inner.at = inner.at - bar.by;
        let Some(index) = bar.index else { return };
        if !bar.has_content {
            self.out.add_port(index, inner.clip);
            return;
        }
        if let Some((outer, content)) = bar.last.filter(|(outer, _)| *outer == place.space) {
            debug_assert_eq!(self.contents.get(&(outer, id)), Some(&content));
            inner.space = content;
            return;
        }
        let key = (place.space, id);
        inner.space = match self.contents.get(&key) {
            Some(space) => *space,
            None => {
                self.out.add_port(index, inner.clip);
                let space = self.out.content(index, place.space, inner.clip);
                self.add_plane(space, place.space);
                self.contents.insert(key, space);
                space
            }
        };
        self.bars.insert(id, Bar { last: Some((place.space, inner.space)), ..bar });
    }

    /// Averigua lo que hay que saber de una caja con barra, y la apunta en el rollo si se puede mover o si corta el paso a las de fuera.
    fn bar(&mut self, id: BoxId, place: &Place, inner: &Place) -> Bar {
        let tree = self.tree;
        let b = &tree[id];
        let (offset, (min, max)) = (tree.scroll_offset(id, self.scene.scroll), tree.scroll_range(id));
        let is_window = id == tree.root();
        let node = tree.node_of(id);
        let is_for_person = b.overflow.map(|how| matches!(how, Overflow::Auto | Overflow::Scroll));
        let keeps_rest = self.keeps_rest(id);
        let can_move = min != max;
        // La que se queda con el movimiento que le sobra lo hace también cuando no tiene a dónde ir, y aunque no la pueda mover la persona.
        if !(can_move || is_window || keeps_rest != [false; 2]) {
            return Bar { index: None, has_content: false, by: offset, last: None };
        }
        // Lo que se ha desplazado se apunta por nodo: la de un `::before` se mueve con lo que se mueva la de su elemento, y no se puede mover una sola.
        let is_own = matches!(tree[id].source, Source::Element(_) | Source::Viewport(_));
        if !is_own && let Some(index) = tree.box_of(node).and_then(|b| self.bars.get(&b)).and_then(|bar| bar.index) {
            self.out.hold(index);
        }
        // Lo que va en columnas se corta según dónde caiga, y con perspectiva lo de dentro no se mueve todo lo mismo.
        let is_free = is_own && place.column.is_none() && tree.perspective(id).is_none() && !tree.keeps_depth(id);
        let mut around = tree.scroller(id);
        let parent = loop {
            match around.map(|a| (a, self.bars.get(&a).and_then(|bar| bar.index))) {
                Some((_, Some(index))) => break Some(index),
                Some((a, None)) => around = tree.scroller(a),
                None => break (!is_window).then_some(0),
            }
        };
        let scroller = Scroller { node, parent, offset, min, max, is_for_person, keeps_rest, is_free };
        let index = self.out.scroller(scroller, place.space, inner.clip);
        let has_content = is_free && (can_move || is_window);
        let by = if has_content { self.out.anchor(index) } else { offset };
        Bar { index: Some(index), has_content, by, last: None }
    }

    /// Si una caja se queda, a lo ancho y a lo alto, con el movimiento que le sobra. Solo cuenta en las que son de verdad cajas con barra.
    fn keeps_rest(&self, id: BoxId) -> [bool; 2] {
        let (tree, document) = (self.tree, self.scene.document);
        // En la ventana manda el de `<html>`. El `overflow` de `<body>` puede pasar a ella, pero esto no.
        let from = if id == tree.root() {
            document.document_element(document.root()).and_then(|html| tree.box_of(html))
        } else {
            Some(id).filter(|id| tree[*id].is_scroll_container())
        };
        let keeps = |how: &OverscrollBehavior| matches!(how, OverscrollBehavior::Contain | OverscrollBehavior::None);
        from.map(|from| self.style(from))
            .map_or([false; 2], |style| [style.overscroll_behavior_x(), style.overscroll_behavior_y()].map(keeps))
    }

    /// Pone en su sitio una caja `sticky`, o que está en una línea que lo es.
    pub(super) fn stick(&mut self, id: BoxId, container: BoxId, place: &mut Place) {
        let tree = self.tree;
        let mut boxes = tree.stuck_by(id).peekable();
        if boxes.peek().is_none() {
            return;
        }
        let (mut pegs, mut still) = (Vec::new(), Point::default());
        for b in boxes {
            match self.peg(b) {
                Some(peg) => pegs.push(peg),
                None => still = still + tree.sticky_offset(b, self.scene.scroll),
            }
        }
        // Con lo de fuera quieto está siempre en el mismo sitio. Y lo que va en columnas, o con perspectiva, no solo se traslada.
        let is_still = pegs.is_empty() || place.column.is_some();
        if is_still || tree.keeps_depth(container) || tree.perspective(container).is_some() {
            place.at = place.at + tree.stuck_offset(id, self.scene.scroll);
            pegs.iter().for_each(|peg| self.out.hold(self.out.scroller_of(*peg)));
            return;
        }
        // Se escribe donde ha quedado, para que cada borde caiga en el píxel que le toca ahí.
        place.at = place.at + still + self.out.stuck(&pegs);
        let area = border_box(tree, id).translate(place.at);
        let space = self.out.stick(place.space, pegs, area);
        self.add_plane(space, place.space);
        place.space = space;
    }

    /// Pone en su sitio una caja anclada a otra que se mueve sin ella.
    pub(super) fn moor(&mut self, id: BoxId, container: BoxId, place: &mut Place) {
        let tree = self.tree;
        // Se pregunta por todas las cajas, y en casi ninguna página hay alguna.
        if tree.anchored().is_empty() {
            return;
        }
        let Some(pull) = tree.pull(id) else { return };
        // Se colocó con lo desplazado sin ajustar a los píxeles.
        place.at = place.at + tree.anchor_drift(id, self.scene.scroll);
        let mut scrollers = Vec::new();
        for scroller in pull.scrollers {
            // Puede que aún no se haya pasado por ella: no tiene nada que ver con lo que rodea a esta.
            if !self.bars.contains_key(&scroller)
                && let Some(outer) = self.places(scroller).first().copied()
            {
                self.inside(scroller, &outer);
            }
            let index = self.bars.get(&scroller).filter(|bar| bar.has_content).and_then(|bar| bar.index);
            scrollers.extend(index.filter(|index| self.out.is_free(*index)).map(|index| index as u32));
        }
        let pegs: Vec<u32> = pull.pegs.into_iter().filter_map(|b| self.peg(b)).collect();
        let is_odd = !pull.is_plain || place.column.is_some();
        if is_odd || tree.keeps_depth(container) || tree.perspective(container).is_some() {
            scrollers.iter().for_each(|index| self.out.hold(*index as usize));
            pegs.iter().for_each(|peg| self.out.hold(self.out.scroller_of(*peg)));
            return;
        }
        if scrollers.is_empty() && pegs.is_empty() {
            return;
        }
        let (space, by) = self.out.follow(place.space, pull.axes, scrollers, pegs);
        self.add_plane(space, place.space);
        (place.space, place.at) = (space, place.at + by);
    }

    /// El puesto de una caja `sticky` entre las que se mueven. `None` si nada la mueve.
    fn peg(&mut self, id: BoxId) -> Option<u32> {
        if let Some(known) = self.pegs.get(&id) {
            return *known;
        }
        let tree = self.tree;
        // Las que la contienen van antes. Se buscan de una vez: puede haber miles, unas dentro de otras.
        let mut unknown = vec![id];
        let mut at = id;
        while let Some(around) = tree.sticky_around(at).filter(|around| !self.pegs.contains_key(around)) {
            unknown.push(around);
            at = around;
        }
        while let Some(next) = unknown.pop() {
            let found = self.new_peg(next);
            self.pegs.insert(next, found);
        }
        self.pegs.get(&id).copied().flatten()
    }

    fn new_peg(&mut self, id: BoxId) -> Option<u32> {
        let tree = self.tree;
        let (peg, scroller) = tree.peg(id)?;
        let scroller = scroller?;
        // Ya se ha pasado por ella para llegar hasta aquí. Si no está, es que no tiene a dónde ir.
        let bar = self.bars.get(&scroller)?;
        let index = bar.index.filter(|index| bar.has_content && self.out.is_free(*index))?;
        let known = |around: Option<BoxId>| around.and_then(|around| self.pegs.get(&around).copied().flatten());
        let around = known(tree.sticky_around(id));
        let is_sticky = tree[scroller].sticky.is_some();
        let beyond = known(if is_sticky { Some(scroller) } else { tree.sticky_around(scroller) });
        Some(self.out.peg(Pegged { peg, scroller: index as u32, around, beyond }))
    }

    /// Pone una caja en coordenadas que se mueven solas. `None` si con lo que tiene alrededor, o por cómo se mueve, no basta con una matriz.
    pub(super) fn move_alone(&mut self, id: BoxId, motion: Arc<dyn Motion>, place: &Place) -> Option<Place> {
        if !self.is_plain_around(id, place.space) {
            return None;
        }
        let (corner, rest) = self.corner(place.at);
        // Lo que solo se desplaza conserva la fracción de píxel, como lo que está quieto.
        let at = if motion.sweep().matrices.iter().all(Matrix4::is_translation) { rest } else { Point::default() };
        let size = self.tree[id].border_box().to_f32().size();
        // Dentro de una transformación no se corta por columnas.
        let clip = place.column.as_ref().map_or(place.clip, |column| column.clip);
        let index = self.out.add_move(Moving::new(motion, id, corner, size, clip)?)?;
        self.moves.entry(id).or_insert(index);
        let space = self.out.moved(place.space, index);
        debug_assert_eq!(space.index(), self.planes.len(), "cada coordenada tiene su plano");
        self.planes.push(Plane { base: place.space, since: Matrix4::IDENTITY, is_upright: false, is_deep: false });
        Some(Place { space, at, clip, column: None })
    }

    /// El puesto de una caja cuya opacidad cambia sola.
    pub(super) fn fade_alone(&mut self, id: BoxId, place: &Place) -> Option<u32> {
        let motion = self.scene.source.motion(id).filter(|motion| motion.fades())?;
        if motion.turns() {
            return self.moves.get(&id).copied();
        }
        let moving = Moving::new(motion, id, [0.0; 2], Size::default(), place.clip);
        let index =
            moving.filter(|_| self.is_plain_around(id, place.space)).and_then(|moving| self.out.add_move(moving));
        if index.is_none() {
            self.out.refuse(id);
        }
        index
    }

    /// Una caja no está en un contexto 3D ni se ve en perspectiva, y tampoco lo empieza.
    fn is_plain_around(&self, id: BoxId, space: SpaceId) -> bool {
        let tree = self.tree;
        let mut around = std::iter::successors(Some(id), |id| tree.step(*id));
        !self.out.is_behind_glass(space)
            && *self.style(id).backface_visibility() != BackfaceVisibility::Hidden
            && tree.step(id).is_none_or(|around| tree.perspective(around).is_none())
            && !around.any(|id| tree.keeps_depth(id))
    }

    /// Apunta en qué plano están unas coordenadas que solo se desplazan respecto a otras.
    fn add_plane(&mut self, space: SpaceId, parent: SpaceId) {
        let is_upright = self.plane(parent).is_upright;
        debug_assert_eq!(space.index(), self.planes.len(), "cada coordenada tiene su plano");
        self.planes.push(Plane { base: parent, since: Matrix4::IDENTITY, is_upright, is_deep: false });
    }
}
