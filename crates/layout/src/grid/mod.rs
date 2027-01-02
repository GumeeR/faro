//! Rejillas (CSS Grid 2).
//!
//! Tres pasos, cada uno en su módulo: qué líneas y pistas hay ([`lines`]), en cuáles cae cada elemento ([`place`]) y cuánto miden
//! ([`tracks`]). Aquí se miden los elementos y se alinean dentro de su zona.
//!
//! Las columnas se cuentan desde el lado en el que empieza el texto. Solo al colocar se pasa a izquierda y derecha.
//!
//! Aquí las **columnas** van siempre una al lado de otra y las **filas**, una debajo de otra, que es como las ve el resto del motor. En una rejilla que
//! se escribe en vertical son al revés que en la hoja de estilos, y [`Flow`] dice qué propiedad manda en cada eje. Lo que llevan dentro sus elementos sí
//! va en horizontal: el texto en vertical no se hace.
//!
//! Las rejillas que usan las pistas de otra (`subgrid`) están en [`sub`].

mod lines;
mod place;
mod sub;
mod tracks;

use std::sync::Arc;

use faro_base::{Lu, Point, Rect, Sides, Size};
use faro_css::ComputedStyle;
use faro_css::values::ToCss;
use faro_css::values::{
    AlignKeyword, Alignment, AutoOr, AutoTracks, BoxSize, Direction, GridLine, GridTemplate, LengthOrPercentage,
    NormalOr, Px, SizeKeyword, TrackBreadth, TrackSize, WritingMode,
};

use crate::align::{self, AxisSides};
use crate::engine::{Baselines, Edge, Engine, Filled, Frame, MinMax, Outcome, Space, StaticPosition};
use crate::sizing::{self, Ratio, Sizer};
use crate::tree::{BoxId, BoxKind};
use lines::{Explicit, Placement, Room, Stretch};
pub(crate) use sub::Lent;
use sub::{Lane, Reach, Strip, Sub, Zone};
use tracks::{Available, Context, Demand, MaxSize, MinSize, Track};

/// Qué propiedades mandan en cada eje.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
struct Flow {
    /// Se escribe en vertical: sus filas van una al lado de otra.
    is_vertical: bool,
    /// Lo que va de lado a lado empieza por la derecha.
    is_mirrored: bool,
}

impl Flow {
    fn of(style: &ComputedStyle) -> Flow {
        let mode = *style.writing_mode();
        if mode.is_vertical() {
            return Flow {
                is_vertical: true,
                is_mirrored: matches!(mode, WritingMode::VerticalRl | WritingMode::SidewaysRl),
            };
        }
        Flow { is_vertical: false, is_mirrored: *style.direction() == Direction::Rtl }
    }

    /// De lo que se dice de las columnas y de las filas, lo que vale a lo ancho.
    fn across<T>(self, columns: T, rows: T) -> T {
        if self.is_vertical { rows } else { columns }
    }

    /// Y lo que vale a lo alto.
    fn down<T>(self, columns: T, rows: T) -> T {
        if self.is_vertical { columns } else { rows }
    }

    /// Dónde caen `start` y `left` cuando las columnas se cuentan desde su principio.
    fn sides(self) -> AxisSides {
        AxisSides { start: Edge::Start, left: if self.is_mirrored { Edge::End } else { Edge::Start } }
    }
}

/// Una rejilla con cada elemento en su sitio y las pistas sin medir.
struct Grid {
    columns: Axis,
    rows: Axis,
    items: Vec<Item>,
    /// Las líneas base que se comparten en cada fila. Vacío si no se comparte ninguna.
    shared: Vec<Shared>,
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
    /// Alto de su zona, si se sabe y cambia algo.
    height: Option<Lu>,
    /// Es otra rejilla que usa las pistas de esta.
    sub: Option<Box<Sub>>,
}

impl Item {
    /// Usa las columnas de esta rejilla.
    fn borrows_columns(&self) -> bool {
        self.sub.as_ref().is_some_and(|sub| sub.columns)
    }

    /// Usa sus filas.
    fn borrows_rows(&self) -> bool {
        self.sub.as_ref().is_some_and(|sub| sub.rows)
    }
}

#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug)]
enum Shares {
    First,
    Last,
}

/// Las líneas base que se comparten en una fila: la de los que empiezan en ella, desde su principio, y la de los que acaban en ella, desde su final.
#[derive(Clone, Copy, PartialEq, Debug, Default)]
struct Shared {
    first: Option<Lu>,
    last: Option<Lu>,
}

impl Shared {
    fn of(&mut self, shares: Shares) -> &mut Option<Lu> {
        match shares {
            Shares::First => &mut self.first,
            Shares::Last => &mut self.last,
        }
    }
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

impl Bounds {
    /// Los de una rejilla de la que ya se sabe el ancho.
    fn of(style: &ComputedStyle, frame: &Frame) -> Bounds {
        let flow = Flow::of(style);
        let stretches = |a: &Alignment| matches!(a.keyword, AlignKeyword::Normal | AlignKeyword::Stretch);
        let content = (stretches(style.justify_content()), stretches(style.align_content()));
        Bounds {
            columns: (Available::Definite(frame.width), Some(frame.width)),
            column_gap: gap(flow.across(style.column_gap(), style.row_gap()), Some(frame.width)),
            height: frame.height,
            min_height: frame.min_height,
            max_height: frame.max_height,
            stretches: (flow.across(content.0, content.1), flow.down(content.0, content.1)),
        }
    }
}

/// Las pistas ya medidas.
struct Sized {
    columns: Vec<Track>,
    rows: Vec<Track>,
}

/// Las pistas de un eje ya medidas, con los nombres de sus líneas.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct TrackList {
    /// Lo que mide cada una.
    pub sizes: Vec<Lu>,
    /// Los nombres escritos en la hoja de estilos y el número de la línea que lo lleva, contando desde cero.
    pub names: Vec<(usize, Arc<str>)>,
    /// Son de la rejilla que contiene a esta.
    pub is_subgrid: bool,
}

