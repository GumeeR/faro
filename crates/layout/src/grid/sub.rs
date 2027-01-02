//! Rejillas que usan las pistas de la que las contiene: `subgrid` (CSS Grid 2 §9).
//!
//! Quien tiene las pistas es quien las mide, y para eso mira también lo que hay dentro de las rejillas que las usan, por hondas que estén:
//! [`Reach`] dice a qué pistas suyas llega cada cosa. Cuando ya están medidas, cada rejilla deja apuntado en las que tiene dentro el trozo que les
//! toca ([`Lent`]), y ellas solo colocan. Así nadie se maqueta dos veces.

use std::sync::Arc;

use faro_base::Lu;
use faro_css::values::{Contain, ContentVisibility, GridTemplate, LengthOrPercentage, NormalOr};

use super::lines::{Explicit, Room};
use super::tracks::Track;
use super::{Flow, Grid, Shared, Shares, Spans, gap};
use crate::engine::Engine;
use crate::sizing::Edges;
use crate::tree::{BoxId, BoxKind, LayoutBox};

/// Lo que una rejilla recibe de la que la contiene, en los ejes en los que usa sus pistas.
#[derive(Clone, Debug, PartialEq, Default)]
pub(crate) struct Lent {
    pub(super) columns: Option<Lane>,
    pub(super) rows: Option<Lane>,
    /// El sitio que se supone que hay a lo ancho y a lo alto, para las pistas suyas que sean las que quepan: cuántas salen se decide antes de medir las
    /// prestadas, y ya no cambia.
    pub(super) rooms: (Room, Room),
}

/// Las pistas prestadas de un eje.
#[derive(Clone, Debug, PartialEq)]
pub(super) struct Lane {
    pub lines: Explicit,
    /// Lo que mide cada una si no hace falta medirla, y el hueco que hay entre ellas.
    pub known: Vec<Option<Lu>>,
    pub gap: Lu,
    /// Dónde está cada una. Vacío si quien las tiene aún no las ha medido.
    pub strips: Vec<Strip>,
}

/// Una pista prestada, vista desde la caja de contenido de quien la usa.
#[derive(Clone, Copy, Debug, PartialEq, Default)]
pub(super) struct Strip {
    pub start: Lu,
    pub end: Lu,
    pub shared: Shared,
}

impl Lane {
    pub fn spans(&self) -> Spans {
        self.strips.iter().map(|s| (s.start, s.end)).collect()
    }
}

/// Una rejilla que usa las pistas de otra.
pub(super) struct Sub {
    /// En qué ejes.
    pub columns: bool,
    pub rows: bool,
    /// Sus columnas van en sentido contrario.
    pub is_reversed: bool,
    /// El ancho de su zona, si se sabe antes de medir las pistas.
    pub known_width: Option<Lu>,
    /// Lo que lleva dentro, si hace falta para medir las pistas.
    pub grid: Option<Grid>,
}

/// En qué ejes usa una caja las pistas de la rejilla que la contiene. Si algo la obliga a ir por su cuenta, en ninguno.
pub(super) fn borrows(b: &LayoutBox) -> (bool, bool) {
    let style = &*b.style;
    let flow = Flow::of(style);
    let is_sub = |template: &GridTemplate| matches!(template, GridTemplate::Subgrid(_));
    let templates = (style.grid_template_columns(), style.grid_template_rows());
    let (columns, rows) = (is_sub(flow.across(templates.0, templates.1)), is_sub(flow.down(templates.0, templates.1)));
    if !(columns || rows) || !matches!(b.kind, BoxKind::Grid) || b.is_fieldset {
        return (false, false);
    }
    let contain = style.contain();
    let is_apart = contain.contains(Contain::LAYOUT)
        || contain.contains(Contain::PAINT)
        || style.container_type().inline_size
        || style.container_type().block_size
        || *style.content_visibility() != ContentVisibility::Visible;
    (columns && !is_apart, rows && !is_apart)
}

/// Cómo se ven las pistas de una rejilla de dentro desde las que se están midiendo.
#[derive(Clone, Copy, Debug)]
pub(super) struct Reach {
    from: usize,
    count: usize,
    is_reversed: bool,
    /// Lo que se separa de esas pistas lo que toca el principio y lo que toca el final: los márgenes, bordes y rellenos que hay entre medias.
    edges: (Lu, Lu),
    /// Lo mismo de lo que no toca ninguno de los dos, si el hueco de dentro es otro.
    inner: Lu,
    /// El hueco entre las pistas que se miden.
    pub gap: Lu,
}

