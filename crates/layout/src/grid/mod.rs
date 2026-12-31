//! Rejillas (CSS Grid 2).
//!
//! Tres pasos, cada uno en su módulo: qué líneas y pistas hay ([`lines`]), en cuáles cae cada elemento ([`place`]) y cuánto miden
//! ([`tracks`]). Aquí se miden los elementos y se alinean dentro de su zona.
//!
//! Las columnas se cuentan desde el lado en el que empieza el texto. Solo al colocar se pasa a izquierda y derecha.

mod lines;
mod place;
mod tracks;

use std::sync::Arc;

use faro_base::{Lu, Point, Rect, Size};
use faro_css::values::ToCss;
use faro_css::values::{
    AlignKeyword, Alignment, AutoOr, AutoTracks, BoxSize, Direction, GridLine, LengthOrPercentage, NormalOr, Px,
    SizeKeyword, TrackBreadth, TrackSize,
};

use crate::align::{self, AxisSides};
use crate::engine::{Baselines, Edge, Engine, Filled, Frame, MinMax, Space, StaticPosition};
use crate::sizing::{self, Ratio, Sizer};
use crate::tree::{BoxId, BoxKind};
use lines::{Explicit, Placement, Room};
use tracks::{Available, Context, Demand, MaxSize, MinSize, Track};

/// Una rejilla con cada elemento en su sitio y las pistas sin medir.
struct Grid {
    columns: Axis,
    rows: Axis,
    items: Vec<Item>,
}

/// Las pistas de uno de los dos ejes.
struct Axis {
    explicit: Explicit,
    /// Pistas implícitas que hay delante de la primera declarada.
    before: i32,
    sizes: Vec<TrackSize>,
    /// Las de `auto-fit` que se han quedado vacías.
    collapsed: Vec<bool>,
}

struct Item {
    id: BoxId,
    /// Pistas que ocupa, contadas desde la primera que existe y con el final sin entrar.
    columns: (usize, usize),
    rows: (usize, usize),
    justify: Alignment,
    align: Alignment,
    /// Hueco que se añade encima, o debajo con `last baseline`, para que su línea base coincida con la de su fila.
    shim: Lu,
    /// Se alinea por su línea base: la primera con los que empiezan en su misma fila, o la última con los que acaban en ella.
    shares: Option<Shares>,
    /// Lo que pide a las columnas depende de lo que midan las filas: es una imagen con `height: 100%`, por ejemplo.
    follows_height: bool,
}

#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug)]
enum Shares {
    First,
    Last,
}

/// Lo que se sabe del contenedor cuando se miden sus pistas.
struct Bounds {
    /// Ancho que hay para las columnas, y a qué se refieren sus porcentajes.
    columns: (Available, Option<Lu>),
    column_gap: Lu,
    /// Alto, si no depende de lo que lleva dentro, y sus límites.
    height: Option<Lu>,
    min_height: Lu,
    max_height: Lu,
    /// Las columnas `auto` se quedan con lo que sobre, y las filas también.
    stretches: (bool, bool),
}

/// Las pistas ya medidas.
struct Sized {
    columns: Vec<Track>,
    rows: Vec<Track>,
    row_gap: Lu,
}

/// Las pistas de un eje ya medidas, con los nombres de sus líneas.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct TrackList {
    /// Lo que mide cada una.
    pub sizes: Vec<Lu>,
    /// Los nombres escritos en la hoja de estilos y el número de la línea que lo lleva, contando desde cero.
    pub names: Vec<(usize, Arc<str>)>,
}

impl TrackList {
    fn new(axis: &Axis, tracks: &[Track]) -> TrackList {
        let place = |(line, name): &(i32, Arc<str>)| Some((usize::try_from(line + axis.before).ok()?, name.clone()));
        TrackList {
            sizes: tracks.iter().map(|t| if *t == Track::COLLAPSED { Lu::ZERO } else { t.base }).collect(),
            names: axis.explicit.labels.iter().filter_map(place).collect(),
        }
    }

    /// Como lo enseña `getComputedStyle`: `[a] 100px [b c] 200px`.
    pub fn to_css(&self) -> String {
        if self.sizes.is_empty() {
            return "none".to_owned();
        }
        let mut words = Vec::new();
        for line in 0..=self.sizes.len() {
            let names: Vec<&str> = self.names.iter().filter(|(at, _)| *at == line).map(|(_, name)| &**name).collect();
            if !names.is_empty() {
                words.push(format!("[{}]", names.join(" ")));
            }
            words.extend(self.sizes.get(line).map(|size| Px(size.to_f32()).to_css_string()));
        }
        words.join(" ")
    }
}

/// Dónde empieza y acaba cada pista.
type Spans = Vec<(Lu, Lu)>;

