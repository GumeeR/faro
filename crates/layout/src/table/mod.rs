//! Tablas (CSS Tables 3, CSS 2 §17).
//!
//! Los navegadores hacen todos lo mismo con las tablas, aunque la norma deje huecos: aquí se sigue a Chromium.
//!
//! 1. [`prepare`], antes de medir nada, averigua la [cuadrícula](structure) y decide los [bordes compartidos](borders).
//! 2. Las celdas dicen cuánto piden y de ahí salen los [anchos de columna](widths).
//! 3. Con esos anchos se miden las celdas y salen las [alturas de fila](heights).
//! 4. Cada celda se maqueta por fin con su ancho y su alto, y su contenido se alinea dentro.
//!
//! La caja de la tabla incluye los títulos; el borde y el fondo son solo de la cuadrícula ([`TableData::grid`]).

mod borders;
mod heights;
mod structure;
mod widths;

use faro_base::hash::HashMap;
use std::cell::OnceCell;
use std::ops::Range;
use std::rc::Rc;

use faro_base::{Lu, Point, Rect, Sides, Size};
use faro_css::ComputedStyle;
use faro_css::values::{
    AlignKeyword, AutoOr, BorderCollapse, BoxSize, BoxSizing, Direction, LengthOrPercentage, SizeKeyword, TableLayout,
    VerticalAlign, VerticalAlignKeyword,
};
use faro_dom::Document;

use crate::align;
use crate::engine::{Baselines, Edge, Engine, MinMax, Outcome, Space, StaticPosition};
use crate::sizing::{self, Edges, Ratio, Sizer};
use crate::tree::{BoxId, BoxKind, CellSpan, LayoutTree, TableData};
use borders::Collapsed;
use structure::{Cell, Group, Structure};
use widths::{Column, Wanted};

/// Lo que se sabe de una tabla antes de maquetarla.
pub(crate) struct Table {
    structure: Structure,
    collapsed: Option<Collapsed>,
    /// Separación entre celdas.
    spacing: Size<Lu>,
    /// `table-layout: fixed`: lo que contienen las celdas no influye en el ancho de las columnas.
    is_fixed: bool,
    /// Los porcentajes de sus columnas cuentan para lo que pide. Dentro de una celda, de flex o de una rejilla no: podrían pedir un ancho infinito.
    scales: bool,
    /// Y para el ancho que acaba teniendo, que no pasa de lo que hay: todas menos las de `width: max-content`.
    spreads: bool,
    rtl: bool,
    /// Lo que piden las columnas. Se calcula la primera vez que hace falta.
    columns: OnceCell<Vec<Column>>,
}

/// Averigua la cuadrícula de todas las tablas de un documento y anota en las cajas lo que se decide solo con ella: la posición de cada
/// celda, su medio borde compartido y cómo se alinea su contenido.
pub(crate) fn prepare(tree: &mut LayoutTree, document: &Document, range: Range<usize>) -> HashMap<BoxId, Rc<Table>> {
    let tables: Vec<BoxId> =
        range.map(|i| tree.id_at(i)).filter(|id| matches!(tree[*id].kind, BoxKind::Table(_))).collect();
    let mut out = HashMap::with_capacity_and_hasher(tables.len(), Default::default());
    for id in tables {
        let style = tree[id].style.clone();
        let is_free = matches!(style.width(), BoxSize::Keyword(SizeKeyword::Auto | SizeKeyword::MaxContent));
        let spreads = !matches!(style.width(), BoxSize::Keyword(SizeKeyword::MaxContent));
        let is_fixed = *style.table_layout() == TableLayout::Fixed && !is_free;
        let structure = Structure::new(tree, document, id, is_fixed);
        let rtl = *style.direction() == Direction::Rtl;
        let collapses = *style.border_collapse() == BorderCollapse::Collapse;
        let collapsed = if collapses { Collapsed::new(tree, id, &structure, rtl) } else { None };
        if let Some(collapsed) = &collapsed {
            tree[id].collapsed_border = Some(collapsed.around());
        } else if collapses && structure.cells.is_empty() {
            // Sin celdas no hay nada que rodear.
            tree[id].collapsed_border = Some(Sides::default());
        }
        for cell in &structure.cells {
            let (rows, columns) = (cell.row..cell.row + cell.rows, cell.column..cell.column + cell.columns);
            let b = &mut tree[cell.id];
            b.collapsed_border = collapsed.as_ref().map(|c| c.half(rows, columns));
            b.kind = BoxKind::TableCell(CellSpan {
                row: cell.row as u32,
                column: cell.column as u32,
                rows: cell.rows as u32,
                columns: cell.columns as u32,
            });
            let align = *b.style.align_content();
            if align.keyword == AlignKeyword::Normal {
                b.content_edge = match b.style.vertical_align() {
                    VerticalAlign::Keyword(VerticalAlignKeyword::Middle) => Edge::Center,
                    VerticalAlign::Keyword(VerticalAlignKeyword::Bottom) => Edge::End,
                    _ => Edge::Start,
                };
            } else {
                (b.content_edge, b.content_spills) = align::content_edge(align);
            }
        }
        let spacing = if collapses {
            Size::default()
        } else {
            let spacing = style.border_spacing();
            Size::new(Lu::from_f32(spacing.first.0), Lu::from_f32(spacing.second.0))
        };
        let limits = |b: BoxId| matches!(tree[b].kind, BoxKind::TableCell(_) | BoxKind::Flex | BoxKind::Grid);
        let scales = spreads && !tree.ancestors(id).any(limits);
        out.insert(
            id,
            Rc::new(Table { structure, collapsed, spacing, is_fixed, scales, spreads, rtl, columns: OnceCell::new() }),
        );
    }
    out
}

