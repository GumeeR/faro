//! Cuánto se mueven las cajas `sticky` para seguir a la vista (CSS Positioned Layout 3 §3.4).

use faro_base::hash::HashMap;

use faro_base::{Lu, Point};

use crate::scroll::ScrollOffsets;
use crate::tree::{BoxId, LayoutTree};

impl LayoutTree {
    /// La caja desde la que se mide lo que ocupa una caja `sticky` y hasta dónde puede llegar.
    pub(crate) fn sticky_base(&self, id: BoxId) -> Option<BoxId> {
        if self[id].is_fragmented() { self.whole_container(id) } else { self.container(id) }
    }

    /// Lo que se mueve una caja por ser `sticky` ella misma o alguna de las cajas en línea en las que está.
    pub fn stuck_offset(&self, id: BoxId, scroll: &ScrollOffsets) -> Point<Lu> {
        let around = self.flow_ancestors(id).take_while(|a| self[*a].is_fragmented());
        std::iter::once(id).chain(around).fold(Point::default(), |sum, b| sum + self.sticky_offset(b, scroll))
    }

    /// Cuánto hay que mover una caja `sticky` para que siga a la vista. Cero en las demás.
    pub fn sticky_offset(&self, id: BoxId, scroll: &ScrollOffsets) -> Point<Lu> {
        let id = self.first_piece(id);
        if self[id].sticky.is_none() {
            return Point::default();
        }
        let mut stuck = scroll.stuck(self.serial);
        let known = &mut stuck.offsets;
        if let Some(offset) = known.get(&id) {
            return *offset;
        }
        // Lo que se mueve cada una depende de lo que se hayan movido las de fuera. Van de fuera adentro y se apuntan: si cada una preguntara a
        // todas las que la contienen, veinte cajas anidadas serían un millón de preguntas.
        let around = std::iter::once(id).chain(self.flow_ancestors(id).map(|a| self.first_piece(a)));
        let mut unknown: Vec<BoxId> =
            around.filter(|a| self[*a].sticky.is_some()).take_while(|a| !known.contains_key(a)).collect();
        let mut offset = Point::default();
        while let Some(next) = unknown.pop() {
            offset = self.offset_after(next, scroll, known);
            known.insert(next, offset);
        }
        offset
    }

    /// Los trozos de una caja en línea se mueven todos juntos: los representa el primero.
    fn first_piece(&self, id: BoxId) -> BoxId {
        self.pieces_of(id).first().copied().unwrap_or(id)
    }

    /// Lo que se mueve una caja, si ya se sabe lo que se mueven las que la contienen.
    fn offset_after(&self, id: BoxId, scroll: &ScrollOffsets, known: &HashMap<BoxId, Point<Lu>>) -> Point<Lu> {
        let (Some(sticky), Some(scroller), Some(base)) = (&self[id].sticky, self.scroller(id), self.sticky_base(id))
        else {
            return Point::default();
        };
        // Todo se lleva a las coordenadas de la caja con barra. Los antepasados pegajosos que haya por medio ya la han movido.
        let mut origin = self.position_in(base, scroller);
        for a in self.flow_ancestors(id).take_while(|a| *a != scroller) {
            origin = origin + known.get(&self.first_piece(a)).copied().unwrap_or_default();
        }
        let own = if self[id].is_fragmented() { self.whole_inline(id) } else { self[id].rect };
        let own = own.translate(origin);
        let limits = sticky.limits.translate(origin);
        let view = self[scroller].padding_box().translate(self.scroll_offset(scroller, scroll));

        // El lado del principio manda si no caben los dos: por eso se aplica el último.
        let mut at = own;
        if let Some(right) = sticky.insets.right {
            at.x = at.x.min((view.right() - right - own.width).max(limits.x.min(own.x)));
        }
        if let Some(left) = sticky.insets.left {
            at.x = at.x.max((view.x + left).min((limits.right() - own.width).max(at.x)));
        }
        if let Some(bottom) = sticky.insets.bottom {
            at.y = at.y.min((view.bottom() - bottom - own.height).max(limits.y.min(own.y)));
        }
        if let Some(top) = sticky.insets.top {
            at.y = at.y.max((view.y + top).min((limits.bottom() - own.height).max(at.y)));
        }
        at.origin() - own.origin()
    }
}
