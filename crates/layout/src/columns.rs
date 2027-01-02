//! Reparto en columnas (CSS Multi-column 1).
//!
//! El contenido se coloca una sola vez, como si fuera una columna muy alta, y después se decide por dónde cortarla. Cortar no mueve nada:
//! quien pinta y quien pregunta por la geometría llevan cada trozo a su sitio con [`ColumnSlice`]. Así, probar alturas hasta que las columnas
//! queden igualadas no cuesta volver a maquetar.
//!
//! Un elemento con `column-span: all` que sea hijo directo del contenedor interrumpe las columnas: lo de antes y lo de después se reparten por
//! separado, y él ocupa todo el ancho.

use std::ops::Range;

use faro_base::{Lu, Point, Rect};
use faro_css::values::{
    AutoOr, BorderStyle, BreakBetween, BreakInside, ColumnFill, ColumnSpan, Contain, Direction, NormalOr,
};

use crate::block::{self, Margin};
use crate::engine::{Baselines, Engine, Filled, Frame, MinMax, Space};
use crate::floats::Band;
use crate::sizing;
use crate::tree::{BoxId, BoxKind, ColumnSlice, Columns, LayoutBox, LayoutTree, Line};
use crate::trim::Trim;

/// Su contenido va en columnas.
pub(crate) fn is_multicol(b: &LayoutBox) -> bool {
    matches!(b.kind, BoxKind::Block)
        && b.auto_size.width.is_none()
        && !(b.style.column_count().is_keyword() && b.style.column_width().is_keyword())
}

/// Cuántas columnas, de qué ancho y con cuánto hueco (CSS Multi-column 1 §3.4).
#[derive(Clone, Copy, PartialEq, Debug)]
struct Grid {
    count: i32,
    width: Lu,
    gap: Lu,
    available: Lu,
}

impl Grid {
    fn new(b: &LayoutBox, available: Lu) -> Grid {
        let s = &*b.style;
        let gap = gap(b, Some(available));
        let wanted = match s.column_count() {
            AutoOr::Auto => None,
            AutoOr::Value(count) => Some((*count).max(1)),
        };
        let count = match s.column_width() {
            AutoOr::Auto => wanted.unwrap_or(1),
            AutoOr::Value(width) => {
                let each = Lu::from_f32(width.0).max(Lu::px(1)) + gap;
                let fit = ((available + gap).raw() / each.raw().max(1)).max(1);
                wanted.map_or(fit, |wanted| wanted.min(fit))
            }
        };
        Grid { count, width: ((available + gap) / count - gap).non_negative(), gap, available }
    }

    /// Donde empieza una columna, desde el lado por el que se lee. El resto de la división se reparte redondeando cada posición.
    fn x(&self, i: i32) -> Lu {
        if self.width == Lu::ZERO {
            return self.gap * i;
        }
        let total = i64::from((self.available + self.gap).raw()) * i64::from(i);
        let count = i64::from(self.count);
        Lu::from_raw(i32::try_from((2 * total + count).div_euclid(2 * count)).unwrap_or(i32::MAX))
    }
}

fn gap(b: &LayoutBox, percent: Option<Lu>) -> Lu {
    match b.style.column_gap() {
        NormalOr::Normal => Lu::from_f32(b.style.font_size().px),
        NormalOr::Value(gap) => sizing::length(gap, percent).non_negative(),
    }
}

/// Anchos de la caja de contenido.
pub(crate) fn intrinsic(engine: &mut Engine<'_>, id: BoxId) -> MinMax {
    let mut widths = engine.flow_intrinsic(id, None);
    let b = &engine.tree[id];
    if let AutoOr::Value(width) = b.style.column_width() {
        widths.min = widths.min.max(Lu::from_f32(width.0));
        widths.max = widths.max.max(widths.min);
    }
    let count = b.style.column_count().value().map_or(1, |count| (*count).max(1));
    let gaps = gap(b, None) * (count - 1);
    MinMax { min: widths.min * count + gaps, max: widths.max * count + gaps }
}

