//! Contenedores flexibles (CSS Flexible Box 1).
//!
//! Todo se calcula en los dos ejes del contenedor, el principal y el transversal, contando desde el lado de `flex-start` de cada uno. Solo al
//! final se pasa a izquierda y arriba, y ahí es donde cuentan `row-reverse`, `wrap-reverse` y el sentido del texto.

mod lengths;

use faro_base::{Lu, Point, Rect, Sides, Size};
use faro_css::ComputedStyle;
use faro_css::values::{
    AlignKeyword, Alignment, AutoOr, BoxAlign, BoxDirection, BoxOrient, BoxPack, BoxSize, Direction, DisplayInside,
    FlexWrap, LengthOrPercentage, NormalOr, SizeKeyword,
};

use crate::align::{self, AxisSides, Distribution, opposite};
use crate::engine::{Baselines, Edge, Engine, Filled, Frame, MinMax, Space, StaticPosition};
use crate::replaced;
use crate::sizing::{self, Ratio, Sizer};
use crate::tree::{BoxId, BoxKind, LayoutBox};
use lengths::Flexible;

/// Lo que dicen las propiedades del contenedor.
#[derive(Clone, Copy)]
struct Axes {
    /// El eje principal es horizontal.
    is_row: bool,
    /// El eje principal empieza por la derecha, o por abajo.
    main_reversed: bool,
    /// El eje transversal empieza por la derecha, o por abajo.
    cross_reversed: bool,
    /// `wrap-reverse`: la primera línea es la de más abajo.
    lines_reversed: bool,
    wraps: bool,
    rtl: bool,
}

impl Axes {
    fn new(b: &LayoutBox) -> Axes {
        let s = &*b.style;
        let rtl = *s.direction() == Direction::Rtl;
        let old = is_old_box(b);
        let (is_column, is_reverse) = if old {
            (*s.box_orient() == BoxOrient::Vertical, *s.box_direction() == BoxDirection::Reverse)
        } else {
            (s.flex_direction().is_column(), s.flex_direction().is_reverse())
        };
        let wrap = if old { FlexWrap::Nowrap } else { *s.flex_wrap() };
        let wrap_reverse = wrap == FlexWrap::WrapReverse;
        Axes {
            is_row: !is_column,
            main_reversed: is_reverse != (!is_column && rtl),
            cross_reversed: wrap_reverse != (is_column && rtl),
            lines_reversed: wrap_reverse,
            wraps: wrap != FlexWrap::Nowrap,
            rtl,
        }
    }

    fn main(self, size: Size<Lu>) -> Lu {
        if self.is_row { size.width } else { size.height }
    }

    fn cross(self, size: Size<Lu>) -> Lu {
        if self.is_row { size.height } else { size.width }
    }

    fn main_sum(self, sides: &Sides<Lu>) -> Lu {
        if self.is_row { sides.horizontal() } else { sides.vertical() }
    }

    fn cross_sum(self, sides: &Sides<Lu>) -> Lu {
        if self.is_row { sides.vertical() } else { sides.horizontal() }
    }

    /// Los dos lados del eje principal, en el orden en que se recorre.
    fn main_ends<T: Copy>(self, s: &Sides<T>) -> (T, T) {
        let (a, b) = if self.is_row { (s.left, s.right) } else { (s.top, s.bottom) };
        if self.main_reversed { (b, a) } else { (a, b) }
    }

    fn cross_ends<T: Copy>(self, s: &Sides<T>) -> (T, T) {
        let (a, b) = if self.is_row { (s.top, s.bottom) } else { (s.left, s.right) };
        if self.cross_reversed { (b, a) } else { (a, b) }
    }

    /// Dónde caen `start` y `left` en el eje principal.
    fn main_sides(self) -> AxisSides {
        let mirror = |reversed: bool| if reversed { Edge::End } else { Edge::Start };
        let start = mirror(self.main_reversed != (self.is_row && self.rtl));
        AxisSides { start, left: if self.is_row { mirror(self.main_reversed) } else { start } }
    }

    fn cross_sides(self) -> AxisSides {
        let start = if self.cross_reversed != (!self.is_row && self.rtl) { Edge::End } else { Edge::Start };
        AxisSides { start, left: if self.cross_reversed && !self.is_row { Edge::End } else { start } }
    }
}

/// `display: -webkit-box`, el flex de 2009 que muchas páginas todavía declaran por si acaso.
fn is_old_box(b: &LayoutBox) -> bool {
    b.style.display().inside() == Some(DisplayInside::WebkitBox)
}

