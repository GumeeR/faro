//! Colocar una línea cuya altura ya se sabe: alinear, justificar, recortar con puntos suspensivos y repartir los trozos.

use faro_base::{Lu, Point, Rect, Size};
use faro_css::ComputedStyle;
use faro_css::values::{Direction, PositionScheme, TextAlign, TextAlignLast, TextJustify};
use faro_unicode::visual_order;

use super::{Draft, Extent, LeafKind, Node, Place, Setting, Text};
use crate::absolute;
use crate::engine::{Edge, Engine, StaticPosition};
use crate::fonts::TextStyle;
use crate::inline::breaker::{Row, limit};
use crate::inline::paragraph::Paragraph;
use crate::inline::shape::Shaped;
use crate::inline::spacing::space_out;
use crate::sizing;
use crate::tree::{InlineFragment, Line, LineItem, TextFragment, TextRole};
use crate::trim::{self, Trim};

impl Draft {
    /// Coloca la línea. Devuelve también dónde habrían quedado las cajas fuera del flujo que hay en ella.
    pub(in crate::inline) fn place(
        mut self,
        engine: &mut Engine<'_>,
        setting: &Setting<'_>,
        row: &Row,
        place: Place,
    ) -> Line {
        let p = setting.paragraph;
        let extent = self.extent();
        let style = p.styles[0].computed.clone();
        let baseline = place.y + extent.ascent;

        let mut free = place.band.width() - row.width;
        let align = used_align(&style, place.is_last);
        let hangs = row.hang > Lu::ZERO;
        if align == TextAlign::Justify && free > Lu::ZERO && self.justify(p, *style.text_justify(), free, hangs) {
            free = Lu::ZERO;
        }
        let shift = align_shift(align, place.rtl, free);
        let left = place.band.left + shift + if place.rtl { -row.hang } else { place.indent };

        let mut spread = Spread::new(engine, &self, left, p.is_bidi.then_some(u8::from(place.rtl)));
        if place.is_clamped || (place.ellipsis && row.width > limit(place.band.width())) {
            self.truncate(engine, p, &mut spread, place);
        }
        // En una caja que se desplaza, una sangría negativa alarga la línea por el final en vez de moverla: así lo cuenta Chromium.
        let scrolls = engine.tree[setting.block].is_scroll_container();
        let pulled = if scrolls { (-place.indent).non_negative() } else { Lu::ZERO };
        let mut line = Line {
            rect: Rect::new(
                place.band.left,
                place.y,
                place.band.width() + if shift == Lu::ZERO { pulled } else { Lu::ZERO },
                extent.height(),
            )
            .translate(-setting.at),
            baseline: baseline - setting.at.y,
            filled: (
                left - setting.at.x - if place.rtl { Lu::ZERO } else { place.indent },
                (place.band.width() - free).max(row.width) + pulled,
            ),
            hangs,
            ..Line::default()
        };
        self.emit(engine, setting, &spread, baseline, &mut line);
        self.note_static_positions(engine, setting, &spread, place, extent);
        line
    }

    /// Reparte el sitio que sobra entre los espacios (CSS Text 3 §6.4), menos los que cuelgan al final. `false` si no hay dónde.
    fn justify(&mut self, p: &Paragraph, how: TextJustify, free: Lu, hangs: bool) -> bool {
        if how == TextJustify::None {
            return false;
        }
        // Posiciones detrás de las que cabe algo más de sitio, en orden de lectura.
        let mut gaps: Vec<u32> = Vec::new();
        let mut last = None;
        // Cuántas había al ver la última letra que no es un espacio.
        let mut count_seen = 0;
        for leaf in &self.leaves {
            let LeafKind::Text(text) = &leaf.kind else {
                if matches!(leaf.kind, LeafKind::Atomic(..)) {
                    (last, count_seen) = (None, gaps.len());
                }
                continue;
            };
            for (i, c) in p.text[text.range.start as usize..text.range.end as usize].char_indices() {
                let at = text.range.start + i as u32;
                let is_wide = is_ideograph(c) || how == TextJustify::InterCharacter;
                // Un ideograma admite sitio por los dos lados: también detrás de lo que lo precede.
                if is_wide
                    && let Some(before) = last
                    && gaps.last() != Some(&before)
                {
                    gaps.push(before);
                }
                if is_wide || matches!(c, ' ' | '\t' | '\u{a0}') {
                    gaps.push(at);
                }
                if !matches!(c, ' ' | '\t') {
                    count_seen = gaps.len();
                }
                last = Some(at);
            }
        }
        if hangs {
            gaps.truncate(count_seen);
        }
        // Al final de la línea no hay nada que separar.
        if gaps.last().is_some() && gaps.last() == last.as_ref() {
            gaps.pop();
        }
        if gaps.is_empty() {
            return false;
        }
        let count = gaps.len() as i32;
        let each = free.to_f32() / count as f32;
        // La suma tiene que dar exactamente lo que sobra, sin que se acumulen los redondeos.
        let up_to = |n: usize| free.mul_div(Lu::from_raw(n as i32), Lu::from_raw(count));
        for leaf in &mut self.leaves {
            let LeafKind::Text(text) = &mut leaf.kind else { continue };
            let from = gaps.partition_point(|g| *g < text.range.start);
            let to = gaps.partition_point(|g| *g < text.range.end);
            if from == to {
                continue;
            }
            leaf.width += up_to(to) - up_to(from);
            let base = text.base;
            space_out(&mut text.runs, text.rtl, |cluster| {
                if gaps[from..to].binary_search(&(cluster + base)).is_ok() { each } else { 0.0 }
            });
        }
        true
    }