/// Coloca el contenido.
pub(crate) fn layout(engine: &mut Engine<'_>, frame: &Frame) -> Filled {
    let grid = Grid::new(&engine.tree[frame.id], frame.width);
    let children = engine.tree[frame.id].children().to_vec();
    let spans = |engine: &Engine<'_>, id: BoxId| {
        let b = &engine.tree[id];
        *b.style.column_span() == ColumnSpan::All && !b.inline_level && !b.is_out_of_flow() && b.float.is_none()
    };
    let origin = frame.content_origin();
    let mut row =
        Row { grid, columns: Columns::default(), y: origin.y, flow: origin.y, baselines: Baselines::default() };
    let mut pending = Margin::default();
    let mut from = 0;
    while from < children.len() {
        if spans(engine, children[from]) {
            pending = row.span(engine, frame, children[from], pending);
            from += 1;
            continue;
        }
        let len = children[from..].iter().position(|c| spans(engine, *c)).unwrap_or(children.len() - from);
        row.y += pending.total();
        pending = Margin::default();
        row.fill(engine, frame, from..from + len, from + len < children.len());
        from += len;
    }
    row.y += pending.total();
    let mut filled = Filled { height: (row.y - origin.y).non_negative(), baselines: row.baselines };
    let shift = block::content_shift(&engine.tree[frame.id], frame, filled.height);
    if shift != Lu::ZERO {
        // Se mueven las columnas, y no lo que llevan dentro.
        row.columns.slices.iter_mut().for_each(|slice| slice.shift.y += shift);
        row.columns.rules.iter_mut().for_each(|rule| rule.y += shift);
        for id in children {
            if spans(engine, id) {
                engine.tree[id].rect.y += shift;
            }
        }
        filled.baselines = filled.baselines.shifted(shift);
    }
    engine.tree[frame.id].columns = Some(Box::new(row.columns));
    filled
}

/// Por dónde se va: las filas de columnas y lo que las interrumpe, de arriba abajo.
struct Row {
    grid: Grid,
    columns: Columns,
    /// Donde empieza lo siguiente, en la caja.
    y: Lu,
    /// Lo mismo, en la columna continua.
    flow: Lu,
    baselines: Baselines,
}

impl Row {
    /// Un elemento que ocupa todo el ancho. Devuelve el margen que queda debajo, que se junta con el de otro que venga justo después.
    fn span(&mut self, engine: &mut Engine<'_>, frame: &Frame, id: BoxId, before: Margin) -> Margin {
        let origin = frame.content_origin();
        let space = Space::new(frame.width, frame.percent());
        let outcome = engine.layout(id, space);
        let mut edges = sizing::edges(&engine.tree[id], Some(frame.width));
        let within = Band { left: origin.x, right: origin.x + frame.width };
        let left = block::align(&engine.tree[frame.id], &engine.tree[id], &mut edges, within, outcome.size.width);
        let top = self.y + before.with(engine.margin_above(id, edges.margin.top)).total();
        engine.tree[id].margin = edges.margin;
        engine.place(id, Point::new(left, top), frame.percent());
        self.y = top + outcome.size.height;
        self.baselines.extend(outcome.baselines.shifted(top));
        engine.margin_below(id, edges.margin.bottom)
    }