impl TrackList {
    fn new(axis: &Axis, tracks: &[Track]) -> TrackList {
        let place = |(line, name): &(i32, Arc<str>)| Some((usize::try_from(line + axis.before).ok()?, name.clone()));
        TrackList {
            sizes: tracks.iter().map(|t| if *t == Track::COLLAPSED { Lu::ZERO } else { t.base }).collect(),
            names: axis.explicit.labels.iter().filter_map(place).collect(),
            is_subgrid: false,
        }
    }

    /// Las que usa de la rejilla que la contiene.
    fn lent(axis: &Axis, strips: &[Strip]) -> TrackList {
        TrackList {
            sizes: strips.iter().map(|s| (s.end - s.start).non_negative()).collect(),
            is_subgrid: true,
            ..TrackList::new(axis, &[])
        }
    }

    /// Como lo enseña `getComputedStyle`: `[a] 100px [b c] 200px`. De las que no son suyas solo se ven los nombres: `subgrid [a] [] [b]`.
    pub fn to_css(&self) -> String {
        if self.is_subgrid {
            let names = |line| {
                let own = self.names.iter().filter(move |(at, _)| *at == line).map(|(_, name)| &**name);
                format!(" [{}]", own.collect::<Vec<_>>().join(" "))
            };
            return format!("subgrid{}", (0..=self.sizes.len()).map(names).collect::<String>());
        }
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
    let flow = Flow::of(&style);
    let bounds = Bounds::of(&style, frame);
    let own_row_gap = flow.down(style.column_gap(), style.row_gap());
    let mut row_gap = gap(own_row_gap, frame.height);
    let room = Room { size: Some(frame.width), min: Lu::ZERO, gap: bounds.column_gap };
    let limit = (frame.max_height < Lu::MAX).then_some(frame.max_height);
    let row_room = Room { size: frame.height.or(limit), min: frame.min_height, gap: row_gap };
    let lent = engine.tree[frame.id].lent.clone();
    let rooms = lent.as_ref().map_or((room, row_room), |lent| lent.rooms);
    let mut grid = arrange(engine, frame.id, rooms, (true, true));

    let lent = lent.unwrap_or_default();
    let spread = |columns: &[Track]| column_spans(&style, columns, bounds.column_gap, frame.width);
    let (columns, column_spans, sized_rows) = match (&lent.columns, &lent.rows) {
        (None, None) => {
            let sized = size_tracks(engine, frame.id, &mut grid, &bounds);
            let spans = spread(&sized.columns);
            (sized.columns, spans, Some(sized.rows))
        }
        (None, Some(rows)) => {
            note_known_heights(engine, &mut grid, rows);
            let columns = size_columns(engine, &grid, &bounds);
            let spans = spread(&columns);
            (columns, spans, None)
        }
        (Some(columns), _) => (Vec::new(), columns.spans(), None),
    };

    let (rows, row_spans, content);
    if let Some(lane) = &lent.rows {
        (rows, row_spans) = (Vec::new(), lane.spans());
        content = row_spans.last().map_or(Lu::ZERO, |s| s.1);
        grid.shared = lane.strips.iter().map(|s| s.shared).collect();
    } else {
        let mut sized =
            sized_rows.unwrap_or_else(|| size_rows(engine, &mut grid, &bounds, frame.height, &column_spans, row_gap));
        content = tracks::total(&sized, row_gap);
        let depends = |size: &TrackSize| has_percentage(size) || matches!(size.min_max().1, TrackBreadth::Flex(_));
        let is_gap_relative = own_row_gap.value().is_some_and(LengthOrPercentage::has_percentage);
        let height = frame.used_height(content);
        // Las que usan las pistas de otra en el otro eje no lo hacen en Chromium.
        let is_free = frame.height.is_none() && lent.columns.is_none();
        if is_free && (is_gap_relative || grid.rows.sizes.iter().any(depends)) {
            // Los porcentajes se refieren a la altura que ha resultado de no contarlos, y las filas flexibles se la reparten (§12.1).
            row_gap = gap(own_row_gap, Some(height));
            for item in &mut grid.items {
                let width = extent(&column_spans, item.columns);
                item.sub.iter_mut().for_each(|sub| sub.known_width = Some(width));
            }
            sized = size_rows(engine, &mut grid, &bounds, Some(height), &column_spans, row_gap);
        }
        row_spans = spans(&sized, row_gap, row_alignment(&style), AxisSides::FORWARD, height);
        rows = sized;
    }
    let height = frame.used_height(content);

    let mirror = flow.is_mirrored.then_some(frame.width);
    let mut placed = Vec::with_capacity(grid.items.len());
    for item in &grid.items {
        let area = area(item, &column_spans, &row_spans);
        if item.sub.is_some() {
            let columns = item.borrows_columns().then(|| lend_columns(engine, item, &column_spans));
            let rows = item.borrows_rows().then(|| lend_rows(engine, item, &row_spans, &grid.shared, area.width));
            sub::grant_strips(engine, item.id, columns, rows);
        }
        let shared = lent.rows.as_ref().map(|_| &grid.shared[..]);
        placed.push(place_item(engine, frame, item, area, mirror, shared));
    }
    note_static_positions(engine, frame, &grid, (&column_spans, &row_spans), Size::new(frame.width, height));
    let templates = (style.grid_template_columns(), style.grid_template_rows());
    let list = |axis: &Axis, tracks: &[Track], lane: &Option<Lane>, template: &GridTemplate| match (lane, template) {
        (Some(lane), _) => TrackList::lent(axis, &lane.strips),
        // No hay de quién usarlas: es como si no se hubieran pedido, y las que se añaden solas no se enseñan.
        (None, GridTemplate::Subgrid(_)) => TrackList::default(),
        (None, _) => TrackList::new(axis, tracks),
    };
    let lists = (
        list(&grid.columns, &columns, &lent.columns, flow.across(templates.0, templates.1)),
        list(&grid.rows, &rows, &lent.rows, flow.down(templates.0, templates.1)),
    );
    let lists = if flow.is_vertical { (lists.1, lists.0) } else { lists };
    engine.tree[frame.id].grid_tracks = Some(Box::new(lists));
    engine.tree[frame.id].grid_area =
        tracks_area(&column_spans, &row_spans, mirror).map(|r| r.translate(frame.content_origin()));
    Filled { height: content, baselines: baselines(&grid.items, &placed) }
}

/// Dónde queda cada columna en una rejilla de ancho `width`.
fn column_spans(style: &ComputedStyle, columns: &[Track], gap: Lu, width: Lu) -> Spans {
    let flow = Flow::of(style);
    spans(columns, gap, *flow.across(style.justify_content(), style.align_content()), flow.sides(), width)
}

/// Cómo se reparten las filas en el alto que sobre.
fn row_alignment(style: &ComputedStyle) -> Alignment {
    *Flow::of(style).down(style.justify_content(), style.align_content())
}

/// Las columnas que le tocan a una rejilla de dentro.
fn lend_columns(engine: &Engine<'_>, item: &Item, columns: &Spans) -> Vec<Strip> {
    let b = &engine.tree[item.id];
    let width = extent(columns, item.columns);
    let insets = sub::insets_across(b, &sizing::edges(b, Some(width)));
    let gap = sub::own_gaps(b, (Some((width - insets.0 - insets.1).non_negative()), None)).0;
    let is_reversed = item.sub.as_ref().is_some_and(|sub| sub.is_reversed);
    sub::lend(columns, &[], item.columns, is_reversed, insets, gap)
}

/// Y las filas. `width` es el ancho de su zona.
fn lend_rows(engine: &Engine<'_>, item: &Item, rows: &Spans, shared: &[Shared], width: Lu) -> Vec<Strip> {
    let b = &engine.tree[item.id];
    let insets = sub::insets_down(&sizing::edges(b, Some(width)));
    let height = extent(rows, item.rows) - insets.0 - insets.1;
    let gap = sub::own_gaps(b, (None, Some(height.non_negative()))).1;
    let mut out = sub::lend(rows, shared, item.rows, false, insets, gap);
    // Las líneas base se midieron con los rellenos que se sabían entonces.
    let noted = sub::insets_down(&sizing::edges(b, item.sub.as_ref().and_then(|sub| sub.known_width)));
    if let Some(first) = out.first_mut().and_then(|s| s.shared.first.as_mut()) {
        *first += insets.0 - noted.0;
    }
    if let Some(last) = out.last_mut().and_then(|s| s.shared.last.as_mut()) {
        *last += insets.1 - noted.1;
    }
    out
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
    let flow = Flow::of(&style);
    let content = flow.down(style.justify_content(), style.align_content()).keyword;
    let mut bounds = Bounds {
        columns: (Available::MinContent, None),
        column_gap: gap(flow.across(style.column_gap(), style.row_gap()), None),
        height,
        min_height: Lu::ZERO,
        max_height: sizing::max_height(&engine.tree[id]),
        stretches: (false, matches!(content, AlignKeyword::Normal | AlignKeyword::Stretch)),
    };
    let room = Room { size: None, min: Lu::ZERO, gap: bounds.column_gap };
    let row_gap = gap(flow.down(style.column_gap(), style.row_gap()), height);
    let row_room = Room { size: height, min: Lu::ZERO, gap: row_gap };
    let rooms = engine.tree[id].lent.as_ref().map_or((room, row_room), |lent| lent.rooms);
    let mut grid = arrange(engine, id, rooms, (true, true));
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
    let row_gap = gap(Flow::of(&style).down(style.column_gap(), style.row_gap()), bounds.height);
    // De unas filas prestadas, cuando solo se quiere saber el ancho, no se sabe nada.
    let follows = !grid.rows.explicit.is_lent && grid.items.iter().any(|i| i.follows_height);
    let whole = Reach::whole(grid.rows.sizes.len(), row_gap);
    if follows {
        // De las filas de tamaño fijo ya se sabe todo.
        let rows = grid.rows.tracks(bounds.height);
        note_heights(engine, grid, &whole, &|tracks| fixed_size(&rows, tracks, row_gap));
    }
    let mut columns = size_columns(engine, grid, bounds);
    let width = bounds.columns.1.unwrap_or_else(|| tracks::total(&columns, bounds.column_gap));
    if !follows && bounds.columns.1.is_none() {
        // Solo se quería saber el ancho.
        return Sized { columns, rows: Vec::new() };
    }
    let place = |columns: &[Track]| column_spans(&style, columns, bounds.column_gap, width);
    let mut rows = size_rows(engine, grid, bounds, bounds.height, &place(&columns), row_gap);
    if follows {
        let height = bounds
            .height
            .unwrap_or_else(|| tracks::total(&rows, row_gap).min(bounds.max_height).max(bounds.min_height));
        let row_spans = spans(&rows, row_gap, row_alignment(&style), AxisSides::FORWARD, height);
        note_heights(engine, grid, &whole, &|tracks| Some(extent(&row_spans, tracks)));
        let again = size_columns(engine, grid, bounds);
        if again != columns {
            columns = again;
            rows = size_rows(engine, grid, bounds, bounds.height, &place(&columns), row_gap);
        }
    }
    Sized { columns, rows }
}

/// Apunta el alto de la zona de cada elemento, también de los que están en rejillas de dentro, a partir de lo que miden unas filas.
fn note_heights(engine: &Engine<'_>, grid: &mut Grid, reach: &Reach, size: &dyn Fn((usize, usize)) -> Option<Lu>) {
    for item in &mut grid.items {
        let zone = reach.zone(item.rows);
        item.height = size(zone.tracks).map(|height| height - zone.extra());
        if item.borrows_columns() && item.borrows_rows() {
            let inner = enter_rows(engine, item, reach);
            if let Some(grid) = item.sub.as_mut().and_then(|sub| sub.grid.as_mut()) {
                note_heights(engine, grid, &inner, size);
            }
        }
    }
}

/// Lo mismo en una rejilla que usa filas de otra. Solo se cuenta con lo que se sabía antes de medirlas: las columnas tienen que salir igual ahora que
/// cuando se midieron las filas.
fn note_known_heights(engine: &Engine<'_>, grid: &mut Grid, rows: &Lane) {
    if grid.items.iter().any(|i| i.follows_height) {
        let whole = Reach::whole(rows.known.len(), rows.gap);
        note_heights(engine, grid, &whole, &|tracks| sub::known_size(&rows.known, rows.gap, tracks));
    }
}

/// Cómo se ven desde dentro de una rejilla que usa estas columnas.
fn enter_columns(engine: &Engine<'_>, item: &Item, reach: &Reach) -> Reach {
    let b = &engine.tree[item.id];
    let is_reversed = item.sub.as_ref().is_some_and(|sub| sub.is_reversed);
    let insets = sub::insets_across(b, &sizing::edges(b, None));
    reach.enter(item.columns, is_reversed, insets, sub::own_gaps(b, (None, None)).0)
}

/// Cómo se ven desde dentro de una rejilla que usa estas filas. Los márgenes y rellenos en porcentaje solo cuentan, como en Chromium, si el ancho de su
/// zona se sabía antes de medir nada.
fn enter_rows(engine: &Engine<'_>, item: &Item, reach: &Reach) -> Reach {
    let b = &engine.tree[item.id];
    let width = item.sub.as_ref().and_then(|sub| sub.known_width);
    let insets = sub::insets_down(&sizing::edges(b, width));
    reach.enter(item.rows, false, insets, sub::own_gaps(b, (None, None)).1)
}

/// Mide las columnas. Si se sabe el alto de la zona de los elementos, ya está apuntado en ellos.
fn size_columns(engine: &mut Engine<'_>, grid: &Grid, bounds: &Bounds) -> Vec<Track> {
    let mut columns = grid.columns.tracks(bounds.columns.1);
    let mut demands = Vec::with_capacity(grid.items.len());
    let whole = Reach::whole(columns.len(), bounds.column_gap);
    column_demands(engine, grid, &whole, &mut columns, &mut demands);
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
    let demands = row_demands(engine, grid, &mut rows, columns, gap);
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

/// Averigua qué pistas hay y dónde va cada elemento, también los de las rejillas de dentro que usen sus pistas, si hace falta para medirlas. `needs` dice
/// en qué ejes se van a medir.
fn arrange(engine: &mut Engine<'_>, id: BoxId, rooms: (Room, Room), needs: (bool, bool)) -> Grid {
    let tree = &engine.tree;
    let style = &*tree[id].style;
    let flow = Flow::of(style);
    let areas = style.grid_template_areas().value().map(|a| &**a);
    let lent = tree[id].lent.as_deref();
    let templates = (style.grid_template_columns(), style.grid_template_rows());
    let columns = match lent.and_then(|lent| lent.columns.as_ref()) {
        Some(lane) => lane.lines.clone(),
        None => Explicit::new(flow.across(templates.0, templates.1), areas, !flow.is_vertical, rooms.0),
    };
    let rows = match lent.and_then(|lent| lent.rows.as_ref()) {
        Some(lane) => lane.lines.clone(),
        None => Explicit::new(flow.down(templates.0, templates.1), areas, flow.is_vertical, rooms.1),
    };

    let children = tree[id].children().iter().copied();
    let mut children: Vec<BoxId> = children.filter(|c| !tree[*c].is_out_of_flow() && !tree[*c].is_apart()).collect();
    children.sort_by_key(|c| *tree[*c].style.order());

    let auto_flow = *style.grid_auto_flow();
    // Se va llenando columna a columna.
    let by_column = auto_flow.column != flow.is_vertical;
    let wanted: Vec<(Placement, Placement)> = children
        .iter()
        .map(|c| {
            let s = &*tree[*c].style;
            let (column, row) = lines_of(s, flow);
            let (column, row) = (columns.placement(column.0, column.1), rows.placement(row.0, row.1));
            if by_column { (column, row) } else { (row, column) }
        })
        .collect();
    let minor_count = if by_column { rows.count() } else { columns.count() };
    let placed = if columns.is_lent || rows.is_lent {
        let limit = |lines: &Explicit| lines.is_lent.then(|| lines.count());
        let limits = (limit(&columns), limit(&rows));
        let limits = if by_column { limits } else { (limits.1, limits.0) };
        place::place_within(&wanted, minor_count, auto_flow.dense, limits)
    } else {
        place::place(&wanted, minor_count, auto_flow.dense)
    };
    let column_of = |a: &place::Area| if by_column { a.major } else { a.minor };
    let row_of = |a: &place::Area| if by_column { a.minor } else { a.major };

    let used_columns: Vec<(i32, i32)> = placed.iter().map(column_of).collect();
    let used_rows: Vec<(i32, i32)> = placed.iter().map(row_of).collect();
    let autos = (style.grid_auto_columns(), style.grid_auto_rows());
    let columns = Axis::new(columns, flow.across(autos.0, autos.1), &used_columns);
    let rows = Axis::new(rows, flow.down(autos.0, autos.1), &used_rows);
    let defaults = (*style.justify_items(), *style.align_items());
    let items = children.into_iter().enumerate().map(|(i, c)| {
        let s = &*tree[c].style;
        let justify = align::self_or_items(*s.justify_self(), defaults.0);
        let align = align::self_or_items(*s.align_self(), defaults.1);
        let (justify, align) = (flow.across(justify, align), flow.down(justify, align));
        let auto = |m: &AutoOr<LengthOrPercentage>| matches!(m, AutoOr::Auto);
        let shares = match align.keyword {
            // La línea base de un texto en vertical no se sabe.
            _ if flow.is_vertical || auto(s.margin_top()) || auto(s.margin_bottom()) => None,
            AlignKeyword::Baseline => Some(Shares::First),
            AlignKeyword::LastBaseline => Some(Shares::Last),
            _ => None,
        };
        Item {
            id: c,
            columns: columns.indices(used_columns[i]),
            rows: rows.indices(used_rows[i]),
            justify,
            align,
            shim: Lu::ZERO,
            shares,
            follows_height: engine.follows_height(c),
            height: None,
            sub: None,
        }
    });
    let items = items.collect();
    let mut grid = Grid { columns, rows, items, shared: Vec::new() };
    let is_sub = |item: &Item| sub::borrows(&engine.tree[item.id]) != (false, false);
    if !grid.items.iter().any(is_sub) {
        return grid;
    }
    let lent = engine.tree[id].lent.clone();
    let known = |axis: &Axis, lane: Option<&Lane>, room: Room| match lane {
        Some(lane) => (lane.known.clone(), lane.gap),
        None => (axis.tracks(room.size).iter().map(Track::known).collect(), room.gap),
    };
    let outer = Outer {
        flow,
        columns: known(&grid.columns, lent.as_ref().and_then(|lent| lent.columns.as_ref()), rooms.0),
        rows: known(&grid.rows, lent.as_ref().and_then(|lent| lent.rows.as_ref()), rooms.1),
    };
    for i in 0..grid.items.len() {
        let borrows = sub::borrows(&engine.tree[grid.items[i].id]);
        if borrows != (false, false) {
            let sub = enter(engine, &grid, &outer, &grid.items[i], borrows, needs);
            let item = &mut grid.items[i];
            if let Some(inner) = sub.grid.as_ref().filter(|_| sub.columns) {
                item.follows_height = inner.items.iter().any(|i| i.follows_height);
            }
            item.shares = item.shares.filter(|_| !sub.rows);
            item.sub = Some(Box::new(sub));
        }
    }
    grid
}

/// Lo que se sabe de una rejilla antes de medirla: cuánto miden las pistas de tamaño fijo de cada eje, y sus huecos.
struct Outer {
    flow: Flow,
    columns: (Vec<Option<Lu>>, Lu),
    rows: (Vec<Option<Lu>>, Lu),
}

/// Prepara una rejilla que usa las pistas de la que la contiene: le dice qué líneas son y averigua dónde va lo que lleva dentro.
fn enter(
    engine: &mut Engine<'_>,
    grid: &Grid,
    outer: &Outer,
    item: &Item,
    (columns, rows): (bool, bool),
    needs: (bool, bool),
) -> Sub {
    let style = engine.tree[item.id].style.clone();
    let flow = Flow::of(&style);
    let areas = style.grid_template_areas().value().map(|a| &**a);
    let is_reversed = flow.is_mirrored != outer.flow.is_mirrored;
    let width = sub::known_size(&outer.columns.0, outer.columns.1, item.columns);
    let height = sub::known_size(&outer.rows.0, outer.rows.1, item.rows);
    let b = &engine.tree[item.id];
    let edges = sizing::edges(b, width);
    let gaps = sub::own_gaps(b, (width, height));
    let lane = |axis: &Axis, known: &(Vec<Option<Lu>>, Lu), (from, to): (usize, usize), is_column: bool| {
        let (is_reversed, insets, gap) = if is_column {
            (is_reversed, sub::insets_across(b, &edges), gaps.0)
        } else {
            (false, sub::insets_down(&edges), gaps.1)
        };
        let line = |index: usize| index as i32 - axis.before;
        let stretch = Stretch { from: line(from), to: line(to), is_reversed };
        let (known, gap) = sub::lend_known(known.0.get(from..to)?, known.1, is_reversed, insets, gap);
        let templates = (style.grid_template_columns(), style.grid_template_rows());
        let own = if is_column { flow.across(templates.0, templates.1) } else { flow.down(templates.0, templates.1) };
        let GridTemplate::Subgrid(names) = own else { return None };
        let lines = Explicit::within(&axis.explicit, stretch, names, areas, is_column != flow.is_vertical);
        Some(Lane { lines, known, gap, strips: Vec::new() })
    };
    let own_columns = columns.then(|| lane(&grid.columns, &outer.columns, item.columns, true)).flatten();
    let own_rows = rows.then(|| lane(&grid.rows, &outer.rows, item.rows, false)).flatten();
    let rooms =
        if columns && rows { (Room::default(), Room::default()) } else { own_rooms(engine, item, (width, height)) };
    sub::grant_lines(engine, item.id, Lent { columns: own_columns, rows: own_rows, rooms });
    // Para medir unas filas hay que saber el ancho de todo lo que hay en ellas, y por tanto las columnas que lo deciden.
    let inner_needs = (if columns { needs.0 } else { needs.1 }, rows && needs.1);
    let is_needed = columns && needs.0 || rows && needs.1;
    let inner = is_needed.then(|| arrange(engine, item.id, rooms, inner_needs));
    Sub { columns, rows, is_reversed, known_width: width, grid: inner }
}

/// El sitio que tiene una rejilla de dentro para sus propias pistas cuando aún no se han medido las de fuera: solo se sabe si ella tiene un tamaño fijo o
/// lo tienen todas las que ocupa, que es lo que dice `zone`.
fn own_rooms(engine: &mut Engine<'_>, item: &Item, zone: (Option<Lu>, Option<Lu>)) -> (Room, Room) {
    let style = engine.tree[item.id].style.clone();
    let flow = Flow::of(&style);
    let gaps = (style.column_gap(), style.row_gap());
    let limit = |max: Lu| (max < Lu::MAX).then_some(max);

    let space = match zone.0 {
        Some(width) => item_space(engine, item, width, zone.1),
        None => Space::new(Lu::MAX, Size::new(None, zone.1)),
    };
    let (size, min) = if space.forced.width.is_some() {
        (Some(sizing::frame(engine, item.id, &space).width), Lu::ZERO)
    } else {
        let edges = sizing::edges(&engine.tree[item.id], zone.0);
        let sizer = Sizer { id: item.id, space: &space, edges: &edges, ratio: None };
        let mut fixed = |size: &BoxSize| sizer.width(engine, size, None).filter(|_| matches!(size, BoxSize::Length(_)));
        let (own, min) = (fixed(style.width()), fixed(style.min_width()).unwrap_or(Lu::ZERO));
        let max = fixed(style.max_width()).unwrap_or(Lu::MAX);
        (own.map(|own| own.min(max).max(min)).or(limit(max)), min)
    };
    let across = Room { size, min, gap: gap(flow.across(gaps.0, gaps.1), size) };
    // El alto no depende del ancho, y averiguarlo cuesta mirar lo que lleva dentro.
    let frame = sizing::frame(engine, item.id, &space.with_width(size.unwrap_or_default()));
    let size = frame.height.or(limit(frame.max_height));
    (across, Room { size, min: frame.min_height, gap: gap(flow.down(gaps.0, gaps.1), frame.height) })
}

/// Las líneas entre las que pide estar un elemento, a lo ancho y a lo alto.
fn lines_of(s: &ComputedStyle, flow: Flow) -> ((&GridLine, &GridLine), (&GridLine, &GridLine)) {
    let (columns, rows) = ((s.grid_column_start(), s.grid_column_end()), (s.grid_row_start(), s.grid_row_end()));
    (flow.across(columns, rows), flow.down(columns, rows))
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

/// Dónde empieza y acaba un tramo de pistas.
fn bounds_of(spans: &Spans, (from, to): (usize, usize)) -> (Lu, Lu) {
    let start = spans.get(from).map_or(Lu::ZERO, |s| s.0);
    (start, spans.get(to.saturating_sub(1)).map_or(start, |s| s.1).max(start))
}

/// Lo que mide un tramo de pistas, con los huecos que tiene dentro.
fn extent(spans: &Spans, tracks: (usize, usize)) -> Lu {
    let (start, end) = bounds_of(spans, tracks);
    end - start
}

/// La zona de un elemento, desde la esquina de la caja de contenido y sin invertir.
fn area(item: &Item, columns: &Spans, rows: &Spans) -> Rect<Lu> {
    let (left, right) = bounds_of(columns, item.columns);
    let (top, bottom) = bounds_of(rows, item.rows);
    Rect::from_edges(left, top, right, bottom)
}

/// Lo que mide un tramo de pistas si todas tienen un tamaño fijo.
fn fixed_size(tracks: &[Track], (from, to): (usize, usize), gap: Lu) -> Option<Lu> {
    let own = tracks.get(from..to)?;
    let sizes = own.iter().try_fold(Lu::ZERO, |sum, t| Some(sum + t.known()?))?;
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

/// El mínimo automático con ese tope. Los márgenes de las rejillas que hay entre medias (`extra`) Chromium los descuenta dos veces.
fn within_ceiling(size: Lu, extra: Lu, ceiling: Option<Lu>) -> Lu {
    ceiling.map_or(size, |ceiling| size.min(ceiling - extra - extra))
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

/// Lo que piden los elementos a las columnas que se miden, que están donde dice `reach`. Los de las rejillas de dentro que las usan también piden, con
/// los márgenes que los separan de ellas.
fn column_demands(engine: &mut Engine<'_>, grid: &Grid, reach: &Reach, tracks: &mut [Track], out: &mut Vec<Demand>) {
    for item in &grid.items {
        let zone = reach.zone(item.columns);
        let extra = zone.extra();
        let edges = sizing::edges(&engine.tree[item.id], None);
        let outside = edges.margin.horizontal() + edges.insets().horizontal();
        if let Some(sub) = item.sub.as_ref().filter(|sub| sub.columns) {
            let inner = enter_columns(engine, item, reach);
            inner.note_edges(tracks);
            if let Some(grid) = &sub.grid {
                engine.disturb(item.id);
                column_demands(engine, grid, &inner, tracks, out);
            }
            continue;
        }
        let height = item.height.filter(|_| item.follows_height);
        let stretched = height.and_then(|height| stretched_height(engine, item, height));
        let widths = engine.contribution(item.id, height, stretched);
        let b = &engine.tree[item.id];
        let style = b.style.clone();
        let is_scroller = b.overflow[0].is_scrollable();
        let minimum = if !depends_on_area(style.width()) {
            widths.min
        } else if !style.min_width().is_auto() {
            let space = Space::new(Lu::MAX, Size::new(None, None));
            let sizer = Sizer { id: item.id, space: &space, edges: &edges, ratio: None };
            sizer.width(engine, style.min_width(), None).unwrap_or(Lu::ZERO) + outside
        } else if is_scroller || !has_automatic_minimum(tracks, zone.tracks) {
            outside
        } else {
            within_ceiling(widths.min, extra, fixed_ceiling(tracks, zone.tracks, reach.gap)).max(outside)
        };
        out.push(Demand {
            tracks: zone.tracks,
            minimum: minimum + extra,
            min_content: widths.min + extra,
            max_content: widths.max + extra,
        });
    }
}

/// Un elemento medido con el ancho de su zona.
struct Measured {
    id: BoxId,
    zone: Zone,
    edges: sizing::Edges,
    height: Lu,
    shares: Option<Shares>,
    /// Lo que hay por encima de su línea base, o por debajo con `last baseline`, hasta el borde de la fila.
    beyond: Lu,
}

/// Lo que piden los elementos a las filas. De paso calcula cuánto hay que bajar cada uno para alinear las líneas base.
fn row_demands(
    engine: &mut Engine<'_>,
    grid: &mut Grid,
    tracks: &mut [Track],
    columns: &Spans,
    gap: Lu,
) -> Vec<Demand> {
    let mut measured = Vec::with_capacity(grid.items.len());
    measure_rows(engine, grid, &Reach::whole(tracks.len(), gap), tracks, columns, &mut measured);
    // Comparten línea base los que empiezan en la misma fila, y con `last baseline`, los que acaban en ella.
    grid.shared = Vec::new();
    let row = |m: &Measured, shares: Shares| match shares {
        Shares::First => m.zone.tracks.0,
        Shares::Last => m.zone.tracks.1.saturating_sub(1),
    };
    for own in &measured {
        let Some(shares) = own.shares else { continue };
        grid.shared.resize(tracks.len().max(grid.shared.len()), Shared::default());
        if let Some(shared) = grid.shared.get_mut(row(own, shares)) {
            let line = shared.of(shares);
            *line = Some(line.map_or(own.beyond, |line| line.max(own.beyond)));
        }
    }
    let shim = |m: &Measured| {
        let line = m.shares.and_then(|shares| *grid.shared.get(row(m, shares)).copied()?.of(shares));
        line.map_or(Lu::ZERO, |line| line - m.beyond)
    };
    let shims: Vec<Lu> = measured.iter().map(shim).collect();
    // Los de la propia rejilla van los primeros.
    for (item, shim) in grid.items.iter_mut().filter(|item| !item.borrows_rows()).zip(&shims) {
        item.shim = *shim;
    }
    let mut out = Vec::with_capacity(measured.len());
    for (Measured { id, zone, edges, height, .. }, shim) in measured.into_iter().zip(shims) {
        let extra = zone.extra();
        let height = height + shim;
        let b = &engine.tree[id];
        let style = &*b.style;
        let outside = edges.margin.vertical() + edges.insets().vertical() + shim;
        let minimum = if !depends_on_area(style.height()) {
            height
        } else if !style.min_height().is_auto() {
            let space = Space::new(Lu::MAX, Size::new(None, None));
            let sizer = Sizer { id, space: &space, edges: &edges, ratio: None };
            sizer.height(style, style.min_height()).unwrap_or(Lu::ZERO) + outside
        } else if b.overflow[1].is_scrollable() || !has_automatic_minimum(tracks, zone.tracks) {
            outside
        } else {
            within_ceiling(height, extra, fixed_ceiling(tracks, zone.tracks, gap)).max(outside)
        };
        let height = height + extra;
        out.push(Demand { tracks: zone.tracks, minimum: minimum + extra, min_content: height, max_content: height });
    }
    out
}

/// Mide los elementos de una rejilla, en orden, y después los de las que tiene dentro y usan las mismas filas.
fn measure_rows(
    engine: &mut Engine<'_>,
    grid: &mut Grid,
    reach: &Reach,
    tracks: &mut [Track],
    columns: &Spans,
    out: &mut Vec<Measured>,
) {
    for item in grid.items.iter_mut().filter(|item| !item.borrows_rows()) {
        let zone = reach.zone(item.rows);
        let width = extent(columns, item.columns);
        if item.borrows_columns() {
            let strips = lend_columns(engine, item, columns);
            sub::grant_strips(engine, item.id, Some(strips), None);
        }
        // Si sus filas tienen un tamaño fijo, los porcentajes de altura ya se pueden resolver.
        let known = fixed_size(tracks, zone.tracks, reach.gap).map(|size| size - zone.extra());
        let space = item_space(engine, item, width, known);
        let edges = sizing::edges(&engine.tree[item.id], Some(width));
        let outcome = engine.measure(item.id, space);
        let height = outcome.size.height + edges.margin.vertical();
        if known.is_none() || grid.rows.explicit.is_lent {
            item.shares = item.shares.filter(|shares| !is_circular(&engine.tree[item.id].style, *shares, &outcome));
        }
        let beyond = item.shares.map_or(Lu::ZERO, |shares| {
            let side = if shares == Shares::Last { zone.after } else { zone.before };
            beyond(shares, &outcome, &edges.margin) + side
        });
        out.push(Measured { id: item.id, zone, edges, height, shares: item.shares, beyond });
    }
    for item in grid.items.iter_mut().filter(|item| item.borrows_rows()) {
        let inner = enter_rows(engine, item, reach);
        inner.note_edges(tracks);
        let Some(columns) = inner_columns(engine, item, columns) else { continue };
        if let Some(grid) = item.sub.as_mut().and_then(|sub| sub.grid.as_mut()) {
            engine.disturb(item.id);
            measure_rows(engine, grid, &inner, tracks, &columns, out);
        }
    }
}

/// Dónde están las columnas de una rejilla de dentro que usa las filas de esta: pueden ser también las de esta, o las suyas, y entonces hay que medirlas.
fn inner_columns(engine: &mut Engine<'_>, item: &mut Item, columns: &Spans) -> Option<Spans> {
    if item.borrows_columns() {
        return Some(lend_columns(engine, item, columns).iter().map(|s| (s.start, s.end)).collect());
    }
    let space = item_space(engine, item, extent(columns, item.columns), None);
    let frame = sizing::frame(engine, item.id, &space);
    let style = engine.tree[item.id].style.clone();
    let bounds = Bounds::of(&style, &frame);
    let grid = item.sub.as_mut()?.grid.as_mut()?;
    if let Some(rows) = engine.tree[item.id].lent.clone().as_ref().and_then(|lent| lent.rows.as_ref()) {
        note_known_heights(engine, grid, rows);
    }
    let columns = size_columns(engine, grid, &bounds);
    Some(column_spans(&style, &columns, bounds.column_gap, frame.width))
}

/// Lo que hay entre el borde de la zona de un elemento y su línea base: por encima de la primera, o por debajo de la última. Si no tiene, vale su borde.
fn beyond(shares: Shares, outcome: &Outcome, margin: &Sides<Lu>) -> Lu {
    let height = outcome.size.height;
    match shares {
        Shares::First => margin.top + outcome.baselines.first.unwrap_or(height),
        Shares::Last => height + margin.vertical() - (margin.top + outcome.baselines.last.unwrap_or(height)),
    }
}

/// Su borde haría de línea base, pero su altura depende de la de la fila y la de la fila dependería de ella.
fn is_circular(style: &ComputedStyle, shares: Shares, outcome: &Outcome) -> bool {
    let own = if shares == Shares::Last { outcome.baselines.last } else { outcome.baselines.first };
    own.is_none() && [style.height(), style.min_height(), style.max_height()].iter().any(|s| s.has_percentage())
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
    if item.borrows_columns() {
        // Llena la zona diga lo que diga su estilo (§9.5).
        space = space.with_width((width - edges.margin.horizontal()).non_negative());
    } else if fills(item.justify, style.width(), auto_x, is_replaced || has_ratio) {
        let wanted = (width - edges.margin.horizontal()).non_negative();
        space = space.with_width(sizing::clamp_width(engine, item.id, &space, &edges, wanted));
    } else {
        // Con proporción y `normal` se comporta como un bloque: llena el ancho salvo que el alto diga otra cosa.
        let is_block =
            has_ratio && matches!(item.justify.keyword, AlignKeyword::Normal | AlignKeyword::Auto) && !auto_x;
        space.shrink = !is_block;
    }
    if let Some(height) = height.filter(|_| item.borrows_rows()) {
        return space.with_height((height - edges.margin.vertical()).non_negative(), true);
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
/// líneas base, desde el borde de la caja de la rejilla. `shared` son las líneas base que se comparten en cada fila si las filas son de otra, que es quien
/// las ha medido.
fn place_item(
    engine: &mut Engine<'_>,
    frame: &Frame,
    item: &Item,
    area: Rect<Lu>,
    mirror: Option<Lu>,
    shared: Option<&[Shared]>,
) -> Baselines {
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
    let flow = Flow::of(&engine.tree[frame.id].style);
    let justify = own_side(item.justify, Flow::of(&style).is_mirrored == flow.is_mirrored);
    // Con márgenes `auto` ya no queda nada que repartir, y si no cabe se sale por el final.
    let is_settled = item.borrows_columns() || auto(style.margin_left()) || auto(style.margin_right());
    let shift = align::place(justify, flow.sides(), free).filter(|_| !is_settled).unwrap_or(Lu::ZERO);
    let start = area.x + shift;
    let x = match mirror {
        Some(width) => width - start - margin.right - size.width,
        None => start + margin.left,
    };

    let free = area.height - size.height - margin.vertical();
    let (mut shares, mut shim) = (item.shares, item.shim);
    if let Some(shared) = shared {
        shares = shares.filter(|shares| !is_circular(&style, *shares, &outcome));
        let line = shares.and_then(|shares| sub::shared_line(shared, shares, item.rows));
        shim = shares.zip(line).map_or(Lu::ZERO, |(shares, line)| line - beyond(shares, &outcome, &margin));
    }
    align::share_auto(
        free,
        (auto(style.margin_top()), &mut margin.top),
        (auto(style.margin_bottom()), &mut margin.bottom),
    );
    let free = area.height - size.height - margin.vertical();
    let shift = match shares {
        Some(Shares::First) => shim,
        Some(Shares::Last) => free - shim,
        None if item.borrows_rows() || auto(style.margin_top()) || auto(style.margin_bottom()) => Lu::ZERO,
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
    let flow = Flow::of(&style);
    let origin = frame.content_origin();
    let (border, padding) = (frame.edges.border, frame.edges.padding);
    for i in 0..engine.tree[frame.id].children().len() {
        let child = engine.tree[frame.id].children()[i];
        if !engine.tree[child].is_out_of_flow() {
            continue;
        }
        let s = engine.tree.base_style(child).clone();
        let mut position =
            StaticPosition { area: Rect::from_parts(origin, size), ..StaticPosition::at(Point::default()) };
        let justify = align::self_or_items(*s.justify_self(), *style.justify_items());
        let align = align::self_or_items(*s.align_self(), *style.align_items());
        let edge = flow.sides().edge(flow.across(justify, align).keyword).unwrap_or(Edge::Start);
        position.x = if flow.is_mirrored { align::opposite(edge) } else { edge };
        position.y = AxisSides::FORWARD.edge(flow.down(justify, align).keyword).unwrap_or(Edge::Start);

        let (across, down) = lines_of(&s, flow);
        let has_area = [across.0, across.1, down.0, down.1].iter().any(|l| !matches!(l, GridLine::Auto));
        if engine.tree.containing_block(child) == Some(frame.id) {
            let x0 = grid.columns.line(across.0, true, columns);
            let x1 = grid.columns.line(across.1, false, columns);
            let y0 = grid.rows.line(down.0, true, rows);
            let y1 = grid.rows.line(down.1, false, rows);
            // Un lado sin línea llega hasta el borde interior de la caja, con el relleno incluido.
            let (x0, x1) =
                if flow.is_mirrored { (x1.map(|x| size.width - x), x0.map(|x| size.width - x)) } else { (x0, x1) };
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
    use faro_css::values::{CustomIdent, SubgridNames};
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
    fn de_las_pistas_prestadas_solo_se_ensenan_los_nombres_propios() {
        let line = |names: &[&str]| SubgridNames::Line(names.iter().map(|n| CustomIdent((*n).into())).collect());
        let names = [line(&["b"]), line(&[]), line(&["c", "d"])];
        let none = Room { size: None, min: Lu::ZERO, gap: Lu::ZERO };
        let outer = Explicit::new(&GridTemplate::None, None, true, none);
        let own = Explicit::within(&outer, Stretch { from: 0, to: 3, is_reversed: false }, &names, None, true);
        let axis = Axis::new(own, &AutoTracks(Arc::new([])), &[]);
        assert_eq!(TrackList::lent(&axis, &[Strip::default(); 3]).to_css(), "subgrid [b] [] [c d] []");
        assert_eq!(TrackList::default().to_css(), "none");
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