    /// Quita lo que no cabe y pone puntos suspensivos (CSS Overflow 4 §4).
    fn truncate(&mut self, engine: &Engine<'_>, p: &Paragraph, spread: &mut Spread, place: Place) {
        let root = &p.styles[0];
        let (text, shaped) = root.ellipsis(engine.fonts);
        let dots = shaped.width(0..text.len() as u32);
        let (left, right) = (place.band.left, place.band.right);

        let mut order: Vec<usize> = (0..spread.order.len()).collect();
        if !place.rtl {
            order.reverse();
        }
        order.retain(|v| matches!(self.leaves[spread.order[*v]].kind, LeafKind::Text(_) | LeafKind::Atomic(..)));
        let first = order.last().copied();
        for v in order {
            let leaf = &self.leaves[spread.order[v]];
            let (x, width) = (spread.x[v], leaf.width);
            let before = if place.rtl { right - x - width } else { x - left };
            let is_first = Some(v) == first;
            let space = right - left - before;
            let room = space - dots;
            let mut kept = None;
            if space <= Lu::ZERO {
                if !is_first {
                    spread.hidden[v] = true;
                    continue;
                }
            } else if room < width {
                match &leaf.kind {
                    LeafKind::Text(text) if (room > Lu::ZERO || is_first) && text.rtl == place.rtl => {
                        kept = shorten(text, room.non_negative(), is_first);
                    }
                    _ => {}
                }
                if kept.is_none() && !is_first {
                    spread.hidden[v] = true;
                    continue;
                }
            }
            let (id, end) = match &leaf.kind {
                LeafKind::Text(text) => (text.id, text.range.start),
                _ => (self.nodes[leaf.node].id, 0),
            };
            let mut edge = if place.rtl { x } else { x + width };
            if let Some((short, short_width)) = kept {
                spread.hidden[v] = true;
                let at = if place.rtl { x + width - short_width } else { x };
                edge = if place.rtl { at } else { at + short_width };
                spread.extra.push((v, at, short_width, short));
            }
            let at = if place.rtl { edge - dots } else { edge };
            let runs = shaped.slice(0..text.len() as u32, 0);
            let base = if let LeafKind::Text(text) = &leaf.kind { text.base } else { 0 };
            let ellipsis = Text { id, range: end..end, base, rtl: place.rtl, role: TextRole::Ellipsis, runs };
            spread.extra.push((v, at, dots, ellipsis));
            return;
        }
    }