    /// Una fila de columnas con unos cuantos hijos seguidos. Si detrás viene algo que ocupa todo el ancho, se igualan siempre.
    fn fill(&mut self, engine: &mut Engine<'_>, frame: &Frame, run: Range<usize>, is_interrupted: bool) {
        let origin = frame.content_origin();
        let Grid { count, width, .. } = self.grid;
        let mut inner = Frame { width, height: None, min_height: Lu::ZERO, max_height: Lu::MAX, ..*frame };
        inner.edges.padding.top += self.flow - origin.y;
        // Los cortes dependen de dónde está todo lo de dentro, y no solo de lo que mide.
        let filled = engine.settled(|engine| block::layout_run(engine, &inner, run.clone()));
        let (start, end) = (self.flow, self.flow + filled.height);

        let breaks = Breaks::collect(&engine.tree, frame.id, run, start);
        let limit = frame.height.or((frame.max_height < Lu::MAX).then_some(frame.max_height));
        let room = limit.map(|height| (origin.y + height - self.y).non_negative());
        let is_balanced = is_interrupted || *engine.tree[frame.id].style.column_fill() == ColumnFill::Balance;
        let height = match room {
            // Una columna de altura cero no llegaría nunca al final.
            Some(room) if frame.height.is_some() && !is_balanced => room.max(Lu::px(1)),
            room => {
                // Sin igualarlas y sin una altura, todo cabe en la primera, salvo que se le mande cortar.
                let wanted = if is_balanced {
                    breaks.balance(start, end, count)
                } else {
                    breaks.guess(start, end.max(breaks.bottom), 0).0
                };
                room.map_or(wanted, |room| wanted.min(room.max(Lu::px(1))))
            }
        };

        let rtl = *engine.tree[frame.id].style.direction() == Direction::Rtl;
        let mut from = Some(start);
        let mut i = 0;
        while let Some(at) = from {
            let cut = breaks.next(at, height);
            let content_end = cut.as_ref().map_or(end, |cut| cut.end);
            let x = if rtl { frame.width - width - self.grid.x(i) } else { self.grid.x(i) };
            self.columns.slices.push(ColumnSlice {
                flow: Rect::from_edges(origin.x, at, origin.x + width, content_end),
                shift: Point::new(x, self.y - at),
                height,
            });
            from = cut.map(|cut| cut.next);
            i += 1;
        }
        self.add_rules(engine, frame, i, height, rtl);

        let last = self.columns.slices.len() - i as usize;
        let shown = |y: Lu, slices: &[ColumnSlice]| {
            let slice = slices.iter().find(|s| y < s.flow.bottom()).or(slices.last());
            slice.map_or(y, |s| y + s.shift.y)
        };
        let slices = &self.columns.slices[last..];
        self.baselines.extend(Baselines {
            first: filled.baselines.first.map(|y| shown(y, slices)),
            last: filled.baselines.last.map(|y| shown(y, slices)),
        });
        self.y += height;
        // Un hueco mínimo, para que lo que acaba en una fila no se confunda con lo que empieza en la siguiente.
        self.flow = end + Lu::from_raw(1);
    }

    /// Las rayas van en medio de los huecos que tienen contenido a los dos lados.
    fn add_rules(&mut self, engine: &Engine<'_>, frame: &Frame, used: i32, height: Lu, rtl: bool) {
        let s = &*engine.tree[frame.id].style;
        if matches!(s.column_rule_style(), BorderStyle::None | BorderStyle::Hidden) {
            return;
        }
        let thickness = Lu::from_f32(s.column_rule_width().0);
        for i in 1..used {
            let middle = self.grid.x(i) - self.grid.gap / 2;
            let x = if rtl { frame.width - middle } else { middle };
            let left = frame.content_origin().x + x - thickness / 2;
            self.columns.rules.push(Rect::new(left, self.y, thickness, height));
        }
    }
}

/// Por dónde se puede cortar la columna continua.
#[derive(Default, Debug)]
struct Breaks {
    /// Lo que no se puede partir: líneas, imágenes, cajas con barra…
    hard: Vec<(Lu, Lu)>,
    /// Lo que es mejor no partir: lo anterior y lo que pide `break-inside: avoid`.
    soft: Vec<(Lu, Lu)>,
    paragraphs: Vec<Paragraph>,
    /// Hasta dónde llega el que más de los párrafos que hay hasta cada uno.
    ends: Vec<Lu>,
    /// Huecos que solo son márgenes: si se corta en uno, desaparece.
    gaps: Vec<(Lu, Lu)>,
    /// Cortes obligatorios: donde acaba lo de antes y donde empieza lo de después, con su margen.
    forced: Vec<(Lu, Lu)>,
    /// Donde acaba lo último, sin su margen. Ese margen no hace falta que quepa.
    bottom: Lu,
    /// Lo primero, si es un bloque vacío que empieza por un margen: dónde empieza y dónde acaba.
    lead: Option<(Lu, Lu)>,
}

