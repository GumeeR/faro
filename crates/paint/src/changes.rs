//! Qué cambia de un dibujo al siguiente, para no repetir lo que ya está hecho.
//!
//! Casi siempre es muy poco: un punto que late, un cursor, el botón que hay debajo del ratón. Redibujar la ventana entera sesenta veces por segundo
//! por un punto de diez píxeles gasta la batería sin que se note ninguna diferencia.

use faro_base::hash::HashMap;
use std::sync::Arc;

use faro_base::{Rect, Sides};

use crate::list::{
    ClipId, DisplayList, Draw, Drawing, Film, Group, Item, Lens, Paint, Picture, Shape, SpaceId, Text, reach,
};

impl DisplayList {
    /// La zona fuera de la que las dos listas dibujan exactamente lo mismo, en las coordenadas de la página. `None` si son iguales.
    ///
    /// Puede sobrar, pero no faltar: lo que no se puede comparar cuenta como distinto.
    pub fn changes_since(&self, old: &DisplayList) -> Option<Rect> {
        let mut pair = Pair::new(old, self);
        let (before, after) = (old.items.as_slice(), self.items.as_slice());
        let start = before.iter().zip(after).take_while(|(a, b)| pair.is_same(a, b)).count();
        let (before, after) = (&before[start..], &after[start..]);
        let end = before.iter().rev().zip(after.iter().rev()).take_while(|(a, b)| pair.is_same(a, b)).count();
        let (before, after) = (&before[..before.len() - end], &after[..after.len() - end]);

        let mut area: Option<Rect> = None;
        // Lo que se ve por una lente la cambia entera: lo que ocupa cada cosa está en las coordenadas de su otro lado.
        let lenses = [old, self].map(|list| list.lenses().collect::<Vec<_>>());
        let mut add = |list: &DisplayList, lenses: &[(usize, usize)], index: usize| {
            let lens = lenses.get(lenses.partition_point(|(_, end)| *end < index)).filter(|(from, _)| *from < index);
            let bounds = list.items[lens.map_or(index, |(from, _)| *from)].bounds;
            if !bounds.is_empty() {
                area = Some(area.map_or(bounds, |area| area.union(&bounds)));
            }
        };
        if before.len() == after.len() {
            for (i, (a, b)) in before.iter().zip(after).enumerate() {
                if !pair.is_same(a, b) {
                    add(old, &lenses[0], start + i);
                    add(self, &lenses[1], start + i);
                }
            }
        } else {
            (start..start + before.len()).for_each(|i| add(old, &lenses[0], i));
            (start..start + after.len()).for_each(|i| add(self, &lenses[1], i));
        }
        // Lo que hay detrás de un cristal que se ve por una lente está también dentro de ella: no se ve nada de fuera.
        let is_outside = |index: usize| !lenses[1].iter().any(|(from, to)| (from + 1..*to).contains(&index));
        let glasses = || -> Vec<Rect> {
            let all = self.items.iter().enumerate();
            all.filter_map(|(index, item)| self.glass_bounds(item).filter(|_| is_outside(index))).collect()
        };
        // Un vídeo que flota puede cambiar de imagen sin que cambie la página, salvo lo que haya encima que deje ver a través.
        let is_known = |film: &Arc<dyn Film>| old.floating().any(|(other, _)| Arc::ptr_eq(film, other));
        for (_, rect) in self.floating().filter(|(film, _)| !is_known(film)) {
            for glass in glasses() {
                if glass.intersect(&rect).is_some() {
                    area = Some(area.map_or(glass, |area| area.union(&glass)));
                }
            }
        }
        let mut area = area?;
        // Un cristal esmerilado enseña, revuelto, todo lo que tiene debajo: si cambia una parte cambia entero. Y puede haber otro encima.
        let glasses = glasses();
        while let Some(wider) =
            glasses.iter().find(|glass| glass.intersect(&area).is_some() && area.union(glass) != area)
        {
            area = area.union(wider);
        }
        Some(area)
    }

