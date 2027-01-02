//! Lo que se lee en una parte de la página: lo que dice la selección y lo que se copia.
//!
//! Las reglas son las de Chromium: un salto donde empieza y donde acaba cada bloque, otro más detrás de un párrafo, y un tabulador entre las celdas de una fila.
//! No cuenta lo que no se ve ni lo que no se deja elegir.

use std::cell::OnceCell;
use std::ops::Range;
use std::vec::IntoIter;

use faro_base::Lu;
use faro_css::values::{Display, DisplayInside, DisplayOutside, Overflow, UserSelect, Visibility};
use faro_dom::{Document, Namespace, NodeId, names};
use faro_layout::{BoxKind, LayoutBox, LayoutTree};

use super::Core;
use crate::fields;
use crate::input::byte_at;

/// Para qué se lee.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(crate) enum Reading {
    /// `Selection.toString()`: lo que hay en el documento, sin entrar en los componentes ni en los campos.
    Selection,
    /// Copiar: lo que enseña la pantalla, con lo de dentro de los componentes y de los campos y con lo que dice `alt` de cada imagen. Las letras van como están
    /// escritas, aunque `text-transform` enseñe otras, y los espacios que no se parten, como los demás.
    Clipboard,
}

/// Un extremo de lo que se lee.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Edge {
    /// Justo delante de un nodo.
    Before(NodeId),
    /// Detrás de todo lo que lleva dentro un nodo.
    Last(NodeId),
    /// Dentro de un texto, a tantos bytes.
    Within(NodeId, usize),
}

impl Edge {
    /// Como los cuentan los rangos: en unidades UTF-16 dentro de un texto, y en hijos en lo demás.
    fn new(document: &Document, (node, offset): (NodeId, u32)) -> Edge {
        match document.text(node) {
            Some(text) => Edge::Within(node, byte_at(text, offset as usize)),
            None => document.children(node).nth(offset as usize).map_or(Edge::Last(node), Edge::Before),
        }
    }
}

enum Step {
    Enter(NodeId),
    Leave(NodeId),
}

/// Un nodo en el que se está.
struct Open {
    node: NodeId,
    /// Los hijos que quedan por ver.
    rest: IntoIter<NodeId>,
    /// No enseña nada de lo que lleva dentro: lo recorta y no mide nada.
    is_shut: bool,
}

/// Un recorrido por el documento, o por lo que se ve de él: el árbol plano.
struct Walk<'a> {
    document: &'a Document,
    is_flat: bool,
    /// De fuera adentro.
    open: Vec<Open>,
}

impl Walk<'_> {
    fn parent(&self, node: NodeId) -> Option<NodeId> {
        if self.is_flat { self.document.flat_parent(node) } else { self.document.parent(node) }
    }

    fn children(&self, node: NodeId) -> Vec<NodeId> {
        if self.is_flat { self.document.flat_children(node) } else { self.document.children(node).collect() }
    }

    fn next(&mut self) -> Option<Step> {
        match self.open.last_mut()?.rest.next() {
            Some(child) => Some(Step::Enter(child)),
            None => self.open.pop().map(|open| Step::Leave(open.node)),
        }
    }
}

struct Reader<'a> {
    core: &'a Core,
    tree: &'a LayoutTree,
    reading: Reading,
    walk: Walk<'a>,
    from: Edge,
    out: String,
    /// Hasta dónde llega lo último que se ve. Detrás solo puede haber separaciones.
    seen: usize,
    has_text: bool,
    /// En la línea del principio ya había algo delante.
    is_following: OnceCell<bool>,
}

impl Core {
    /// Lo que se lee entre dos puntos del documento.
    pub fn read(&mut self, from: (NodeId, u32), to: (NodeId, u32), reading: Reading) -> String {
        let text = self.with_view(|core, view| {
            let (from, to) = (Edge::new(&core.document, from), Edge::new(&core.document, to));
            let read = |is_flat| Reader::new(core, &view.tree, reading, is_flat, from)?.read(to);
            // Un extremo puede no verse, o quedar en la pantalla al revés que en el documento.
            let found = if reading == Reading::Clipboard { read(true) } else { None };
            found.or_else(|| read(false))
        });
        let text = text.flatten().unwrap_or_default();
        if reading == Reading::Clipboard { text.replace('\u{a0}', " ") } else { text }
    }

