//! Las pistas que declara una rejilla, los nombres de sus líneas y qué líneas señala cada elemento (CSS Grid 2 §7 y §8).
//!
//! Las líneas se numeran desde cero: la cero está delante de la primera pista declarada. Las que quedan antes son negativas.

use faro_base::hash::HashMap;
use std::sync::Arc;

use faro_base::Lu;
use faro_css::values::{
    CustomIdent, GridLine, GridTemplate, RepeatCount, SubgridNames, TemplateAreas, TrackBreadth, TrackListItem,
    TrackSize,
};

use crate::sizing;

/// Pistas que se admiten a cada lado del origen. La norma deja recortar, y sin tope `grid-row: 1000000000` pediría toda la memoria.
pub(super) const MAX_TRACKS: i32 = 10_000;

/// Lo que se declara para uno de los dos ejes.
#[derive(Clone, Debug, Default, PartialEq)]
pub(super) struct Explicit {
    pub tracks: Vec<TrackSize>,
    /// Líneas que tienen cada nombre, en orden.
    names: HashMap<Arc<str>, Vec<i32>>,
    /// Lo mismo en el orden en que se escribió y sin lo que ponen las áreas: es lo que enseña `getComputedStyle`.
    pub labels: Vec<(i32, Arc<str>)>,
    /// Pistas que salieron de un `repeat(auto-fit)`: las que queden vacías desaparecen.
    pub auto_fit: std::ops::Range<usize>,
    /// Pistas que hay como poco por culpa de `grid-template-areas`.
    minimum: i32,
    /// Las áreas con nombre y entre qué líneas está cada una.
    areas: Vec<(Arc<str>, i32, i32)>,
    /// Las pistas son de la rejilla que contiene a esta: no puede haber más.
    pub is_lent: bool,
}

/// Una rejilla de dentro que usa las pistas de otra: entre qué líneas de la de fuera está, y si va en sentido contrario.
#[derive(Clone, Copy)]
pub(super) struct Stretch {
    pub from: i32,
    pub to: i32,
    pub is_reversed: bool,
}

/// Sitio para las repeticiones automáticas.
#[derive(Clone, Copy, PartialEq, Debug)]
pub(super) struct Room {
    /// Tamaño del contenedor, o su máximo, si se sabe.
    pub size: Option<Lu>,
    /// Su mínimo, que hay que llenar si no se sabe otra cosa.
    pub min: Lu,
    pub gap: Lu,
}

impl Default for Room {
    /// No se sabe nada.
    fn default() -> Room {
        Room { size: None, min: Lu::ZERO, gap: Lu::ZERO }
    }
}

impl Explicit {
    /// Desarrolla `grid-template-columns` o `grid-template-rows` y añade las áreas. `is_column` dice de cuál de los dos ejes se trata.
    pub fn new(template: &GridTemplate, areas: Option<&TemplateAreas>, is_column: bool, room: Room) -> Explicit {
        let mut out = Explicit::default();
        if let GridTemplate::Tracks(list) = template {
            let repeats = automatic_repeats(list, room);
            for (i, item) in list.items.iter().enumerate() {
                out.name_line(&list.names[i]);
                match item {
                    TrackListItem::Track(size) => out.push(size.clone()),
                    TrackListItem::Repeat { count, tracks, names } => {
                        let times = match count {
                            RepeatCount::Number(n) => *n,
                            RepeatCount::AutoFill | RepeatCount::AutoFit => repeats,
                        };
                        let start = out.tracks.len();
                        for _ in 0..times {
                            if out.tracks.len() >= MAX_TRACKS as usize {
                                break;
                            }
                            for (size, line) in tracks.iter().zip(names) {
                                out.name_line(line);
                                out.push(size.clone());
                            }
                            if let Some(last) = names.get(tracks.len()) {
                                out.name_line(last);
                            }
                        }
                        if matches!(count, RepeatCount::AutoFit) {
                            out.auto_fit = start..out.tracks.len();
                        }
                    }
                }
            }
            if let Some(last) = list.names.last() {
                out.name_line(last);
            }
        }
        if let Some(areas) = areas {
            out.name_areas(areas, is_column, MAX_TRACKS);
            let count = if is_column { areas.column_count() } else { areas.row_count() };
            // Las que faltan toman su tamaño de `grid-auto-columns` o `grid-auto-rows`: eso lo hace quien coloca, que ve que sobran líneas.
            out.minimum = (count as i32).min(MAX_TRACKS);
        }
        out.sort_names();
        out
    }

