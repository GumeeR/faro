//! Texto y cajas en línea (CSS Inline 3, CSS Text 3 y CSS 2 §9.4.2 y §10.8).
//!
//! Un bloque con texto se maqueta en tres pasos, cada uno en su módulo:
//!
//! 1. [`paragraph`] junta todo lo que contiene en una sola tira: compone las letras y busca dónde se puede cortar. No depende del ancho, y
//!    se hace una vez.
//! 2. [`breaker`] la reparte en líneas. Tampoco sabe nada de alturas.
//! 3. [`line`] decide a qué altura va cada cosa y la coloca.
//!
//! Aquí está el bucle que los une y que busca sitio a cada línea entre los flotantes.

mod breaker;
mod line;
mod paragraph;
mod shape;
mod spacing;

use faro_base::{Lu, Point};
use faro_css::ComputedStyle;
use faro_css::values::{
    Clear, Direction, Display, HorizontalSide, Overflow, TextOverflow, TextWrapMode, TextWrapStyle, VerticalAlign,
    VerticalAlignKeyword,
};
use faro_dom::QuirksMode;
use faro_font::FontContext;

use self::breaker::{Breaker, Cursor, Ending, ItemSize, Row, limit};
use self::line::{Atom, Draft, Extent, OpenBoxes, Place, Setting};
use self::paragraph::{Item, ItemKind};
use self::shape::Shaped;
use crate::block::Flow;
use crate::engine::{Baselines, Engine, Filled, Frame, MinMax, Outcome, Space};
use crate::floats::Band;
use crate::fonts::TextStyle;
use crate::query::has_no_margin;
use crate::sizing::{self, Edges};
use crate::tree::{BoxId, BoxKind, FieldText, LayoutBox, LayoutTree, Source};
use crate::trim::{self, Trim};

pub(crate) use self::line::align_shift;
pub(crate) use self::paragraph::Paragraph;
pub use self::paragraph::TextMemory;
pub(crate) use self::shape::Stops;

/// Lo que suben y bajan las letras de la fuente principal de un estilo.
#[derive(Clone, Copy, PartialEq, Debug)]
pub(crate) struct FontMetrics {
    pub ascent: Lu,
    pub descent: Lu,
}

impl FontMetrics {
    pub fn height(self) -> Lu {
        self.ascent + self.descent
    }
}

pub(crate) fn font_metrics(fonts: &FontContext, style: &ComputedStyle) -> FontMetrics {
    let style = TextStyle::new(fonts, style);
    FontMetrics { ascent: style.ascent, descent: style.descent }
}

/// Alto de una línea en la que solo hay texto de ese estilo.
pub(crate) fn line_height(fonts: &FontContext, style: &ComputedStyle) -> Lu {
    TextStyle::new(fonts, style).line_height
}

/// Alto de la línea de un campo de una línea con ese estilo.
pub(crate) fn field_line_height(fonts: &FontContext, style: &ComputedStyle) -> Lu {
    TextStyle::of_field(fonts, style).line_height
}

/// Lo que sube y lo que baja de su línea base una línea en la que solo hay texto de ese estilo.
pub(crate) fn strut(fonts: &FontContext, style: &ComputedStyle) -> (Lu, Lu) {
    let extent = Extent::strut(&TextStyle::new(fonts, style));
    (extent.ascent, extent.descent)
}

/// Lo que mide un texto en una sola línea.
pub(crate) fn text_width(fonts: &FontContext, style: &ComputedStyle, text: &str) -> Lu {
    let end = text.len() as u32;
    Shaped::new(fonts, &TextStyle::new(fonts, style), text, 0..end, false).width(0..end)
}