/// Se alinea con las demás celdas de su fila por la línea base. Lo hacen todas las que no dicen arriba, abajo o en medio.
fn is_on_baseline(style: &ComputedStyle) -> bool {
    use VerticalAlignKeyword::{Bottom, Middle, Top};
    style.align_content().keyword == AlignKeyword::Normal
        && !matches!(style.vertical_align(), VerticalAlign::Keyword(Top | Middle | Bottom))
}

/// Dónde empieza y acaba una columna o una fila.
type Span = (Lu, Lu);

/// Lo que va desde el principio de la primera pista de un tramo hasta el final de la última.
fn extent(spans: &[Span], range: Range<usize>) -> Span {
    let own = spans.get(range).unwrap_or_default();
    let start = own.first().map_or(Lu::ZERO, |s| s.0);
    (start, own.last().map_or(start, |s| s.1).max(start))
}

/// Pone unas pistas una detrás de otra a partir de `start`, con una separación detrás de cada una. Las que desaparecen no ocupan nada.
/// Devuelve también dónde acaba la última separación.
fn line_up(sizes: impl Iterator<Item = Option<Lu>>, start: Lu, spacing: Lu) -> (Vec<Span>, Lu) {
    let mut at = start;
    let mut end = start;
    let mut out = Vec::new();
    for size in sizes {
        match size {
            Some(size) => {
                end = at + size;
                out.push((at, end));
                at = end + spacing;
            }
            // Está donde acaba la anterior, para que una celda que la cruza no gane una separación.
            None => out.push((end, end)),
        }
    }
    (out, at)
}

impl Table {
    /// Lo que pide cada columna.
    fn columns(&self, engine: &mut Engine<'_>) -> &[Column] {
        // `measure` puede volver a preguntar por esta misma tabla mientras se calcula, así que no sirve `get_or_init`.
        if self.columns.get().is_none() {
            let columns = if self.is_fixed { self.fixed_columns(engine) } else { self.auto_columns(engine) };
            let _ = self.columns.set(columns);
        }
        self.columns.get().map_or(&[], Vec::as_slice)
    }

    fn auto_columns(&self, engine: &mut Engine<'_>) -> Vec<Column> {
        let mut columns = vec![Column::EMPTY; self.structure.column_count];
        self.include_declared(&mut columns);
        let mut wide = Vec::new();
        for cell in &self.structure.cells {
            let wanted = wanted_by_cell(engine, cell.id, false);
            columns[cell.column].is_spanned = false;
            if !cell.is_wide {
                columns[cell.column].include(&wanted);
            } else {
                wide.push((cell, wanted));
            }
        }
        // De menos a más anchas: lo que consigan las primeras ya no hay que pedirlo.
        wide.sort_by_key(|(cell, _)| (cell.columns, cell.column));
        for (cell, wanted) in wide {
            let own = &mut columns[cell.column..cell.column + cell.columns];
            widths::include_spanning(own, &wanted, self.spacing.width);
        }
        widths::cap_percentages(&mut columns);
        columns
    }

    /// Con reparto fijo solo cuentan los `<col>` y la primera fila (CSS 2 §17.5.2.1).
    fn fixed_columns(&self, engine: &mut Engine<'_>) -> Vec<Column> {
        let mut columns = vec![Column { is_spanned: false, ..Column::EMPTY }; self.structure.column_count];
        self.include_declared(&mut columns);
        for cell in self.structure.cells.iter().take_while(|c| c.row == 0) {
            let wanted = wanted_by_cell(engine, cell.id, true);
            let count = i32::try_from(cell.columns).unwrap_or(i32::MAX);
            let inner = self.spacing.width * (count - 1);
            let part = Wanted {
                max: (wanted.max - inner).non_negative() / count,
                percent: wanted.percent.map(|p| p / count as f32),
                ..wanted
            };
            for column in &mut columns[cell.column..cell.column + cell.columns] {
                // Lo que diga su `<col>` va por delante.
                if !column.fixed && column.percent.is_none() {
                    column.include(&part);
                }
            }
        }
        widths::cap_percentages(&mut columns);
        columns
    }