    /// Las líneas de una rejilla que usa las pistas de otra (§9.3): valen los nombres que tienen en la de fuera, y se suman los suyos.
    pub fn within(
        outer: &Explicit,
        stretch: Stretch,
        names: &[SubgridNames<i32>],
        areas: Option<&TemplateAreas>,
        is_column: bool,
    ) -> Explicit {
        let Stretch { from, to, is_reversed } = stretch;
        let count = to - from;
        let mut out = Explicit { minimum: count, is_lent: true, ..Explicit::default() };
        let inside = |line: i32| if is_reversed { to - line } else { line - from };
        for (name, lines) in &outer.names {
            let is_seen = |line: i32| (from..=to).contains(&line) && !outer.is_edge_outside(name, line, (from, to));
            for line in lines.iter().filter(|line| is_seen(**line)) {
                out.name(name.clone(), inside(*line));
            }
        }
        // De un área que se sale solo se ve un trozo, y sus líneas son las del borde.
        for (name, start, end) in outer.areas.iter().filter(|(_, start, end)| *start < to && *end > from) {
            out.name_area(name.clone(), inside(*start.max(&from)), inside(*end.min(&to)));
        }
        for (line, (names, is_shown)) in (0..=count).zip(line_names(names, count as usize + 1)) {
            for name in names {
                if is_shown {
                    out.labels.push((line, name.0.clone()));
                }
                out.name(name.0.clone(), line);
            }
        }
        if let Some(areas) = areas {
            out.name_areas(areas, is_column, count);
        }
        out.sort_names();
        out
    }

    /// Ese nombre solo lo tiene la línea por ser el borde de un área que queda entera fuera de ese tramo, pegada a él.
    fn is_edge_outside(&self, name: &str, line: i32, (from, to): (i32, i32)) -> bool {
        let is_named = |(area, start, end): &(Arc<str>, i32, i32)| {
            (*end <= from || *start >= to)
                && (*start == line || *end == line)
                && name.strip_prefix(&**area).is_some_and(|side| matches!(side, "-start" | "-end"))
        };
        self.areas.iter().any(is_named) && !self.labels.iter().any(|(l, label)| *l == line && **label == *name)
    }

    fn sort_names(&mut self) {
        for lines in self.names.values_mut() {
            lines.sort_unstable();
            lines.dedup();
        }
    }

    /// Las áreas de `grid-template-areas`. Las que no caben en `count` pistas se recortan.
    fn name_areas(&mut self, areas: &TemplateAreas, is_column: bool, count: i32) {
        for area in areas.areas() {
            let (start, end) =
                if is_column { (area.column_start, area.column_end) } else { (area.row_start, area.row_end) };
            self.name_area(area.name.0.clone(), (start as i32).min(count), (end as i32).min(count));
        }
    }

    /// Un área da nombre a sus cuatro líneas.
    fn name_area(&mut self, name: Arc<str>, start: i32, end: i32) {
        self.name(format!("{name}-start").into(), start);
        self.name(format!("{name}-end").into(), end);
        self.areas.push((name, start.min(end), start.max(end)));
    }

    fn push(&mut self, size: TrackSize) {
        if self.tracks.len() < MAX_TRACKS as usize {
            self.tracks.push(size);
        }
    }

    fn name_line(&mut self, names: &[CustomIdent]) {
        let line = self.tracks.len() as i32;
        for name in names {
            self.labels.push((line, name.0.clone()));
            self.name(name.0.clone(), line);
        }
    }

    fn name(&mut self, name: Arc<str>, line: i32) {
        self.names.entry(name).or_default().push(line);
    }

    /// Pistas de la rejilla explícita, contando las que solo salen de `grid-template-areas`.
    pub fn count(&self) -> i32 {
        (self.tracks.len() as i32).max(self.minimum)
    }

    /// Resuelve las dos propiedades de colocación de un elemento en este eje (§8.3).
    pub fn placement(&self, start: &GridLine, end: &GridLine) -> Placement {
        let from = self.line(start, "-start");
        let to = self.line(end, "-end");
        match (from, to) {
            (Edge::Line(a), Edge::Line(b)) if a == b => Placement::at(a, a + 1),
            (Edge::Line(a), Edge::Line(b)) => Placement::at(a.min(b), a.max(b)),
            (Edge::Line(a), Edge::Span(n, name)) => Placement::at(a, self.after(a, n, name.as_deref())),
            (Edge::Span(n, name), Edge::Line(b)) => Placement::at(self.before(b, n, name.as_deref()), b),
            (Edge::Line(a), Edge::Auto) => Placement::at(a, a + 1),
            (Edge::Auto, Edge::Line(b)) => Placement::at(b - 1, b),
            // Un `span` hasta una línea con nombre no significa nada si no se sabe desde dónde: vale una pista.
            (Edge::Span(_, Some(_)), _) | (Edge::Auto, Edge::Span(_, Some(_))) => Placement::Auto(1),
            (Edge::Span(n, None), _) | (Edge::Auto, Edge::Span(n, None)) => Placement::Auto(n),
            (Edge::Auto, Edge::Auto) => Placement::Auto(1),
        }
    }