/// Un hijo del contenedor mientras se reparte el sitio.
struct Item {
    id: BoxId,
    /// Los `auto` valen cero hasta el final.
    margin: Sides<Lu>,
    auto_margin: Sides<bool>,
    flexible: Flexible,
    /// Tamaño definitivo de la caja de borde.
    main: Lu,
    cross: Lu,
    align: Alignment,
    /// Llena la línea a lo ancho.
    stretches: bool,
    /// Tamaño transversal de su línea.
    line_cross: Lu,
    /// Cómo se alinea por su línea base, si es lo que hace.
    shared: Option<Shared>,
    baselines: Baselines,
    /// El tamaño del que parte no depende de lo que lleva dentro: los porcentajes de sus hijos se refieren al que le acabe tocando (§9.8).
    is_definite: bool,
    /// Tamaño transversal de su caja de borde si se estira en un contenedor de una sola línea y tamaño conocido.
    stretched: Option<Lu>,
}

/// Alineación por la línea base.
#[derive(Clone, Copy)]
struct Shared {
    /// Va con el grupo que se pega al final de la línea: el de `last baseline` o, con las líneas del revés, el de `baseline`.
    at_end: bool,
    /// Lo que ocupa su caja de margen por encima y por debajo.
    above: Lu,
    below: Lu,
}

/// Una línea del contenedor: qué elementos tiene y lo que ocupa a lo ancho.
struct Row {
    items: std::ops::Range<usize>,
    cross: Lu,
    /// Lo más que ocupan por encima y por debajo de su línea base los que la comparten: los que se pegan al principio y los que se pegan al final.
    groups: [Option<(Lu, Lu)>; 2],
}

impl Row {
    fn new(items: std::ops::Range<usize>) -> Row {
        Row { items, cross: Lu::ZERO, groups: [None; 2] }
    }

    /// Altura de la línea base común, desde arriba. `at_end` dice cuál se prefiere.
    fn baseline(&self, at_end: bool) -> Option<Lu> {
        let start = self.groups[0].map(|(above, _)| above);
        let end = self.groups[1].map(|(_, below)| self.cross - below);
        if at_end { end.or(start) } else { start.or(end) }
    }
}

/// Coloca los elementos de un contenedor.
pub(crate) fn layout(engine: &mut Engine<'_>, frame: &Frame) -> Filled {
    let axes = Axes::new(&engine.tree[frame.id]);
    let style = engine.tree[frame.id].style.clone();
    let (main_gap, cross_gap) = gaps(&engine.tree[frame.id], axes, frame);
    let known_main = if axes.is_row { Some(frame.width) } else { frame.height };
    // Con una sola línea, la altura que da `aspect-ratio` también sirve para estirar, aunque luego el contenedor pueda crecer.
    let from_ratio = frame.percent_height.filter(|_| frame.height.is_none() && axes.is_row && !axes.wraps);
    let known_cross = if axes.is_row { frame.height.or(from_ratio) } else { Some(frame.width) };

    let children = in_order(engine, frame.id);
    let mut items: Vec<Item> = Vec::with_capacity(children.len());
    for id in children {
        items.push(measure_item(engine, frame.id, frame.child_space(), axes, id, known_cross));
    }

    // Una columna sin altura propia mide lo que sus elementos, pero sus límites sí valen para repartir.
    let hypothetical: Lu = items.iter().map(|i| i.flexible.hypothetical() + i.flexible.margins).sum();
    let gaps_total = |count: usize| main_gap * i32::try_from(count.saturating_sub(1)).unwrap_or(i32::MAX);
    let wrap_at = known_main.unwrap_or(frame.max_height);
    let mut rows = break_lines(&items, axes.wraps.then_some(wrap_at), main_gap);
    let main_size = known_main.unwrap_or_else(|| {
        let widest = rows.iter().map(|r| {
            let items = &items[r.items.clone()];
            items.iter().map(|i| i.flexible.hypothetical() + i.flexible.margins).sum::<Lu>() + gaps_total(items.len())
        });
        let content =
            if axes.wraps { widest.max().unwrap_or_default() } else { hypothetical + gaps_total(items.len()) };
        frame.used_height(content)
    });

    for row in &rows {
        let line = &mut items[row.items.clone()];
        let flexible: Vec<Flexible> = line.iter().map(|i| i.flexible).collect();
        let sizes = lengths::resolve(&flexible, main_size - gaps_total(line.len()));
        for (item, size) in line.iter_mut().zip(sizes) {
            item.main = size;
        }
    }

    let single_cross = known_cross.filter(|_| !axes.wraps);
    for row in &mut rows {
        for item in &mut items[row.items.clone()] {
            size_across(engine, frame, axes, item, single_cross);
        }
        measure_row(&items, axes, row, single_cross, frame);
    }
    let cross_size = stack_rows(&mut rows, &style, axes, known_cross, cross_gap, frame);

    // El tamaño transversal ya se sabe: los que se estiran toman el suyo, y todos se maquetan de verdad.
    let align_content = *style.align_content();
    let used: Lu = rows.iter().map(|r| r.cross).sum::<Lu>() + cross_gap * count(rows.len().saturating_sub(1));
    let spread = align::distribute(align_content, axes.cross_sides(), cross_size - used, rows.len());
    let mut cross_used = Lu::ZERO;
    let justify =
        if is_old_box(&engine.tree[frame.id]) { old_pack(*style.box_pack()) } else { *style.justify_content() };
    let mut tops = Vec::with_capacity(rows.len());
    for (r, row) in rows.iter().enumerate() {
        let cross_at = cross_used + if axes.wraps { spread.offset(r) } else { Lu::ZERO };
        let line = &mut items[row.items.clone()];
        let taken: Lu = line.iter().map(|i| i.main + axes.main_sum(&i.margin)).sum::<Lu>() + gaps_total(line.len());
        let shift = justify_line(line, axes, justify, main_size - taken);
        let mut main_used = Lu::ZERO;
        for (i, item) in line.iter_mut().enumerate() {
            item.line_cross = row.cross;
            let (before, after) = axes.main_ends(&item.margin);
            let across = place_across(axes, item, row);
            let at = Point::new(main_used + before + shift.offset(i), cross_at + across);
            finish_item(engine, frame, axes, item, at, (main_size, cross_size));
            main_used = main_used + before + item.main + after + main_gap;
        }
        tops.push(frame.insets().top + if axes.cross_reversed { cross_size - cross_at - row.cross } else { cross_at });
        cross_used = cross_used + row.cross + cross_gap;
    }
    note_static_positions(engine, frame, axes, justify, (main_size, cross_size));

    let height = match from_ratio {
        Some(height) => items.iter().map(|i| i.cross + axes.cross_sum(&i.margin)).max().unwrap_or(height).max(height),
        None if axes.is_row => cross_size,
        None => main_size,
    };
    Filled { height, baselines: baselines(engine, axes, &rows, &items, &tops) }
}