/// Coloca los elementos de una rejilla.
pub(crate) fn layout(engine: &mut Engine<'_>, frame: &Frame) -> Filled {
    let style = engine.tree[frame.id].style.clone();
    let stretches = |a: &Alignment| matches!(a.keyword, AlignKeyword::Normal | AlignKeyword::Stretch);
    let bounds = Bounds {
        columns: (Available::Definite(frame.width), Some(frame.width)),
        column_gap: gap(style.column_gap(), Some(frame.width)),
        height: frame.height,
        min_height: frame.min_height,
        max_height: frame.max_height,
        stretches: (stretches(style.justify_content()), stretches(style.align_content())),
    };
    let row_gap = gap(style.row_gap(), frame.height);
    let room = Room { size: Some(frame.width), min: Lu::ZERO, gap: bounds.column_gap };
    let limit = (frame.max_height < Lu::MAX).then_some(frame.max_height);
    let row_room = Room { size: frame.height.or(limit), min: frame.min_height, gap: row_gap };
    let mut grid = arrange(engine, frame.id, room, row_room);

    let sized = size_tracks(engine, frame.id, &mut grid, &bounds);
    let content = tracks::total(&sized.rows, sized.row_gap);
    let height = frame.used_height(content);
    let column_spans =
        spans(&sized.columns, bounds.column_gap, *style.justify_content(), inline_sides(&style), frame.width);
    let (mut rows, mut row_gap) = (sized.rows, sized.row_gap);
    let depends = |size: &TrackSize| has_percentage(size) || matches!(size.min_max().1, TrackBreadth::Flex(_));
    let is_gap_relative = style.row_gap().value().is_some_and(LengthOrPercentage::has_percentage);
    if frame.height.is_none() && (is_gap_relative || grid.rows.sizes.iter().any(depends)) {
        // Los porcentajes se refieren a la altura que ha resultado de no contarlos, y las filas flexibles se la reparten (§12.1).
        row_gap = gap(style.row_gap(), Some(height));
        rows = size_rows(engine, &mut grid, &bounds, Some(height), &column_spans, row_gap);
    }
    let row_spans = spans(&rows, row_gap, *style.align_content(), AxisSides::FORWARD, height);

    let mirror = (*style.direction() == Direction::Rtl).then_some(frame.width);
    let mut placed = Vec::with_capacity(grid.items.len());
    for item in &grid.items {
        let area = area(item, &column_spans, &row_spans);
        placed.push(place_item(engine, frame, item, area, mirror));
    }
    note_static_positions(engine, frame, &grid, (&column_spans, &row_spans), Size::new(frame.width, height));
    let lists = (TrackList::new(&grid.columns, &sized.columns), TrackList::new(&grid.rows, &rows));
    engine.tree[frame.id].grid_tracks = Some(Box::new(lists));
    engine.tree[frame.id].grid_area =
        tracks_area(&column_spans, &row_spans, mirror).map(|r| r.translate(frame.content_origin()));
    Filled { height: content, baselines: baselines(&grid.items, &placed) }
}

/// Lo que ocupan todas las pistas, contado desde el contenido.
fn tracks_area(columns: &[(Lu, Lu)], rows: &[(Lu, Lu)], mirror: Option<Lu>) -> Option<Rect<Lu>> {
    let (left, right) = (columns.first()?.0, columns.last()?.1);
    let (left, right) = mirror.map_or((left, right), |width| (width - right, width - left));
    Some(Rect::from_edges(left, rows.first()?.0, right, rows.last()?.1))
}

/// Anchos de la caja de contenido: la suma de las columnas cuando cada una mide lo que pide su contenido. `height` es su alto, si se conoce.
pub(crate) fn intrinsic(engine: &mut Engine<'_>, id: BoxId, height: Option<Lu>) -> MinMax {
    let style = engine.tree[id].style.clone();
    let mut bounds = Bounds {
        columns: (Available::MinContent, None),
        column_gap: gap(style.column_gap(), None),
        height,
        min_height: Lu::ZERO,
        max_height: sizing::max_height(&engine.tree[id]),
        stretches: (false, matches!(style.align_content().keyword, AlignKeyword::Normal | AlignKeyword::Stretch)),
    };
    let room = Room { size: None, min: Lu::ZERO, gap: bounds.column_gap };
    let row_room = Room { size: height, min: Lu::ZERO, gap: gap(style.row_gap(), height) };
    let mut grid = arrange(engine, id, room, row_room);
    let mut total = |available: Available| {
        bounds.columns.0 = available;
        let sized = size_tracks(engine, id, &mut grid, &bounds);
        tracks::total(&sized.columns, bounds.column_gap)
    };
    let (min, max) = (total(Available::MinContent), total(Available::MaxContent));
    MinMax { min, max: max.max(min) }
}