/// Unas líneas seguidas.
#[derive(Debug)]
struct Paragraph {
    /// Principio de cada línea.
    tops: Vec<Lu>,
    bottom: Lu,
    /// Líneas que tienen que quedar juntas antes y después de un corte.
    orphans: usize,
    widows: usize,
}

/// El final de una columna.
#[derive(Clone, Copy, PartialEq, Debug)]
struct Cut {
    /// Donde acaba lo que contiene.
    end: Lu,
    /// Donde empieza la siguiente.
    next: Lu,
    /// Ha partido algo que era mejor no partir.
    is_bad: bool,
    /// Lo que tendría que crecer la columna para que cupiera algo más. `None` si el corte es obligatorio.
    shortage: Option<Lu>,
}

impl Breaks {
    fn collect(tree: &LayoutTree, container: BoxId, run: Range<usize>, top: Lu) -> Breaks {
        let mut out = Breaks { bottom: top, ..Breaks::default() };
        if tree.has_inline_content(container) {
            out.add_lines(&tree[container], Lu::ZERO, (Lu::MIN, Lu::MAX));
        }
        out.add_children(tree, &tree[container].children()[run], Lu::ZERO, top, true);
        out.finish()
    }

    fn finish(mut self) -> Breaks {
        self.soft.extend_from_slice(&self.hard);
        self.hard = merged(self.hard);
        self.soft = merged(self.soft);
        self.paragraphs.sort_by_key(|p| p.tops.first().copied());
        let mut end = Lu::MIN;
        self.ends.clear();
        self.ends.extend(self.paragraphs.iter().map(|p| {
            end = end.max(p.bottom);
            end
        }));
        self.gaps.sort();
        self.forced.sort();
        self
    }

    /// Los bloques de `children`, que se miden desde `dy`. `top` es donde empieza su contenedor, que puede ser la propia columna continua.
    fn add_children(&mut self, tree: &LayoutTree, children: &[BoxId], dy: Lu, top: Lu, is_flow: bool) {
        let mut previous: Option<(BoxId, Lu)> = None;
        for &id in children {
            let b = &tree[id];
            if b.is_fragmented() || b.inline_level || b.is_out_of_flow() || b.is_apart() {
                continue;
            }
            let own = b.rect.translate(Point::new(Lu::ZERO, dy));
            self.bottom = self.bottom.max(own.bottom());
            self.add_box(tree, id, own);
            if b.float.is_some() {
                continue;
            }
            let above = previous.map_or(top, |(_, bottom)| bottom);
            if above < own.y {
                self.gaps.push((above, own.y));
                if previous.is_none() {
                    // El margen de lo primero no se puede quedar solo. En lo alto de una columna, ni siquiera a las malas.
                    let start = own.y + own.height.min(Lu::from_raw(1));
                    let list = if is_flow { &mut self.hard } else { &mut self.soft };
                    list.push((above, start));
                    self.lead = (is_flow && is_empty(tree, b)).then(|| (own.y, own.bottom()));
                }
            }
            let after = previous.map_or(BreakBetween::Auto, |(p, _)| *tree[p].style.break_after());
            let before = *b.style.break_before();
            if previous.is_some() && (is_forced(before) || is_forced(after)) {
                self.forced.push((above, (own.y - b.margin.top.non_negative()).max(above)));
            } else if previous.is_some() && (is_avoided(before) || is_avoided(after)) {
                // Se pega a lo de antes: para separarlos habría que cortar una tira que los une.
                self.soft.push((above - Lu::from_raw(1), own.y + Lu::from_raw(1)));
            }
            previous = Some((id, own.bottom()));
        }
    }