fn count(n: usize) -> i32 {
    i32::try_from(n).unwrap_or(i32::MAX)
}

/// Hijos que participan, en el orden que dice `order`.
fn in_order(engine: &Engine<'_>, id: BoxId) -> Vec<BoxId> {
    let tree = &engine.tree;
    let children = tree[id].children().iter().copied();
    let mut children: Vec<BoxId> = children.filter(|c| !tree[*c].is_out_of_flow() && !tree[*c].is_apart()).collect();
    let old = is_old_box(&tree[id]);
    children.sort_by_key(|c| {
        let s = &*tree[*c].style;
        if old { *s.box_ordinal_group() } else { *s.order() }
    });
    children
}

/// Huecos entre elementos y entre líneas. Un porcentaje de una altura que no se sabe vale cero.
fn gaps(b: &LayoutBox, axes: Axes, frame: &Frame) -> (Lu, Lu) {
    if is_old_box(b) {
        return (Lu::ZERO, Lu::ZERO);
    }
    let get = |gap: &NormalOr<LengthOrPercentage>, base: Option<Lu>| {
        gap.value().map_or(Lu::ZERO, |g| sizing::length(g, base).non_negative())
    };
    let column = get(b.style.column_gap(), Some(frame.width));
    let row = get(b.style.row_gap(), frame.percent_height);
    if axes.is_row { (column, row) } else { (row, column) }
}

/// `align-self` ya resuelto, y si la caja se estira.
fn alignment(container: &LayoutBox, style: &ComputedStyle, axes: Axes, auto_margin: &Sides<bool>) -> (Alignment, bool) {
    let align = if is_old_box(container) {
        Alignment::new(match container.style.box_align() {
            BoxAlign::Stretch => AlignKeyword::Stretch,
            BoxAlign::Start => AlignKeyword::FlexStart,
            BoxAlign::End => AlignKeyword::FlexEnd,
            BoxAlign::Center => AlignKeyword::Center,
            BoxAlign::Baseline => AlignKeyword::Baseline,
        })
    } else {
        align::self_or_items(*style.align_self(), *container.style.align_items())
    };
    let size = if axes.is_row { style.height() } else { style.width() };
    let (from, to) = axes.cross_ends(auto_margin);
    let wants = matches!(align.keyword, AlignKeyword::Stretch | AlignKeyword::Normal | AlignKeyword::Auto);
    (align, wants && size.is_auto() && !from && !to)
}

fn old_pack(pack: BoxPack) -> Alignment {
    Alignment::new(match pack {
        BoxPack::Start => AlignKeyword::FlexStart,
        BoxPack::End => AlignKeyword::FlexEnd,
        BoxPack::Center => AlignKeyword::Center,
        BoxPack::Justify => AlignKeyword::SpaceBetween,
    })
}

