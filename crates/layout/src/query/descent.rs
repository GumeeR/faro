//! De la ventana a las cajas: dónde cae un punto en las coordenadas de cada una, y si ahí se ve.

use faro_base::Point;
use faro_base::hash::HashMap;
use faro_css::values::{BackfaceVisibility, Matrix4};

use super::{Spot, flattened, is_facing_away, translation};
use crate::scroll::ScrollOffsets;
use crate::tree::{BoxId, LayoutTree};

/// Un sitio de la ventana visto desde una caja.
#[derive(Clone, Copy, PartialEq, Debug)]
struct Seen {
    /// `None` si en el plano de ella no cae en ninguna parte: está de canto, o ahí queda detrás de quien mira. Lo que lleva puede estar en otro.
    local: Option<Spot>,
    /// Con `preserve-3d` las transformaciones se acumulan sobre el último plano: aquí está el punto en ese plano y lo acumulado.
    plane: Option<(Spot, Matrix4)>,
    /// Lo cerca que está ahí de quien mira, respecto a donde empieza el contexto 3D más interior. Lo que va aplastado en un plano está donde él.
    depth: f64,
}

impl Seen {
    fn from_viewport(spot: Spot) -> Seen {
        Seen { local: Some(spot), plane: None, depth: 0.0 }
    }
}

/// Baja un mismo punto hasta muchas cajas. Las de una página comparten casi todo el camino: lo que ya se sabe de las de arriba no se repite.
pub(super) struct Descent<'a> {
    tree: &'a LayoutTree,
    scroll: &'a ScrollOffsets,
    spot: Spot,
    /// Por dónde se ha pasado. `None` si ahí no se ve.
    known: HashMap<BoxId, Option<Seen>>,
    /// Las que faltan por bajar. Se guarda para no reservar sitio cada vez.
    chain: Vec<BoxId>,
}

impl<'a> Descent<'a> {
    pub fn new(tree: &'a LayoutTree, scroll: &'a ScrollOffsets, spot: Spot) -> Descent<'a> {
        Descent { tree, scroll, spot, known: HashMap::default(), chain: Vec::new() }
    }

    /// El punto en las coordenadas de una caja. `None` si en ese punto la recorta alguna de las que la contienen, si está de espaldas y no se ve, o
    /// si ahí no llega la columna en la que está.
    pub fn to(&mut self, id: BoxId) -> Option<Spot> {
        self.seen(id)?.local
    }

    /// Lo cerca que está ahí una caja de quien mira: ver [`Seen::depth`]. `None` si no se ve.
    pub fn depth(&mut self, id: BoxId) -> Option<f64> {
        self.seen(id).map(|seen| seen.depth)
    }

    fn seen(&mut self, id: BoxId) -> Option<Seen> {
        self.chain.clear();
        let mut next = id;
        let (mut container, mut seen) = loop {
            if let Some(known) = self.known.get(&next) {
                break (next, *known);
            }
            let Some(up) = self.tree.step(next) else {
                let seen = Some(Seen::from_viewport(self.spot));
                self.known.insert(next, seen);
                break (next, seen);
            };
            self.chain.push(next);
            next = up;
        };
        while let Some(at) = self.chain.pop() {
            seen = seen.and_then(|seen| self.tree.enter(at, container, seen, self.scroll));
            self.known.insert(at, seen);
            container = at;
        }
        #[cfg(debug_assertions)]
        {
            let local = seen.and_then(|seen| seen.local);
            let long = self.tree.lower(id, self.spot, self.scroll);
            // Una transformación imposible puede dar algo que no es un número, y eso no es igual ni a sí mismo.
            assert!(local == long || format!("{local:?}") == format!("{long:?}"), "{id:?}: {local:?} no es {long:?}");
        }
        seen
    }
}

/// A qué profundidad queda un punto de un plano, ya con la perspectiva.
fn depth_at(m: &Matrix4, at: Point) -> f64 {
    let (x, y) = (f64::from(at.x), f64::from(at.y));
    let [z, w] = [2, 3].map(|i| m.0[i] * x + m.0[i + 4] * y + m.0[i + 12]);
    z / w
}

impl LayoutTree {
    /// Un sitio de la ventana en las coordenadas de una caja, por el camino largo.
    pub(super) fn lower(&self, id: BoxId, spot: Spot, scroll: &ScrollOffsets) -> Option<Spot> {
        let mut chain = vec![id];
        while let Some(up) = self.step(*chain.last().unwrap_or(&id)) {
            chain.push(up);
        }
        let mut steps = chain.windows(2).rev();
        let seen = steps.try_fold(Seen::from_viewport(spot), |seen, pair| self.enter(pair[0], pair[1], seen, scroll));
        seen?.local
    }

    /// Pasa de una caja a otra de las que contiene, deshaciendo desplazamientos y transformaciones.
    fn enter(&self, at: BoxId, container: BoxId, seen: Seen, scroll: &ScrollOffsets) -> Option<Seen> {
        let Seen { mut local, plane, depth } = seen;
        let is_scrolled = !self.is_fixed_to_viewport(at);
        if is_scrolled && local.is_some_and(|local| !self.shows(container, &local)) {
            return None;
        }
        let mut shift = self.position_in(at, container) + self.stuck_offset(at, scroll);
        if self.flows_in_columns(at, container) {
            local = self.to_flow(container, local?);
        }
        if is_scrolled {
            shift = shift - self.scroll_offset(container, scroll);
        }
        let own = self.transform(at);
        // Lo que lleva una que no aplasta nada se ve con la perspectiva de quien la contiene, aunque ella no se mueva.
        let sees_perspective = || self.keeps_depth(at) && self.perspective(container).is_some();
        if own.is_none() && plane.is_none() && !sees_perspective() {
            let local = local?.moved(-shift.to_f32());
            // Con esta puede que empiece un contexto 3D, y está en su plano.
            let depth = if self.keeps_depth(at) { 0.0 } else { depth };
            return self.is_in_clip(at, &local).then_some(Seen { local: Some(local), plane: None, depth });
        }
        let mut step = translation(shift);
        if let Some(own) = &own {
            step = step.then_inner(own);
        }
        if let Some(perspective) = self.perspective(container) {
            step = perspective.then_inner(&step);
        }
        let (base, all) = match plane {
            Some((base, before)) => (base, before.then_inner(&step)),
            None => (local?, step),
        };
        if *self[at].style.backface_visibility() == BackfaceVisibility::Hidden && is_facing_away(&all) {
            return None;
        }
        let keeps_depth = self.keeps_depth(at);
        let plane = keeps_depth.then_some((base, all));
        let Some(local) = flattened(&all).invert().and_then(|back| base.through(&back)) else {
            return plane.map(|_| Seen { local: None, plane, depth: f64::NEG_INFINITY });
        };
        let depth = if keeps_depth || self.keeps_depth(container) { depth_at(&all, local.at) } else { depth };
        self.is_in_clip(at, &local).then_some(Seen { local: Some(local), plane, depth })
    }

    /// La propiedad `clip` de una caja, si la tiene, deja ver ese sitio.
    fn is_in_clip(&self, id: BoxId, local: &Spot) -> bool {
        self.clip_rect(id).is_none_or(|rect| local.touches(&rect.to_f32()))
    }
}