    fn add_box(&mut self, tree: &LayoutTree, id: BoxId, own: Rect<Lu>) {
        let b = &tree[id];
        let whole = (own.y, own.bottom());
        let is_monolithic = matches!(b.kind, BoxKind::Replaced(_) | BoxKind::Marker(_))
            || b.is_scroll_container()
            || b.auto_size.height.is_some()
            || b.columns.is_some()
            || b.style.contain().contains(Contain::SIZE);
        if is_monolithic {
            self.hard.push(whole);
            return;
        }
        if matches!(b.style.break_inside(), BreakInside::Avoid | BreakInside::AvoidColumn)
            || matches!(b.kind, BoxKind::TableRow)
            || tree[id].parent().is_some_and(|p| matches!(tree[p].kind, BoxKind::Flex | BoxKind::Grid))
        {
            self.soft.push(whole);
        }
        // Un corte entre el borde de arriba y lo primero que hay dentro dejaría el borde solo. Si no hay nada dentro, da igual.
        let insets = b.border + b.padding;
        let step = if is_empty(tree, b) && own.height > insets.vertical() { Lu::ZERO } else { Lu::from_raw(1) };
        let (top, bottom) = (own.y + insets.top, own.bottom() - insets.bottom);
        self.hard.extend([(own.y, top), (bottom, own.bottom())]);
        if insets.top > Lu::ZERO {
            self.soft.push((own.y, top + step));
        }
        if insets.bottom > Lu::ZERO {
            self.soft.push((bottom - step, own.bottom()));
        }
        // Lo que se ha recortado encima de la primera línea y debajo de la última no ocupa sitio.
        let trim = Trim::of_style(&b.style);
        let low = if trim.start || b.trimmed.start { top } else { Lu::MIN };
        let high = if trim.end || b.trimmed.end { bottom } else { Lu::MAX };
        self.add_lines(b, own.y, (low, high));
        self.add_children(tree, b.children(), own.y, top, false);
    }

    /// Las líneas de una caja, que se miden desde `dy`. Lo que se sale de `low` y `high` no cuenta.
    fn add_lines(&mut self, b: &LayoutBox, dy: Lu, (low, high): (Lu, Lu)) {
        let Some(last) = b.lines.last() else { return };
        let bottom = (last.rect.bottom() + dy).min(high);
        let whole = |line: &Line| ((line.rect.y + dy).max(low), (line.rect.bottom() + dy).min(high));
        self.hard.extend(b.lines.iter().map(whole));
        let least = |n: i32| usize::try_from(n).unwrap_or(1);
        self.paragraphs.push(Paragraph {
            tops: b.lines.iter().map(|line| whole(line).0).collect(),
            bottom,
            orphans: least(*b.style.orphans()),
            widows: least(*b.style.widows()),
        });
        self.bottom = self.bottom.max(bottom);
    }

    /// Hasta dónde llega una columna que empieza en `from` y mide `height`. `None` si cabe todo lo que queda.
    fn next(&self, from: Lu, height: Lu) -> Option<Cut> {
        let limit = from + height;
        let forced = self.forced.get(self.forced.partition_point(|(before, _)| *before <= from));
        if let Some(&(end, next)) = forced.filter(|(before, _)| *before <= limit) {
            return Some(Cut { end, next, is_bad: false, shortage: None });
        }
        if self.bottom <= limit {
            return None;
        }
        let i = self.hard.partition_point(|(_, bottom)| *bottom <= limit);
        let shortage = Some(self.hard.get(i).map_or(self.bottom, |(_, bottom)| *bottom) - limit);
        let settle = |strict: bool| {
            let cut = self.settle(from, limit, strict).and_then(|at| self.trimmed(at, from));
            cut.map(|cut| (cut, !strict))
        };
        let (cut, is_bad) = settle(true)
            .or_else(|| settle(false))
            .or_else(|| {
                let at = around(&self.hard, limit).map_or(limit, |(top, _)| top);
                (at > from).then(|| self.trimmed(at, from)).flatten().map(|cut| (cut, true))
            })
            .or_else(|| {
                // No hay por dónde: lo que no se puede partir se sale por debajo de la columna.
                let (_, bottom) = around(&self.hard, from + Lu::from_raw(1))?;
                self.trimmed(bottom, from).map(|cut| (cut, true))
            })?;
        // Detrás de un margen puede quedar aún un bloque sin altura.
        Some(Cut { end: cut.0, next: cut.1, is_bad, shortage })
            .filter(|cut| cut.next < self.bottom || cut.end < cut.next)
    }