/// Tamaño del que parte un elemento y límites entre los que se puede mover (§9.2). `space` es el sitio que da el contenedor, y `known_cross`, su
/// tamaño transversal si ya se sabe.
fn measure_item(
    engine: &mut Engine<'_>,
    container: BoxId,
    space: Space,
    axes: Axes,
    id: BoxId,
    known_cross: Option<Lu>,
) -> Item {
    let edges = sizing::edges(&engine.tree[id], space.percent.width);
    let insets = edges.insets();
    let style = engine.tree[id].style.clone();
    let auto = |m: &AutoOr<LengthOrPercentage>| matches!(m, AutoOr::Auto);
    let auto_margin = Sides::new(
        auto(style.margin_top()),
        auto(style.margin_right()),
        auto(style.margin_bottom()),
        auto(style.margin_left()),
    );
    let (align, stretches) = alignment(&engine.tree[container], &engine.tree[id].style, axes, &auto_margin);
    let is_replaced = matches!(engine.tree[id].kind, BoxKind::Replaced(_));
    let ratio = if is_replaced { replaced::ratio(&engine.tree[id], insets) } else { Ratio::of(&style) };
    let sizer = Sizer { id, space: &space, edges: &edges, ratio };
    let main_insets = axes.main_sum(&insets);
    let old = is_old_box(&engine.tree[container]);

    // Medida de contenido en el otro eje, si ya se sabe: con proporción, el tamaño principal sale de ella.
    let cross_limits = if axes.is_row {
        sizer.height_limits(&style)
    } else {
        let max = sizer.width(engine, style.max_width(), None).unwrap_or(Lu::MAX);
        let min = sizer.width(engine, style.min_width(), None).unwrap_or(Lu::ZERO);
        (min, max.max(min))
    };
    let own_cross =
        if axes.is_row { sizer.height(&style, style.height()) } else { sizer.width(engine, style.width(), None) };
    let stretched = known_cross.filter(|_| stretches && !axes.wraps && own_cross.is_none());
    let stretched = stretched.map(|c| (c - axes.cross_sum(&edges.margin) - axes.cross_sum(&insets)).non_negative());
    let cross = own_cross.or(stretched).map(|c| c.min(cross_limits.1).max(cross_limits.0));
    let by_ratio =
        |ratio: Ratio, cross: Lu| if axes.is_row { ratio.width(cross, insets) } else { ratio.height(cross, insets) };
    let from_ratio = ratio.zip(cross).map(|(ratio, cross)| by_ratio(ratio, cross));

    // Medida del contenido a lo largo del eje principal, en la caja de contenido.
    let content = |engine: &mut Engine<'_>, wants_min: bool| {
        if axes.is_row {
            if !wants_min && cross.is_none() && space.width < Lu::MAX && replaced::only_has_ratio(&engine.tree[id]) {
                return (space.width - edges.margin.horizontal() - insets.horizontal()).non_negative();
            }
            let widths = engine.intrinsic(id, cross);
            let width = match (wants_min, old) {
                (true, _) => widths.min,
                (false, false) => widths.max,
                // En las cajas antiguas nadie pide más sitio que el que hay, aunque ya esté cogido.
                (false, true) => widths.max.min((space.width - edges.margin.horizontal()).max(widths.min)),
            };
            return (width - sizing::edges(&engine.tree[id], None).insets().horizontal()).non_negative();
        }
        // En una columna de varias líneas todavía no se sabe cuánto va a medir la suya.
        let mut space = item_space(space, stretches && !axes.wraps);
        if let Some(cross) = cross {
            space = space.with_width(cross + insets.horizontal());
        }
        space.ignores_height = true;
        space.ignores_ratio = wants_min && ratio.is_some();
        (engine.measure(id, space).size.height - insets.vertical()).non_negative()
    };
    let main_property = if axes.is_row { style.width() } else { style.height() };
    let resolve = |engine: &mut Engine<'_>, size: &BoxSize| {
        let value = if axes.is_row { sizer.width(engine, size, cross) } else { sizer.height(&style, size) };
        // `min-content` y compañía en vertical son la altura del contenido.
        let is_content = matches!(
            size,
            BoxSize::Keyword(SizeKeyword::MinContent | SizeKeyword::MaxContent | SizeKeyword::FitContent)
        );
        value.or_else(|| (is_content && !axes.is_row).then(|| content(engine, false)))
    };

    let basis = match style.flex_basis() {
        BoxSize::Keyword(SizeKeyword::Auto) => main_property.clone(),
        other => other.clone(),
    };
    let own = resolve(engine, main_property);
    let wanted = resolve(engine, &basis);
    // Los límites del otro eje se trasladan a este por la proporción.
    let limit = |size: Lu| {
        let Some(ratio) = ratio else { return size };
        let top = if cross_limits.1 < Lu::MAX { by_ratio(ratio, cross_limits.1) } else { Lu::MAX };
        let bottom = if cross_limits.0 > Lu::ZERO { by_ratio(ratio, cross_limits.0) } else { Lu::ZERO };
        size.min(top).max(bottom)
    };
    let base = wanted.or(from_ratio).unwrap_or_else(|| limit(content(engine, false)));

    let (min_property, max_property) =
        if axes.is_row { (style.min_width(), style.max_width()) } else { (style.min_height(), style.max_height()) };
    let max = resolve(engine, max_property).unwrap_or(Lu::MAX);
    let is_scroller = engine.tree[id].overflow[usize::from(!axes.is_row)].is_scrollable();
    let min = match resolve(engine, min_property) {
        Some(min) => min,
        None if !min_property.is_auto() || is_scroller => Lu::ZERO,
        None => {
            // Mínimo automático (§4.5): lo que ocupa el contenido, o el tamaño que se pidió si es menor.
            let transferred = from_ratio.filter(|_| !is_replaced).unwrap_or_default();
            let content = limit(content(engine, true).max(transferred));
            own.or(from_ratio.filter(|_| is_replaced)).map_or(content, |wanted| content.min(wanted)).min(max)
        }
    };
    // Diga lo que diga, una tabla nunca mide menos que lo que contiene.
    let is_table = matches!(engine.tree[id].kind, BoxKind::Table(_));
    let min = if is_table { min.max(content(engine, true)) } else { min };
    let grow = if old { style.box_flex().max(0.0) } else { *style.flex_grow() };
    let shrink = if old { style.box_flex().max(0.0) } else { *style.flex_shrink() };
    let flexible = Flexible {
        base: base + main_insets,
        min: min + main_insets,
        max: if max == Lu::MAX { max } else { max + main_insets },
        insets: main_insets,
        margins: axes.main_sum(&edges.margin),
        grow,
        shrink,
    };
    Item {
        id,
        margin: edges.margin,
        auto_margin,
        flexible,
        main: flexible.hypothetical(),
        cross: Lu::ZERO,
        align,
        stretches,
        line_cross: Lu::ZERO,
        shared: None,
        baselines: Baselines::default(),
        is_definite: if wanted.is_some() { !matches!(basis, BoxSize::Keyword(_)) } else { ratio.is_some() },
        stretched: stretched.map(|cross| cross + axes.cross_sum(&insets)),
    }
}