    /// Lo que ocupa un cristal con lo que alcanza a mirar alrededor.
    fn glass_bounds(&self, item: &Item) -> Option<Rect> {
        let Draw::Begin(group) = &item.draw else { return None };
        let (filters, _) = group.backdrop.as_ref()?;
        Some(item.bounds.outset(Sides::all(reach(filters, &self.space(item.space)))))
    }
}

struct Pair<'a> {
    old: &'a DisplayList,
    new: &'a DisplayList,
    /// Los recortes que ya se han comparado: los comparten muchos elementos.
    clips: HashMap<(ClipId, ClipId), bool>,
}

/// Verdadero si por dos lentes se ve lo mismo, aunque se mire desde otro sitio.
pub(crate) fn same_inside((old, a): (&DisplayList, usize), (new, b): (&DisplayList, usize)) -> bool {
    let (Some((outer, one, lens)), Some((other_outer, other, other_lens))) = (old.lens(a), new.lens(b)) else {
        return false;
    };
    let count = one.end - a;
    let is_same_glass = lens.area == other_lens.area && lens.inner == other_lens.inner;
    if count != other.end - b || !is_same_glass || one.layer.filters != other.layer.filters {
        return false;
    }
    let mut pair = Pair::new(old, new);
    // Lo que recorta desde fuera no cambia lo de dentro.
    pair.clips.insert((old.around(outer.clip, one), new.around(other_outer.clip, other)), true);
    (1..count).all(|i| pair.is_same(&old.items[a + i], &new.items[b + i]))
}

impl<'a> Pair<'a> {
    fn new(old: &'a DisplayList, new: &'a DisplayList) -> Pair<'a> {
        Pair { old, new, clips: HashMap::default() }
    }

    fn is_same(&mut self, a: &Item, b: &Item) -> bool {
        self.is_same_space(a.space, b.space) && same_draw(&a.draw, &b.draw) && self.is_same_clip(a.clip, b.clip)
    }

    fn is_same_space(&self, a: SpaceId, b: SpaceId) -> bool {
        self.old.space(a) == self.new.space(b)
    }

    fn is_same_clip(&mut self, a: ClipId, b: ClipId) -> bool {
        // De dentro afuera, hasta llegar a dos que ya se conozcan o al que no recorta nada.
        let (mut inner, mut outer) = ((a, b), Vec::new());
        let is_same = loop {
            if let Some(known) = self.clips.get(&inner) {
                break *known;
            }
            let (one, other) = (self.old.clip(inner.0), self.new.clip(inner.1));
            if one.depth != other.depth {
                break false;
            }
            if one.depth == 0 {
                break true;
            }
            outer.push(inner);
            if !(self.is_same_space(one.space, other.space) && same_shape(&one.shape, &other.shape)) {
                break false;
            }
            inner = (one.parent, other.parent);
        };
        self.clips.extend(outer.into_iter().map(|pair| (pair, is_same)));
        is_same
    }
}

fn same_shape(a: &Shape, b: &Shape) -> bool {
    match (a, b) {
        (Shape::Path(a, rule), Shape::Path(b, other)) => rule == other && (Arc::ptr_eq(a, b) || a == b),
        _ => a == b,
    }
}

