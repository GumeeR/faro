//! El texto y sus posiciones: rangos, cursor y selección.

use std::ops::Range;

use faro_base::{Lu, Point, Rect};
use faro_dom::NodeId;
use faro_unicode::{next_grapheme, previous_grapheme};

use super::Until;
use crate::inline::Stops;
use crate::scroll::ScrollOffsets;
use crate::tree::{BoxId, BoxKind, LayoutTree, LineItem, Source, TextFragment, TextRole};

/// Un sitio entre dos letras del documento.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct TextPosition {
    /// El nodo de texto. En un campo de formulario, el elemento.
    pub node: NodeId,
    /// Posición en su texto, en bytes.
    pub offset: u32,
}

impl LayoutTree {
    /// Lo que ocupa en la ventana una parte de un nodo de texto (`Range.getClientRects`). `range` son bytes del texto del nodo; si está vacío,
    /// da una raya sin ancho. En un campo de formulario, son los del texto que se ve en él.
    pub fn text_rects(&self, node: NodeId, range: Range<u32>, scroll: &ScrollOffsets) -> Vec<Rect> {
        let mut out = Vec::new();
        for id in self.texts_of(node) {
            let (BoxKind::Text(data), Some(container)) = (&self[id].kind, self.container(id)) else { continue };
            let mut shown = data.offsets.to_shown(range.start)..data.offsets.to_shown(range.end);
            let text = &*data.text;
            let is_whole = |at: u32| text.is_char_boundary(at as usize);
            if shown.start < shown.end && is_whole(shown.start) && is_whole(shown.end) {
                // Un trozo de una letra con acentos, o de un emoji de varias piezas, ocupa lo que la letra entera.
                let start = previous_grapheme(text, next_grapheme(text, shown.start as usize)) as u32;
                let end = next_grapheme(text, previous_grapheme(text, shown.end as usize)) as u32;
                shown = start..end;
            }
            let stuck = self.stuck_offset(id, scroll) - self.scroll_offset(container, scroll);
            let rects = self.shown_rects(id, container, shown).into_iter().map(|r| r.translate(stuck)).collect();
            out.extend(self.raise(container, rects, Until::Viewport(scroll)));
        }
        out
    }

    /// Lo que se lee de una parte de un nodo de texto: con los espacios juntos, sin los que sobran y con las letras que pone `text-transform`. `range`
    /// son bytes suyos. De un campo de formulario, lo que enseña.
    pub fn shown_text(&self, node: NodeId, range: Range<u32>) -> String {
        let mut out = String::new();
        for id in self.texts_of(node) {
            let BoxKind::Text(data) = &self[id].kind else { continue };
            let shown = data.offsets.to_shown(range.start)..data.offsets.to_shown(range.end);
            out.push_str(data.text.get(shown.start as usize..shown.end as usize).unwrap_or_default());
        }
        out
    }

    /// Lo mismo con las letras del documento, aunque `text-transform` enseñe otras. `text` es todo lo que pone en el nodo.
    pub fn written_text(&self, node: NodeId, text: &str, range: Range<u32>) -> String {
        let mut out = String::new();
        let wanted = range.start as usize..range.end as usize;
        for id in self.texts_of(node) {
            let BoxKind::Text(data) = &self[id].kind else { continue };
            for (shown, source) in data.offsets.seen() {
                let (start, end) = (source.start.max(wanted.start), source.end.min(wanted.end));
                let piece = if start < end { text.get(start..end).unwrap_or_default() } else { "" };
                // Un salto de línea o un tabulador que se ven como un espacio.
                let is_flat = data.text.get(shown).is_some_and(|shown| !shown.contains(['\n', '\t']));
                out.extend(piece.chars().map(|c| if is_flat && matches!(c, '\n' | '\t' | '\r') { ' ' } else { c }));
            }
        }
        out
    }

    /// Las cajas de texto de un nodo de texto, o las que enseñan lo escrito en un campo.
    fn texts_of(&self, node: NodeId) -> Vec<BoxId> {
        let mut out = Vec::new();
        let mut pending: Vec<BoxId> = self.boxes_of(node).iter().rev().copied().collect();
        while let Some(id) = pending.pop() {
            match self[id].source {
                Source::Text(_) => out.push(id),
                Source::Generated(owner) if owner == node && matches!(self[id].kind, BoxKind::Text(_)) => out.push(id),
                Source::Element(owner) if owner != node => {}
                _ => pending.extend(self[id].children().iter().rev()),
            }
        }
        out
    }