    /// Escribe los elementos de la línea de izquierda a derecha, con cada caja delante de lo que contiene.
    fn emit(&self, engine: &mut Engine<'_>, setting: &Setting<'_>, spread: &Spread, baseline: Lu, line: &mut Line) {
        let p = setting.paragraph;
        // Los antepasados van siempre antes.
        let mut baselines = vec![baseline; self.nodes.len()];
        let mut offsets = vec![Point::default(); self.nodes.len()];
        for n in 1..self.nodes.len() {
            let node = &self.nodes[n];
            baselines[n] = baselines[node.anchor] + node.lowered + node.drift;
            offsets[n] = offsets[node.parent];
            if !node.is_atomic && engine.tree[node.id].position() == PositionScheme::Relative {
                offsets[n] = offsets[n] + sizing::relative_offset(&engine.tree, node.id, setting.percent);
            }
        }
        // Con una línea vacía, lo que hay en ella no mide nada.
        let height = |style: &TextStyle| {
            if self.is_visible { (style.ascent, style.descent) } else { (Lu::ZERO, Lu::ZERO) }
        };
        let text_fragment = |x: Lu, width: Lu, node: usize, text: &Text| {
            // El texto de ejemplo de un campo no está en ninguna caja, y su estilo va detrás del del campo.
            let style = if p.is_field { p.styles.last() } else { None }.unwrap_or(&p.styles[self.nodes[node].style]);
            let (ascent, descent) = height(&style.text);
            let at = offsets[node] - setting.at;
            TextFragment {
                id: text.id,
                rect: Rect::new(x, baselines[node] - ascent, width, ascent + descent).translate(at),
                baseline: baselines[node] + at.y,
                range: text.range.start - text.base..text.range.end - text.base,
                rtl: text.rtl,
                role: text.role,
                runs: text.runs.clone(),
                style: (text.role == TextRole::Ellipsis).then(|| p.styles[0].computed.clone()),
            }
        };

        let mut open: Vec<(usize, usize)> = Vec::new();
        let mut next = 0;
        for (v, leaf) in spread.order.iter().map(|l| &self.leaves[*l]).enumerate() {
            while let Some(fragment) = spread.fragments.get(next).filter(|f| f.first == v) {
                let node = &self.nodes[fragment.node];
                let b = &engine.tree[node.id];
                let (mut ascent, mut descent) = height(&p.styles[node.style].text);
                let trim = Trim::of_style(&b.style);
                if self.is_visible && (trim.start || trim.end) {
                    let (over, under) = trim::edges(&b.style, &p.styles[node.style].text);
                    ascent = if trim.start { over } else { ascent };
                    descent = if trim.end { under } else { descent };
                }
                let (above, below) = if self.is_visible {
                    (b.border.top + b.padding.top, b.border.bottom + b.padding.bottom)
                } else {
                    (Lu::ZERO, Lu::ZERO)
                };
                let top = baselines[fragment.node] - ascent - above;
                let rect = Rect::from_edges(
                    fragment.left,
                    top,
                    fragment.right.max(fragment.left),
                    top + above + ascent + descent + below,
                );
                open.push((line.items.len(), fragment.last));
                line.items.push(LineItem::Inline(InlineFragment {
                    id: node.id,
                    rect: rect.translate(offsets[fragment.node] - setting.at),
                    has_left: fragment.has_left,
                    has_right: fragment.has_right,
                    inside: 0,
                }));
                next += 1;
            }
            let item = match &leaf.kind {
                LeafKind::Text(text) => Some(LineItem::Text(text_fragment(spread.x[v], leaf.width, leaf.node, text))),
                LeafKind::Atomic(node, item) => {
                    let id = self.nodes[*node].id;
                    let ascent = setting.atoms[*item].map_or(Lu::ZERO, |a| a.extent.ascent);
                    let margin = engine.tree[id].margin;
                    let corner = Point::new(spread.x[v] + margin.left, baselines[*node] - ascent + margin.top);
                    engine.place(id, corner + offsets[leaf.node] - setting.at, setting.percent);
                    Some(LineItem::Atomic(id))
                }
                LeafKind::OutOfFlow { .. } | LeafKind::Empty | LeafKind::Isolate => None,
            };
            match item {
                Some(item) if spread.hidden[v] => line.concealed.push(item),
                Some(item) => line.items.push(item),
                None => {}
            }
            for (_, x, width, text) in spread.extra.iter().filter(|e| e.0 == v) {
                line.items.push(LineItem::Text(text_fragment(*x, *width, leaf.node, text)));
            }
            while let Some((at, _)) = open.pop_if(|(_, last)| *last == v) {
                let inside = (line.items.len() - at - 1) as u32;
                if let LineItem::Inline(fragment) = &mut line.items[at] {
                    fragment.inside = inside;
                }
            }
        }
    }

