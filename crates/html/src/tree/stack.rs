//! La pila de elementos abiertos y las preguntas que se le hacen.

use faro_dom::{Name, NodeId, names};

use super::Place;

/// Espacio de nombres de un elemento que puede salir del analizador.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Space {
    Html,
    Svg,
    MathMl,
}

/// Un elemento abierto. Guarda su nombre para no tener que ir a buscarlo al documento, que además un guion puede haber cambiado.
#[derive(Debug, Clone)]
pub(crate) struct Open {
    pub id: NodeId,
    pub space: Space,
    pub name: Name,
    /// Dónde van sus hijos si no es dentro de él. Solo pasa en una `<template>`: a su contenido, a la raíz de sombra que declara o al hueco
    /// que rellena.
    pub contents: Option<Place>,
    /// Es un `<annotation-xml>` cuyo `encoding` dice que dentro hay HTML.
    pub holds_html: bool,
}

impl Open {
    /// Un elemento de HTML corriente.
    pub fn html(id: NodeId, name: Name) -> Open {
        Open { id, space: Space::Html, name, contents: None, holds_html: false }
    }

    pub fn is_html(&self, name: &Name) -> bool {
        self.space == Space::Html && self.name == *name
    }

    /// Uno de estos elementos de HTML.
    pub fn is_any(&self, known: &[Name]) -> bool {
        self.space == Space::Html && known.contains(&self.name)
    }

    /// Dónde van sus hijos.
    pub fn inside(&self) -> Place {
        self.contents.unwrap_or(Place { parent: self.id, before: None })
    }

    /// Si lo que no es de una tabla no cabe directamente en él y hay que sacarlo delante de la tabla.
    pub fn fosters(&self) -> bool {
        self.is_any(&[names::TABLE, names::TBODY, names::TFOOT, names::THEAD, names::TR])
    }

    /// «HTML integration point»: elemento de SVG o MathML cuyo contenido vuelve a ser HTML.
    pub fn is_html_integration_point(&self) -> bool {
        match self.space {
            Space::Html => false,
            Space::Svg => matches!(self.name, names::FOREIGN_OBJECT | names::DESC | names::TITLE),
            Space::MathMl => self.holds_html,
        }
    }

    /// «MathML text integration point»: elemento de MathML que contiene texto, y en el que caben etiquetas de HTML.
    pub fn is_text_integration_point(&self) -> bool {
        self.space == Space::MathMl && matches!(self.name, names::MI | names::MO | names::MN | names::MS | names::MTEXT)
    }

    /// La categoría «special»: los que una etiqueta de cierre desconocida no puede atravesar.
    pub fn is_special(&self) -> bool {
        match self.space {
            Space::Html => is_special_html(&self.name),
            Space::Svg => self.is_html_integration_point(),
            Space::MathMl => self.is_text_integration_point() || self.name == names::ANNOTATION_XML,
        }
    }

    /// Los que cierran el paso al buscar si algo está «in scope».
    fn is_scope_marker(&self) -> bool {
        match self.space {
            Space::Html => matches!(
                self.name,
                names::APPLET
                    | names::CAPTION
                    | names::HTML
                    | names::TABLE
                    | names::TD
                    | names::TH
                    | names::MARQUEE
                    | names::OBJECT
                    | names::SELECT
                    | names::TEMPLATE
            ),
            _ => self.is_special(),
        }
    }
}

/// La norma añade `<search>`, que Chromium trata aquí como un elemento cualquiera.
fn is_special_html(name: &Name) -> bool {
    matches!(
        *name,
        names::ADDRESS
            | names::APPLET
            | names::AREA
            | names::ARTICLE
            | names::ASIDE
            | names::BASE
            | names::BASEFONT
            | names::BGSOUND
            | names::BLOCKQUOTE
            | names::BODY
            | names::BR
            | names::BUTTON
            | names::CAPTION
            | names::CENTER
            | names::COL
            | names::COLGROUP
            | names::DD
            | names::DETAILS
            | names::DIR
            | names::DIV
            | names::DL
            | names::DT
            | names::EMBED
            | names::FIELDSET
            | names::FIGCAPTION
            | names::FIGURE
            | names::FOOTER
            | names::FORM
            | names::FRAME
            | names::FRAMESET
            | names::H1
            | names::H2
            | names::H3
            | names::H4
            | names::H5
            | names::H6
            | names::HEAD
            | names::HEADER
            | names::HGROUP
            | names::HR
            | names::HTML
            | names::IFRAME
            | names::IMG
            | names::INPUT
            | names::KEYGEN
            | names::LI
            | names::LINK
            | names::LISTING
            | names::MAIN
            | names::MARQUEE
            | names::MENU
            | names::META
            | names::NAV
            | names::NOEMBED
            | names::NOFRAMES
            | names::NOSCRIPT
            | names::OBJECT
            | names::OL
            | names::P
            | names::PARAM
            | names::PLAINTEXT
            | names::PRE
            | names::SCRIPT
            | names::SECTION
            | names::SELECT
            | names::SOURCE
            | names::STYLE
            | names::SUMMARY
            | names::TABLE
            | names::TBODY
            | names::TD
            | names::TEMPLATE
            | names::TEXTAREA
            | names::TFOOT
            | names::TH
            | names::THEAD
            | names::TITLE
            | names::TR
            | names::TRACK
            | names::UL
            | names::WBR
            | names::XMP
    )
}