/// Ancho de un campo de texto en el que caben `count` letras corrientes. `is_field` es verdadero en `<input>` y falso en `<textarea>`.
///
/// Los navegadores imitan todavía a Internet Explorer: en un `<input>` una de las letras cuenta como la más ancha de la fuente, que se da por
/// tan ancha como alta. En algunas fuentes de macOS, en cambio, se cuenta con el cero y sin nada más.
pub(crate) fn field_width(fonts: &FontContext, style: &ComputedStyle, count: u32, is_field: bool) -> Lu {
    use faro_css::values::FontFamily;
    const COUNTED_BY_ZERO: [&str; 10] = [
        "Courier",
        "Geneva",
        "Gill Sans",
        "Helvetica",
        "Hoefler Text",
        "Lucida Grande",
        "Monaco",
        "Symbol",
        "Times",
        "American Typewriter",
    ];
    let width = |text: &str| Shaped::new(fonts, &TextStyle::new(fonts, style), text, 0..1, false).x_at(1);
    if let Some(FontFamily::Named(name)) = style.font_family().0.first()
        && COUNTED_BY_ZERO.iter().any(|n| name.eq_ignore_ascii_case(n))
    {
        return Lu::px((width("0") * count as f32).ceil() as i32);
    }
    let x = width("x");
    let letter = x.max(x.round());
    let ascent = font_metrics(fonts, style).ascent.to_f32();
    let extra = if is_field { (ascent - letter).max(0.0) } else { 0.0 };
    Lu::px((letter * count as f32 + extra).ceil() as i32)
}

/// No hay nada que genere una línea: ni letras, ni cajas con borde, ni imágenes. Un bloque así no separa los márgenes de lo que lo rodea.
pub(crate) fn is_empty(tree: &LayoutTree, id: BoxId) -> bool {
    if tree[id].children().iter().any(|c| tree[*c].is_marker) {
        // La viñeta que cuelga fuera también es algo.
        return false;
    }
    tree[id].children().iter().all(|child| {
        let b = &tree[*child];
        match &b.kind {
            _ if b.is_apart() || b.is_out_of_flow() || b.float.is_some() => true,
            BoxKind::Text(data) => data.text.is_empty(),
            BoxKind::Inline => !has_edge(b, true) && !has_edge(b, false) && is_empty(tree, *child),
            _ => false,
        }
    })
}

/// Una caja en línea lleva margen, borde o relleno por el lado por el que empieza, o por el que acaba. Aunque luego sumen cero, con eso ya
/// hay línea.
fn has_edge(b: &LayoutBox, start: bool) -> bool {
    let (from_before, goes_on) = b.continues;
    !(if start { from_before } else { goes_on }) && style_has_edge(&b.style, start)
}

/// Una caja en línea con este estilo tiene algún borde, margen o relleno por donde empieza, o por donde acaba.
fn style_has_edge(s: &ComputedStyle, start: bool) -> bool {
    let is_left = start == (*s.direction() == Direction::Ltr);
    let border = sizing::style_border(s);
    let (margin, padding, border) = if is_left {
        (s.margin_left(), s.padding_left(), border.left)
    } else {
        (s.margin_right(), s.padding_right(), border.right)
    };
    margin.value().is_some_and(|m| !m.is_zero()) || !padding.is_zero() || border != Lu::ZERO
}

/// Márgenes, bordes y rellenos de una caja en línea. Si un bloque la ha partido, cada trozo lleva solo los de sus extremos.
fn inline_edges(b: &LayoutBox, percent_width: Option<Lu>) -> Edges {
    let mut edges = sizing::edges(b, percent_width);
    let rtl = *b.style.direction() == Direction::Rtl;
    let (from_before, goes_on) = b.continues;
    let (no_left, no_right) = if rtl { (goes_on, from_before) } else { (from_before, goes_on) };
    for sides in [&mut edges.margin, &mut edges.border, &mut edges.padding] {
        if no_left {
            sides.left = Lu::ZERO;
        }
        if no_right {
            sides.right = Lu::ZERO;
        }
    }
    edges
}

/// Lo que ocupa por delante y por detrás, en el orden en que se lee.
fn edge_sizes(b: &LayoutBox, edges: &Edges) -> (Lu, Lu) {
    let all = edges.margin + edges.border + edges.padding;
    if *b.style.direction() == Direction::Rtl { (all.right, all.left) } else { (all.left, all.right) }
}