/// Mide las columnas y después las filas, porque la altura de un texto depende de su ancho. Si luego resulta que lo que pedía algún elemento
/// a las columnas dependía de las filas, las columnas se miden otra vez, solo una (§12.1).
fn size_tracks(engine: &mut Engine<'_>, id: BoxId, grid: &mut Grid, bounds: &Bounds) -> Sized {
    let style = engine.tree[id].style.clone();
    let row_gap = gap(style.row_gap(), bounds.height);
    let follows = grid.items.iter().any(|i| i.follows_height);
    // De las filas de tamaño fijo ya se sabe todo.
    let known: Vec<Option<Lu>> = if follows {
        let rows = grid.rows.tracks(bounds.height);
        grid.items.iter().map(|item| fixed_size(&rows, item.rows, row_gap)).collect()
    } else {
        vec![None; grid.items.len()]
    };
    let mut columns = size_columns(engine, grid, bounds, &known);
    let width = bounds.columns.1.unwrap_or_else(|| tracks::total(&columns, bounds.column_gap));
    let place =
        |columns: &[Track]| spans(columns, bounds.column_gap, *style.justify_content(), inline_sides(&style), width);
    if !follows && bounds.columns.1.is_none() {
        // Solo se quería saber el ancho.
        return Sized { columns, rows: Vec::new(), row_gap };
    }
    let column_spans = place(&columns);
    let mut rows = size_rows(engine, grid, bounds, bounds.height, &column_spans, row_gap);
    if follows {
        let height = bounds
            .height
            .unwrap_or_else(|| tracks::total(&rows, row_gap).min(bounds.max_height).max(bounds.min_height));
        let row_spans = spans(&rows, row_gap, *style.align_content(), AxisSides::FORWARD, height);
        let heights: Vec<Option<Lu>> =
            grid.items.iter().map(|item| Some(area(item, &column_spans, &row_spans).height)).collect();
        let again = size_columns(engine, grid, bounds, &heights);
        if again != columns {
            columns = again;
            rows = size_rows(engine, grid, bounds, bounds.height, &place(&columns), row_gap);
        }
    }
    Sized { columns, rows, row_gap }
}

/// Mide las columnas. `heights` es el alto de la zona de cada elemento, si se sabe.
fn size_columns(engine: &mut Engine<'_>, grid: &Grid, bounds: &Bounds, heights: &[Option<Lu>]) -> Vec<Track> {
    let mut columns = grid.columns.tracks(bounds.columns.1);
    let demands = column_demands(engine, grid, &columns, bounds.column_gap, heights);
    let context = Context {
        available: bounds.columns.0,
        gap: bounds.column_gap,
        stretches: bounds.stretches.0,
        min_size: Lu::ZERO,
        max_size: Lu::MAX,
    };
    tracks::size(&mut columns, &demands, &context);
    columns
}

/// Mide las filas con las columnas ya en su sitio. `size` es el alto que hay para ellas.
fn size_rows(
    engine: &mut Engine<'_>,
    grid: &mut Grid,
    bounds: &Bounds,
    size: Option<Lu>,
    columns: &Spans,
    gap: Lu,
) -> Vec<Track> {
    let mut rows = grid.rows.tracks(size);
    let demands = row_demands(engine, grid, &rows, columns, gap);
    let context = Context {
        available: size.map_or(Available::MaxContent, Available::Definite),
        gap,
        stretches: bounds.stretches.1,
        min_size: bounds.min_height,
        max_size: bounds.max_height,
    };
    tracks::size(&mut rows, &demands, &context);
    rows
}

fn gap(value: &NormalOr<LengthOrPercentage>, base: Option<Lu>) -> Lu {
    value.value().map_or(Lu::ZERO, |g| sizing::length(g, base).non_negative())
}

fn has_percentage(size: &TrackSize) -> bool {
    use faro_css::values::TrackBreadth::Length;
    let (min, max) = size.min_max();
    let limit = matches!(size, TrackSize::FitContent(l) if l.has_percentage());
    limit || [min, max].iter().any(|b| matches!(b, Length(l) if l.has_percentage()))
}

/// Dónde caen `start` y `left` cuando las columnas se cuentan desde el principio del texto.
fn inline_sides(style: &faro_css::ComputedStyle) -> AxisSides {
    let left = if *style.direction() == Direction::Rtl { Edge::End } else { Edge::Start };
    AxisSides { start: Edge::Start, left }
}