    /// El último corte bueno que no pasa de `at`, si hay alguno por debajo de `from`. Si no es `strict` puede dejar menos líneas juntas de
    /// las que se piden.
    fn settle(&self, from: Lu, mut at: Lu, strict: bool) -> Option<Lu> {
        loop {
            let before = at;
            if let Some((top, _)) = around(&self.soft, at) {
                at = top;
            }
            // Si varios párrafos van uno al lado de otro, el corte tiene que ser bueno para todos.
            let mut i = if strict { 0 } else { self.paragraphs.len() };
            loop {
                // Los que acaban antes no pintan nada, y puede haber miles.
                i = i.max(self.ends.partition_point(|end| *end <= at));
                let Some(p) = self.paragraphs.get(i).filter(|p| p.tops.first().is_none_or(|top| *top < at)) else {
                    break;
                };
                if p.contains(at) {
                    at = p.keep_together(from, at);
                }
                i += 1;
            }
            if at <= from {
                return None;
            }
            if at == before {
                return Some(at);
            }
        }
    }

    /// Un corte, saltándose el hueco de márgenes en el que caiga.
    fn trimmed(&self, at: Lu, from: Lu) -> Option<(Lu, Lu)> {
        let i = self.gaps.partition_point(|(_, bottom)| *bottom < at);
        match self.gaps.get(i) {
            Some(&(top, bottom)) if top <= at && (top > from || at < bottom) => (top > from).then_some((top, bottom)),
            _ => Some((at, at)),
        }
    }

    /// La menor altura con la que todo cabe en `count` columnas sin partir nada que no se deba.
    ///
    /// Se empieza por la que saldría si se pudiera cortar por cualquier sitio, y se crece lo justo para que entre algo más en alguna.
    fn balance(&self, start: Lu, end: Lu, count: i32) -> Lu {
        /// Con esto sobra: la primera altura ya se acerca mucho.
        const MAX_TRIES: usize = 400;
        // Lo que se sale de un bloque con altura también tiene que caber.
        let end = end.max(self.bottom);
        let total = end - start;
        // Lo que sube por un margen negativo no necesita toda su altura.
        let tallest = self.hard.iter().map(|(top, bottom)| *bottom - *top).max().unwrap_or(Lu::ZERO).min(total);
        let (guess, count) = self.guess(start, end, count);
        let mut height = guess.max(tallest);
        if let Some((_, bottom)) = self.lead.filter(|(top, _)| start + guess < *top) {
            height = height.max(bottom - start);
        }
        for _ in 0..MAX_TRIES {
            let (mut from, mut used, mut is_bad, mut shortage) = (start, 1, false, None);
            while let Some(cut) = self.next(from, height) {
                (from, used) = (cut.next, used + 1);
                is_bad |= cut.is_bad;
                shortage = shortage.into_iter().chain(cut.shortage).min();
                if used > count && is_bad {
                    break;
                }
            }
            if used <= count && !is_bad {
                return height;
            }
            match shortage {
                Some(more) if height < total => height += more.max(Lu::from_raw(1)),
                _ => break,
            }
        }
        total.max(tallest)
    }