fn same_draw(a: &Draw, b: &Draw) -> bool {
    match (a, b) {
        (Draw::Fill(a, with), Draw::Fill(b, other)) => same_shape(a, b) && same_paint(with, other),
        (Draw::Stroke(a, line, with), Draw::Stroke(b, other_line, other)) => {
            line == other_line && (Arc::ptr_eq(a, b) || a == b) && same_paint(with, other)
        }
        (
            Draw::Image { image, source, target, sampling },
            Draw::Image { image: image_b, source: source_b, target: target_b, sampling: sampling_b },
        ) => Arc::ptr_eq(image, image_b) && source == source_b && target == target_b && sampling == sampling_b,
        (Draw::Drawing(a, at), Draw::Drawing(b, other)) => at == other && same_drawing(a, b),
        (
            Draw::Film { film, target, sampling, is_floating },
            Draw::Film { film: film_b, target: target_b, sampling: sampling_b, is_floating: floating_b },
        ) => {
            // Un hueco es igual a otro, sea lo que sea lo que se vea por él.
            target == target_b
                && is_floating == floating_b
                && (*is_floating || (Arc::ptr_eq(film, film_b) && sampling == sampling_b))
        }
        (Draw::Shadow(a, radii, shadow), Draw::Shadow(b, other_radii, other)) => {
            a == b && radii == other_radii && shadow == other
        }
        (Draw::Text(a), Draw::Text(b)) => same_text(a, b),
        (Draw::Begin(a), Draw::Begin(b)) => same_group(a, b),
        (Draw::End, Draw::End) => true,
        _ => false,
    }
}

fn same_text(a: &Text, b: &Text) -> bool {
    Arc::ptr_eq(&a.font, &b.font)
        && a.color == b.color
        && a.is_smooth == b.is_smooth
        && (Arc::ptr_eq(&a.glyphs, &b.glyphs) || a.glyphs == b.glyphs)
}

fn same_group(a: &Group, b: &Group) -> bool {
    let is_same_clip = match (&a.clip, &b.clip) {
        (Some(a), Some(b)) => same_shape(a, b),
        (None, None) => true,
        _ => false,
    };
    let is_same_backdrop = match (&a.backdrop, &b.backdrop) {
        (Some((filters, a)), Some((other, b))) => filters == other && same_shape(a, b),
        (None, None) => true,
        _ => false,
    };
    let is_same_lens = match (&a.lens, &b.lens) {
        (Some(a), Some(b)) => same_lens(a, b),
        (None, None) => true,
        _ => false,
    };
    a.is_mask == b.is_mask && a.cuts == b.cuts && is_same_clip && is_same_backdrop && is_same_lens && a.layer == b.layer
}

fn same_lens(a: &Lens, b: &Lens) -> bool {
    a.projection == b.projection && a.size == b.size && a.inner == b.inner && a.area == b.area
}

pub(crate) fn same_paint(a: &Paint, b: &Paint) -> bool {
    match (a, b) {
        (Paint::Color(a), Paint::Color(b)) => a == b,
        (Paint::Gradient(a), Paint::Gradient(b)) => Arc::ptr_eq(a, b) || a == b,
        (Paint::Tiles(a), Paint::Tiles(b)) => {
            Arc::ptr_eq(a, b)
                || (a.size == b.size
                    && a.step == b.step
                    && a.origin == b.origin
                    && a.sampling == b.sampling
                    && same_picture(&a.picture, &b.picture))
        }
        _ => false,
    }
}

pub(crate) fn same_picture(a: &Picture, b: &Picture) -> bool {
    match (a, b) {
        (Picture::Bitmap(a), Picture::Bitmap(b)) => Arc::ptr_eq(a, b),
        (Picture::Gradient(a), Picture::Gradient(b)) => Arc::ptr_eq(a, b) || a == b,
        (Picture::Drawing(a), Picture::Drawing(b)) => same_drawing(a, b),
        (Picture::Film(a), Picture::Film(b)) => Arc::ptr_eq(a, b),
        (Picture::Page { image: a, .. }, Picture::Page { image: b, .. }) => Arc::ptr_eq(a, b),
        _ => false,
    }
}

pub(crate) fn same_drawing(a: &Arc<dyn Drawing>, b: &Arc<dyn Drawing>) -> bool {
    // La clave es la dirección de algo que las dos listas tienen cogido, así que no la puede haber heredado otro.
    Arc::ptr_eq(a, b) || a.key().is_some_and(|key| b.key() == Some(key))
}