/// Sangría de cada línea (CSS Text 4 §8.1).
struct Indent {
    amount: Lu,
    /// La primera línea del bloque es también la primera de su contenedor.
    starts: bool,
    each_line: bool,
    hanging: bool,
}

impl Indent {
    fn new(tree: &LayoutTree, id: BoxId, percent_width: Option<Lu>) -> Indent {
        let b = &tree[id];
        let indent = b.style.text_indent();
        // La caja anónima que envuelve un texto suelto no estrena sangría si tiene algo delante. Las de una fila flexible o de una rejilla sí.
        let starts = b.source != Source::Anonymous
            || b.parent().is_none_or(|p| {
                let before = tree[p].children().iter().take_while(|c| **c != id).map(|c| &tree[*c]);
                matches!(tree[p].kind, BoxKind::Flex | BoxKind::Grid)
                    || before.into_iter().all(|b| b.is_apart() || b.is_out_of_flow() || b.float.is_some())
            });
        Indent {
            amount: sizing::length(&indent.length, percent_width),
            starts,
            each_line: indent.each_line,
            hanging: indent.hanging,
        }
    }

    fn of(&self, is_first: bool, after_break: bool) -> Lu {
        let applies = (is_first && self.starts) || (after_break && self.each_line);
        if applies != self.hanging { self.amount } else { Lu::ZERO }
    }
}

/// Mide lo que no es texto. Las cajas atómicas quedan maquetadas.
fn measure_contents(engine: &mut Engine<'_>, p: &Paragraph, frame: &Frame) -> (Vec<ItemSize>, Vec<Option<Atom>>) {
    let mut sizes = vec![ItemSize::None; p.items.len()];
    let mut atoms = vec![None; p.items.len()];
    let mut open: Vec<(BoxId, usize)> = Vec::new();
    for (i, item) in p.items.iter().enumerate() {
        let (Item { kind, style, .. }, id) = (item, &p.id(item));
        match kind {
            ItemKind::Open => {
                if let Some((parent, around)) = open.last() {
                    let (own, around) = (&p.styles[*style], &p.styles[*around].text);
                    let s = &*own.computed;
                    let is_even = (own.text.ascent, own.text.descent) == (around.ascent, around.descent)
                        && matches!(s.vertical_align(), VerticalAlign::Keyword(VerticalAlignKeyword::Baseline))
                        && has_no_margin(s);
                    engine.tree[*parent].is_uneven |= !is_even;
                }
                engine.tree[*id].is_uneven = false;
                open.push((*id, *style));
            }
            ItemKind::Close => {
                open.pop();
            }
            ItemKind::Atomic => {
                if let Some((parent, _)) = open.last() {
                    engine.tree[*parent].is_uneven = true;
                }
            }
            _ => {}
        }
        match kind {
            ItemKind::Open | ItemKind::Close => {
                let b = &mut engine.tree[*id];
                let edges = inline_edges(b, Some(frame.width));
                (b.margin, b.border, b.padding) = (edges.margin, edges.border, edges.padding);
                let (start, end) = edge_sizes(b, &edges);
                sizes[i] = ItemSize::Edge(if matches!(kind, ItemKind::Open) { start } else { end });
            }
            ItemKind::Atomic => {
                let outcome = engine.layout(*id, frame.child_space().shrinking());
                let b = &engine.tree[*id];
                sizes[i] = ItemSize::Atomic(outcome.size.width + b.margin.horizontal());
                atoms[i] =
                    Some(Atom { extent: atom_extent(b, &outcome), is_glyph: matches!(b.kind, BoxKind::Marker(_)) });
            }
            _ => {}
        }
    }
    (sizes, atoms)
}