/// Averigua qué pistas hay y dónde va cada elemento.
fn arrange(engine: &Engine<'_>, id: BoxId, column_room: Room, row_room: Room) -> Grid {
    let tree = &engine.tree;
    let style = &*tree[id].style;
    let areas = style.grid_template_areas().value().map(|a| &**a);
    let columns = Explicit::new(style.grid_template_columns(), areas, true, column_room);
    let rows = Explicit::new(style.grid_template_rows(), areas, false, row_room);

    let children = tree[id].children().iter().copied();
    let mut children: Vec<BoxId> = children.filter(|c| !tree[*c].is_out_of_flow() && !tree[*c].is_apart()).collect();
    children.sort_by_key(|c| *tree[*c].style.order());

    let flow = *style.grid_auto_flow();
    let wanted: Vec<(Placement, Placement)> = children
        .iter()
        .map(|c| {
            let s = &*tree[*c].style;
            let column = columns.placement(s.grid_column_start(), s.grid_column_end());
            let row = rows.placement(s.grid_row_start(), s.grid_row_end());
            if flow.column { (column, row) } else { (row, column) }
        })
        .collect();
    let minor_count = if flow.column { rows.count() } else { columns.count() };
    let placed = place::place(&wanted, minor_count, flow.dense);
    let column_of = |a: &place::Area| if flow.column { a.major } else { a.minor };
    let row_of = |a: &place::Area| if flow.column { a.minor } else { a.major };

    let used_columns: Vec<(i32, i32)> = placed.iter().map(column_of).collect();
    let used_rows: Vec<(i32, i32)> = placed.iter().map(row_of).collect();
    let columns = Axis::new(columns, style.grid_auto_columns(), &used_columns);
    let rows = Axis::new(rows, style.grid_auto_rows(), &used_rows);
    let items = children.into_iter().enumerate().map(|(i, c)| {
        let s = &*tree[c].style;
        let align = align::self_or_items(*s.align_self(), *style.align_items());
        let auto = |m: &AutoOr<LengthOrPercentage>| matches!(m, AutoOr::Auto);
        let shares = match align.keyword {
            _ if auto(s.margin_top()) || auto(s.margin_bottom()) => None,
            AlignKeyword::Baseline => Some(Shares::First),
            AlignKeyword::LastBaseline => Some(Shares::Last),
            _ => None,
        };
        Item {
            id: c,
            columns: columns.indices(used_columns[i]),
            rows: rows.indices(used_rows[i]),
            justify: align::self_or_items(*s.justify_self(), *style.justify_items()),
            align,
            shim: Lu::ZERO,
            shares,
            follows_height: engine.follows_height(c),
        }
    });
    let items = items.collect();
    Grid { columns, rows, items }
}

impl Axis {
    /// Añade a las pistas declaradas las implícitas que hagan falta para los elementos que ocupan `used`.
    fn new(explicit: Explicit, auto: &AutoTracks, used: &[(i32, i32)]) -> Axis {
        let first = used.iter().map(|u| u.0).min().unwrap_or(0).min(0);
        let last = used.iter().map(|u| u.1).max().unwrap_or(0).max(explicit.count());
        let auto = &auto.0;
        let count = auto.len().max(1) as i32;
        let before = -first;
        let declared = explicit.tracks.len() as i32;
        let sizes: Vec<TrackSize> = (first..last)
            .map(|line| match explicit.tracks.get(usize::try_from(line).unwrap_or(usize::MAX)) {
                Some(size) => size.clone(),
                // La lista se repite hacia los dos lados: la última toca con la primera pista declarada, y la primera, con la última.
                None => {
                    let i = if line < 0 { line.rem_euclid(count) } else { (line - declared) % count };
                    auto.get(i as usize).cloned().unwrap_or(TrackSize::AUTO)
                }
            })
            .collect();
        let mut collapsed = vec![false; sizes.len()];
        for i in explicit.auto_fit.clone() {
            let line = i as i32;
            collapsed[i + before as usize] = !used.iter().any(|u| u.0 <= line && line < u.1);
        }
        Axis { explicit, before, sizes, collapsed }
    }

    fn indices(&self, (start, end): (i32, i32)) -> (usize, usize) {
        ((start + self.before).max(0) as usize, (end + self.before).max(0) as usize)
    }

    fn tracks(&self, base: Option<Lu>) -> Vec<Track> {
        let sizes = self.sizes.iter().zip(&self.collapsed);
        sizes.map(|(size, collapsed)| if *collapsed { Track::COLLAPSED } else { Track::new(size, base) }).collect()
    }

    /// Posición en `spans` de la línea que nombra una propiedad de colocación. `None` si es `auto` o no existe.
    fn line(&self, line: &GridLine, is_start: bool, spans: &Spans) -> Option<Lu> {
        if matches!(line, GridLine::Auto | GridLine::Span(..)) {
            return None;
        }
        let placement = if is_start {
            self.explicit.placement(line, &GridLine::Auto)
        } else {
            self.explicit.placement(&GridLine::Auto, line)
        };
        let Placement::At(start, end) = placement else { return None };
        let line = usize::try_from(if is_start { start } else { end } + self.before).ok()?;
        // La línea que hay entre dos pistas separadas por un hueco está a los dos lados de él: al empezar, después; al acabar, antes.
        match (is_start, line) {
            (true, line) if line < spans.len() => Some(spans[line].0),
            (false, line) if line >= 1 && line <= spans.len() => Some(spans[line - 1].1),
            (true, line) if line == spans.len() => spans.last().map(|s| s.1),
            (false, 0) => spans.first().map(|s| s.0),
            _ => None,
        }
    }
}

/// Reparte lo que sobra entre las pistas y dice dónde queda cada una.
fn spans(tracks: &[Track], gap: Lu, alignment: Alignment, sides: AxisSides, size: Lu) -> Spans {
    let shown = tracks.iter().filter(|t| **t != Track::COLLAPSED).count();
    let spread = align::distribute(alignment, sides, size - tracks::total(tracks, gap), shown);
    let mut at = spread.before;
    let mut is_first = true;
    let mut out = Vec::with_capacity(tracks.len());
    for track in tracks {
        if *track == Track::COLLAPSED {
            out.push((at, at));
            continue;
        }
        if !is_first {
            at = at + gap + spread.between;
        }
        is_first = false;
        out.push((at, at + track.base));
        at += track.base;
    }
    out
}