#[cfg(test)]
mod tests {
    use faro_base::{Affine, Color};
    use faro_gfx::{Filter, Layer};

    use super::*;
    use crate::builder::Builder;

    fn square(x: f32, y: f32, color: Color) -> Draw {
        Draw::Fill(Shape::Rect(Rect::new(x, y, 10.0, 10.0)), Paint::Color(color))
    }

    /// Tres cuadrados en fila, con el del medio como se diga.
    fn row(middle: Option<Color>) -> DisplayList {
        let mut b = Builder::new();
        let (space, clip) = (SpaceId::default(), ClipId::default());
        b.add(space, clip, square(0.0, 0.0, Color::BLACK));
        if let Some(color) = middle {
            b.add(space, clip, square(20.0, 0.0, color));
        }
        b.add(space, clip, square(40.0, 0.0, Color::BLACK));
        b.finish()
    }

    #[test]
    fn dos_listas_iguales_no_cambian_nada() {
        assert_eq!(row(Some(Color::BLACK)).changes_since(&row(Some(Color::BLACK))), None);
        assert_eq!(DisplayList::empty().changes_since(&DisplayList::empty()), None);
    }

    #[test]
    fn solo_cuenta_lo_que_es_distinto() {
        let middle = Some(Rect::new(20.0, 0.0, 10.0, 10.0));
        assert_eq!(row(Some(Color::WHITE)).changes_since(&row(Some(Color::BLACK))), middle, "otro color");
        assert_eq!(row(None).changes_since(&row(Some(Color::BLACK))), middle, "uno que se va");
        assert_eq!(row(Some(Color::BLACK)).changes_since(&row(None)), middle, "uno que llega");
    }

    #[test]
    fn mover_algo_ensucia_de_donde_sale_y_adonde_llega() {
        let at = |x: f32| {
            let mut b = Builder::new();
            let space = b.space(Affine::translate(x, 0.0));
            b.add(space, ClipId::default(), square(0.0, 0.0, Color::BLACK));
            b.finish()
        };
        assert_eq!(at(30.0).changes_since(&at(0.0)), Some(Rect::new(0.0, 0.0, 40.0, 10.0)));
    }

    #[test]
    fn otro_recorte_es_otro_dibujo() {
        let with = |width: f32| {
            let mut b = Builder::new();
            let space = SpaceId::default();
            let outer = b.clip(ClipId::default(), space, Shape::Rect(Rect::new(0.0, 0.0, width, 50.0)));
            let inner = b.clip(outer, space, Shape::Rect(Rect::new(0.0, 0.0, 50.0, 50.0)));
            b.add(space, inner, square(0.0, 0.0, Color::BLACK));
            b.finish()
        };
        assert_eq!(with(8.0).changes_since(&with(8.0)), None);
        assert_eq!(with(8.0).changes_since(&with(4.0)), Some(Rect::new(0.0, 0.0, 8.0, 10.0)));
    }

    #[test]
    fn lo_que_cambia_debajo_de_un_cristal_lo_cambia_entero() {
        let with = |color: Color| {
            let mut b = Builder::new();
            let (space, clip) = (SpaceId::default(), ClipId::default());
            b.add(space, clip, square(0.0, 0.0, color));
            let filters: Arc<[Filter]> = vec![Filter::Blur { x: 1.0, y: 1.0 }].into();
            let shape = Shape::Rect(Rect::new(5.0, 0.0, 100.0, 20.0));
            b.begin(
                space,
                clip,
                Group { layer: Layer::default(), backdrop: Some((filters, shape)), ..Group::default() },
            );
            b.end();
            b.finish()
        };
        let area = with(Color::WHITE).changes_since(&with(Color::BLACK)).expect("cambia");
        assert!(area.right() >= 105.0 && area.bottom() >= 20.0, "{area:?}");
    }
}