    /// Reparte las columnas entre los tramos que hay de un corte obligatorio a otro, y da la altura que les tocaría y cuántas salen.
    fn guess(&self, start: Lu, end: Lu, count: i32) -> (Lu, i32) {
        let mut runs: Vec<Lu> = Vec::new();
        let mut from = start;
        for &(before, after) in &self.forced {
            runs.push(before - from);
            from = after;
        }
        runs.push(end - from);
        // La menor altura con la que no salen más de las que hay. Repartirlas una a una no acabaría nunca con `column-count: 1000000000`.
        let used = i32::try_from(runs.len()).unwrap_or(i32::MAX).max(count);
        let columns = |height: i64| -> i64 {
            runs.iter().map(|run| (i64::from(run.raw()) + height - 1).div_euclid(height).max(1)).sum()
        };
        let (mut low, mut high) = (0, i64::from(runs.iter().copied().max().unwrap_or(Lu::ZERO).raw().max(0)));
        while low + 1 < high {
            let middle = (low + high) / 2;
            if columns(middle) <= i64::from(used) {
                high = middle;
            } else {
                low = middle;
            }
        }
        (Lu::from_raw(i32::try_from(high).unwrap_or(i32::MAX)), used)
    }
}

impl Paragraph {
    /// Un corte ahí lo partiría.
    fn contains(&self, at: Lu) -> bool {
        self.tops.first().is_some_and(|top| *top < at) && at < self.bottom
    }

    /// El último corte hasta `at` que respeta `orphans` y `widows`. Si no hay ninguno, delante de la primera línea.
    ///
    /// Un trozo que no es el primero tiene un corte a cada lado, y se le piden las dos cosas. Las viudas solo cuentan mientras queden huérfanas
    /// suficientes.
    fn keep_together(&self, from: Lu, at: Lu) -> Lu {
        let first = self.tops.partition_point(|top| *top < from);
        let next = self.tops.partition_point(|top| *top < at).max(first);
        let (before, after) = (next - first, self.tops.len() - next);
        let least = if first == 0 { self.orphans } else { self.orphans.max(self.widows) };
        let lines = match () {
            () if after == 0 => return at,
            () if before < least => 0,
            () if after < self.widows => (before + after).saturating_sub(self.widows).max(self.orphans),
            () => before,
        };
        self.tops[first + lines]
    }
}

/// No tiene nada dentro que se pueda separar.
fn is_empty(tree: &LayoutTree, b: &LayoutBox) -> bool {
    b.lines.is_empty() && b.children().iter().all(|c| tree[*c].is_out_of_flow())
}

fn is_forced(value: BreakBetween) -> bool {
    matches!(value, BreakBetween::Column)
}

fn is_avoided(value: BreakBetween) -> bool {
    matches!(value, BreakBetween::Avoid | BreakBetween::AvoidColumn)
}

/// Intervalos ordenados y separados. Los que solo se tocan siguen siendo dos: entre ellos se puede cortar.
fn merged(mut list: Vec<(Lu, Lu)>) -> Vec<(Lu, Lu)> {
    list.sort();
    let mut out: Vec<(Lu, Lu)> = Vec::with_capacity(list.len());
    for (top, bottom) in list {
        match out.last_mut() {
            Some(last) if top < last.1 => last.1 = last.1.max(bottom),
            _ if top < bottom => out.push((top, bottom)),
            _ => {}
        }
    }
    out
}