    /// Lo que dicen los `<col>` y los `<colgroup>`.
    fn include_declared(&self, columns: &mut [Column]) {
        for declared in &self.structure.declared {
            let Some(wanted) = &declared.wanted else { continue };
            columns.iter_mut().take(declared.columns.end).skip(declared.columns.start).for_each(|c| c.include(wanted));
        }
    }

    /// Lo que ocupan a lo ancho las separaciones, contando la de cada lado.
    fn column_gaps(&self, columns: &[Column]) -> Lu {
        let shown = columns.iter().filter(|c| !c.is_spanned).count();
        if shown == 0 { Lu::ZERO } else { self.spacing.width * i32::try_from(shown + 1).unwrap_or(i32::MAX) }
    }

    fn captions(&self) -> impl Iterator<Item = BoxId> {
        self.structure.top_captions.iter().chain(&self.structure.bottom_captions).copied()
    }

    /// Anchos de la caja de borde, contando o no con los porcentajes de las columnas. Nunca es más estrecha que lo menos que puede medir un título.
    fn sizes(&self, engine: &mut Engine<'_>, edges: &Edges, percentages: bool) -> MinMax {
        let columns = self.columns(engine);
        let (min, max) = widths::totals(columns, self.is_fixed, percentages);
        let extra = self.column_gaps(columns) + edges.insets().horizontal();
        let caption = self.captions().map(|c| engine.contribution(c, None, None).min).max().unwrap_or_default();
        MinMax { min: (min + extra).max(caption), max: (max + extra).max(caption) }
    }

    /// Ancho de la caja de borde.
    fn used_width(&self, engine: &mut Engine<'_>, id: BoxId, space: &Space, edges: &Edges) -> Lu {
        let content = self.sizes(engine, edges, self.spreads);
        if let Some(width) = space.forced.width {
            return width.max(content.min);
        }
        let style = engine.tree[id].style.clone();
        let insets = edges.insets().horizontal();
        let sizer = Sizer { id, space, edges, ratio: None };
        let mut get = |size: &BoxSize| sizer.width(engine, size, None).map(|w| w + insets);
        let available = (space.width - edges.margin.horizontal()).non_negative();
        // `fit-content` es lo mismo que no decir nada.
        let own =
            if matches!(style.width(), BoxSize::Keyword(SizeKeyword::FitContent)) { None } else { get(style.width()) };
        let width = own.unwrap_or_else(|| content.fit(available));
        let max = get(style.max_width()).unwrap_or(Lu::MAX);
        let min = get(style.min_width()).unwrap_or(Lu::ZERO);
        width.min(max).max(min).max(content.min)
    }
}

/// Lo que pide un `<col>` con ancho, o un `<colgroup>` sin columnas.
fn declared_width(style: &ComputedStyle) -> Option<Wanted> {
    let (px, percent) = (pixels(style.width()), percentage(style.width()));
    let min = pixels(style.min_width()).unwrap_or(Lu::ZERO);
    (px.is_some() || percent.is_some()).then(|| {
        let max = px.unwrap_or(Lu::ZERO).max(min);
        Wanted { min, max, percent, fixed: px.is_some(), percent_extra: Lu::ZERO }
    })
}

/// Una medida que no depende de nada. En una tabla, lo que mezcla píxeles y porcentajes no cuenta.
fn pixels(size: &BoxSize) -> Option<Lu> {
    size.as_length().filter(|l| !l.has_percentage()).map(|l| sizing::length(l, None).non_negative())
}

fn percentage(size: &BoxSize) -> Option<f32> {
    match size.as_length() {
        Some(LengthOrPercentage::Percentage(percent)) if *percent > 0.0 => Some(*percent),
        _ => None,
    }
}

/// Lo que pide una celda, en su caja de borde.
fn wanted_by_cell(engine: &mut Engine<'_>, id: BoxId, is_fixed: bool) -> Wanted {
    let content = if is_fixed { MinMax::default() } else { engine.intrinsic(id, None) };
    let b = &engine.tree[id];
    let style = &*b.style;
    let insets = sizing::edges(b, None).insets().horizontal();
    let get = |size: &BoxSize| pixels(size).map(|px| sizing::to_content(style, px, insets) + insets);
    let limit_percent = percentage(style.max_width()).unwrap_or(f32::INFINITY);
    let width = get(style.width());
    let mut min = content.min.max(get(style.min_width()).unwrap_or(Lu::ZERO));
    let mut max = width.unwrap_or(content.max);
    if let Some(limit) = get(style.max_width()) {
        (min, max) = (min.min(limit), max.min(limit));
    }
    let adds_insets = is_fixed && *style.box_sizing() == BoxSizing::ContentBox;
    Wanted {
        min,
        max: max.max(min),
        percent: percentage(style.width()).map(|p| p.min(limit_percent)),
        fixed: width.is_some(),
        percent_extra: if adds_insets { insets } else { Lu::ZERO },
    }
}