    /// Lo mismo con una parte del texto que se ve, en las coordenadas del contenedor.
    fn shown_rects(&self, id: BoxId, container: BoxId, range: Range<u32>) -> Vec<Rect<Lu>> {
        let mut out: Vec<Rect<Lu>> = Vec::new();
        for (line, item) in self.pieces_in_lines(id) {
            let LineItem::Text(text) = item else { continue };
            if text.role == TextRole::Ellipsis {
                continue;
            }
            let shift = self.column_shift(container, line.rect.y);
            if text.role == TextRole::Hyphen {
                // El guion que se añade al partir una palabra va con la última letra.
                if range.start < text.range.end
                    && range.end >= text.range.end
                    && let Some(last) = out.last_mut()
                {
                    *last = last.union(&text.rect.translate(shift));
                }
                continue;
            }
            let (from, to) = (range.start.max(text.range.start), range.end.min(text.range.end));
            if from < to || (from == to && range.is_empty()) {
                out.push(text.part(from..to).translate(shift));
            }
        }
        out
    }

    /// El sitio más cercano a un punto dentro del texto de una caja o de sus descendientes. El punto va en las coordenadas de la caja, o en las
    /// de su contenedor si está hecha de trozos. `None` si no contiene texto.
    pub fn text_position_near(&self, id: BoxId, p: Point) -> Option<TextPosition> {
        let start = if self[id].is_fragmented() { self.container(id)? } else { id };
        // Se busca la línea más cercana en altura, y en esa línea el trozo más cercano a lo ancho.
        let mut best: Option<((f32, f32), TextPosition)> = None;
        let mut pending = vec![(start, p)];
        while let Some((id, p)) = pending.pop() {
            for line in &self[id].lines {
                let line_distance = distance(line.rect.y, line.rect.bottom(), p.y);
                if best.as_ref().is_some_and(|((dy, _), _)| line_distance > *dy) {
                    continue;
                }
                for item in &line.items {
                    let LineItem::Text(text) = item else { continue };
                    let far = (line_distance, distance(text.rect.x, text.rect.right(), p.x));
                    if text.role != TextRole::Content || best.as_ref().is_some_and(|(d, _)| *d <= far) {
                        continue;
                    }
                    best = self.position_in_fragment(text, p.x).map(|position| (far, position)).or(best);
                }
            }
            for &child in self[id].children() {
                if self[child].is_fragmented() || self[child].is_out_of_flow() {
                    continue;
                }
                pending.push((child, p - self[child].rect.origin().to_f32()));
            }
        }
        best.map(|(_, position)| position)
    }

    /// El sitio de un trozo de texto más cercano a una x de su contenedor.
    pub fn position_in_fragment(&self, text: &TextFragment, x: f32) -> Option<TextPosition> {
        let BoxKind::Text(data) = &self[text.id].kind else { return None };
        let (Source::Text(node) | Source::Generated(node)) = self[text.id].source else { return None };
        let inside = x - text.rect.x.to_f32();
        let advance = if text.rtl { text.rect.width.to_f32() - inside } else { inside };
        let shown = Stops::new(&text.runs, text.range.clone(), text.rtl).nearest(advance);
        Some(TextPosition { node, offset: data.offsets.to_source(shown) })
    }
}

impl TextFragment {
    /// Lo que ocupa una parte del trozo, con `range` en bytes del texto que se ve.
    pub fn part(&self, range: Range<u32>) -> Rect<Lu> {
        let stops = Stops::new(&self.runs, self.range.clone(), self.rtl);
        // Los extremos del trozo son exactos; los de dentro se redondean hacia fuera.
        let at = |at: u32, up: bool| match at {
            at if at <= self.range.start => Lu::ZERO,
            at if at >= self.range.end => self.rect.width,
            at if up => Lu::from_f32_ceil(stops.x_at(at)),
            at => Lu::from_f32(stops.x_at(at)),
        };
        let (from, to) = (at(range.start, false), at(range.end, true).max(at(range.start, false)));
        let to = if range.is_empty() { from } else { to };
        let x = if self.rtl { self.rect.right() - to } else { self.rect.x + from };
        Rect::new(x, self.rect.y, to - from, self.rect.height)
    }
}

fn distance(low: Lu, high: Lu, at: f32) -> f32 {
    (low.to_f32() - at).max(at - high.to_f32()).max(0.0)
}
