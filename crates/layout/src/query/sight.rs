//! Qué parte de algo dejan ver las cajas que lo contienen (Intersection Observer §3.2.6).

use faro_base::{Lu, Point, Rect, Sides};
use faro_css::values::{ClipMarginBox, Contain, Overflow};
use faro_dom::NodeId;

use crate::scroll::ScrollOffsets;
use crate::tree::{BoxId, LayoutTree};

/// Lo que se ve de algo desde la ventana, o desde una de las cajas que lo contienen.
#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Sight {
    /// Esa caja no lo contiene: desde ahí no se mira.
    Outside,
    /// No se ve nada.
    Hidden,
    /// Esa parte. Puede no tener área, si solo toca el borde.
    Seen(Rect),
}

/// Con qué se mueve algo al desplazar. Ver [`LayoutTree::ride`].
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Ride {
    /// Con nada: está sujeto a la ventana.
    Pinned,
    /// Con lo que lleva dentro esa caja con barra.
    On(BoxId),
}

impl Sight {
    /// Lo que queda al mirarlo además a través de ese hueco.
    #[must_use]
    pub fn through(self, port: &Rect) -> Sight {
        let Sight::Seen(part) = self else { return self };
        let (x, y) = (part.x.max(port.x), part.y.max(port.y));
        let (right, bottom) = (part.right().min(port.right()), part.bottom().min(port.bottom()));
        if right < x || bottom < y { Sight::Hidden } else { Sight::Seen(Rect::new(x, y, right - x, bottom - y)) }
    }
}

impl LayoutTree {
    /// Por dónde se ve lo que hay dentro de una caja, en sus coordenadas. Por el eje en el que no recorta llega lejísimos. `None` si no recorta nada.
    pub fn content_clip(&self, id: BoxId) -> Option<Rect<Lu>> {
        let b = &self[id];
        if id == self.root() || !b.clips() {
            return None;
        }
        let mut area = b.view_box();
        if !b.is_scroll_container() {
            let margin = b.style.overflow_clip_margin();
            let from = match margin.reference {
                ClipMarginBox::BorderBox => b.border_box(),
                ClipMarginBox::PaddingBox => area,
                ClipMarginBox::ContentBox => b.content_box(),
            };
            area = from.outset(Sides::all(Lu::from_f32(margin.length.0)));
        }
        let contains = b.style.contain().contains(Contain::PAINT);
        let [clips_x, clips_y] = b.overflow.map(|o| contains || o != Overflow::Visible);
        // Más lejos no cabría en un `Lu` al moverlo.
        let far = Lu::from_f32(1e7);
        if !clips_x {
            (area.x, area.width) = (-far, far + far);
        }
        if !clips_y {
            (area.y, area.height) = (-far, far + far);
        }
        Some(area)
    }

    /// Lo que decide, además de su transformación, cómo se ve lo que lleva dentro una caja y cuánto de ello.
    pub(crate) fn port(&self, id: BoxId) -> impl PartialEq + use<> {
        let shape = self.clip_path(id).and_then(|(path, _)| path.bounds());
        (self.content_clip(id), self.clip_rect(id), shape, self.perspective(id), self.keeps_depth(id))
    }

    /// Lo que se ve desde `root`, o desde la ventana, de algo de la caja `id` que está en `rect` de la ventana. Con `is_inside` es algo que la caja lleva
    /// dentro, y entonces también lo recorta ella. Falta mirarlo a través del hueco de `root` o de la ventana: quien pregunta puede querer otro mayor.
    pub fn sight(&self, id: BoxId, rect: Rect, is_inside: bool, root: Option<NodeId>, scroll: &ScrollOffsets) -> Sight {
        self.sight_below(None, id, Sight::Seen(rect), is_inside, root, scroll).0
    }

    /// Lo mismo, de algo de lo que ya se sabe lo que dejan ver otras cajas, y sin pasar de `top`: lo que recortan ella y las que la contienen no se cuenta.
    /// Dice también si falta contarlo, que es cuando no ha aparecido antes `root`.
    pub fn sight_below(
        &self,
        top: Option<BoxId>,
        id: BoxId,
        mut sight: Sight,
        is_inside: bool,
        root: Option<NodeId>,
        scroll: &ScrollOffsets,
    ) -> (Sight, bool) {
        let through = |sight: Sight, space: BoxId, area: Rect<Lu>| {
            let port = self.to_viewport(space, area, scroll).into_iter().reduce(|a, b| a.union(&b));
            port.map_or(sight, |port| sight.through(&port))
        };
        let within = |sight, id| self.content_clip(id).map_or(sight, |area| through(sight, id, area));
        let root = root.map(|root| self.boxes_of(root));
        if is_inside {
            sight = within(sight, id);
        }
        let mut at = id;
        loop {
            let up = self.step(at);
            // Estos dos recortan la caja con todo lo que lleva.
            let shape = self.clip_path(at).and_then(|(path, _)| path.bounds());
            let shape = shape.map(|r| {
                let [x, y, width, height] = [r.x, r.y, r.width, r.height].map(Lu::from_f32);
                Rect::new(x, y, width, height)
            });
            // La forma de una caja en línea va en las coordenadas de quien contiene sus líneas.
            let space = if self[at].is_fragmented() { up.unwrap_or(at) } else { at };
            for area in [self.clip_rect(at), shape].into_iter().flatten() {
                sight = through(sight, space, area);
            }
            let Some(up) = up else { return (if root.is_some() { Sight::Outside } else { sight }, false) };
            if root.is_some_and(|root| root.contains(&up)) {
                return (sight, false);
            }
            if top == Some(up) {
                return (sight, true);
            }
            sight = within(sight, up);
            at = up;
        }
    }

    /// Con qué se mueve en la ventana lo de una caja cuando lo único que cambia es lo que se ha desplazado cada caja con barra. `None` si no se mueve entero o
    /// no siempre igual: es `sticky`, o a la caja con barra que lo lleva la gira o la estira algo, o va en unas columnas.
    pub fn ride(&self, id: BoxId) -> Option<Ride> {
        let mut at = id;
        loop {
            if self.stuck_by(at).next().is_some() || self.transform(at).is_some_and(|m| !m.is_2d()) {
                return None;
            }
            let Some(up) = self.step(at).filter(|_| !self.is_fixed_to_viewport(at)) else { return Some(Ride::Pinned) };
            let (min, max) = self[up].scroll_range();
            if up == self.root() || self[up].can_scroll() && min != max {
                let mut around = std::iter::successors(Some(up), |at| self.step(*at));
                let is_plain = |at: BoxId| {
                    self.transform(at).is_none_or(|m| m.is_translation())
                        && self.step(at).is_none_or(|container| !self.flows_in_columns(at, container))
                };
                return around.all(is_plain).then_some(Ride::On(up));
            }
            at = up;
        }
    }

    /// Dónde está en la ventana el origen de lo que se mueve con eso.
    pub fn ride_origin(&self, ride: Ride, scroll: &ScrollOffsets) -> Point {
        let Ride::On(id) = ride else { return Point::default() };
        let place = self.to_viewport(id, self[id].border_box(), scroll).first().map_or(Point::default(), Rect::origin);
        place - self.scroll_offset(id, scroll).to_f32()
    }
}