/// La zona de un elemento en las pistas que se miden.
#[derive(Clone, Copy, Debug)]
pub(super) struct Zone {
    pub tracks: (usize, usize),
    /// Lo que se separa de ellas por delante y por detrás.
    pub before: Lu,
    pub after: Lu,
}

impl Reach {
    /// Las de la propia rejilla.
    pub fn whole(count: usize, gap: Lu) -> Reach {
        Reach { from: 0, count, is_reversed: false, edges: (Lu::ZERO, Lu::ZERO), inner: Lu::ZERO, gap }
    }

    pub fn zone(&self, (start, end): (usize, usize)) -> Zone {
        let before = if start == 0 { self.edges.0 } else { self.inner };
        let after = if end >= self.count { self.edges.1 } else { self.inner };
        if self.is_reversed {
            let end_line = self.from + self.count;
            Zone {
                tracks: (end_line.saturating_sub(end), end_line.saturating_sub(start)),
                before: after,
                after: before,
            }
        } else {
            Zone { tracks: (self.from + start, self.from + end), before, after }
        }
    }

    /// Las de una rejilla que ocupa esa zona. `insets` es lo que hay entre la zona y su contenido, en el orden de sus pistas, y `gap`, su hueco, si no es
    /// el de fuera.
    pub fn enter(&self, tracks: (usize, usize), is_reversed: bool, insets: (Lu, Lu), gap: Option<Lu>) -> Reach {
        let Zone { tracks: (from, to), before, after } = self.zone(tracks);
        let is_reversed = self.is_reversed != is_reversed;
        let (start, end) = if is_reversed { (after, before) } else { (before, after) };
        Reach {
            from,
            count: to - from,
            is_reversed,
            edges: (insets.0 + start, insets.1 + end),
            inner: gap.map_or(self.inner, |gap| (gap - self.gap) / 2),
            gap: self.gap,
        }
    }

    /// Una rejilla de dentro, esté vacía o no, pide sitio en la primera y en la última de sus pistas para lo que la rodea (§9.5).
    pub fn note_edges(&self, tracks: &mut [Track]) {
        let last = self.count.saturating_sub(1);
        let (before, after) = self.edges;
        let both = if last == 0 { [(0, before + after), (0, Lu::ZERO)] } else { [(0, before), (last, after)] };
        for (i, size) in both {
            if let Some(track) = tracks.get_mut(self.zone((i, i + 1)).tracks.0) {
                track.floor = track.floor.max(size);
            }
        }
    }
}

impl Zone {
    /// Lo que se separa de sus pistas entre los dos lados.
    pub fn extra(&self) -> Lu {
        self.before + self.after
    }
}

/// El hueco de una rejilla en cada eje, si no es el de la que le presta las pistas. `size` es su caja de contenido, hasta donde se sepa.
pub(super) fn own_gaps(b: &LayoutBox, size: (Option<Lu>, Option<Lu>)) -> (Option<Lu>, Option<Lu>) {
    let (style, flow) = (&*b.style, Flow::of(&b.style));
    let gaps = (style.column_gap(), style.row_gap());
    let own = |value: &NormalOr<LengthOrPercentage>, size| value.value().map(|_| gap(value, size));
    (own(flow.across(gaps.0, gaps.1), size.0), own(flow.down(gaps.0, gaps.1), size.1))
}

/// Lo que hay entre la zona de una rejilla y su contenido a lo ancho, en el orden de sus columnas.
pub(super) fn insets_across(b: &LayoutBox, edges: &Edges) -> (Lu, Lu) {
    let (margin, insets) = (edges.margin, edges.insets());
    let (left, right) = (margin.left + insets.left, margin.right + insets.right);
    if Flow::of(&b.style).is_mirrored { (right, left) } else { (left, right) }
}

/// Lo mismo a lo alto.
pub(super) fn insets_down(edges: &Edges) -> (Lu, Lu) {
    let (margin, insets) = (edges.margin, edges.insets());
    (margin.top + insets.top, margin.bottom + insets.bottom)
}