/// Lo que sube y baja una caja atómica desde su línea base (CSS 2 §10.8.1).
fn atom_extent(b: &LayoutBox, outcome: &Outcome) -> Extent {
    let height = outcome.size.height;
    let baseline = match b.kind {
        BoxKind::Flex | BoxKind::Grid | BoxKind::Table(_) => outcome.baselines.first,
        // Una caja con barra no enseña siempre la misma línea, así que se apoya en su borde.
        _ if b.is_scroll_container() => None,
        _ => outcome.baselines.last,
    };
    match baseline {
        Some(at) => Extent { ascent: at + b.margin.top, descent: height - at + b.margin.bottom },
        None => Extent { ascent: height + b.margin.vertical(), descent: Lu::ZERO },
    }
}

/// Coloca el contenido de un bloque con texto. `at` es la esquina de su caja de borde en el contexto de formato.
pub(crate) fn layout(engine: &mut Engine<'_>, frame: &Frame, flow: &mut Flow, at: Point<Lu>) -> Filled {
    let paragraph = engine.paragraph(frame.id);
    let p = &paragraph;
    let (sizes, atoms) = measure_contents(engine, p, frame);
    let fonts = engine.fonts;
    let breaker = Breaker { paragraph: p, fonts, sizes: &sizes, for_min: false };
    // En los elementos de lista no se hace, tengan viñeta o no.
    let is_item = matches!(engine.tree[frame.id].style.display(), Display::Box { list_item: true, .. });
    let quirks = engine.document.quirks() != QuirksMode::NoQuirks && !is_item;
    let origin = at + frame.content_origin();
    let within = Band { left: origin.x, right: origin.x + frame.width };
    let setting =
        Setting { block: frame.id, paragraph: p, atoms: &atoms, at, within, percent: frame.percent(), quirks };
    let indent = Indent::new(&engine.tree, frame.id, Some(frame.width));
    let has_floats = p.items.iter().any(|i| matches!(i.kind, ItemKind::Float));
    let b = &engine.tree[frame.id];
    let ellipsis = b.overflow[0] != Overflow::Visible
        && *b.style.text_overflow() != TextOverflow::Clip
        && b.field != Some(FieldText::Typing);
    let balances = *b.style.text_wrap_style() == TextWrapStyle::Balance && !has_floats && flow.floats.is_empty();
    let balanced = if balances { balance(&breaker, &indent, frame.width) } else { None };
    let wraps = *b.style.text_wrap_mode() == TextWrapMode::Wrap;
    let has_marker = b.children().iter().any(|c| engine.tree[*c].is_marker);
    let trim = Trim::of(b, frame);
    // Lo que sobra por encima y por debajo de una línea, si hay que recortarla.
    let spare = |extent: Extent| {
        let (over, under) = trim::edges(&p.styles[0].computed, &p.styles[0].text);
        (extent.ascent - over, extent.descent - under)
    };

    let mut floats = FloatPlacer { frame, at, within, next: 0 };
    let mut open = OpenBoxes::new();
    let mut lines = Vec::new();
    let mut baselines = Baselines::default();
    let mut cursor = Cursor::default();
    let mut y = origin.y;
    // Lo que hay que quitar por debajo si ya no hay más líneas.
    let mut below = Lu::ZERO;
    let (mut is_first, mut after_break) = (true, false);
    while cursor.item < p.items.len() {
        if has_floats {
            floats.place_leading(engine, flow, p, &sizes, cursor.item, y);
        }
        let line_indent = indent.of(is_first, after_break);

        // Busca sitio: si la línea no cabe junto a los flotantes baja hasta donde haya más, y si resulta más alta de lo que se creía se
        // comprueba que no toque otros de más abajo.
        let saved = has_floats.then(|| flow.floats.clone());
        let mut height = Lu::ZERO;
        let mut start = (y, flow.floats.band(y, Lu::ZERO, within));
        let (row, draft, mut band, found) = loop {
            if let Some(saved) = &saved {
                flow.floats = saved.clone();
            }
            let mut found: Vec<(usize, bool)> = Vec::new();
            let mut band = flow.floats.band(y, height, within);
            let width = balanced.map_or(band.width(), |w| w.min(band.width()));
            let row = breaker.next_row(cursor.clone(), line_indent, width, |item, used| {
                if item < floats.next {
                    return None;
                }
                let beside = found.iter().all(|(_, beside)| *beside)
                    && floats.fits(engine, flow, p.id(&p.items[item]), y, band.width() - used);
                found.push((item, beside));
                if beside {
                    engine.trying(|engine| floats.place(engine, flow, p.id(&p.items[item]), y));
                    band = flow.floats.band(y, height, within);
                }
                beside.then(|| band.width())
            });
            let has_own_float = || {
                p.items
                    .get(cursor.item..row.next.item)
                    .unwrap_or_default()
                    .iter()
                    .any(|i| matches!(i.kind, ItemKind::Float))
            };
            // Los que lleva la propia línea bajan con ella: solo hay que esquivar los de antes. Si no, no acabaría nunca de bajar.
            let others = saved.as_ref().unwrap_or(&flow.floats);
            if row.width > limit(band.width())
                && wraps
                && (row.has_content || row.pieces.iter().any(|piece| piece.width != Lu::ZERO) && !has_own_float())
                && others.band(y, height, within).width() < within.width()
                && let Some(next) = others.next_edge(y)
            {
                (y, height) = (next, Lu::ZERO);
                continue;
            }
            let mut draft = Draft::new(engine, &setting, &row, &open);
            // La viñeta que cuelga por fuera también está en la primera línea, así que nunca está vacía.
            draft.is_visible |= is_first && has_marker;
            let own = draft.extent().height();
            let real = flow.floats.band(y, own, within);
            if row.width > limit(real.width()) && real != band && own > height {
                height = own;
                continue;
            }
            break (row, draft, real, found);
        };
        Draft::advance(p, &row, &mut open);

        // Los flotantes que han acabado en la línea siguiente no cuentan en esta, salvo que solo falten cajas por abrir para llegar a ellos.
        let is_near = |item: usize| {
            let between = p.items.get(row.next.item..item).unwrap_or_default();
            between
                .iter()
                .all(|i| matches!(i.kind, ItemKind::Open | ItemKind::Close | ItemKind::Float | ItemKind::OutOfFlow))
        };
        floats.next = row.next.item;
        if let Some(saved) = saved {
            flow.floats = saved;
            for (item, _) in found.iter().filter(|(item, beside)| *beside && is_near(*item)) {
                floats.place(engine, flow, p.id(&p.items[*item]), y);
                floats.next = floats.next.max(item + 1);
            }
            if found.iter().any(|(item, beside)| *beside && !is_near(*item)) {
                // Se había hecho sitio a uno que al final va en la línea siguiente.
                band = flow.floats.band(y, draft.extent().height(), within);
            }
        }
        let extent = draft.extent();
        let is_visible = draft.is_visible;
        let above = if trim.start && is_first && is_visible { spare(extent).0 } else { Lu::ZERO };
        if above != Lu::ZERO && y == start.0 {
            // La línea sube con los flotantes que lleva, aunque a los demás les siguen estorbando donde estaban.
            start.0 -= above;
            for item in p.items[cursor.item..floats.next].iter().filter(|i| matches!(i.kind, ItemKind::Float)) {
                engine.tree[p.id(item)].rect.y -= above;
            }
        }
        y -= above;
        let mut bottom = y + extent.height();
        if is_visible {
            below = if trim.end { spare(extent).1 } else { Lu::ZERO };
            if let Some(clamp) = flow.clamp.filter(|clamp| clamp.is_at_last() && (clamp.trims || trim.end)) {
                // Donde se cortan las líneas es como si acabaran. Chromium, si acaban justo ahí, no recorta lo que pide la caja que pone el límite.
                if row.next.item < p.items.len() || !trim.end || !clamp.trims {
                    bottom -= spare(extent).1;
                }
                below = Lu::ZERO;
            }
        }
        let is_clamped = is_visible && flow.clamp_line(bottom, row.next.item < p.items.len());
        let place = Place {
            y,
            band,
            start,
            above: stays_above(p, cursor.item),
            indent: line_indent,
            rtl: p.is_rtl(cursor.at),
            is_last: row.ending != Ending::Wrap,
            ellipsis,
            is_clamped,
        };
        let line = draft.place(engine, &setting, &row, place);
        if is_visible {
            let baseline = Some(line.baseline);
            baselines.extend(Baselines { first: baseline, last: baseline });
        }
        if is_visible || !line.items.is_empty() {
            lines.push(line);
        }

        for (item, _) in found.iter().filter(|(item, beside)| !*beside && *item < row.next.item) {
            floats.place(engine, flow, p.id(&p.items[*item]), bottom);
        }
        y = bottom;
        if row.ending == Ending::Forced
            && let Some(edge) = cleared(&engine.tree, p, &row, flow)
        {
            y = y.max(edge);
        }
        after_break = row.ending == Ending::Forced;
        is_first &= !is_visible;
        cursor = row.next;
    }
    engine.tree.set_lines(frame.id, lines);

    // Las cajas en línea también pueden ser bloque contenedor de las posicionadas. Las que siguen en otros trozos aún no están completas.
    if !engine.is_measuring() {
        for item in p.items.iter().filter(|i| matches!(i.kind, ItemKind::Open)) {
            if engine.tree[p.id(item)].continues == (false, false) {
                engine.place_out_of_flow(p.id(item));
            }
        }
    }
    Filled { height: y - below - origin.y, baselines }
}