    fn line(&self, line: &GridLine, suffix: &str) -> Edge {
        match line {
            GridLine::Auto => Edge::Auto,
            GridLine::Name(name) => {
                // Primero el borde de un área que se llame así, y si no, la primera línea con ese nombre.
                let edge = self.names.get(&*format!("{}{suffix}", name.0)).and_then(|lines| lines.first());
                Edge::Line(edge.copied().unwrap_or_else(|| self.nth(1, Some(&name.0))))
            }
            GridLine::Line(index, name) => Edge::Line(self.nth(*index, name.as_ref().map(|n| &*n.0))),
            GridLine::Span(count, name) => {
                Edge::Span((*count).clamp(1, MAX_TRACKS), name.as_ref().map(|n| n.0.clone()))
            }
        }
    }

    /// La línea número `n` contando desde uno, o desde el final si es negativo. Con nombre, solo cuentan las que lo tienen, y si no hay
    /// bastantes se supone que todas las implícitas se llaman así.
    fn nth(&self, n: i32, name: Option<&str>) -> i32 {
        let n = n.clamp(-MAX_TRACKS, MAX_TRACKS);
        let last = self.count();
        let line = match name {
            None if n > 0 => n - 1,
            None => last + 1 + n,
            Some(name) => {
                let lines = self.names.get(name).map_or(&[][..], Vec::as_slice);
                let found = lines.len() as i32;
                if n > 0 {
                    if n <= found { lines[n as usize - 1] } else { last + n - found }
                } else if -n <= found {
                    lines[(found + n) as usize]
                } else {
                    n + found
                }
            }
        };
        line.clamp(-MAX_TRACKS, MAX_TRACKS)
    }

    /// Línea que está `n` pistas detrás de otra, o la enésima con ese nombre.
    fn after(&self, from: i32, n: i32, name: Option<&str>) -> i32 {
        let Some(name) = name else { return from + n };
        let lines = self.names.get(name).map_or(&[][..], Vec::as_slice);
        let following: Vec<i32> = lines.iter().copied().filter(|l| *l > from).collect();
        let found = following.len() as i32;
        if n <= found { following[n as usize - 1] } else { from.max(self.count()) + n - found }
    }

    fn before(&self, from: i32, n: i32, name: Option<&str>) -> i32 {
        let Some(name) = name else { return from - n };
        let lines = self.names.get(name).map_or(&[][..], Vec::as_slice);
        let previous: Vec<i32> = lines.iter().copied().filter(|l| *l < from).collect();
        let found = previous.len() as i32;
        if n <= found { previous[(found - n) as usize] } else { from.min(0) - (n - found) }
    }
}

/// Los nombres que da `subgrid` a cada una de `count` líneas, y si se enseñan. `repeat(auto-fill)` se repite las veces que quepa entero; si no cabe
/// ninguna, en Chromium sus nombres valen pero no se ven.
fn line_names(list: &[SubgridNames<i32>], count: usize) -> impl Iterator<Item = (&[CustomIdent], bool)> {
    let fixed: usize = list
        .iter()
        .map(|item| match item {
            SubgridNames::Line(_) => 1,
            SubgridNames::Repeat(RepeatCount::Number(n), lines) => (*n).max(0) as usize * lines.len(),
            SubgridNames::Repeat(..) => 0,
        })
        .sum();
    list.iter().flat_map(move |item| {
        let (lines, times, is_shown) = match item {
            SubgridNames::Line(names) => (std::slice::from_ref(names), 1, true),
            SubgridNames::Repeat(RepeatCount::Number(n), lines) => (&lines[..], (*n).max(0) as usize, true),
            SubgridNames::Repeat(_, lines) => {
                let times = count.saturating_sub(fixed) / lines.len().max(1);
                (&lines[..], times.max(usize::from(count > fixed)), times > 0 && lines.len() < count)
            }
        };
        (0..times).flat_map(move |_| lines).map(move |names| (&names[..], is_shown))
    })
}

enum Edge {
    Auto,
    Line(i32),
    Span(i32, Option<Arc<str>>),
}

/// Sitio de un elemento en uno de los ejes.
#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug)]
pub(super) enum Placement {
    /// Entre dos líneas.
    At(i32, i32),
    /// Donde quepa, ocupando estas pistas.
    Auto(i32),
}

