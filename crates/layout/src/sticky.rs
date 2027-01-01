//! Cuánto se mueven las cajas `sticky` para seguir a la vista (CSS Positioned Layout 3 §3.4).

use faro_base::hash::HashMap;
use std::ops::Add;

use faro_base::{Lu, Point, Rect, Sides};
use faro_css::values::PositionScheme;

use crate::scroll::ScrollOffsets;
use crate::tree::{BoxId, LayoutTree};

/// Lo justo para saber cuánto se mueve una caja `sticky` sin tener delante el árbol: solo depende de por dónde va la caja con barra que la mueve.
///
/// Todo está en las coordenadas de esa caja con barra, desde la esquina de su caja de borde y sin nada desplazado.
#[derive(Clone, Copy, PartialEq, Debug)]
pub struct Peg {
    /// Lo que ocupa donde la ha puesto la maquetación.
    own: Rect<Lu>,
    /// Hasta dónde puede llegar sin salirse de su contenedor.
    limits: Rect<Lu>,
    /// A qué distancia de cada lado de lo que se ve se queda. `None` en los lados que le dan igual.
    insets: Sides<Option<Lu>>,
    /// Lo que se ve de la caja con barra.
    view: Rect<Lu>,
}

impl Peg {
    /// Cuánto hay que moverla para que siga a la vista, con la caja con barra desplazada `scroll`. `carried` es lo que ya la han movido las `sticky` en
    /// las que está.
    pub fn offset(&self, scroll: Point<Lu>, carried: Point<Lu>) -> Point<Lu> {
        self.follow(scroll, carried).0
    }

    /// Lo mismo, y si a lo ancho y a lo alto queda pegada a un lado de lo que se ve. Entonces va a donde vaya él, la hayan movido lo que la hayan movido
    /// las de fuera. Si no, está donde la ha puesto la maquetación o al final de su contenedor.
    pub fn follow(&self, scroll: Point<Lu>, carried: Point<Lu>) -> (Point<Lu>, [bool; 2]) {
        let (own, limits, view) =
            (self.own.translate(carried), self.limits.translate(carried), self.view.translate(scroll));
        let insets = &self.insets;
        let x = settle(
            [own.x, own.right()],
            [limits.x, limits.right()],
            [insets.left.map(|left| view.x + left), insets.right.map(|right| view.right() - right)],
        );
        let y = settle(
            [own.y, own.bottom()],
            [limits.y, limits.bottom()],
            [insets.top.map(|top| view.y + top), insets.bottom.map(|bottom| view.bottom() - bottom)],
        );
        (Point::new(x.0, y.0) - own.origin(), [x.1, y.1])
    }
}

/// Dónde queda a lo largo de un eje lo que está en `own`, y si es por seguir a lo que se ve. De todo se da el principio y el final: de `edges`, los lados a
/// los que se pega.
fn settle(own: [Lu; 2], limits: [Lu; 2], edges: [Option<Lu>; 2]) -> (Lu, bool) {
    type Spot = (Lu, bool);
    // Si dan lo mismo, la primera.
    let least = |a: Spot, b: Spot| if b.0 < a.0 { b } else { a };
    let most = |a: Spot, b: Spot| if b.0 > a.0 { b } else { a };
    let size = own[1] - own[0];
    let mut at = (own[0], false);
    if let Some(end) = edges[1] {
        at = least(at, most((limits[0].min(own[0]), false), (end - size, true)));
    }
    // El lado del principio manda si no caben los dos: por eso se aplica el último.
    if let Some(start) = edges[0] {
        at = most(at, least(most((limits[1] - size, false), at), (start, true)));
    }
    at
}

impl LayoutTree {
    /// La caja desde la que se mide lo que ocupa una caja `sticky` y hasta dónde puede llegar.
    pub(crate) fn sticky_base(&self, id: BoxId) -> Option<BoxId> {
        if self[id].is_fragmented() { self.whole_container(id) } else { self.container(id) }
    }