/// El trozo de unas pistas ya medidas que le toca a una rejilla de dentro. Con otro hueco, las líneas siguen cayendo en medio de los de fuera. Una que no
/// llegue para lo que se le quita acaba antes de empezar: lo que la ocupa no mide nada, pero lo que ocupa varias llega igual hasta su final.
pub(super) fn lend(
    spans: &[(Lu, Lu)],
    shared: &[Shared],
    (from, to): (usize, usize),
    is_reversed: bool,
    insets: (Lu, Lu),
    gap: Option<Lu>,
) -> Vec<Strip> {
    let Some(own) = spans.get(from..to).filter(|own| !own.is_empty()) else { return Vec::new() };
    let (first, last) = (own[0].0, own[own.len() - 1].1);
    let line = |i: usize| shared.get(from + i).copied().unwrap_or_default();
    let mut out: Vec<Strip> =
        own.iter().enumerate().map(|(i, s)| Strip { start: s.0 - first, end: s.1 - first, shared: line(i) }).collect();
    if is_reversed {
        // Solo pasa con las columnas, que no comparten líneas base.
        out.reverse();
        out.iter_mut().for_each(|s| (s.start, s.end) = (last - first - s.end, last - first - s.start));
    }
    let trim = |strip: &mut Strip, before: Lu, after: Lu| {
        (strip.start, strip.end) = (strip.start + before, strip.end - after);
        strip.shared.first = strip.shared.first.map(|b| b - before);
        strip.shared.last = strip.shared.last.map(|b| b - after);
    };
    if let Some(gap) = gap {
        for i in 1..out.len() {
            let half = (gap - (out[i].start - out[i - 1].end)) / 2;
            trim(&mut out[i - 1], Lu::ZERO, half);
            trim(&mut out[i], half, Lu::ZERO);
        }
    }
    trim(&mut out[0], insets.0, Lu::ZERO);
    let last = out.len() - 1;
    trim(&mut out[last], Lu::ZERO, insets.1);
    for strip in &mut out {
        (strip.start, strip.end) = (strip.start - insets.0, strip.end - insets.0);
    }
    out
}

/// La línea base que comparten los que ocupan unas filas: en la que empiezan, o en la que acaban.
pub(super) fn shared_line(shared: &[Shared], shares: Shares, (from, to): (usize, usize)) -> Option<Lu> {
    match shares {
        Shares::First => shared.get(from)?.first,
        Shares::Last => shared.get(to.checked_sub(1)?)?.last,
    }
}

/// Dice a una rejilla de dentro qué líneas tiene en los ejes en los que usa las pistas de otra. Si son las que ya tenía, lo que se sabía de ella sigue
/// valiendo.
pub(super) fn grant_lines(engine: &mut Engine<'_>, id: BoxId, lent: Lent) {
    let same = |a: &Option<Lane>, b: &Option<Lane>| match (a, b) {
        (Some(a), Some(b)) => a.lines == b.lines && a.known == b.known && a.gap == b.gap,
        (a, b) => a.is_none() && b.is_none(),
    };
    let old = engine.tree[id].lent.as_ref();
    if !old.is_some_and(|o| same(&o.columns, &lent.columns) && same(&o.rows, &lent.rows) && o.rooms == lent.rooms) {
        engine.set_lent(id, lent, false);
    }
}

/// Lo que mide un tramo de pistas si se sabe lo que miden todas.
pub(super) fn known_size(known: &[Option<Lu>], gap: Lu, (from, to): (usize, usize)) -> Option<Lu> {
    let own = known.get(from..to)?;
    let sizes = own.iter().try_fold(Lu::ZERO, |sum, size| Some(sum + (*size)?))?;
    Some(sizes + gap * i32::try_from(own.len().saturating_sub(1)).unwrap_or(0))
}

/// Lo que miden las pistas prestadas, si se sabe antes de medir nada. `gap` es su propio hueco, si no es el de fuera.
pub(super) fn lend_known(
    known: &[Option<Lu>],
    outer_gap: Lu,
    is_reversed: bool,
    insets: (Lu, Lu),
    gap: Option<Lu>,
) -> (Vec<Option<Lu>>, Lu) {
    let gap = gap.unwrap_or(outer_gap);
    let half = (gap - outer_gap) / 2;
    let mut out = known.to_vec();
    if is_reversed {
        out.reverse();
    }
    let count = out.len();
    for (i, size) in out.iter_mut().enumerate() {
        let before = if i == 0 { insets.0 } else { half };
        let after = if i + 1 == count { insets.1 } else { half };
        *size = size.map(|size| (size - before - after).non_negative());
    }
    (out, gap)
}