/// La zona de un elemento, desde la esquina de la caja de contenido y sin invertir.
fn area(item: &Item, columns: &Spans, rows: &Spans) -> Rect<Lu> {
    let edge = |spans: &Spans, (from, to): (usize, usize)| {
        let start = spans.get(from).map_or(Lu::ZERO, |s| s.0);
        (start, spans.get(to.saturating_sub(1)).map_or(start, |s| s.1).max(start))
    };
    let (left, right) = edge(columns, item.columns);
    let (top, bottom) = edge(rows, item.rows);
    Rect::from_edges(left, top, right, bottom)
}

/// Lo que mide un tramo de pistas si todas tienen un tamaño fijo.
fn fixed_size(tracks: &[Track], (from, to): (usize, usize), gap: Lu) -> Option<Lu> {
    let own = tracks.get(from..to)?;
    let sizes = own.iter().try_fold(Lu::ZERO, |sum, t| match (t.min, t.max) {
        (MinSize::Fixed(min), MaxSize::Fixed(max)) if max <= min => Some(sum + min),
        _ => None,
    })?;
    Some(sizes + gap * i32::try_from(to - from - 1).unwrap_or(0))
}

/// Tope que ponen al mínimo automático unas pistas que no pueden crecer: su máximo (§6.6).
fn fixed_ceiling(tracks: &[Track], (from, to): (usize, usize), gap: Lu) -> Option<Lu> {
    let own = tracks.get(from..to)?;
    let sizes = own.iter().try_fold(Lu::ZERO, |sum, t| match t.max {
        MaxSize::Fixed(max) => Some(sum + max),
        _ => None,
    })?;
    Some(sizes + gap * i32::try_from(to - from - 1).unwrap_or(0))
}

/// El mínimo automático de un elemento cuenta solo si toca alguna pista `auto`, y si ocupa varias, ninguna puede ser flexible (§6.6).
fn has_automatic_minimum(tracks: &[Track], (from, to): (usize, usize)) -> bool {
    let own = tracks.get(from..to).unwrap_or_default();
    own.iter().any(|t| t.min == MinSize::Auto)
        && (own.len() == 1 || !own.iter().any(|t| matches!(t.max, MaxSize::Flex(_))))
}

/// Una medida que depende de la zona, y que por tanto no puede decidir cuánto mide la zona.
fn depends_on_area(size: &BoxSize) -> bool {
    size.is_auto() || size.has_percentage() || *size == BoxSize::Keyword(SizeKeyword::Stretch)
}

/// Lo que piden los elementos a las columnas.
fn column_demands(
    engine: &mut Engine<'_>,
    grid: &Grid,
    tracks: &[Track],
    gap: Lu,
    heights: &[Option<Lu>],
) -> Vec<Demand> {
    let mut out = Vec::with_capacity(grid.items.len());
    for (item, height) in grid.items.iter().zip(heights) {
        let height = height.filter(|_| item.follows_height);
        let stretched = height.and_then(|height| stretched_height(engine, item, height));
        let widths = engine.contribution(item.id, height, stretched);
        let b = &engine.tree[item.id];
        let style = b.style.clone();
        let edges = sizing::edges(b, None);
        let outside = edges.margin.horizontal() + edges.insets().horizontal();
        let is_scroller = b.overflow[0].is_scrollable();
        let minimum = if !depends_on_area(style.width()) {
            widths.min
        } else if !style.min_width().is_auto() {
            let space = Space::new(Lu::MAX, Size::new(None, None));
            let sizer = Sizer { id: item.id, space: &space, edges: &edges, ratio: None };
            sizer.width(engine, style.min_width(), None).unwrap_or(Lu::ZERO) + outside
        } else if is_scroller || !has_automatic_minimum(tracks, item.columns) {
            outside
        } else {
            let ceiling = fixed_ceiling(tracks, item.columns, gap).unwrap_or(Lu::MAX);
            widths.min.min(ceiling).max(outside)
        };
        out.push(Demand { tracks: item.columns, minimum, min_content: widths.min, max_content: widths.max });
    }
    out
}