/// Anchos de la caja de borde.
pub(crate) fn intrinsic(engine: &mut Engine<'_>, id: BoxId) -> MinMax {
    let edges = sizing::edges(&engine.tree[id], None);
    let table = engine.table(id);
    table.sizes(engine, &edges, table.scales)
}

/// Una celda ya medida con el ancho de sus columnas.
#[derive(Clone, Copy)]
struct Measured {
    width: Lu,
    /// Lo que necesita su contenido o lo que pide su `height`, lo que sea más.
    height: Lu,
    /// Solo lo que necesita su contenido.
    natural: Lu,
    /// Altura de su línea base si su contenido empieza arriba del todo, y se alinea por ella. Sin texto, hace de línea base el final de lo que
    /// contiene, y una celda vacía no tiene ninguna.
    baseline: Option<Lu>,
    /// Borde y relleno de abajo: sin ninguna línea base, la fila se apoya en el final del contenido.
    bottom: Lu,
    /// Tiene un `height`, y los porcentajes de sus hijos se pueden referir a él.
    has_height: bool,
}

/// Maqueta una tabla entera: títulos, filas y celdas. Decide también su tamaño, que no sigue las reglas de los bloques.
pub(crate) fn layout(engine: &mut Engine<'_>, id: BoxId, space: Space) -> Outcome {
    let table = engine.table(id);
    let edges = sizing::edges(&engine.tree[id], space.percent.width);
    let insets = edges.insets();
    let mut width = table.used_width(engine, id, &space, &edges);

    // Columnas, contadas desde el lado en que empieza el texto.
    let columns = table.columns(engine);
    let room = (width - insets.horizontal() - table.column_gaps(columns)).non_negative();
    let widths =
        if table.is_fixed { widths::distribute_fixed(columns, room) } else { widths::distribute(columns, room, true) };
    let is_hidden = |c: usize| table.structure.declared.iter().any(|d| d.is_collapsed && d.columns.contains(&c));
    let sizes = widths.iter().enumerate().map(|(c, w)| {
        let hidden = is_hidden(c);
        if hidden {
            // Una columna con `visibility: collapse` se lleva también su separación, y la tabla encoge.
            width -= *w + table.spacing.width;
        }
        (!hidden && !columns[c].is_spanned).then_some(*w)
    });
    let sizes: Vec<Option<Lu>> = sizes.collect();
    let start = if table.rtl { insets.right } else { insets.left };
    let (column_spans, _) = line_up(sizes.into_iter(), start + table.spacing.width, table.spacing.width);

    let top = place_captions(engine, &table.structure.top_captions, width, Lu::ZERO);

    // Filas.
    let inner_width = width - insets.horizontal();
    let measured: Vec<Measured> =
        table.structure.cells.iter().map(|cell| measure_cell(engine, cell, &column_spans, inner_width)).collect();
    let mut rows = row_heights(engine, &table, &measured);
    let mut groups: Vec<Lu> = table.structure.groups.iter().map(|g| empty_height(engine, g)).collect();
    let captions = top + captions_height(engine, &table.structure.bottom_captions, width);
    let wanted = wanted_height(engine, id, &space, &edges, width, captions);
    if let Some(wanted) = wanted {
        stretch_groups(engine, &table, &mut rows, &mut groups, wanted - insets.vertical() - table.spacing.height);
    }
    // Si no hay ninguna columna tampoco hay separaciones.
    let has_columns = columns.iter().any(|c| !c.is_spanned);
    let row_gap = if has_columns { table.spacing.height } else { Lu::ZERO };
    let (group_spans, row_spans, rows_end) = stack_rows(&table.structure, &rows, &groups, top + insets.top, row_gap);
    let grid_height = (rows_end - top + insets.bottom).max(wanted.unwrap_or_default());

    let across = if has_columns {
        let (start, end) = extent(&column_spans, 0..column_spans.len());
        if table.rtl { (width - end, width - start) } else { (start, end) }
    } else {
        (insets.left, (width - insets.right).max(insets.left))
    };
    let positions = Positions {
        columns: &column_spans,
        rows: &row_spans,
        width,
        rtl: table.rtl,
        groups: &group_spans,
        across,
        has_columns,
    };
    place_cells(engine, &table, &measured, &rows, &positions, inner_width, wanted.is_some());
    let feet = row_feet(&table, &measured);
    place_rows(engine, &table, &positions, &rows, &feet);
    place_columns(engine, &table, columns, &positions, id);
    let bottom = place_captions(engine, &table.structure.bottom_captions, width, top + grid_height);
    for i in 0..engine.tree[id].children().len() {
        let child = engine.tree[id].children()[i];
        if engine.tree[child].is_out_of_flow() {
            engine.set_static_position(child, StaticPosition::at(Point::new(insets.left, top + insets.top)));
        }
    }

    let grid = Rect::new(Lu::ZERO, top, width, grid_height);
    if table.collapsed.is_some() && engine.is_measuring() {
        // Los bordes se dejan para la definitiva.
        engine.note_unsettled();
    }
    let collapsed = match &table.collapsed {
        Some(collapsed) if !engine.is_measuring() => {
            let first_row = row_spans.first().map_or(top + insets.top, |row| row.0);
            collapsed.strips(&engine.tree, &positions.column_lines(), &positions.row_lines(first_row))
        }
        _ => Vec::new(),
    };
    engine.tree[id].kind = BoxKind::Table(Box::new(TableData { grid, collapsed }));

    let baseline_of = |r: Option<usize>| {
        let (top, bottom) = row_spans[r?];
        row_baseline(&rows[r?], &feet[r?], bottom - top).map(|baseline| top + baseline)
    };
    let baselines =
        Baselines { first: baseline_of((!rows.is_empty()).then_some(0)), last: baseline_of(rows.len().checked_sub(1)) };
    engine.finish(id, &edges, Size::new(width, top + grid_height + bottom), baselines)
}