/// El sitio de un elemento sin ninguna medida impuesta.
fn item_space(mut space: Space, stretches: bool) -> Space {
    space.shrink = !stretches;
    space
}

/// Reparte los elementos en líneas (§9.3).
fn break_lines(items: &[Item], limit: Option<Lu>, gap: Lu) -> Vec<Row> {
    let mut rows = Vec::new();
    let mut start = 0;
    let mut used = Lu::ZERO;
    for (i, item) in items.iter().enumerate() {
        let outer = item.flexible.hypothetical() + item.flexible.margins;
        if i > start && limit.is_some_and(|limit| used + gap + outer > limit) {
            rows.push(Row::new(start..i));
            (start, used) = (i, outer);
        } else {
            used = used + outer + if i > start { gap } else { Lu::ZERO };
        }
    }
    if start < items.len() {
        rows.push(Row::new(start..items.len()));
    }
    rows
}

/// El sitio de un elemento con su tamaño principal ya decidido.
fn sized_space(frame: &Frame, axes: Axes, item: &Item) -> Space {
    if axes.is_row {
        item_space(frame.child_space(), item.stretches).with_width(item.main)
    } else {
        // La altura que sale del reparto vale para los porcentajes si el contenedor tiene la suya, o si la tenía el elemento.
        item_space(frame.child_space(), false)
            .with_height(item.main, frame.percent_height.is_some() || item.is_definite)
    }
}

/// Tamaño transversal de un elemento antes de estirarlo (§9.4). `line` es el de la línea si se sabe de antemano.
fn size_across(engine: &mut Engine<'_>, frame: &Frame, axes: Axes, item: &mut Item, line: Option<Lu>) {
    let mut space = sized_space(frame, axes, item);
    if let Some(line) = line.filter(|_| item.stretches) {
        space = stretch(engine, axes, item, space, line);
    }
    let outcome = engine.measure(item.id, space);
    item.cross = axes.cross(outcome.size);
    item.baselines = outcome.baselines;
    let is_baseline = matches!(item.align.keyword, AlignKeyword::Baseline | AlignKeyword::LastBaseline);
    let (from, to) = axes.cross_ends(&item.auto_margin);
    if is_baseline && !from && !to {
        let wants_last = item.align.keyword == AlignKeyword::LastBaseline;
        let at_end = wants_last != axes.lines_reversed;
        item.shared = Some(if axes.is_row {
            // Una caja sin texto se alinea por su borde inferior.
            let own = if wants_last { outcome.baselines.last } else { outcome.baselines.first };
            let above = item.margin.top + own.unwrap_or(outcome.size.height);
            Shared { at_end, above, below: item.margin.vertical() + outcome.size.height - above }
        } else {
            // En una columna hace de línea base el borde izquierdo.
            let above = item.margin.left;
            Shared { at_end: at_end != axes.rtl, above, below: outcome.size.width + item.margin.right }
        });
    }
}