/// El intervalo que tiene ese punto dentro, sin contar los extremos.
fn around(list: &[(Lu, Lu)], at: Lu) -> Option<(Lu, Lu)> {
    let i = list.partition_point(|(_, bottom)| *bottom <= at);
    list.get(i).copied().filter(|(top, _)| *top < at)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn px(list: &[(i32, i32)]) -> Vec<(Lu, Lu)> {
        list.iter().map(|(a, b)| (Lu::px(*a), Lu::px(*b))).collect()
    }

    fn breaks(hard: &[(i32, i32)], gaps: &[(i32, i32)]) -> Breaks {
        let bottom = hard.last().map_or(Lu::ZERO, |last| Lu::px(last.1));
        Breaks { hard: px(hard), gaps: px(gaps), bottom, ..Breaks::default() }.finish()
    }

    /// Un párrafo de líneas de veinte píxeles.
    fn paragraph(lines: i32, orphans: usize, widows: usize) -> Breaks {
        let mut out = breaks(&(0..lines).map(|i| (i * 20, i * 20 + 20)).collect::<Vec<_>>(), &[]);
        let tops = (0..lines).map(|i| Lu::px(i * 20)).collect();
        out.paragraphs.push(Paragraph { tops, bottom: Lu::px(lines * 20), orphans, widows });
        out
    }

    /// Los cortes con columnas de `height`: donde acaba cada una y donde empieza la siguiente.
    fn cuts(breaks: &Breaks, height: i32) -> Vec<(i32, i32)> {
        let mut out = Vec::new();
        let mut from = Lu::ZERO;
        while let Some(cut) = breaks.next(from, Lu::px(height)) {
            out.push((cut.end.round(), cut.next.round()));
            from = cut.next;
        }
        out
    }

    #[test]
    fn no_se_parten_las_lineas() {
        let lines = breaks(&[(0, 20), (20, 40), (40, 60), (60, 80)], &[]);
        assert_eq!(cuts(&lines, 50), [(40, 40)]);
        assert_eq!(cuts(&lines, 40), [(40, 40)]);
        assert_eq!(cuts(&lines, 39), [(20, 20), (40, 40), (60, 60)]);
        assert_eq!(cuts(&lines, 5), [(20, 20), (40, 40), (60, 60)], "una línea que no cabe se sale");
    }

    #[test]
    fn los_margenes_desaparecen_en_un_corte() {
        let blocks = breaks(&[(0, 20), (30, 50)], &[(20, 30)]);
        assert_eq!(cuts(&blocks, 25), [(20, 30)]);
        assert_eq!(cuts(&blocks, 20), [(20, 30)]);
        assert_eq!(cuts(&blocks, 50), []);
    }

    /// Todos comprobados con Chromium: líneas por columna y altura de la fila.
    #[test]
    fn viudas_y_huerfanas_como_en_chromium() {
        let run = |lines, count, orphans, widows| {
            let p = paragraph(lines, orphans, widows);
            let end = Lu::px(lines * 20);
            let height = p.balance(Lu::ZERO, end, count);
            let mut from = 0;
            let mut out = Vec::new();
            for (before, next) in cuts(&p, height.round()).into_iter().chain([(lines * 20, 0)]) {
                out.push((before - from) / 20);
                from = next;
            }
            (height.round(), out)
        };
        assert_eq!(run(2, 2, 2, 2), (40, vec![2]));
        assert_eq!(run(3, 2, 2, 2), (40, vec![2, 1]));
        assert_eq!(run(5, 2, 2, 2), (60, vec![3, 2]));
        assert_eq!(run(5, 3, 2, 2), (40, vec![2, 2, 1]));
        assert_eq!(run(7, 3, 2, 2), (60, vec![3, 2, 2]));
        assert_eq!(run(8, 3, 2, 2), (60, vec![3, 3, 2]));
        assert_eq!(run(3, 2, 1, 3), (40, vec![1, 2]));
        assert_eq!(run(4, 2, 1, 3), (60, vec![1, 3]));
        assert_eq!(run(4, 2, 3, 3), (60, vec![3, 1]));
        assert_eq!(run(7, 2, 3, 3), (80, vec![4, 3]));
    }

    #[test]
    fn una_imagen_no_se_reparte() {
        let image = breaks(&[(0, 100)], &[]);
        assert_eq!(image.balance(Lu::ZERO, Lu::px(100), 3), Lu::px(100));
    }

    #[test]
    fn los_intervalos_que_se_tocan_no_se_juntan() {
        assert_eq!(merged(px(&[(20, 40), (0, 20), (10, 15), (39, 50)])), px(&[(0, 20), (20, 50)]));
        assert_eq!(around(&px(&[(0, 20), (20, 50)]), Lu::px(20)), None);
        assert_eq!(around(&px(&[(0, 20), (20, 50)]), Lu::px(30)), Some((Lu::px(20), Lu::px(50))));
    }
}