/// Dónde ha quedado cada columna, desde el lado en que empieza el texto, y cada fila.
struct Positions<'a> {
    columns: &'a [Span],
    rows: &'a [Span],
    groups: &'a [Span],
    /// Ancho de la tabla.
    width: Lu,
    rtl: bool,
    /// Izquierda y derecha de todas las columnas, que es lo que ocupan las filas.
    across: Span,
    has_columns: bool,
}

impl Positions<'_> {
    /// Izquierda y derecha de unas columnas. Las que no existen están al principio.
    fn across(&self, columns: Range<usize>) -> Span {
        let count = self.columns.len();
        let columns = if columns.start < count { columns.start..columns.end.min(count) } else { 0..0 };
        let (start, end) = extent(self.columns, columns);
        if self.rtl { (self.width - end, self.width - start) } else { (start, end) }
    }

    /// Las rayas de la cuadrícula cuando no hay separación, desde la izquierda.
    fn column_lines(&self) -> Vec<Lu> {
        let first = self.columns.first().map_or(Lu::ZERO, |c| c.0);
        let lines = std::iter::once(first).chain(self.columns.iter().map(|c| c.1));
        lines.map(|x| if self.rtl { self.width - x } else { x }).collect()
    }

    fn row_lines(&self, first: Lu) -> Vec<Lu> {
        std::iter::once(first).chain(self.rows.iter().map(|r| r.1)).collect()
    }
}

/// El sitio de un título: todo el ancho de la tabla.
fn caption_space(width: Lu) -> Space {
    Space::new(width, Size::new(Some(width), None))
}

/// Coloca unos títulos uno debajo de otro y devuelve lo que ocupan. Sus márgenes no se juntan.
fn place_captions(engine: &mut Engine<'_>, captions: &[BoxId], width: Lu, start: Lu) -> Lu {
    let mut y = start;
    for caption in captions.iter().copied() {
        let space = caption_space(width);
        let size = engine.layout(caption, space).size;
        let b = &mut engine.tree[caption];
        let auto = |m: &AutoOr<LengthOrPercentage>| matches!(m, AutoOr::Auto);
        let (left, right) = (auto(b.style.margin_left()), auto(b.style.margin_right()));
        let free = width - size.width - b.margin.horizontal();
        align::share_auto(free, (left, &mut b.margin.left), (right, &mut b.margin.right));
        let margin = b.margin;
        engine.place(caption, Point::new(margin.left, y + margin.top), space.percent);
        y = y + margin.vertical() + size.height;
    }
    y - start
}

/// Lo que ocuparán unos títulos.
fn captions_height(engine: &mut Engine<'_>, captions: &[BoxId], width: Lu) -> Lu {
    let mut height = Lu::ZERO;
    for caption in captions.iter().copied() {
        let margin = sizing::edges(&engine.tree[caption], Some(width)).margin;
        height = height + engine.measure(caption, caption_space(width)).size.height + margin.vertical();
    }
    height
}

fn measure_cell(engine: &mut Engine<'_>, cell: &Cell, columns: &[Span], table_width: Lu) -> Measured {
    let (start, end) = extent(columns, cell.column..cell.column + cell.columns);
    let width = end - start;
    let mut space = Space::new(width, Size::new(Some(table_width), None)).with_width(width);
    space.ignores_height = true;
    let outcome = engine.measure(cell.id, space);
    let b = &engine.tree[cell.id];
    let edges = sizing::edges(b, Some(table_width));
    let insets = edges.insets();
    let own = Sizer { id: cell.id, space: &space, edges: &edges, ratio: None }.height(&b.style, b.style.height());
    let natural = outcome.size.height;
    Measured {
        width,
        height: natural.max(own.map_or(Lu::ZERO, |h| h + engine.cell_insets(cell.id, insets.vertical()))),
        natural,
        baseline: (is_on_baseline(&b.style) && !b.children().is_empty())
            .then(|| outcome.baselines.first.unwrap_or(natural - insets.bottom)),
        bottom: insets.bottom,
        has_height: own.is_some(),
    }
}