/// Impone a un elemento el tamaño transversal de su línea, dentro de sus propios límites.
fn stretch(engine: &mut Engine<'_>, axes: Axes, item: &Item, space: Space, line: Lu) -> Space {
    let edges = sizing::edges(&engine.tree[item.id], space.percent.width);
    let wanted = (line - axes.cross_sum(&item.margin)).non_negative();
    if axes.is_row {
        space.with_height(sizing::clamp_height(engine, item.id, &space, &edges, wanted), true)
    } else {
        space.with_width(sizing::clamp_width(engine, item.id, &space, &edges, wanted))
    }
}

/// Ancho de una línea: el del elemento más grande, contando con que los alineados por la línea base sobresalen a los dos lados (§9.4.8).
fn measure_row(items: &[Item], axes: Axes, row: &mut Row, single: Option<Lu>, frame: &Frame) {
    let mut largest = Lu::ZERO;
    for item in &items[row.items.clone()] {
        largest = largest.max(item.cross + axes.cross_sum(&item.margin));
        if let Some(own) = item.shared {
            let group = &mut row.groups[usize::from(own.at_end)];
            *group = Some(group.map_or((own.above, own.below), |(a, b)| (a.max(own.above), b.max(own.below))));
        }
    }
    let largest = row.groups.iter().flatten().fold(largest, |largest, (above, below)| largest.max(*above + *below));
    row.cross = match single {
        Some(cross) => cross,
        None if axes.wraps => largest,
        // La única línea respeta los límites del contenedor.
        None => largest.min(frame.max_height).max(frame.min_height),
    };
}

/// Tamaño transversal del contenedor, y el de las líneas si `align-content` las estira (§9.4.9, §9.6).
fn stack_rows(
    rows: &mut [Row],
    style: &faro_css::ComputedStyle,
    axes: Axes,
    known: Option<Lu>,
    gap: Lu,
    frame: &Frame,
) -> Lu {
    let used: Lu = rows.iter().map(|r| r.cross).sum::<Lu>() + gap * count(rows.len().saturating_sub(1));
    let cross = known.unwrap_or_else(|| if axes.is_row { frame.used_height(used) } else { frame.width });
    let free = cross - used;
    let stretches = matches!(style.align_content().keyword, AlignKeyword::Normal | AlignKeyword::Stretch);
    if axes.wraps && stretches && free > Lu::ZERO && !rows.is_empty() {
        let share = free / count(rows.len());
        for row in rows.iter_mut() {
            row.cross += share;
        }
    }
    cross
}

/// Reparte lo que sobra a lo largo de la línea (§9.5).
fn justify_line(line: &mut [Item], axes: Axes, justify: Alignment, free: Lu) -> Distribution {
    let autos: usize = line
        .iter()
        .map(|i| {
            let (a, b) = axes.main_ends(&i.auto_margin);
            usize::from(a) + usize::from(b)
        })
        .sum();
    if autos > 0 {
        // Los márgenes `auto` se lo quedan todo y `justify-content` ya no tiene nada que hacer.
        let share = free.non_negative() / count(autos);
        for item in line.iter_mut() {
            let auto = item.auto_margin;
            let sides: [(bool, &mut Lu); 2] = if axes.is_row {
                [(auto.left, &mut item.margin.left), (auto.right, &mut item.margin.right)]
            } else {
                [(auto.top, &mut item.margin.top), (auto.bottom, &mut item.margin.bottom)]
            };
            for (_, margin) in sides.into_iter().filter(|(auto, _)| *auto) {
                *margin = share;
            }
        }
        if free >= Lu::ZERO {
            return Distribution::default();
        }
    }
    align::distribute(justify, axes.main_sides(), free, line.len())
}

/// Dónde queda un elemento a lo ancho de su línea, desde el lado de `flex-start` (§9.6). Aquí se reparten los márgenes `auto` transversales.
fn place_across(axes: Axes, item: &mut Item, row: &Row) -> Lu {
    let cross = if item.stretches { item.cross.max(row.cross - axes.cross_sum(&item.margin)) } else { item.cross };
    let free = row.cross - cross - axes.cross_sum(&item.margin);
    let (from, to) = axes.cross_ends(&item.auto_margin);
    if from || to {
        let share = free.non_negative() / if from && to { 2 } else { 1 };
        let auto = item.auto_margin;
        let sides: [(bool, &mut Lu); 2] = if axes.is_row {
            [(auto.top, &mut item.margin.top), (auto.bottom, &mut item.margin.bottom)]
        } else {
            [(auto.left, &mut item.margin.left), (auto.right, &mut item.margin.right)]
        };
        for (_, margin) in sides.into_iter().filter(|(auto, _)| *auto) {
            *margin = share;
        }
        return axes.cross_ends(&item.margin).0;
    }
    let before = axes.cross_ends(&item.margin).0;
    if let Some(own) = item.shared {
        let (above, below) = row.groups[usize::from(own.at_end)].unwrap_or_default();
        // La línea base se mide desde arriba, o desde la izquierda, también con las líneas del revés.
        let margin = if axes.is_row { item.margin.top } else { item.margin.left };
        let top = if own.at_end { row.cross - below - own.above } else { above - own.above } + margin;
        return if axes.cross_reversed { row.cross - top - item.cross } else { top };
    }
    before + align::place(item.align, axes.cross_sides(), free).unwrap_or(Lu::ZERO)
}