/// Detrás de un flotante se puede cortar la línea: si lo que sigue tiene que bajar, todo lo que no ocupa nada hasta el último flotante, y lo que va
/// justo detrás de él, se queda arriba. Devuelve el primer elemento que baja.
fn stays_above(p: &Paragraph, from: usize) -> usize {
    let (mut end, mut is_after_float) = (from, false);
    for (i, item) in p.items.iter().enumerate().skip(from) {
        match item.kind {
            ItemKind::Float => is_after_float = true,
            ItemKind::OutOfFlow | ItemKind::Close => {}
            ItemKind::Open => is_after_float = false,
            _ => break,
        }
        if is_after_float {
            end = i + 1;
        }
    }
    end
}

/// Dónde empezaría una línea sin nada en un bloque de ancho `width`: su izquierda, o su derecha si va de derecha a izquierda.
pub(crate) fn empty_line_start(tree: &LayoutTree, id: BoxId, band: Band, width: Lu) -> Lu {
    let style = &tree[id].style;
    let rtl = *style.direction() == Direction::Rtl;
    let indent = sizing::length(&style.text_indent().length, Some(width));
    let start = band.left + line::align_shift(line::used_align(style, true), rtl, band.width());
    if rtl { start - indent } else { start + indent }
}

/// Hasta dónde hay que bajar después de un `<br clear>`.
fn cleared(tree: &LayoutTree, p: &Paragraph, row: &Row, flow: &Flow) -> Option<Lu> {
    let last = row.pieces.iter().rev().find(|piece| matches!(p.items[piece.item].kind, ItemKind::Break))?;
    let b = &tree[p.id(&p.items[last.item])];
    if !matches!(b.kind, BoxKind::LineBreak) || *b.style.clear() == Clear::None {
        return None;
    }
    let (left, right) = b.clears();
    flow.floats.clear(left, right)
}