/// Alto de cada fila antes de estirar la tabla.
fn row_heights(engine: &Engine<'_>, table: &Table, measured: &[Measured]) -> Vec<heights::Row> {
    let tree = &engine.tree;
    let structure = &table.structure;
    let rows = structure.rows.iter().map(|row| {
        let height = tree[row.id].style.height();
        let (px, percent) = (pixels(height), percentage(height));
        let is_sized = px.is_some() || percent.is_some();
        heights::Row { height: px.unwrap_or_default(), percent, is_sized, ..heights::Row::default() }
    });
    let mut rows: Vec<heights::Row> = rows.collect();
    let mut descents: Vec<Option<Lu>> = vec![None; rows.len()];
    for (cell, m) in structure.cells.iter().zip(measured) {
        let row = &mut rows[cell.row];
        if let Some(baseline) = m.baseline {
            row.baseline = row.baseline.max(baseline);
        }
        if cell.rows > 1 {
            row.starts_span = true;
            continue;
        }
        if let Some(baseline) = m.baseline {
            let descent = m.natural - baseline;
            descents[cell.row] = Some(descents[cell.row].map_or(descent, |most| most.max(descent)));
        }
        row.height = row.height.max(m.height);
        row.is_sized |= m.has_height;
        if let Some(percent) = percentage(tree[cell.id].style.height()) {
            row.percent = Some(row.percent.map_or(percent, |p| p.max(percent)));
            row.is_sized = true;
        }
    }
    for (row, descent) in rows.iter_mut().zip(descents) {
        // Las celdas que se alinean por la línea base sobresalen por arriba y por abajo.
        row.height = row.height.max(row.baseline + descent.unwrap_or_default());
    }
    // Una celda metida dentro de las filas de otra se atiende antes que la grande.
    let mut tall: Vec<_> = structure.cells.iter().zip(measured).filter(|(c, _)| c.rows > 1).collect();
    tall.sort_by_key(|(c, m)| (c.row + c.rows, std::cmp::Reverse(c.row), std::cmp::Reverse(m.height)));
    for (cell, m) in tall {
        heights::stretch(&mut rows[cell.row..cell.row + cell.rows], m.height, table.spacing.height, None, true);
    }
    for group in &structure.groups {
        if let Some(height) = pixels(tree[group.id].style.height()) {
            heights::stretch(&mut rows[group.rows.clone()], height, table.spacing.height, Some(height), false);
        }
    }
    rows
}

/// Alto que tiene que tener la cuadrícula con su borde, si la tabla o quien la contiene lo dice. No cuentan los títulos.
fn wanted_height(
    engine: &mut Engine<'_>,
    id: BoxId,
    space: &Space,
    edges: &Edges,
    width: Lu,
    captions: Lu,
) -> Option<Lu> {
    if let Some(height) = space.forced.height {
        return Some((height - captions).non_negative());
    }
    if engine.is_quirky() && engine.table(id).structure.groups.is_empty() {
        // En una página antigua, una tabla sin filas no ocupa nada diga lo que diga (Quirks Mode §3.13).
        return None;
    }
    let style = &engine.tree[id].style;
    let sizer = Sizer { id, space, edges, ratio: None };
    let (min, max) = sizer.height_limits(style);
    let own = sizer.height(style, style.height()).filter(|_| !space.ignores_height);
    let insets = edges.insets();
    let own = own.or_else(|| {
        Ratio::of(style).map(|ratio| Ratio { border_box: true, ..ratio }.height(width - insets.horizontal(), insets))
    });
    let height = match own {
        Some(height) => height.min(max).max(min),
        None if min > Lu::ZERO => min,
        None => return None,
    };
    Some(height + edges.insets().vertical())
}

/// Alto de un grupo sin filas: el que diga.
fn empty_height(engine: &Engine<'_>, group: &Group) -> Lu {
    if group.rows.is_empty() { pixels(engine.tree[group.id].style.height()).unwrap_or_default() } else { Lu::ZERO }
}