    /// Una caja fuera del flujo que sería de línea habría quedado donde aparece; un bloque, al principio de la línea, o debajo si ya hay
    /// algo en ella.
    fn note_static_positions(
        &self,
        engine: &mut Engine<'_>,
        setting: &Setting<'_>,
        spread: &Spread,
        place: Place,
        extent: Extent,
    ) {
        for (v, l) in spread.order.iter().enumerate() {
            let LeafKind::OutOfFlow { id, item, has_before } = self.leaves[*l].kind else { continue };
            // Lo que va detrás de un flotante y delante de todo lo demás no ha bajado con la línea.
            let has_stayed = !has_before && item < place.above;
            let top = if has_stayed { place.start.0 } else { place.y };
            let mut point = Point::new(spread.x[v], top);
            if place.start.0 < place.y && has_stayed {
                point.x =
                    crate::inline::empty_line_start(&engine.tree, setting.block, place.start.1, setting.within.width());
            }
            let mut edge = Edge::Start;
            let mut width = Lu::ZERO;
            if !engine.tree[id].was_inline {
                // Un bloque habría empezado una línea, sin hacer caso de los flotantes.
                let within = setting.within;
                point = Point::new(within.left, if has_before { place.y + extent.height() } else { top });
                if place.rtl {
                    (edge, width) = (Edge::End, within.width());
                }
            } else if place.rtl {
                edge = Edge::End;
            }
            // Las cajas en línea en las que está también la mueven.
            let carried = sizing::inline_offset(&engine.tree, id, setting.percent);
            // De alto, lo que la línea.
            let area = Rect::from_parts(point + carried - setting.at, Size::new(width, extent.height()));
            let (across, down) = absolute::own_edges(engine.tree.base_style(id), place.rtl);
            let (x, y) = (across.unwrap_or(edge), down.unwrap_or_default());
            engine.set_static_position(id, StaticPosition { area, x, y, containing: None });
        }
    }
}

/// Un trozo de una caja en línea.
struct Fragment {
    node: usize,
    /// Primera y última hoja que contiene, en el orden en que se ven.
    first: usize,
    last: usize,
    /// Su borde.
    left: Lu,
    right: Lu,
    has_left: bool,
    has_right: bool,
}

/// Dónde queda cada cosa a lo ancho.
struct Spread {
    /// Las hojas, de izquierda a derecha.
    order: Vec<usize>,
    /// Donde empieza cada una, en ese orden.
    x: Vec<Lu>,
    /// Las tapan los puntos suspensivos.
    hidden: Vec<bool>,
    /// Textos que se añaden detrás de una hoja: el que queda después de recortarla y los puntos suspensivos.
    extra: Vec<(usize, Lu, Lu, Text)>,
    /// Por orden de su primera hoja, y los de fuera antes que los de dentro.
    fragments: Vec<Fragment>,
}

impl Spread {
    /// `base` es el nivel de la línea, si hay algo que va en sentido contrario.
    fn new(engine: &Engine<'_>, draft: &Draft, left: Lu, base: Option<u8>) -> Spread {
        let nodes = &draft.nodes;
        let order: Vec<usize> =
            if let Some(base) = base { visual_order(&draft.levels(base)) } else { (0..draft.leaves.len()).collect() };

        // Una caja partida por el cambio de sentido lleva sus bordes solo en el primer trozo y en el último.
        let mut ends = vec![(usize::MAX, 0); nodes.len()];
        for (v, l) in order.iter().enumerate() {
            let mut node = draft.leaves[*l].node;
            while node != 0 {
                ends[node] = (ends[node].0.min(v), v);
                node = nodes[node].parent;
            }
        }

        let mut spread = Spread {
            x: Vec::with_capacity(order.len()),
            hidden: vec![false; order.len()],
            extra: Vec::new(),
            fragments: Vec::new(),
            order,
        };
        let mut x = left;
        let mut open: Vec<usize> = Vec::new();
        for v in 0..spread.order.len() {
            let leaf = &draft.leaves[spread.order[v]];
            let chain = chain(nodes, leaf.node);
            let common = open.iter().zip(&chain).take_while(|(f, n)| spread.fragments[**f].node == **n).count();
            spread.close(engine, nodes, &ends, &mut open, common, v, &mut x);
            for n in &chain[common..] {
                let node = &nodes[*n];
                let b = &engine.tree[node.id];
                let rtl = *b.style.direction() == Direction::Rtl;
                let has_left = ends[*n].0 == v && if rtl { node.closes } else { node.opens };
                let edge = if has_left { b.margin.left } else { Lu::ZERO };
                let start = x + edge;
                x = if has_left { start + b.border.left + b.padding.left } else { start };
                open.push(spread.fragments.len());
                let (left, right) = (start, start);
                spread.fragments.push(Fragment {
                    node: *n,
                    first: v,
                    last: v,
                    left,
                    right,
                    has_left,
                    has_right: false,
                });
            }
            spread.x.push(x);
            x += leaf.width;
        }
        spread.close(engine, nodes, &ends, &mut open, 0, spread.order.len(), &mut x);
        spread
    }