/// El menor ancho con el que el texto ocupa las mismas líneas, para que queden todas parecidas (`text-wrap: balance`). Solo merece la pena en
/// títulos: con más de seis líneas se deja como está.
fn balance(breaker: &Breaker<'_>, indent: &Indent, width: Lu) -> Option<Lu> {
    const MAX_LINES: usize = 6;
    let count = |width: Lu| -> Option<usize> {
        let mut cursor = Cursor::default();
        let mut after_break = false;
        for n in 0.. {
            if cursor.item >= breaker.paragraph.items.len() {
                return Some(n);
            }
            let row = breaker.next_row(cursor, indent.of(n == 0, after_break), width, |_, _| None);
            if n == MAX_LINES || row.width > limit(width) {
                return None;
            }
            after_break = row.ending == Ending::Forced;
            cursor = row.next;
        }
        None
    };
    let wanted = count(width).filter(|n| *n > 1)?;
    let (mut low, mut high) = (0, width.ceil());
    while high - low > 1 {
        let middle = low + (high - low) / 2;
        if count(Lu::px(middle)) == Some(wanted) { high = middle } else { low = middle }
    }
    Some(Lu::px(high).min(width))
}

/// Coloca los flotantes que aparecen entre el texto.
struct FloatPlacer<'f> {
    frame: &'f Frame,
    at: Point<Lu>,
    within: Band,
    /// Los elementos anteriores a este ya están colocados.
    next: usize,
}