/// Coloca los grupos y las filas uno debajo de otro a partir de `top`. Devuelve dónde ha quedado cada grupo y cada fila, y dónde acaba la
/// última separación. Los grupos sin filas, de alto `empty`, no llevan ninguna.
fn stack_rows(
    structure: &Structure,
    rows: &[heights::Row],
    empty: &[Lu],
    top: Lu,
    gap: Lu,
) -> (Vec<Span>, Vec<Span>, Lu) {
    let mut groups = Vec::with_capacity(structure.groups.len());
    let mut spans = Vec::with_capacity(rows.len());
    let mut at = top;
    for (group, empty) in structure.groups.iter().zip(empty) {
        if group.rows.is_empty() {
            groups.push((at, at + *empty));
            at += *empty;
            continue;
        }
        let own = structure.rows[group.rows.clone()].iter().zip(&rows[group.rows.clone()]);
        let own = own.map(|(row, r)| (!row.is_collapsed).then_some(r.height));
        let (placed, _) = line_up(own, at + gap, gap);
        let span = extent(&placed, 0..placed.len());
        groups.push(span);
        spans.extend(placed);
        // Si han desaparecido todas, tampoco queda su separación.
        at = if structure.rows[group.rows.clone()].iter().all(|r| r.is_collapsed) { at } else { span.1 };
    }
    let end = if structure.groups.is_empty() { at } else { at + gap };
    (groups, spans, end)
}

/// Reparte entre los grupos de filas lo que le sobra a la tabla, y luego entre las filas de cada uno. `room` es el alto de todos con una
/// separación detrás de cada uno, aunque los que no tienen filas luego no la lleven. `empty` es el alto de estos últimos.
fn stretch_groups(engine: &Engine<'_>, table: &Table, rows: &mut [heights::Row], empty: &mut [Lu], room: Lu) {
    let spacing = table.spacing.height;
    let gaps = |count: usize| spacing * i32::try_from(count).unwrap_or(i32::MAX);
    let groups = &table.structure.groups;
    let height = |(group, empty): (&Group, &Lu)| {
        let own = &rows[group.rows.clone()];
        *empty + own.iter().map(|r| r.height).sum::<Lu>() + gaps(own.len().saturating_sub(1))
    };
    let mut sizes: Vec<Lu> = groups.iter().zip(&*empty).map(height).collect();
    let room = room - gaps(groups.len());
    let mut free = room - sizes.iter().copied().sum();
    if free <= Lu::ZERO {
        return;
    }
    // Primero los que piden un porcentaje, hasta su porcentaje.
    let own = |i: usize| engine.tree[groups[i].id].style.height();
    for (i, size) in sizes.iter_mut().enumerate() {
        if let Some(percent) = percentage(own(i)) {
            let more = (room.percent(percent) - *size).non_negative().min(free);
            *size += more;
            free -= more;
        }
    }
    // Lo demás, para los cuerpos antes que para la cabecera y el pie, y para los que no tienen altura propia antes que para los que sí.
    let all: Vec<usize> = (0..groups.len()).collect();
    let bodies: Vec<usize> = all.iter().copied().filter(|i| groups[*i].is_body).collect();
    let candidates = if bodies.is_empty() { all } else { bodies };
    let class = |i: &usize| {
        if percentage(own(*i)).is_some() { 2 } else { i32::from(pixels(own(*i)).is_some()) }
    };
    let best = candidates.iter().map(class).min();
    let growing: Vec<usize> = candidates.into_iter().filter(|i| Some(class(i)) == best).collect();
    let total: Lu = growing.iter().map(|i| sizes[*i]).sum();
    let mut left = free;
    for (n, i) in growing.iter().enumerate() {
        let part = if n + 1 == growing.len() {
            left
        } else if total > Lu::ZERO {
            free.mul_div(sizes[*i], total)
        } else {
            free / i32::try_from(growing.len()).unwrap_or(i32::MAX)
        };
        sizes[*i] += part;
        left -= part;
    }
    for ((group, size), empty) in groups.iter().zip(sizes).zip(empty) {
        if group.rows.is_empty() {
            *empty = size;
        } else {
            heights::stretch(&mut rows[group.rows.clone()], size, spacing, Some(size), false);
        }
    }
}

/// Maqueta las celdas con su tamaño definitivo y las coloca en su fila.
fn place_cells(
    engine: &mut Engine<'_>,
    table: &Table,
    measured: &[Measured],
    rows: &[heights::Row],
    positions: &Positions<'_>,
    table_width: Lu,
    table_has_height: bool,
) {
    let row_left = positions.across.0;
    for (cell, m) in table.structure.cells.iter().zip(measured) {
        let (top, bottom) = extent(positions.rows, cell.row..cell.row + cell.rows);
        // Los porcentajes de altura de lo que hay dentro valen solo si alguien ha dicho una altura.
        let is_definite = table_has_height || m.has_height;
        let space = Space::new(m.width, Size::new(Some(table_width), None))
            .with_width(m.width)
            .with_height(bottom - top, is_definite);
        engine.layout(cell.id, space);
        // Puede quedar más estrecha que su propio relleno.
        engine.tree[cell.id].rect.width = m.width;
        let drop = m.baseline.map_or(Lu::ZERO, |baseline| (rows[cell.row].baseline - baseline).non_negative());
        engine.set_content_shift(cell.id, drop);
        let left = positions.across(cell.column..cell.column + cell.columns).0;
        engine.place(cell.id, Point::new(left - row_left, Lu::ZERO), Size::new(Some(table_width), None));
    }
}