/// Lo que piden los elementos a las filas. De paso calcula cuánto hay que bajar cada uno para alinear las líneas base.
fn row_demands(engine: &mut Engine<'_>, grid: &mut Grid, tracks: &[Track], columns: &Spans, gap: Lu) -> Vec<Demand> {
    /// Un elemento medido con el ancho de su zona.
    struct Measured {
        edges: sizing::Edges,
        height: Lu,
        /// Lo que hay por encima de su línea base, o por debajo con `last baseline`.
        beyond: Lu,
    }
    let mut measured = Vec::with_capacity(grid.items.len());
    for item in &mut grid.items {
        let zone = area(item, columns, &Vec::new());
        // Si sus filas tienen un tamaño fijo, los porcentajes de altura ya se pueden resolver.
        let known = fixed_size(tracks, item.rows, gap);
        let space = item_space(engine, item, zone.width, known);
        let edges = sizing::edges(&engine.tree[item.id], Some(zone.width));
        let outcome = engine.measure(item.id, space);
        let height = outcome.size.height + edges.margin.vertical();
        let own = if item.shares == Some(Shares::Last) { outcome.baselines.last } else { outcome.baselines.first };
        let style = &engine.tree[item.id].style;
        let is_relative = [style.height(), style.min_height(), style.max_height()].iter().any(|s| s.has_percentage());
        if own.is_none() && known.is_none() && is_relative {
            // Su borde haría de línea base, pero su altura depende de la de la fila y la de la fila dependería de ella.
            item.shares = None;
        }
        let above = edges.margin.top + own.unwrap_or(outcome.size.height);
        let beyond = if item.shares == Some(Shares::Last) { height - above } else { above };
        measured.push(Measured { edges, height, beyond });
    }
    // Comparten línea base los que empiezan en la misma fila, y con `last baseline`, los que acaban en ella.
    let group = |item: &Item| match item.shares? {
        Shares::First => Some((Shares::First, item.rows.0)),
        Shares::Last => Some((Shares::Last, item.rows.1)),
    };
    let mut deepest = faro_base::hash::HashMap::default();
    for (item, own) in grid.items.iter().zip(&measured) {
        if let Some(group) = group(item) {
            let entry = deepest.entry(group).or_insert(own.beyond);
            *entry = (*entry).max(own.beyond);
        }
    }
    let mut out = Vec::with_capacity(measured.len());
    for (item, Measured { edges, height, beyond }) in grid.items.iter_mut().zip(measured) {
        item.shim = group(item).map_or(Lu::ZERO, |group| deepest[&group] - beyond);
        let height = height + item.shim;
        let b = &engine.tree[item.id];
        let style = &*b.style;
        let outside = edges.margin.vertical() + edges.insets().vertical() + item.shim;
        let minimum = if !depends_on_area(style.height()) {
            height
        } else if !style.min_height().is_auto() {
            let space = Space::new(Lu::MAX, Size::new(None, None));
            let sizer = Sizer { id: item.id, space: &space, edges: &edges, ratio: None };
            sizer.height(style, style.min_height()).unwrap_or(Lu::ZERO) + outside
        } else if b.overflow[1].is_scrollable() || !has_automatic_minimum(tracks, item.rows) {
            outside
        } else {
            height.min(fixed_ceiling(tracks, item.rows, gap).unwrap_or(Lu::MAX)).max(outside)
        };
        out.push(Demand { tracks: item.rows, minimum, min_content: height, max_content: height });
    }
    out
}

/// Un eje en el que un elemento con medida `auto` llena su zona (§6.2). Con `normal`, las imágenes conservan su tamaño y lo que tiene
/// proporción solo se estira a lo ancho.
fn fills(alignment: Alignment, size: &BoxSize, has_auto_margin: bool, keeps_size: bool) -> bool {
    size.is_auto()
        && !has_auto_margin
        && match alignment.keyword {
            AlignKeyword::Stretch => true,
            AlignKeyword::Normal | AlignKeyword::Auto => !keeps_size,
            _ => false,
        }
}

/// Alto de la caja de borde de un elemento que se estira para llenar una zona de alto `height`. Aquí `normal` estira también lo que tiene
/// proporción: es como se sabe cuánto ancho va a necesitar.
fn stretched_height(engine: &Engine<'_>, item: &Item, height: Lu) -> Option<Lu> {
    let b = &engine.tree[item.id];
    let auto = |m: &AutoOr<LengthOrPercentage>| matches!(m, AutoOr::Auto);
    let has_auto_margin = auto(b.style.margin_top()) || auto(b.style.margin_bottom());
    let is_replaced = matches!(b.kind, BoxKind::Replaced(_));
    if !fills(item.align, b.style.height(), has_auto_margin, is_replaced) {
        return None;
    }
    let space = Space::new(Lu::MAX, Size::new(None, Some(height)));
    let edges = sizing::edges(b, None);
    let wanted = (height - edges.margin.vertical()).non_negative();
    Some(sizing::clamp_height(engine, item.id, &space, &edges, wanted))
}