/// Y cuando ya están medidas, dónde está cada pista. Lo que no se da se queda como estaba.
pub(super) fn grant_strips(engine: &mut Engine<'_>, id: BoxId, columns: Option<Vec<Strip>>, rows: Option<Vec<Strip>>) {
    let Some(old) = engine.tree[id].lent.clone() else { return };
    let is_same = |lane: &Option<Lane>, strips: &Option<Vec<Strip>>| match (lane, strips) {
        (Some(lane), Some(strips)) => lane.strips == *strips,
        _ => true,
    };
    if is_same(&old.columns, &columns) && is_same(&old.rows, &rows) {
        return;
    }
    let mut lent = Arc::unwrap_or_clone(old);
    for (lane, strips) in [(&mut lent.columns, columns), (&mut lent.rows, rows)] {
        if let (Some(lane), Some(strips)) = (lane, strips) {
            lane.strips = strips;
        }
    }
    // Los anchos que pide su contenido dependen de qué líneas hay, pero no de dónde están.
    engine.set_lent(id, lent, true);
}

#[cfg(test)]
mod tests {
    use super::*;

    fn px(v: i32) -> Lu {
        Lu::px(v)
    }

    fn strips(edges: &[(i32, i32)]) -> Vec<Strip> {
        edges.iter().map(|(start, end)| Strip { start: px(*start), end: px(*end), ..Strip::default() }).collect()
    }

    #[test]
    fn el_trozo_prestado_se_ve_desde_el_contenido_de_quien_lo_usa() {
        let outer = [(0, 50), (60, 160), (170, 240), (250, 330)].map(|(a, b)| (px(a), px(b)));
        let lend = |tracks, is_reversed, insets, gap| super::lend(&outer, &[], tracks, is_reversed, insets, gap);
        let zero = (px(0), px(0));
        assert_eq!(lend((1, 4), false, zero, None), strips(&[(0, 100), (110, 180), (190, 270)]));
        assert_eq!(lend((1, 4), true, zero, None), strips(&[(0, 80), (90, 160), (170, 270)]), "al revés");
        assert_eq!(lend((1, 4), false, (px(5), px(7)), None), strips(&[(0, 95), (105, 175), (185, 258)]));
        let wider = lend((1, 4), false, zero, Some(px(30)));
        assert_eq!(wider, strips(&[(0, 90), (120, 170), (200, 270)]), "las líneas no se mueven");
        let none = lend((1, 4), false, zero, Some(px(0)));
        assert_eq!(none, strips(&[(0, 105), (105, 185), (185, 270)]));
        assert_eq!(lend((0, 1), false, (px(40), px(40)), None), strips(&[(0, -30)]), "no llega para los bordes");
        assert_eq!(lend((3, 9), false, zero, None), []);
    }

    #[test]
    fn desde_fuera_se_llega_a_las_mismas_pistas_con_los_margenes_de_por_medio() {
        let whole = Reach::whole(6, px(10));
        let zone = |reach: &Reach, tracks| {
            let zone = reach.zone(tracks);
            (zone.tracks, zone.before.floor(), zone.after.floor())
        };
        assert_eq!(zone(&whole, (2, 3)), ((2, 3), 0, 0));
        let inner = whole.enter((1, 5), false, (px(3), px(4)), Some(px(20)));
        assert_eq!(zone(&inner, (0, 1)), ((1, 2), 3, 5));
        assert_eq!(zone(&inner, (1, 3)), ((2, 4), 5, 5));
        assert_eq!(zone(&inner, (0, 4)), ((1, 5), 3, 4));
        // Una que va al revés, pegada al final de la anterior: su principio es el final de las de fuera.
        let deeper = inner.enter((2, 4), true, (px(1), px(2)), None);
        assert_eq!(zone(&deeper, (0, 1)), ((4, 5), 5, 1 + 4));
        assert_eq!(zone(&deeper, (1, 2)), ((3, 4), 2 + 5, 5));
    }
}