impl Placement {
    fn at(start: i32, end: i32) -> Placement {
        let start = start.clamp(-MAX_TRACKS, MAX_TRACKS - 1);
        Placement::At(start, end.clamp(start + 1, MAX_TRACKS))
    }
}

/// Cuántas veces se repite un `repeat(auto-fill)` (§7.2.3.2): las que quepan, o las necesarias para llenar el mínimo.
fn automatic_repeats(list: &faro_css::values::TrackList<TrackSize, i32>, room: Room) -> i32 {
    // Tamaño de una pista que no depende del contenido. Los porcentajes se refieren al mismo sitio que se reparte.
    let fixed = |size: &TrackSize| {
        let (min, max) = size.min_max();
        let length = |b: &TrackBreadth<_, f32>| {
            if let TrackBreadth::Length(l) = b { Some(sizing::length(l, room.size)) } else { None }
        };
        match (length(&max), length(&min)) {
            (Some(max), Some(min)) => max.max(min),
            (Some(size), None) | (None, Some(size)) => size,
            (None, None) => Lu::ZERO,
        }
    };
    let mut others = Lu::ZERO;
    let mut other_count = 0;
    let mut group = Lu::ZERO;
    let mut group_count = 0;
    for item in &list.items {
        match item {
            TrackListItem::Track(size) => {
                others += fixed(size);
                other_count += 1;
            }
            TrackListItem::Repeat { count: RepeatCount::Number(n), tracks, .. } => {
                others += tracks.iter().map(fixed).sum::<Lu>() * *n;
                other_count += tracks.len() as i32 * n;
            }
            TrackListItem::Repeat { tracks, .. } => {
                group = tracks.iter().map(fixed).sum();
                group_count = tracks.len() as i32;
            }
        }
    }
    if group_count == 0 {
        return 0;
    }
    // Cada repetición añade sus pistas y otros tantos huecos. Un píxel como mínimo, para no dividir entre cero.
    let step = i64::from((group + room.gap * group_count).max(Lu::px(1)).raw());
    let taken = others + room.gap * (other_count - 1).max(-1);
    let count = match room.size {
        Some(size) => i64::from((size - taken).raw()) / step,
        None if room.min > Lu::ZERO => {
            let missing = i64::from((room.min - taken).raw());
            (missing + step - 1) / step
        }
        None => 1,
    };
    count.clamp(1, i64::from(MAX_TRACKS)) as i32
}

#[cfg(test)]
mod tests {
    use super::*;
    use faro_css::values::{CustomIdent, LengthOrPercentage, TrackList};

    fn px(v: f32) -> TrackSize {
        TrackSize::Breadth(TrackBreadth::Length(LengthOrPercentage::Length(v)))
    }

    fn ident(name: &str) -> CustomIdent {
        CustomIdent(name.into())
    }

    const ROOM: Room = Room { size: Some(Lu::px(500)), min: Lu::ZERO, gap: Lu::ZERO };

    fn grid(items: Vec<TrackListItem<TrackSize, i32>>, names: &[&[&str]], room: Room) -> Explicit {
        let names =
            (0..=items.len()).map(|i| names.get(i).map_or(vec![], |n| n.iter().map(|n| ident(n)).collect())).collect();
        Explicit::new(&GridTemplate::Tracks(Arc::new(TrackList { items, names })), None, true, room)
    }

    fn line(n: i32) -> GridLine {
        GridLine::Line(n, None)
    }

    #[test]
    fn lineas_por_numero_desde_los_dos_lados() {
        let g = grid(vec![TrackListItem::Track(px(10.0)); 3], &[], ROOM);
        assert_eq!(g.placement(&line(1), &line(3)), Placement::At(0, 2));
        assert_eq!(g.placement(&line(1), &line(-1)), Placement::At(0, 3), "de lado a lado");
        assert_eq!(g.placement(&line(3), &line(1)), Placement::At(0, 2), "al revés se intercambian");
        assert_eq!(g.placement(&line(2), &line(2)), Placement::At(1, 2), "iguales: una pista");
        assert_eq!(g.placement(&line(-5), &GridLine::Auto), Placement::At(-1, 0), "antes de la primera");
        assert_eq!(g.placement(&GridLine::Auto, &line(1)), Placement::At(-1, 0));
        assert_eq!(g.placement(&GridLine::Span(2, None), &line(3)), Placement::At(0, 2));
        assert_eq!(g.placement(&GridLine::Span(2, None), &GridLine::Span(5, None)), Placement::Auto(2));
    }