impl FloatPlacer<'_> {
    fn space(&self) -> Space {
        Space::new(self.within.width(), self.frame.percent()).shrinking()
    }

    /// Los que están al principio de la línea van a su altura, aunque luego la línea tenga que bajar.
    fn place_leading(
        &mut self,
        engine: &mut Engine<'_>,
        flow: &mut Flow,
        p: &Paragraph,
        sizes: &[ItemSize],
        from: usize,
        y: Lu,
    ) {
        for (i, item) in p.items.iter().enumerate().skip(from) {
            match item.kind {
                ItemKind::Float if i >= self.next => {
                    self.place(engine, flow, p.id(item), y);
                    self.next = i + 1;
                }
                ItemKind::Float | ItemKind::OutOfFlow => {}
                ItemKind::Open | ItemKind::Close if sizes[i] == ItemSize::Edge(Lu::ZERO) => {}
                _ => return,
            }
        }
    }

    /// Cabe al lado de lo que ya hay en la línea. No, si por otro motivo tuviera que ir más abajo.
    fn fits(&self, engine: &mut Engine<'_>, flow: &Flow, id: BoxId, y: Lu, room: Lu) -> bool {
        let width = engine.measure(id, self.space()).size.width + engine.tree[id].margin.horizontal();
        let (left, right) = engine.tree[id].clears();
        width.non_negative() <= limit(room)
            && flow.floats.top().is_none_or(|top| top <= y)
            && flow.floats.clear(left, right).is_none_or(|edge| edge <= y)
    }

    fn place(&self, engine: &mut Engine<'_>, flow: &mut Flow, id: BoxId, y: Lu) {
        let side = engine.tree[id].float.unwrap_or(HorizontalSide::Left);
        flow.place_float(engine, id, side, y, self.within, self.frame.percent(), self.at);
    }
}