/// Maqueta de verdad un elemento y lo pone en su sitio. `at` es su esquina en los ejes del contenedor.
fn finish_item(
    engine: &mut Engine<'_>,
    frame: &Frame,
    axes: Axes,
    item: &mut Item,
    at: Point<Lu>,
    (main_size, cross_size): (Lu, Lu),
) {
    let mut space = sized_space(frame, axes, item);
    if !axes.is_row {
        // En una columna de varias líneas cada elemento puede llegar a ser tan ancho como la suya.
        space.width = item.line_cross;
    }
    if item.stretches {
        space = stretch(engine, axes, item, space, item.line_cross);
    }
    let outcome = engine.layout(item.id, space);
    item.baselines = outcome.baselines;
    let size = outcome.size;
    let main = if axes.main_reversed { main_size - at.x - axes.main(size) } else { at.x };
    let cross = if axes.cross_reversed { cross_size - at.y - axes.cross(size) } else { at.y };
    let corner = if axes.is_row { Point::new(main, cross) } else { Point::new(cross, main) };
    engine.tree[item.id].margin = item.margin;
    engine.place(item.id, corner + frame.content_origin(), frame.percent());
}

/// Líneas base del contenedor (§8.5): la que comparten los elementos de su primera línea o, si no la comparte ninguno, la del primero. Primero es el
/// de más arriba, vayan como vayan las líneas y la columna.
fn baselines(engine: &Engine<'_>, axes: Axes, rows: &[Row], items: &[Item], tops: &[Lu]) -> Baselines {
    let find = |wants_last: bool| {
        let r = if wants_last != axes.lines_reversed { rows.len().checked_sub(1)? } else { 0 };
        let row = rows.get(r)?;
        if let Some(shared) = row.baseline(wants_last).filter(|_| axes.is_row) {
            return Some(tops[r] + shared);
        }
        let line = &items[row.items.clone()];
        let is_reversed = axes.main_reversed != (axes.is_row && axes.rtl);
        let item = if wants_last != is_reversed { line.last() } else { line.first() }?;
        let own = if wants_last { item.baselines.last } else { item.baselines.first };
        let rect = engine.tree.resting_rect(item.id);
        Some(rect.y + own.unwrap_or(rect.height))
    };
    Baselines { first: find(false), last: find(true) }
}

/// Lo que está fuera del flujo se coloca, si no dice dónde, como si fuera el único elemento (§4.1).
fn note_static_positions(
    engine: &mut Engine<'_>,
    frame: &Frame,
    axes: Axes,
    justify: Alignment,
    (main_size, cross_size): (Lu, Lu),
) {
    let size = if axes.is_row { Size::new(main_size, cross_size) } else { Size::new(cross_size, main_size) };
    let area = Rect::from_parts(frame.content_origin(), size);
    for i in 0..engine.tree[frame.id].children().len() {
        let child = engine.tree[frame.id].children()[i];
        if !engine.tree[child].is_out_of_flow() {
            continue;
        }
        let (align, _) = alignment(&engine.tree[frame.id], engine.tree.base_style(child), axes, &Sides::all(false));
        let physical = |edge: Edge, reversed: bool| if reversed { opposite(edge) } else { edge };
        // Los repartos valen aquí lo que su alternativa: `space-between` es el principio, y los otros dos, el centro.
        let main = match justify.keyword {
            AlignKeyword::SpaceAround | AlignKeyword::SpaceEvenly => Edge::Center,
            keyword => axes.main_sides().edge(keyword).unwrap_or(Edge::Start),
        };
        let main = physical(main, axes.main_reversed);
        // Los que se alinearían por la línea base van arriba aunque las líneas vayan del revés.
        let start = if !axes.is_row && axes.rtl { Edge::End } else { Edge::Start };
        let cross = match align.keyword {
            AlignKeyword::LastBaseline => opposite(start),
            AlignKeyword::Baseline => start,
            keyword => physical(axes.cross_sides().edge(keyword).unwrap_or(Edge::Start), axes.cross_reversed),
        };
        let (x, y) = if axes.is_row { (main, cross) } else { (cross, main) };
        engine.set_static_position(child, StaticPosition { area, x, y, containing: None });
    }
}