    #[test]
    fn dentro_valen_los_nombres_de_fuera_y_los_propios() {
        let tracks = vec![TrackListItem::Track(px(10.0)); 4];
        let outer = grid(tracks, &[&["a"], &["b"], &["a"], &["c"], &["fin"]], ROOM);
        let own = [
            SubgridNames::Line(vec![ident("x")]),
            SubgridNames::Repeat(RepeatCount::AutoFill, vec![vec![ident("y")], vec![ident("x")]]),
        ];
        let named = |name: &str| GridLine::Name(ident(name));
        let nth = |n: i32, name: &str| GridLine::Line(n, Some(ident(name)));
        let g = Explicit::within(&outer, Stretch { from: 1, to: 4, is_reversed: false }, &own, None, true);
        assert_eq!(g.count(), 3);
        assert_eq!(g.placement(&named("a"), &named("fin")), Placement::At(1, 3), "la primera `a` queda fuera");
        assert_eq!(g.placement(&nth(2, "x"), &GridLine::Auto), Placement::At(2, 3), "se repite una vez");
        assert_eq!(g.placement(&nth(-1, "y"), &GridLine::Auto), Placement::At(1, 2));
        let g = Explicit::within(&outer, Stretch { from: 1, to: 4, is_reversed: true }, &[], None, true);
        assert_eq!(g.placement(&named("fin"), &named("b")), Placement::At(0, 3), "al revés");
    }

    #[test]
    fn lineas_por_nombre() {
        let tracks = vec![TrackListItem::Track(px(10.0)); 3];
        let g = grid(tracks, &[&["a"], &["b"], &["a"], &["fin"]], ROOM);
        let named = |n: i32, name: &str| GridLine::Line(n, Some(ident(name)));
        assert_eq!(g.placement(&named(2, "a"), &GridLine::Auto), Placement::At(2, 3));
        assert_eq!(g.placement(&named(-1, "a"), &GridLine::Auto), Placement::At(2, 3));
        assert_eq!(g.placement(&GridLine::Name(ident("b")), &GridLine::Name(ident("fin"))), Placement::At(1, 3));
        assert_eq!(
            g.placement(&line(1), &GridLine::Span(1, Some(ident("a")))),
            Placement::At(0, 2),
            "hasta la siguiente «a»"
        );
        assert_eq!(
            g.placement(&GridLine::Name(ident("no")), &GridLine::Auto),
            Placement::At(4, 5),
            "la primera implícita"
        );
        assert_eq!(g.placement(&GridLine::Span(2, Some(ident("a"))), &GridLine::Auto), Placement::Auto(1));
    }

    #[test]
    fn auto_fill_mete_las_que_caben() {
        let fill = |tracks: Vec<TrackSize>, room: Room| {
            let names = vec![vec![]; tracks.len() + 1];
            grid(vec![TrackListItem::Repeat { count: RepeatCount::AutoFill, tracks, names }], &[], room).tracks.len()
        };
        assert_eq!(fill(vec![px(100.0)], ROOM), 5);
        assert_eq!(fill(vec![px(100.0)], Room { gap: Lu::px(1), ..ROOM }), 4, "los huecos también ocupan");
        assert_eq!(fill(vec![px(100.0)], Room { size: Some(Lu::px(520)), gap: Lu::px(5), ..ROOM }), 5);
        assert_eq!(fill(vec![px(900.0)], ROOM), 1, "una como mínimo");
        assert_eq!(fill(vec![px(100.0)], Room { size: None, ..ROOM }), 1);
        assert_eq!(fill(vec![px(100.0)], Room { size: None, min: Lu::px(250), ..ROOM }), 3, "las que llenen el mínimo");
        assert_eq!(fill(vec![px(0.0)], ROOM), 500, "las de cero cuentan un píxel");
        assert_eq!(fill(vec![px(100.0), px(50.0)], ROOM), 6);
    }

    #[test]
    fn numeros_enormes_se_recortan() {
        let g = grid(vec![TrackListItem::Track(px(10.0))], &[], ROOM);
        assert_eq!(g.placement(&line(i32::MAX), &GridLine::Auto), Placement::At(MAX_TRACKS - 1, MAX_TRACKS));
        assert_eq!(g.placement(&line(i32::MIN), &line(i32::MAX)), Placement::At(-MAX_TRACKS + 2, MAX_TRACKS - 1));
        let names = vec![vec![]; 2];
        let many = TrackListItem::Repeat { count: RepeatCount::Number(100_000), tracks: vec![px(1.0)], names };
        assert_eq!(grid(vec![many], &[], ROOM).tracks.len(), MAX_TRACKS as usize);
    }
}
