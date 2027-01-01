//! Una ventana de mentira: tiene el último rollo de la página y mueve lo que hay en él sin esperarla.

use faro_base::{Lu, Point};
use faro_paint::{DisplayList, Roll, Scroller};
use faro_web::{Glide, Page, Slope, Wheel};

use super::NONE;

/// La ventana, que escribe siempre lo mismo de más.
pub struct Window {
    margin: f32,
    roll: Option<Roll>,
}

impl Window {
    pub fn new(margin: f32) -> Window {
        Window { margin, roll: None }
    }

    /// Coge otro rollo si el que tiene ya no vale. Devuelve si hacía falta.
    pub fn renew(&mut self, page: &mut Page) -> bool {
        let is_due = self.roll.is_none() || page.needs_roll();
        if is_due {
            self.roll = Some(page.roll(self.margin));
            assert!(!page.needs_roll(), "el rollo no vale recién escrito");
        }
        is_due
    }

    pub fn scrollers(&self) -> &[Scroller] {
        self.roll.as_ref().map_or(&[], Roll::scrollers)
    }

    /// Lo que enseña, con cada cosa por donde dice la página que va.
    pub fn list(&self, page: &Page) -> DisplayList {
        self.roll.as_ref().map_or_else(DisplayList::empty, |roll| roll.through(&page.offsets()))
    }

    /// La primera caja del camino que se puede mover hacia ahí, cuánto, y si la puede mover la ventana sin la página.
    fn choose(&self, page: &Page, slope: &Slope, at: Point, delta: Point) -> Option<(Glide, bool)> {
        let places = page.offsets();
        for node in &slope.chain {
            let i = self.scrollers().iter().position(|s| s.node == *node).expect("lo que no está se pregunta");
            let (Scroller { min, max, is_for_person, keeps_rest, is_free, .. }, now) =
                (&self.scrollers()[i], places[i]);
            let to = |now: Lu, by: f32, min: Lu, max: Lu, can: bool| {
                if can { (now + Lu::from_f32(by)).max(min).min(max) } else { now }
            };
            let [across, down] = *is_for_person;
            let to = Point::new(to(now.x, delta.x, min.x, max.x, across), to(now.y, delta.y, min.y, max.y, down));
            if to != now {
                return Some((
                    Glide { wheel: Some(Wheel::fine(at, delta, NONE)), node: *node, by: to - now },
                    *is_free,
                ));
            }
            if delta.x != 0.0 && keeps_rest[0] || delta.y != 0.0 && keeps_rest[1] {
                return None;
            }
        }
        None
    }

    /// Un paso de la rueda sin preguntar, si se puede. Devuelve si ha habido que preguntar.
    pub fn push(&mut self, page: &mut Page, at: Point, delta: Point) -> bool {
        self.renew(page);
        let slope = page.slope(at);
        let chosen = if slope.asks { None } else { self.choose(page, &slope, at, delta) };
        let has_asked = slope.asks || matches!(chosen, Some((_, false)));
        match chosen {
            _ if has_asked => drop(page.wheel(&Wheel::fine(at, delta, NONE)).is_done()),
            Some((glide, _)) => _ = page.glide(&glide),
            None => {}
        }
        has_asked
    }
}