/// Anchos de la caja de contenido (§9.9). `height` es su alto, si se conoce: con proporción, el ancho de los elementos sale de él.
pub(crate) fn intrinsic(engine: &mut Engine<'_>, id: BoxId, height: Option<Lu>) -> MinMax {
    let axes = Axes::new(&engine.tree[id]);
    let style = engine.tree[id].style.clone();
    let old = is_old_box(&engine.tree[id]);
    let length = |gap: &NormalOr<LengthOrPercentage>, base: Option<Lu>| {
        gap.value().filter(|_| !old).map_or(Lu::ZERO, |g| sizing::length(g, base).non_negative())
    };
    let gap = length(style.column_gap(), None);
    let children = in_order(engine, id);
    let mut out = MinMax::default();

    if !axes.is_row {
        let widths: Vec<MinMax> = children.iter().map(|child| engine.contribution(*child, height, None)).collect();
        out = widths.iter().fold(out, |all, own| all.stack(*own));
        let limit = height.unwrap_or_else(|| sizing::max_height(&engine.tree[id]));
        if axes.wraps && limit < Lu::MAX {
            // Varias columnas, una al lado de otra: cada una es tan ancha como su elemento más ancho.
            let space = Space::new(out.max, Size::new(None, height));
            let items: Vec<Item> =
                children.iter().map(|child| measure_item(engine, id, space, axes, *child, None)).collect();
            let rows = break_lines(&items, Some(limit), length(style.row_gap(), height));
            let widest = |row: &Row| widths[row.items.clone()].iter().map(|w| w.max).max().unwrap_or_default();
            out.max = rows.iter().map(widest).sum::<Lu>() + gap * count(rows.len().saturating_sub(1));
        }
    } else {
        let space = Space::new(Lu::MAX, Size::new(None, height));
        for (i, child) in children.into_iter().enumerate() {
            let item = measure_item(engine, id, space, axes, child, height);
            let flexible = &item.flexible;
            let margins = flexible.margins;
            let own = engine.contribution(child, height, item.stretched) + -margins;
            // Lo que un elemento no puede crecer o encoger no cuenta: se queda con el tamaño del que parte.
            let settle = |wanted: Lu| {
                let is_stuck = if wanted > flexible.base { flexible.grow == 0.0 } else { flexible.shrink == 0.0 };
                if is_stuck { flexible.hypothetical() } else { wanted }
            };
            // Si parte de lo que ocupa su contenido, en el ancho mínimo parte de lo mínimo que ocupa.
            let min = if item.is_definite { settle(own.min) } else { own.min };
            let before = if i > 0 { gap } else { Lu::ZERO };
            out.max = out.max + before + settle(own.max) + margins;
            // Si puede haber varias líneas, lo mínimo es que quepa el elemento más ancho.
            out.min = if axes.wraps { out.min.max(own.min + margins) } else { out.min + before + min + margins };
        }
    }
    MinMax { min: out.min.non_negative(), max: out.max.max(out.min).non_negative() }
}

#[cfg(test)]
mod tests {
    use faro_css::values::FlexDirection;

    use super::*;

    fn axes(direction: FlexDirection, wrap: FlexWrap, rtl: bool) -> Axes {
        let is_row = !direction.is_column();
        Axes {
            is_row,
            main_reversed: direction.is_reverse() != (is_row && rtl),
            cross_reversed: (wrap == FlexWrap::WrapReverse) != (!is_row && rtl),
            lines_reversed: wrap == FlexWrap::WrapReverse,
            wraps: wrap != FlexWrap::Nowrap,
            rtl,
        }
    }

    #[test]
    fn start_no_se_invierte_con_row_reverse_y_flex_start_si() {
        let reverse = axes(FlexDirection::RowReverse, FlexWrap::Nowrap, false).main_sides();
        assert_eq!(reverse.edge(AlignKeyword::FlexStart), Some(Edge::Start));
        assert_eq!(reverse.edge(AlignKeyword::Start), Some(Edge::End));
        assert_eq!(reverse.edge(AlignKeyword::Left), Some(Edge::End));
        let rtl = axes(FlexDirection::Row, FlexWrap::Nowrap, true).main_sides();
        assert_eq!(rtl.edge(AlignKeyword::Start), Some(Edge::Start));
        assert_eq!(rtl.edge(AlignKeyword::Left), Some(Edge::End));
        let both = axes(FlexDirection::RowReverse, FlexWrap::Nowrap, true).main_sides();
        assert_eq!(both.edge(AlignKeyword::Start), Some(Edge::End));
        assert_eq!(both.edge(AlignKeyword::Left), Some(Edge::Start));
    }

    #[test]
    fn en_columna_el_texto_de_derecha_a_izquierda_invierte_el_eje_transversal() {
        let column = axes(FlexDirection::Column, FlexWrap::Nowrap, true);
        assert!(column.cross_reversed && !column.main_reversed);
        assert_eq!(column.cross_sides().edge(AlignKeyword::Start), Some(Edge::Start));
        let reversed = axes(FlexDirection::Column, FlexWrap::WrapReverse, true);
        assert!(!reversed.cross_reversed);
        assert_eq!(reversed.cross_sides().edge(AlignKeyword::Start), Some(Edge::End));
    }
}