/// Lo que hace falta de las celdas de una fila para saber su línea base.
#[derive(Clone, Default)]
struct Feet {
    has_baseline: bool,
    /// El relleno de abajo de la que más lleva. Ninguno si no hay celdas.
    bottom: Option<Lu>,
}

/// Lo de todas las filas. Se junta en una pasada: buscar las celdas de cada fila entre todas tarda el cuadrado.
fn row_feet(table: &Table, measured: &[Measured]) -> Vec<Feet> {
    let mut feet = vec![Feet::default(); table.structure.rows.len()];
    for (cell, m) in table.structure.cells.iter().zip(measured) {
        if let Some(own) = feet.get_mut(cell.row) {
            own.has_baseline |= m.baseline.is_some();
            own.bottom = own.bottom.max(Some(m.bottom));
        }
    }
    feet
}

/// Altura de la línea base de una fila de alto `height`: la que comparten sus celdas o, si ninguna tiene, donde acaba el hueco para el contenido
/// de la que más relleno lleva debajo.
fn row_baseline(row: &heights::Row, feet: &Feet, height: Lu) -> Option<Lu> {
    if feet.has_baseline {
        return Some(row.baseline);
    }
    feet.bottom.map(|bottom| (height - bottom).non_negative())
}

/// Da su rectángulo a las filas y a los grupos.
fn place_rows(engine: &mut Engine<'_>, table: &Table, positions: &Positions<'_>, rows: &[heights::Row], feet: &[Feet]) {
    let (left, right) = positions.across;
    let none = Size::new(None, None);
    for (group, (top, bottom)) in table.structure.groups.iter().zip(positions.groups.iter().copied()) {
        for r in group.rows.clone() {
            let id = table.structure.rows[r].id;
            let (from, to) = positions.rows[r];
            let baseline = row_baseline(&rows[r], &feet[r], to - from);
            engine.place(id, Point::new(Lu::ZERO, from - top), none);
            let size = Size::new(right - left, to - from);
            engine.finish(id, &Edges::default(), size, Baselines { first: baseline, last: baseline });
        }
        engine.place(group.id, Point::new(left, top), none);
        engine.finish(group.id, &Edges::default(), Size::new(right - left, bottom - top), Baselines::default());
    }
}

/// Da su rectángulo a los `<col>` y `<colgroup>`, que solo sirven para pintar.
fn place_columns(engine: &mut Engine<'_>, table: &Table, columns: &[Column], positions: &Positions<'_>, id: BoxId) {
    if !positions.has_columns {
        // Se quedan en la esquina, sin medir nada.
        return;
    }
    let (top, bottom) = extent(positions.rows, 0..positions.rows.len());
    for declared in &table.structure.declared {
        let (left, right) = positions.across(declared.columns.clone());
        // Una columna sin celdas ni ancho no mide nada.
        let is_shown = columns.iter().take(declared.columns.end).skip(declared.columns.start).any(|c| !c.is_spanned);
        let (left, height) = if is_shown {
            (left, bottom - top)
        } else if declared.columns.start < columns.len() {
            (left, Lu::ZERO)
        } else {
            (positions.across.0, Lu::ZERO)
        };
        let mut at = Point::new(left, top);
        if let Some(group) = engine.tree[declared.id].parent().filter(|p| *p != id) {
            // Los grupos van en la lista delante de sus columnas.
            at = at - engine.tree[group].rect.origin();
        }
        let width = if is_shown { right - left } else { Lu::ZERO };
        engine.set_box(declared.id, &Edges::default(), Size::new(width, height));
        engine.place(declared.id, at, Size::new(None, None));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn lo_que_desaparece_no_deja_separacion() {
        let sizes = [Some(Lu::px(10)), None, Some(Lu::px(20))];
        let (spans, end) = line_up(sizes.into_iter(), Lu::px(2), Lu::px(2));
        assert_eq!(spans, [(Lu::px(2), Lu::px(12)), (Lu::px(12), Lu::px(12)), (Lu::px(14), Lu::px(34))]);
        assert_eq!(end, Lu::px(36));
        assert_eq!(extent(&spans, 0..2), (Lu::px(2), Lu::px(12)), "una celda no se ensancha por cruzarlo");
        assert_eq!(extent(&spans, 1..3), (Lu::px(12), Lu::px(34)));
    }

    #[test]
    fn de_derecha_a_izquierda_las_columnas_se_reflejan() {
        let columns = [(Lu::px(2), Lu::px(12)), (Lu::px(14), Lu::px(34))];
        let positions = Positions {
            columns: &columns,
            rows: &[],
            width: Lu::px(40),
            rtl: true,
            groups: &[],
            across: (Lu::px(6), Lu::px(38)),
            has_columns: true,
        };
        assert_eq!(positions.across(0..1), (Lu::px(28), Lu::px(38)));
        assert_eq!(positions.column_lines(), [Lu::px(38), Lu::px(28), Lu::px(6)]);
    }
}