/// El sitio de un elemento en su zona, con las medidas que le impone estirarse. El alto falta si las filas aún no están medidas.
fn item_space(engine: &mut Engine<'_>, item: &Item, width: Lu, height: Option<Lu>) -> Space {
    let b = &engine.tree[item.id];
    let style = b.style.clone();
    let is_replaced = matches!(b.kind, BoxKind::Replaced(_));
    let has_ratio = !is_replaced && Ratio::of(&style).is_some();
    let edges = sizing::edges(b, Some(width));
    let auto = |a: &AutoOr<LengthOrPercentage>, b: &AutoOr<LengthOrPercentage>| {
        matches!(a, AutoOr::Auto) || matches!(b, AutoOr::Auto)
    };
    let auto_x = auto(style.margin_left(), style.margin_right());
    let auto_y = auto(style.margin_top(), style.margin_bottom());

    let mut space = Space::new(width, Size::new(Some(width), height));
    space.height = height;
    let is_wide = fills(item.justify, style.width(), auto_x, is_replaced);
    if fills(item.justify, style.width(), auto_x, is_replaced || has_ratio) {
        let wanted = (width - edges.margin.horizontal()).non_negative();
        space = space.with_width(sizing::clamp_width(engine, item.id, &space, &edges, wanted));
    } else {
        // Con proporción y `normal` se comporta como un bloque: llena el ancho salvo que el alto diga otra cosa.
        let is_block =
            has_ratio && matches!(item.justify.keyword, AlignKeyword::Normal | AlignKeyword::Auto) && !auto_x;
        space.shrink = !is_block;
    }
    if let Some(height) = height
        && fills(item.align, style.height(), auto_y, is_replaced)
    {
        let wanted = (height - edges.margin.vertical()).non_negative();
        let wanted = sizing::clamp_height(engine, item.id, &space, &edges, wanted);
        if !has_ratio || item.align.keyword == AlignKeyword::Stretch {
            space = space.with_height(wanted, true);
        } else if let Some(ratio) = Ratio::of(&style).filter(|_| !is_wide && style.width().is_auto()) {
            // Con `normal`, de la altura de la zona sale solo el ancho; la suya la dice luego la proporción.
            let insets = edges.insets();
            let width = ratio.width((wanted - insets.vertical()).non_negative(), insets) + insets.horizontal();
            space = space.with_width(sizing::clamp_width(engine, item.id, &space, &edges, width));
        }
    }
    space
}

/// Maqueta un elemento y lo pone en su zona. `mirror` es el ancho de la rejilla si las columnas van de derecha a izquierda. Devuelve sus
/// líneas base, desde el borde de la caja de la rejilla.
fn place_item(engine: &mut Engine<'_>, frame: &Frame, item: &Item, area: Rect<Lu>, mirror: Option<Lu>) -> Baselines {
    let space = item_space(engine, item, area.width, Some(area.height));
    let outcome = engine.layout(item.id, space);
    let size = outcome.size;
    let style = engine.tree[item.id].style.clone();
    let mut margin = sizing::edges(&engine.tree[item.id], Some(area.width)).margin;
    let auto = |m: &AutoOr<LengthOrPercentage>| matches!(m, AutoOr::Auto);

    let free = area.width - size.width - margin.horizontal();
    align::share_auto(
        free,
        (auto(style.margin_left()), &mut margin.left),
        (auto(style.margin_right()), &mut margin.right),
    );
    let free = area.width - size.width - margin.horizontal();
    let container = &engine.tree[frame.id].style;
    let justify = own_side(item.justify, *style.direction() == *container.direction());
    let shift = align::place(justify, inline_sides(container), free).unwrap_or(Lu::ZERO);
    let start = area.x + shift;
    let x = match mirror {
        Some(width) => width - start - margin.right - size.width,
        None => start + margin.left,
    };

    let free = area.height - size.height - margin.vertical();
    align::share_auto(
        free,
        (auto(style.margin_top()), &mut margin.top),
        (auto(style.margin_bottom()), &mut margin.bottom),
    );
    let free = area.height - size.height - margin.vertical();
    let shift = match item.shares {
        Some(Shares::First) => item.shim,
        Some(Shares::Last) => free - item.shim,
        None => align::place(item.align, AxisSides::FORWARD, free).unwrap_or(Lu::ZERO),
    };
    let y = area.y + shift + margin.top;

    engine.tree[item.id].margin = margin;
    let at = Point::new(x, y) + frame.content_origin();
    engine.place(item.id, at, Size::new(Some(area.width), Some(area.height)));
    let own = outcome.baselines;
    Baselines { first: own.first.or(Some(size.height)), last: own.last.or(Some(size.height)) }.shifted(at.y)
}

/// `self-start` y `self-end` miran el sentido del propio elemento; las demás palabras, el de la rejilla.
fn own_side(alignment: Alignment, same_direction: bool) -> Alignment {
    let keyword = match alignment.keyword {
        AlignKeyword::SelfStart if !same_direction => AlignKeyword::SelfEnd,
        AlignKeyword::SelfEnd if !same_direction => AlignKeyword::SelfStart,
        other => other,
    };
    Alignment { keyword, ..alignment }
}

/// Las de la rejilla son las de su primera y su última fila: la de los que se alinean por ella o, si no hay, la del primer elemento (§10.6).
fn baselines(items: &[Item], placed: &[Baselines]) -> Baselines {
    let first_row = items.iter().map(|i| i.rows.0).min();
    let last_row = items.iter().map(|i| i.rows.1).max();
    let pick = |in_row: &dyn Fn(&Item) -> bool| {
        let candidates = || items.iter().zip(placed).filter(|(i, _)| in_row(i));
        let aligned = candidates().find(|(i, _)| i.shares.is_some());
        aligned.or_else(|| candidates().min_by_key(|(i, _)| i.columns.0)).map(|(_, b)| *b)
    };
    Baselines {
        first: pick(&|i| Some(i.rows.0) == first_row).and_then(|b| b.first),
        last: pick(&|i| Some(i.rows.1) == last_row).and_then(|b| b.last),
    }
}