    /// Las cajas `sticky` que mueven a una: ella misma, si lo es, y las cajas en línea en las que está. De las que están hechas de trozos, el primero.
    pub fn stuck_by(&self, id: BoxId) -> impl Iterator<Item = BoxId> + '_ {
        // Se pregunta por todas las cajas, y en casi ninguna página hay alguna.
        let own = (!self.pegged.is_empty()).then_some(id);
        let around = own.map(|id| self.carriers(id).take_while(|a| self[*a].is_fragmented()));
        let all = own.into_iter().chain(around.into_iter().flatten());
        all.map(|b| self.first_piece(b)).filter(|b| self[*b].sticky.is_some())
    }

    /// La caja `sticky` más cercana que mueve a otra por contenerla.
    pub fn sticky_around(&self, id: BoxId) -> Option<BoxId> {
        self.carriers(id).map(|a| self.first_piece(a)).find(|a| self[*a].sticky.is_some())
    }

    /// Los antepasados de una caja que, si se mueven, se la llevan. Una `fixed` solo se mueve con el que la contiene, que no siempre es el de al lado, y con
    /// ninguno si es la ventana.
    fn carriers(&self, id: BoxId) -> impl Iterator<Item = BoxId> + '_ {
        let next = |id: BoxId| match self[id].position() {
            PositionScheme::Fixed => self.containing_block(id).filter(|block| *block != self.root()),
            _ => self.flow_ancestors(id).next(),
        };
        std::iter::successors(next(id), move |a| next(*a))
    }

    /// Lo que se mueve una caja por ser `sticky` ella misma o alguna de las cajas en línea en las que está.
    pub fn stuck_offset(&self, id: BoxId, scroll: &ScrollOffsets) -> Point<Lu> {
        self.stuck_by(id).map(|b| self.sticky_offset(b, scroll)).fold(Point::default(), Add::add)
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
        let around = std::iter::once(id).chain(self.carriers(id).map(|a| self.first_piece(a)));
        let mut unknown: Vec<BoxId> =
            around.filter(|a| self[*a].sticky.is_some()).take_while(|a| !known.contains_key(a)).collect();
        let mut offset = Point::default();
        while let Some(next) = unknown.pop() {
            offset = self.offset_after(next, scroll, known);
            known.insert(next, offset);
        }
        offset
    }

    /// Los datos de una caja `sticky` para moverla sin el árbol, y la caja con barra de la que depende: ninguna si está en algo `fixed`, que ve siempre lo
    /// mismo. `None` si no es `sticky`.
    pub fn peg(&self, id: BoxId) -> Option<(Peg, Option<BoxId>)> {
        let (sticky, scroller, base) = (self[id].sticky.as_ref()?, self.scroller(id)?, self.sticky_base(id)?);
        let origin = self.position_in(base, scroller);
        let own = if self[id].is_fragmented() { self.whole_inline(id) } else { self[id].rect };
        let peg = Peg {
            own: own.translate(origin),
            limits: sticky.limits.translate(origin),
            insets: sticky.insets,
            view: self[scroller].padding_box(),
        };
        let is_still = scroller == self.root()
            && std::iter::once(id).chain(self.carriers(id)).any(|a| self.is_fixed_to_viewport(a));
        Some((peg, (!is_still).then_some(scroller)))
    }

    /// Los trozos de una caja en línea se mueven todos juntos: los representa el primero.
    fn first_piece(&self, id: BoxId) -> BoxId {
        self.pieces_of(id).first().copied().unwrap_or(id)
    }

    /// Lo que se mueve una caja, si ya se sabe lo que se mueven las que la contienen.
    fn offset_after(&self, id: BoxId, scroll: &ScrollOffsets, known: &HashMap<BoxId, Point<Lu>>) -> Point<Lu> {
        let Some((peg, scroller)) = self.peg(id) else { return Point::default() };
        // Las que haya entre ella y su caja con barra ya la han movido.
        let around = self.carriers(id).take_while(|a| Some(*a) != scroller).map(|a| self.first_piece(a));
        let carried = around.filter_map(|a| known.get(&a).copied()).fold(Point::default(), Add::add);
        peg.offset(scroller.map_or(Point::default(), |scroller| self.scroll_offset(scroller, scroll)), carried)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn rect(x: i32, y: i32, width: i32, height: i32) -> Rect<Lu> {
        Rect::new(Lu::px(x), Lu::px(y), Lu::px(width), Lu::px(height))
    }

    fn point(x: i32, y: i32) -> Point<Lu> {
        Point::new(Lu::px(x), Lu::px(y))
    }

    #[test]
    fn se_pega_a_la_vista_y_no_se_sale_de_su_sitio() {
        let insets = Sides::new(Some(Lu::px(5)), None, None, None);
        let peg = Peg { own: rect(0, 100, 50, 20), limits: rect(0, 0, 50, 300), insets, view: rect(0, 0, 50, 200) };
        let at = |scroll: i32, carried: i32| peg.offset(point(0, scroll), point(0, carried)).y.to_f32();
        assert_eq!([at(0, 0), at(95, 0), at(120, 0), at(900, 0)], [0.0, 0.0, 25.0, 180.0]);
        assert_eq!(at(120, 10), 15.0, "lo que ya la han movido no hace falta moverlo");
        let follows = |scroll: i32| peg.follow(point(0, scroll), Point::default()).1;
        assert_eq!(
            [follows(0), follows(95), follows(120), follows(900)],
            [false, false, true, false].map(|y| [false, y])
        );
    }

    #[test]
    fn el_lado_del_principio_manda() {
        let insets = Sides::all(Some(Lu::ZERO));
        let peg = Peg { own: rect(10, 100, 50, 80), limits: rect(0, 0, 500, 500), insets, view: rect(0, 0, 40, 60) };
        assert_eq!(peg.offset(point(0, 0), Point::default()), point(-10, -100));
        assert_eq!(peg.offset(point(200, 200), Point::default()), point(190, 100));
    }
}