/// Hasta dónde se busca un elemento abierto.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Scope {
    /// «In scope».
    Default,
    /// Para `<li>`: una lista también cierra el paso.
    ListItem,
    /// Para `<p>`: un botón también.
    Button,
    /// Solo `<html>`, `<table>` y `<template>` cierran el paso.
    Table,
}

impl Scope {
    fn stops_at(self, open: &Open) -> bool {
        match self {
            Scope::Default => open.is_scope_marker(),
            Scope::ListItem => open.is_scope_marker() || open.is_any(&[names::OL, names::UL]),
            Scope::Button => open.is_scope_marker() || open.is_html(&names::BUTTON),
            Scope::Table => open.is_any(&[names::HTML, names::TABLE, names::TEMPLATE]),
        }
    }
}

/// Elementos abiertos, el más externo primero.
#[derive(Debug, Default)]
pub(crate) struct Stack {
    open: Vec<Open>,
    /// Cuántos de ellos son `<p>`. Casi todas las etiquetas de bloque preguntan si hay alguno que cerrar, y casi siempre no lo hay.
    paragraphs: usize,
}

impl Stack {
    /// Con más elementos abiertos que estos, abrir uno cierra el último.
    ///
    /// Casi todo lo que hace el analizador recorre la pila, y sin tope un archivo de un millón de `<div>` tardaría horas. El límite queda
    /// muy por encima de los 512 niveles a partir de los que el árbol se aplana.
    const MAX: usize = 2048;

    pub fn push(&mut self, open: Open) {
        if self.open.len() >= Stack::MAX {
            self.pop();
        }
        self.insert(self.open.len(), open);
    }

    pub fn pop(&mut self) -> Option<Open> {
        let index = self.open.len().checked_sub(1)?;
        Some(self.remove(index))
    }

    pub fn len(&self) -> usize {
        self.open.len()
    }

    /// «Current node»: el último abierto.
    pub fn current(&self) -> Option<&Open> {
        self.open.last()
    }

    pub fn get(&self, index: usize) -> Option<&Open> {
        self.open.get(index)
    }

    pub fn as_slice(&self) -> &[Open] {
        &self.open
    }

    /// Posición de un elemento. Se busca desde el último, que es donde suele estar.
    pub fn position(&self, id: NodeId) -> Option<usize> {
        self.open.iter().rposition(|open| open.id == id)
    }

    /// Posición del último elemento de HTML con ese nombre.
    pub fn last_index(&self, name: &Name) -> Option<usize> {
        self.open.iter().rposition(|open| open.is_html(name))
    }

    pub fn has(&self, name: &Name) -> bool {
        self.last_index(name).is_some()
    }

    pub fn remove(&mut self, index: usize) -> Open {
        let open = self.open.remove(index);
        self.paragraphs -= usize::from(open.is_html(&names::P));
        open
    }

    pub fn insert(&mut self, index: usize, open: Open) {
        self.paragraphs += usize::from(open.is_html(&names::P));
        self.open.insert(index, open);
    }

    /// Pone en el sitio de un elemento una copia suya.
    pub fn replace(&mut self, index: usize, id: NodeId) {
        self.open[index].id = id;
    }

    /// Si hay un elemento de HTML con ese nombre antes de toparse con uno que cierre el paso.
    pub fn in_scope(&self, name: &Name, scope: Scope) -> bool {
        (*name != names::P || self.paragraphs > 0) && self.any_in_scope(std::slice::from_ref(name), scope)
    }

    /// Lo mismo con cualquiera de varios nombres.
    pub fn any_in_scope(&self, wanted: &[Name], scope: Scope) -> bool {
        for open in self.open.iter().rev() {
            if open.is_any(wanted) {
                return true;
            }
            if scope.stops_at(open) {
                return false;
            }
        }
        false
    }

    /// Lo mismo con un elemento concreto.
    pub fn node_in_scope(&self, id: NodeId) -> bool {
        for open in self.open.iter().rev() {
            if open.id == id {
                return true;
            }
            if Scope::Default.stops_at(open) {
                return false;
            }
        }
        false
    }
}
