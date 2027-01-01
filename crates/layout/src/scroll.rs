//! Cuánto se ha desplazado cada caja con barra.

use faro_base::hash::HashMap;
use std::borrow::Cow;
use std::sync::{Mutex, MutexGuard, PoisonError};

use faro_base::{Lu, Point};
use faro_dom::{NodeId, NodeMap};

use crate::tree::BoxId;

/// Cuánto se ha desplazado cada caja con barra.
///
/// Va por nodo y no por caja para sobrevivir a la siguiente maquetación. El de la ventana va con el nodo del documento.
#[derive(Clone, Debug, Default)]
pub struct ScrollOffsets {
    offsets: NodeMap<Point<Lu>>,
    /// Cuántos hay que no son cero.
    count: usize,
    stuck: StuckCache,
}

impl ScrollOffsets {
    /// El desplazamiento guardado de un nodo, sin comprobar si todavía es posible.
    pub fn get(&self, node: NodeId) -> Point<Lu> {
        self.offsets.get(node).copied().unwrap_or_default()
    }

    /// Guarda el desplazamiento de un nodo.
    pub fn set(&mut self, node: NodeId, offset: Point<Lu>) {
        self.stuck = StuckCache::default();
        let had =
            if offset == Point::default() { self.offsets.remove(node) } else { self.offsets.insert(node, offset) };
        self.count = self.count + usize::from(offset != Point::default()) - usize::from(had.is_some());
    }

    /// No hay nada desplazado.
    pub fn is_empty(&self) -> bool {
        self.count == 0
    }

    /// Los nodos en los que hay algo desplazado.
    pub fn nodes(&self) -> impl Iterator<Item = NodeId> + '_ {
        self.offsets.iter().map(|(node, _)| node)
    }

    /// Los mismos, cada uno en el píxel entero más cercano de una pantalla con `scale` por cada píxel de la página: así se dibujan. Lo que se mueve se ve
    /// igual de nítido en todas partes, y lo que ya estaba dibujado se puede aprovechar. La posición exacta la sigue guardando este, que un trackpad
    /// avanza menos de un píxel por vez.
    pub fn on_pixels(&self, scale: f32) -> Cow<'_, ScrollOffsets> {
        let place = |at: &Point<Lu>| on_pixel(*at, scale);
        if self.offsets.iter().all(|(_, at)| place(at) == *at) {
            return Cow::Borrowed(self);
        }
        let mut out = ScrollOffsets::default();
        self.offsets.iter().for_each(|(node, at)| out.set(node, place(at)));
        Cow::Owned(out)
    }

    /// Lo que ya se sabe de las cajas `sticky` de un árbol con estos desplazamientos.
    pub(crate) fn stuck(&self, tree: u64) -> MutexGuard<'_, Stuck> {
        // Si alguien falló con esto en la mano, lo apuntado hasta entonces sigue siendo cierto.
        let mut stuck = self.stuck.0.lock().unwrap_or_else(PoisonError::into_inner);
        if stuck.tree != tree {
            *stuck = Stuck { tree, offsets: HashMap::default() };
        }
        stuck
    }
}

/// El desplazamiento más cercano a otro que son píxeles enteros de una pantalla con `scale` por cada píxel de la página.
pub fn on_pixel(offset: Point<Lu>, scale: f32) -> Point<Lu> {
    let snap = |v: Lu| Lu::from_f32_round((v.to_f32() * scale).round() / scale);
    Point::new(snap(offset.x), snap(offset.y))
}

/// Cuánto se mueve cada caja `sticky` por la que ya se ha preguntado. Depende de las que la contienen, y al pintar o al buscar qué hay bajo el
/// ratón se pregunta por todas: sin apuntarlo, con unos cientos anidadas no se acababa.
#[derive(Debug, Default)]
pub(crate) struct Stuck {
    /// El árbol del que son: ver [`LayoutTree::serial`](crate::LayoutTree).
    tree: u64,
    pub offsets: HashMap<BoxId, Point<Lu>>,
}

#[derive(Debug, Default)]
struct StuckCache(Mutex<Stuck>);

impl Clone for StuckCache {
    /// La copia empieza sin saber nada.
    fn clone(&self) -> StuckCache {
        StuckCache::default()
    }
}
