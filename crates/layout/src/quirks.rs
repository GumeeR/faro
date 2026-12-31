//! Lo que cambia en las páginas antiguas, las que no empiezan por `<!DOCTYPE html>` (Quirks Mode §3.5, §3.6 y §3.7).
//!
//! `<html>` llena la ventana y `<body>` llena `<html>`, y los porcentajes de altura atraviesan los contenedores que no dicen la suya.
//! Los márgenes que el navegador pone a los párrafos y a los títulos no cuentan al principio de `<body>` ni en los bordes de una celda: las
//! páginas de entonces metían un `<p>` en cada una y contaban con que no la separara de nada.

use faro_base::{Lu, Sides};
use faro_css::values::BoxSizing;
use faro_dom::{Name, QuirksMode, names};

use crate::block::Margin;
use crate::engine::{Engine, Frame, Space};
use crate::tree::{BoxId, BoxKind, Source};

/// Los elementos a los que el navegador pone esos márgenes. Los de `<figure>`, `<hr>` y `<form>` sí cuentan siempre.
const QUIRKY_AT_START: [Name; 12] = [
    names::UL,
    names::OL,
    names::DL,
    names::DIR,
    names::MENU,
    names::BLOCKQUOTE,
    names::H1,
    names::H2,
    names::H3,
    names::H4,
    names::H5,
    names::H6,
];

/// Los que además lo pierden al final de una celda. La norma no hace distinciones; Chromium sí.
const QUIRKY: [Name; 5] = [names::P, names::PRE, names::LISTING, names::PLAINTEXT, names::XMP];

impl Engine<'_> {
    pub fn is_quirky(&self) -> bool {
        self.document.quirks() == QuirksMode::Quirks
    }

    /// Es `<body>` o una celda en una página antigua.
    pub fn drops_quirky_margins(&self, id: BoxId) -> bool {
        self.is_quirky()
            && match (&self.tree[id].kind, self.tree[id].source) {
                (BoxKind::TableCell(_), _) => true,
                (_, Source::Element(node)) => self.document.body(self.document.root()) == Some(node),
                _ => false,
            }
    }

    /// El margen de arriba de una caja, para juntarlo con otros.
    pub fn margin_above(&self, id: BoxId, margin: Lu) -> Margin {
        self.margin_of(id, margin, |own| own.top)
    }

    /// El de abajo.
    pub fn margin_below(&self, id: BoxId, margin: Lu) -> Margin {
        self.margin_of(id, margin, |own| own.bottom)
    }

    fn margin_of(&self, id: BoxId, margin: Lu, side: fn(Sides<bool>) -> bool) -> Margin {
        let b = &self.tree[id];
        let Source::Element(node) = b.source else { return Margin::of(margin) };
        if !self.is_quirky() || margin <= Lu::ZERO || side(b.style.authored_margins()) {
            return Margin::of(margin);
        }
        let is_one_of = |names: &[Name]| names.iter().any(|name| self.document.is_html(node, name));
        match () {
            () if is_one_of(&QUIRKY) => Margin::quirky(margin),
            () if is_one_of(&QUIRKY_AT_START) => Margin::quirky_start(margin),
            () => Margin::of(margin),
        }
    }

    /// Es `<html>` o `<body>` en una página antigua, y tiene que ser tan alto como lo que lo contiene.
    pub fn fills_window(&self, id: BoxId) -> bool {
        let b = &self.tree[id];
        if !self.is_quirky() || !b.style.height().is_auto() {
            return false;
        }
        let Source::Element(node) = b.source else { return false };
        let (document, root) = (self.document, self.document.root());
        let is_flowing = !b.inline_level && b.float.is_none() && !b.is_out_of_flow();
        let is_body = || {
            document.body(root) == Some(node)
                && !matches!(b.kind, BoxKind::Table(_))
                && b.parent().is_some_and(|p| self.tree[p].is_topmost())
        };
        is_flowing && (document.document_element(root) == Some(node) || is_body())
    }

    /// Completa las medidas de una caja con `height: auto`, antes de mirar lo que lleva dentro.
    pub fn apply_quirks(&self, frame: &mut Frame, space: &Space) {
        let b = &self.tree[frame.id];
        if !self.is_quirky() || frame.height.is_some() || frame.percent_height.is_some() || !b.style.height().is_auto()
        {
            return;
        }
        if self.fills_window(frame.id) {
            let Some(outer) = space.percent.height else { return };
            let own = (outer - frame.edges.margin.vertical() - frame.insets().vertical()).non_negative();
            frame.percent_height = Some(own.min(frame.max_height).max(frame.min_height));
            if b.establishes_context() && !space.ignores_height {
                frame.min_height = frame.min_height.max(own.min(frame.max_height));
            }
            return;
        }
        let stops = matches!(b.kind, BoxKind::TableCell(_) | BoxKind::Flex | BoxKind::Grid) || b.is_out_of_flow();
        if !stops && b.source != Source::Anonymous {
            frame.percent_height = space.percent.height;
        }
    }

    /// Cuánto crece una celda por encima de la altura que pide: su relleno y su borde, que en una página antigua ya van contados en ella
    /// (Quirks Mode §3.12).
    pub fn cell_insets(&self, id: BoxId, insets: Lu) -> Lu {
        let b = &self.tree[id];
        let is_cell = matches!((&b.kind, b.source), (BoxKind::TableCell(_), Source::Element(_)));
        // Con `box-sizing: border-box` ya se han descontado de lo que pide.
        let is_cell = is_cell && *b.style.box_sizing() == BoxSizing::ContentBox;
        if self.is_quirky() && is_cell { Lu::ZERO } else { insets }
    }

    /// Alto de la caja de borde de un `<body>` que comparte márgenes con lo que lleva dentro: llega hasta el final de `<html>`, contando el
    /// margen de abajo con el que de verdad se queda. `top` y `end` son su borde de arriba y donde acaba `<html>`.
    pub fn stretched_body(&self, frame: &Frame, top: Lu, end: Lu, trailing: Margin) -> Lu {
        let own = end
            - top
            - self.margin_below(frame.id, frame.edges.margin.bottom).with(trailing).total()
            - frame.insets().vertical();
        own.min(frame.max_height)
    }
}