    /// Lo que enseña un campo. Nada si no se ve.
    pub fn read_field(&mut self, field: NodeId) -> String {
        self.with_view(|_, view| view.tree.shown_text(field, 0..u32::MAX)).unwrap_or_default()
    }
}

impl<'a> Reader<'a> {
    /// `None` si el principio no está en el árbol que se recorre.
    fn new(core: &'a Core, tree: &'a LayoutTree, reading: Reading, is_flat: bool, from: Edge) -> Option<Reader<'a>> {
        let walk = Walk { document: &core.document, is_flat, open: Vec::new() };
        let is_following = OnceCell::new();
        let mut reader =
            Reader { core, tree, reading, walk, from, out: String::new(), seen: 0, has_text: false, is_following };
        let (mut at, mut rest) = match from {
            Edge::Last(node) => (node, Vec::new()),
            Edge::Before(node) | Edge::Within(node, _) => {
                let parent = reader.walk.parent(node)?;
                let children = reader.walk.children(parent);
                (parent, children.into_iter().skip_while(|child| *child != node).collect())
            }
        };
        let mut path = Vec::new();
        loop {
            path.push((at, rest));
            let Some(parent) = reader.walk.parent(at) else { break };
            rest = reader.walk.children(parent).into_iter().skip_while(|child| *child != at).skip(1).collect();
            at = parent;
        }
        if is_flat && at != core.document.root() {
            return None;
        }
        path.into_iter().rev().for_each(|(node, rest)| reader.open(node, rest));
        Some(reader)
    }

    /// `None` si no se llega al final.
    fn read(mut self, to: Edge) -> Option<String> {
        loop {
            match self.walk.next()? {
                Step::Enter(node) if to == Edge::Before(node) => break,
                Step::Leave(node) if to == Edge::Last(node) => break,
                Step::Leave(node) => self.leave(node),
                Step::Enter(node) => {
                    let Some(text) = self.core.document.text(node) else {
                        self.enter(node);
                        continue;
                    };
                    let at =
                        |edge: Edge| if let Edge::Within(own, at) = edge { (own == node).then_some(at) } else { None };
                    let (start, end) = (at(self.from), at(to));
                    let shown = self.shown(node, text, start.unwrap_or(0)..end.unwrap_or(text.len()));
                    self.add(&shown);
                    if end.is_some() {
                        break;
                    }
                }
            }
        }
        // Lo que separa de lo siguiente solo cuenta si se llega hasta ello.
        if self.out.len() > self.seen && !self.goes_on(to) {
            self.out.truncate(self.seen);
        }
        Some(self.out)
    }

    fn open(&mut self, node: NodeId, rest: Vec<NodeId>) {
        let was_shut = self.walk.open.last().is_some_and(|open| open.is_shut);
        let is_shut = self.box_of(node).map_or(was_shut, |b| {
            let is_empty = b.rect.width <= Lu::ZERO || b.rect.height <= Lu::ZERO;
            was_shut && !b.is_out_of_flow() || is_empty && b.overflow.iter().any(|o| *o != Overflow::Visible)
        });
        self.walk.open.push(Open { node, rest: rest.into_iter(), is_shut });
    }

    fn open_all(&mut self, node: NodeId) {
        self.open(node, self.walk.children(node));
    }

    fn box_of(&self, node: NodeId) -> Option<&'a LayoutBox> {
        self.tree.box_of(node).map(|id| &self.tree[id])
    }

    /// Lo que se lee de una parte de un nodo de texto en el que se está.
    fn shown(&self, node: NodeId, text: &str, range: Range<usize>) -> String {
        let document = &self.core.document;
        let owner = document.flat_parent(node);
        let Some(style) = owner.and_then(|owner| self.core.styles.style(owner)) else { return String::new() };
        let is_shut = self.walk.open.last().is_some_and(|open| open.is_shut);
        if is_shut || *style.visibility() != Visibility::Visible || *style.user_select() == UserSelect::None {
            return String::new();
        }
        if owner.and_then(|owner| drawn_name(document, owner)).is_some() {
            return text[range].split_whitespace().collect::<Vec<_>>().join(" ");
        }
        let bytes = range.start as u32..range.end as u32;
        match self.reading {
            Reading::Selection => self.tree.shown_text(node, bytes),
            Reading::Clipboard => self.tree.written_text(node, text, bytes),
        }
    }

    fn add(&mut self, text: &str) {
        if !text.is_empty() {
            self.out.push_str(text);
            (self.seen, self.has_text) = (self.out.len(), true);
        }
    }

    /// Separa lo que viene de lo que hay delante. En una línea recién empezada no hace falta.
    fn separate(&mut self, separator: char) {
        let is_open = if self.out.is_empty() { self.is_following() } else { !self.out.ends_with('\n') };
        if is_open {
            self.out.push(separator);
        }
    }

    fn enter(&mut self, node: NodeId) {
        let document = &self.core.document;
        let Some(style) = self.core.styles.style(node) else { return };
        let Some(b) = self.box_of(node) else {
            match drawn_name(document, node) {
                Some("text") if *style.display() != Display::None => self.separate('\n'),
                Some(_) if *style.display() != Display::None => {}
                _ if *style.display() == Display::Contents => {}
                _ => return,
            }
            return self.open_all(node);
        };
        if matches!(b.kind, BoxKind::LineBreak) {
            // El final de la línea es el de lo que hay en ella.
            self.seen = self.out.len();
            self.out.push('\n');
        } else if self.is_leaf(node, b) {
            self.read_leaf(node);
        } else {
            match b.kind {
                BoxKind::TableCell(_) => self.separate('\t'),
                _ if self.is_block(node, b) => self.separate('\n'),
                _ if is_inline_table(b) => self.separate(' '),
                _ => {}
            }
            self.open_all(node);
        }
    }

    fn leave(&mut self, node: NodeId) {
        let document = &self.core.document;
        let is_block = match self.box_of(node) {
            Some(b) if is_inline_table(b) => return self.out.push(' '),
            Some(b) => self.is_block(node, b),
            None => drawn_name(document, node) == Some("text"),
        };
        if is_block && self.has_text {
            self.end_block(document.is_html(node, &names::P));
        }
    }

    fn end_block(&mut self, is_paragraph: bool) {
        if !self.out.ends_with('\n') {
            self.out.push('\n');
        }
        if is_paragraph {
            self.out.push('\n');
        }
    }

    /// Una imagen o un control: nada de lo que lleve dentro es texto del documento.
    fn is_leaf(&self, node: NodeId, b: &LayoutBox) -> bool {
        let document = &self.core.document;
        matches!(document.html_name(node), Some(&names::IMG | &names::INPUT | &names::TEXTAREA | &names::SELECT))
            || matches!(b.kind, BoxKind::Replaced(_)) && drawn_name(document, node).is_none()
    }

    fn read_leaf(&mut self, node: NodeId) {
        self.seen = self.out.len();
        if self.reading != Reading::Clipboard {
            return;
        }
        let document = &self.core.document;
        let is_image = document.is_html(node, &names::IMG)
            || document.is_html(node, &names::INPUT) && fields::input_type(document, node) == "image";
        if is_image {
            let alt = document.element(node).and_then(|element| element.attr(&names::ALT));
            self.add(alt.unwrap_or_default());
        } else if fields::is_typed(document, node) || document.is_html(node, &names::SELECT) {
            // Lo escrito en un campo va en su propia línea.
            self.separate('\n');
            let written = self.tree.shown_text(node, 0..u32::MAX);
            let hint = document.element(node).and_then(|element| element.attr(&names::PLACEHOLDER));
            self.add(if written.is_empty() { hint.unwrap_or_default() } else { &written });
            // Uno vacío de una sola línea no aparta nada si es lo primero.
            if !self.out.is_empty() || document.is_html(node, &names::TEXTAREA) {
                self.end_block(false);
            }
        }
    }

    /// Ocupa su propia línea.
    fn is_block(&self, node: NodeId, b: &LayoutBox) -> bool {
        let is_part = matches!(
            b.kind,
            BoxKind::Text(_) | BoxKind::TableCell(_) | BoxKind::TableColumn | BoxKind::TableColumnGroup
        );
        let is_placed = b.float.is_some() || b.is_out_of_flow();
        !b.inline_level && !is_part && !is_placed && !self.core.document.is_html(node, &names::BODY)
    }

    /// Delante del principio, en su misma línea, ya se ve algo.
    fn is_following(&self) -> bool {
        *self.is_following.get_or_init(|| {
            let mut at = match self.from {
                Edge::Within(node, at) => {
                    let text = self.core.document.text(node).unwrap_or_default();
                    if !self.shown(node, text, 0..at).is_empty() {
                        return true;
                    }
                    node
                }
                Edge::Before(node) => node,
                Edge::Last(node) => {
                    let inside = self.walk.children(node);
                    match inside.into_iter().rev().find_map(|child| self.ends_in_text(child)) {
                        Some(found) => return found,
                        None if self.box_of(node).is_some_and(|b| !b.inline_level) => return false,
                        None => node,
                    }
                }
            };
            while let Some(parent) = self.walk.parent(at) {
                let before = self.walk.children(parent).into_iter().take_while(|child| *child != at);
                let before = before.collect::<Vec<_>>();
                if let Some(found) = before.iter().rev().find_map(|child| self.ends_in_text(*child)) {
                    return found;
                }
                if self.box_of(parent).is_some_and(|b| !b.inline_level) {
                    return false;
                }
                at = parent;
            }
            false
        })
    }

    /// Lo último de un nodo es algo que se ve en la línea, o es un bloque o un salto. `None` si no hay nada.
    fn ends_in_text(&self, node: NodeId) -> Option<bool> {
        let document = &self.core.document;
        if let Some(text) = document.text(node) {
            return (!self.shown(node, text, 0..text.len()).is_empty()).then_some(true);
        }
        match self.box_of(node) {
            Some(b) if matches!(b.kind, BoxKind::LineBreak) || self.is_block(node, b) => Some(false),
            Some(b) if self.is_leaf(node, b) => Some(true),
            _ => self.walk.children(node).into_iter().rev().find_map(|child| self.ends_in_text(child)),
        }
    }

    /// Detrás del final, en su mismo bloque, aún se ve algo.
    fn goes_on(&mut self, to: Edge) -> bool {
        let document = &self.core.document;
        let (holder, mut step) = match to {
            Edge::Before(node) => (self.walk.parent(node), Some(Step::Enter(node))),
            Edge::Last(node) => (Some(node), Some(Step::Leave(node))),
            Edge::Within(node, at) => {
                let text = document.text(node).unwrap_or_default();
                if !self.shown(node, text, at..text.len()).is_empty() {
                    return true;
                }
                (self.walk.parent(node), self.walk.next())
            }
        };
        let block = std::iter::successors(holder, |node| self.walk.parent(*node))
            .find(|node| self.box_of(*node).is_some_and(|b| !b.inline_level));
        while let Some(now) = step {
            match now {
                Step::Leave(node) if Some(node) == block => return false,
                Step::Leave(_) => {}
                Step::Enter(node) => match (document.text(node), self.box_of(node)) {
                    (Some(text), _) if !self.shown(node, text, 0..text.len()).is_empty() => return true,
                    (Some(_), _) => {}
                    (None, Some(b)) if matches!(b.kind, BoxKind::LineBreak) || self.is_leaf(node, b) => return true,
                    _ => self.open_all(node),
                },
            }
            step = self.walk.next();
        }
        false
    }
}

fn is_inline_table(b: &LayoutBox) -> bool {
    let (outside, inside) = (DisplayOutside::Inline, DisplayInside::Table);
    matches!(b.style.display(), Display::Box { outside: o, inside: i, .. } if *o == outside && *i == inside)
}

/// El nombre de lo que lleva letras en un dibujo, o puede contenerlas.
fn drawn_name(document: &Document, node: NodeId) -> Option<&str> {
    let element = document.element(node).filter(|element| *element.namespace() == Namespace::Svg)?;
    let name: &str = element.local_name();
    matches!(name, "svg" | "g" | "a" | "switch" | "text" | "tspan" | "textPath").then_some(name)
}