/// Lo que está fuera del flujo se coloca, si no dice dónde, como si fuera el único elemento de una zona tan grande como la rejilla. Y si la
/// rejilla es su bloque contenedor, `grid-column` y `grid-row` eligen qué parte de ella lo es (§9).
fn note_static_positions(
    engine: &mut Engine<'_>,
    frame: &Frame,
    grid: &Grid,
    (columns, rows): (&Spans, &Spans),
    size: Size<Lu>,
) {
    let style = engine.tree[frame.id].style.clone();
    let rtl = *style.direction() == Direction::Rtl;
    let origin = frame.content_origin();
    let (border, padding) = (frame.edges.border, frame.edges.padding);
    for i in 0..engine.tree[frame.id].children().len() {
        let child = engine.tree[frame.id].children()[i];
        if !engine.tree[child].is_out_of_flow() {
            continue;
        }
        let s = engine.tree[child].style.clone();
        let mut position =
            StaticPosition { area: Rect::from_parts(origin, size), ..StaticPosition::at(Point::default()) };
        let justify = align::self_or_items(*s.justify_self(), *style.justify_items());
        let edge = inline_sides(&style).edge(justify.keyword).unwrap_or(Edge::Start);
        position.x = if rtl { align::opposite(edge) } else { edge };
        let align = align::self_or_items(*s.align_self(), *style.align_items());
        position.y = AxisSides::FORWARD.edge(align.keyword).unwrap_or(Edge::Start);

        let lines = [s.grid_column_start(), s.grid_column_end(), s.grid_row_start(), s.grid_row_end()];
        let has_area = lines.iter().any(|l| !matches!(l, GridLine::Auto));
        if engine.tree.containing_block(child) == Some(frame.id) {
            let x0 = grid.columns.line(lines[0], true, columns);
            let x1 = grid.columns.line(lines[1], false, columns);
            let y0 = grid.rows.line(lines[2], true, rows);
            let y1 = grid.rows.line(lines[3], false, rows);
            // Un lado sin línea llega hasta el borde interior de la caja, con el relleno incluido.
            let (x0, x1) = if rtl { (x1.map(|x| size.width - x), x0.map(|x| size.width - x)) } else { (x0, x1) };
            let left = x0.map_or(border.left, |x| origin.x + x);
            let right = x1.map_or(origin.x + size.width + padding.right, |x| origin.x + x);
            let top = y0.map_or(border.top, |y| origin.y + y);
            let bottom = y1.map_or(origin.y + size.height + padding.bottom, |y| origin.y + y);
            position.area = Rect::from_edges(left.min(right), top.min(bottom), right.max(left), bottom.max(top));
            position.containing = has_area.then_some(position.area);
        }
        engine.set_static_position(child, position);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use faro_css::values::GridTemplate;
    use std::sync::Arc;

    fn px(v: f32) -> TrackSize {
        TrackSize::Breadth(TrackBreadth::Length(LengthOrPercentage::Length(v)))
    }

    #[test]
    fn las_pistas_implicitas_repiten_su_lista_hacia_los_dos_lados() {
        let none = Explicit::new(&GridTemplate::None, None, true, Room { size: None, min: Lu::ZERO, gap: Lu::ZERO });
        let auto = AutoTracks(Arc::new([px(1.0), px(2.0), px(3.0)]));
        let axis = Axis::new(none, &auto, &[(-4, -3), (0, 1), (3, 5)]);
        let sizes: Vec<TrackSize> = [3.0, 1.0, 2.0, 3.0, 1.0, 2.0, 3.0, 1.0, 2.0].map(px).into();
        assert_eq!(axis.sizes, sizes);
        assert_eq!(axis.indices((-4, -3)), (0, 1));
        assert_eq!(axis.indices((0, 1)), (4, 5));
    }

    #[test]
    fn el_reparto_salta_las_pistas_que_han_desaparecido() {
        let mut fixed = Track::new(&px(100.0), None);
        fixed.base = Lu::px(100);
        let tracks = [fixed, Track::COLLAPSED, fixed];
        let between = Alignment::new(AlignKeyword::SpaceBetween);
        let got = spans(&tracks, Lu::px(10), between, AxisSides::FORWARD, Lu::px(300));
        let got: Vec<_> = got.into_iter().map(|(a, b)| (a.floor(), b.floor())).collect();
        assert_eq!(got, [(0, 100), (100, 100), (200, 300)]);
        let end = Alignment::new(AlignKeyword::End);
        let got = spans(&tracks[..2], Lu::px(10), end, AxisSides::FORWARD, Lu::px(300));
        assert_eq!(got[0].0, Lu::px(200));
    }
}