/// Anchos de la caja de contenido de un bloque con texto: el de su palabra más larga y el que tendría sin partir ninguna línea.
pub(crate) fn intrinsic(engine: &mut Engine<'_>, id: BoxId, height: Option<Lu>) -> MinMax {
    let paragraph = engine.paragraph(id);
    let p = &paragraph;
    let indent = Indent::new(&engine.tree, id, None);
    let (mut min_sizes, mut max_sizes) = (Vec::new(), Vec::new());
    let mut floats = vec![MinMax::default(); p.items.len()];
    for (i, item) in p.items.iter().enumerate() {
        let (min, max) = match item.kind {
            ItemKind::Open | ItemKind::Close => {
                let b = &engine.tree[p.id(item)];
                let (start, end) = edge_sizes(b, &inline_edges(b, None));
                let size = ItemSize::Edge(if matches!(item.kind, ItemKind::Open) { start } else { end });
                (size, size)
            }
            ItemKind::Atomic => {
                let widths = engine.contribution(p.id(item), height, None);
                (ItemSize::Atomic(widths.min), ItemSize::Atomic(widths.max))
            }
            ItemKind::Float => {
                floats[i] = engine.contribution(p.id(item), height, None);
                (ItemSize::None, ItemSize::None)
            }
            _ => (ItemSize::None, ItemSize::None),
        };
        min_sizes.push(min);
        max_sizes.push(max);
    }

    let fonts = engine.fonts;
    let widest = |sizes: &[ItemSize], for_min: bool| {
        let breaker = Breaker { paragraph: p, fonts, sizes, for_min };
        let available = if for_min { Lu::ZERO } else { Lu::MAX };
        let mut cursor = Cursor::default();
        let mut widest = Lu::ZERO;
        let (mut is_first, mut after_break) = (true, false);
        // Los flotantes que hay entre dos saltos caben todos al lado del texto. Si uno despeja al anterior van en dos filas, y manda la mayor.
        let (mut beside, mut widest_beside) = (Lu::ZERO, Lu::ZERO);
        let mut last_side = None;
        while cursor.item < p.items.len() {
            let start = cursor.item;
            let row = breaker.next_row(cursor, indent.of(is_first, after_break), available, |_, _| None);
            for (item, float) in p.items.iter().zip(&floats).take(row.next.item).skip(start) {
                if !matches!(item.kind, ItemKind::Float) {
                    continue;
                }
                if for_min {
                    widest = widest.max(float.min);
                    continue;
                }
                let b = &engine.tree[p.id(item)];
                let (left, right) = b.clears();
                if last_side.is_some_and(|side| if side == HorizontalSide::Left { left } else { right }) {
                    beside = Lu::ZERO;
                }
                last_side = b.float;
                beside += float.max.non_negative();
                widest_beside = widest_beside.max(beside);
            }
            let hyphen = if for_min && row.ending == Ending::End { breaker.closing_hyphen() } else { Lu::ZERO };
            widest = widest.max(row.width + hyphen + widest_beside);
            after_break = row.ending == Ending::Forced;
            if after_break {
                (beside, widest_beside, last_side) = (Lu::ZERO, Lu::ZERO, None);
            }
            is_first = false;
            cursor = row.next;
        }
        widest.non_negative()
    };
    let last = Breaker { paragraph: p, fonts, sizes: &min_sizes, for_min: true }.last_item_min();
    let min = widest(&min_sizes, true).max(last);
    MinMax { min, max: widest(&max_sizes, false).max(min) }
}

/// Límite de líneas de `-webkit-line-clamp`, que cuenta las de todos los bloques de dentro.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Clamp {
    /// Las que quedan por ver.
    left: u32,
    /// Borde inferior de la última que se ve.
    end: Option<Lu>,
    /// Ha habido más después.
    exceeded: bool,
    /// La última que se ve se recorta por debajo.
    trims: bool,
}

impl Clamp {
    pub fn of(b: &LayoutBox, frame: &Frame) -> Option<Clamp> {
        let lines = b.style.clamped_lines()?;
        Some(Clamp {
            left: u32::try_from(lines).unwrap_or(1).max(1),
            end: None,
            exceeded: false,
            trims: Trim::of(b, frame).end,
        })
    }

    /// La línea que viene es la última que se ve.
    fn is_at_last(self) -> bool {
        self.left == 1
    }

    /// Donde acaba la caja si tiene más líneas de las que se ven.
    pub fn end(self) -> Option<Lu> {
        self.end.filter(|_| self.exceeded)
    }
}

impl Flow {
    /// Cuenta una línea que acaba en `bottom`. Verdadero si es la última que se ve y el texto sigue.
    fn clamp_line(&mut self, bottom: Lu, goes_on: bool) -> bool {
        let Some(clamp) = &mut self.clamp else { return false };
        if clamp.left == 0 {
            clamp.exceeded = true;
            return false;
        }
        clamp.left -= 1;
        if clamp.left == 0 {
            clamp.end = Some(bottom);
        }
        clamp.left == 0 && goes_on
    }
}