    /// Cierra las cajas que ya no contienen a la hoja `v`.
    #[expect(clippy::too_many_arguments, reason = "es un paso del bucle de `new` y todo son variables suyas")]
    fn close(
        &mut self,
        engine: &Engine<'_>,
        nodes: &[Node],
        ends: &[(usize, usize)],
        open: &mut Vec<usize>,
        keep: usize,
        v: usize,
        x: &mut Lu,
    ) {
        while open.len() > keep {
            let Some(f) = open.pop() else { return };
            let fragment = &mut self.fragments[f];
            let node = &nodes[fragment.node];
            let b = &engine.tree[node.id];
            let rtl = *b.style.direction() == Direction::Rtl;
            fragment.last = v - 1;
            fragment.has_right = ends[fragment.node].1 == fragment.last && if rtl { node.opens } else { node.closes };
            if fragment.has_right {
                *x += b.padding.right + b.border.right;
            }
            fragment.right = *x;
            if fragment.has_right {
                *x += b.margin.right;
            }
        }
    }
}

/// Las cajas que contienen a otra dentro de la línea, de fuera a dentro y con ella incluida.
fn chain(nodes: &[Node], mut node: usize) -> Vec<usize> {
    let mut out = Vec::new();
    while node != 0 {
        out.push(node);
        node = nodes[node].parent;
    }
    out.reverse();
    out
}

/// Lo que queda de un texto en `room`, y cuánto mide. `None` si no cabe ninguna letra, salvo que sea lo primero de la línea: entonces deja
/// una, porque algo hay que enseñar.
fn shorten(text: &Text, room: Lu, is_first: bool) -> Option<(Text, Lu)> {
    let range = text.range.start - text.base..text.range.end - text.base;
    let shaped = Shaped::from_runs(text.runs.clone(), range.clone(), text.rtl);
    let mut cut = shaped.fit(range.start, room);
    if cut <= range.start {
        if !is_first {
            return None;
        }
        cut = shaped.after_first(range.start);
    }
    let kept = range.start..cut;
    let width = shaped.width(kept.clone());
    let range = kept.start + text.base..kept.end + text.base;
    Some((Text { range, runs: shaped.slice(kept, 0), ..text.clone() }, width))
}

/// La alineación de una línea. La última de un texto justificado no se estira.
pub(in crate::inline) fn used_align(style: &ComputedStyle, is_last: bool) -> TextAlign {
    let all = *style.text_align();
    if !is_last {
        return all;
    }
    match style.text_align_last() {
        TextAlignLast::Auto if all == TextAlign::Justify => TextAlign::Start,
        TextAlignLast::Auto => all,
        TextAlignLast::Start => TextAlign::Start,
        TextAlignLast::End => TextAlign::End,
        TextAlignLast::Left => TextAlign::Left,
        TextAlignLast::Right => TextAlign::Right,
        TextAlignLast::Center => TextAlign::Center,
        TextAlignLast::Justify => TextAlign::Justify,
    }
}

/// Cuánto se separa la línea del borde izquierdo si sobran `free`. Lo que no cabe se sale siempre por el final de la línea.
pub(crate) fn align_shift(align: TextAlign, rtl: bool, free: Lu) -> Lu {
    let to_right = match align {
        TextAlign::Start | TextAlign::Justify => rtl,
        TextAlign::End => !rtl,
        TextAlign::Left | TextAlign::WebkitLeft => false,
        TextAlign::Right | TextAlign::WebkitRight => true,
        TextAlign::Center | TextAlign::WebkitCenter => {
            return if free > Lu::ZERO {
                free / 2
            } else if rtl {
                free
            } else {
                Lu::ZERO
            };
        }
    };
    match (rtl, to_right) {
        (false, true) => free.non_negative(),
        (false, false) => Lu::ZERO,
        (true, true) => free,
        (true, false) => free.min(Lu::ZERO),
    }
}

/// Ideogramas y sílabas de chino, japonés y coreano, que se pueden separar unos de otros al justificar.
fn is_ideograph(c: char) -> bool {
    matches!(u32::from(c), 0x2e80..=0x312f | 0x3190..=0x31ff | 0x3220..=0xa4cf | 0xf900..=0xfaff | 0xfe30..=0xfe4f
        | 0xff01..=0xff60 | 0x20000..=0x3ffff)
}
