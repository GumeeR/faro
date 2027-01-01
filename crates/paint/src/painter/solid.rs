//! Lo que está en un mismo contexto 3D (`transform-style: preserve-3d`), que se pinta por su profundidad.

use faro_base::Rect;
use faro_base::hash::HashMap;
use faro_css::values::Matrix4;
use faro_layout::BoxId;

use super::{Painter, Place};
use crate::builder::Mark;
use crate::depth::{self, Flat};
use crate::list::SpaceId;

/// Un contexto 3D a medio pintar.
pub(super) struct Solid {
    /// Las coordenadas de las que parte.
    base: SpaceId,
    /// Las de la caja que lo empieza.
    own: SpaceId,
    /// Dónde empieza lo que lleva.
    mark: Mark,
    /// Los planos que tiene, por el orden en que se pintan. El primero es el de la caja que lo empieza.
    flats: Vec<Flat>,
    /// El puesto de cada uno, por sus coordenadas.
    known: HashMap<SpaceId, usize>,
}

impl Painter<'_> {
    /// Empieza a pintar una caja con sus capas. Devuelve si con ella empieza un contexto 3D: hay que cerrarlo con [`end_solid`](Self::end_solid).
    pub(super) fn begin_solid(&mut self, root: BoxId, place: &Place) -> bool {
        let tree = self.tree;
        let begins = tree.keeps_depth(root) && !tree.container(root).is_some_and(|around| tree.keeps_depth(around));
        if begins {
            let base = if self.has_depth(root) { self.plane(place.space).base } else { place.space };
            let mark = self.out.mark(base);
            self.solids.push(Solid { base, own: place.space, mark, flats: Vec::new(), known: HashMap::default() });
        }
        if !self.solids.is_empty() && !tree[root].is_fragmented() {
            self.add_flat(root, place);
        }
        begins
    }

    /// Apunta hasta dónde llega una capa en su plano. Se cuenta la caja y no lo que lleva dentro, para que no dependa de qué parte se vea.
    fn add_flat(&mut self, root: BoxId, place: &Place) {
        self.grow_flat(place.space, &self.tree[root].decorated_box().translate(place.at).to_f32());
    }

    /// Lo mismo con un rectángulo de unas coordenadas.
    fn grow_flat(&mut self, from: SpaceId, area: &Rect) {
        let Some((base, own)) = self.solids.last().map(|solid| (solid.base, solid.own)) else { return };
        let space = self.flat_of(from, base, own);
        let Some(area) = self.out.lifted(from, space, area) else { return };
        let since = if space == base { Matrix4::IDENTITY } else { self.plane(space).since };
        let Some(solid) = self.solids.last_mut() else { return };
        match solid.known.get(&space).and_then(|at| solid.flats.get_mut(*at)) {
            Some(flat) => flat.area = flat.area.union(&area),
            None => {
                solid.known.insert(space, solid.flats.len());
                solid.flats.push(Flat { since, area });
            }
        }
    }

    /// El plano de un contexto 3D en el que están unas coordenadas: las suyas, o las de lo que las contiene si va aplastado en él.
    fn flat_of(&self, space: SpaceId, base: SpaceId, own: SpaceId) -> SpaceId {
        let mut at = space;
        while at != base && at != SpaceId::default() {
            let plane = self.plane(at);
            if plane.base == base {
                return if plane.is_deep || at == own { at } else { base };
            }
            at = plane.base;
        }
        base
    }

    /// Pone lo que se ha pintado del último contexto 3D por su orden.
    pub(super) fn end_solid(&mut self) {
        let Some(Solid { base, own, mark, flats, known }) = self.solids.pop() else { return };
        // Dentro de otro va aplastado en un plano: lo que ocupa también cuenta ahí.
        if let Some(seen) = flats.iter().filter_map(Flat::seen).reduce(|a, b| a.union(&b)) {
            self.grow_flat(base, &seen);
        }
        let Some(pieces) = depth::sort(&flats) else { return };
        let spaces = self.out.since(&mark);
        let flat_of = |space: SpaceId| known.get(&self.flat_of(space, base, own)).copied().unwrap_or(0);
        let owners: Vec<usize> = spaces.into_iter().map(flat_of).collect();
        if !owners.is_empty() {
            self.out.arrange(&mark, base, &pieces, &owners);
        }
    }
}
