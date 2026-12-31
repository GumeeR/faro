//! Moverse por el árbol y comparar posiciones.

use std::cmp::Ordering;

use crate::document::Document;
use crate::namespace::Namespace;
use crate::node::{DocumentKind, Node, NodeId, NodeKind};

/// Posición de un nodo respecto a otro, con los bits de `compareDocumentPosition`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct Position(u16);

impl Position {
    /// Están en árboles distintos.
    pub const DISCONNECTED: Position = Position(1);
    /// Va antes.
    pub const PRECEDING: Position = Position(2);
    /// Va después.
    pub const FOLLOWING: Position = Position(4);
    /// Lo contiene.
    pub const CONTAINS: Position = Position(8);
    /// Está contenido en él.
    pub const CONTAINED_BY: Position = Position(16);
    /// El orden es arbitrario, aunque siempre el mismo.
    pub const IMPLEMENTATION_SPECIFIC: Position = Position(32);

    /// El número que devuelve JavaScript.
    pub fn bits(self) -> u16 {
        self.0
    }

    /// Si incluye todos los bits de `other`.
    pub fn contains(self, other: Position) -> bool {
        self.0 & other.0 == other.0
    }

    const fn with(self, other: Position) -> Position {
        Position(self.0 | other.0)
    }
}

/// Recorridos. Los iteradores toman prestado el documento: para modificarlo mientras se recorre, `Vec` por medio.
impl Document {
    /// Padre.
    pub fn parent(&self, id: NodeId) -> Option<NodeId> {
        self.get(id).and_then(Node::parent)
    }

    /// Primer hijo.
    pub fn first_child(&self, id: NodeId) -> Option<NodeId> {
        self.get(id).and_then(Node::first_child)
    }

    /// Último hijo.
    pub fn last_child(&self, id: NodeId) -> Option<NodeId> {
        self.get(id).and_then(Node::last_child)
    }

    /// Hermano siguiente.
    pub fn next_sibling(&self, id: NodeId) -> Option<NodeId> {
        self.get(id).and_then(Node::next_sibling)
    }

    /// Hermano anterior.
    pub fn previous_sibling(&self, id: NodeId) -> Option<NodeId> {
        self.get(id).and_then(Node::previous_sibling)
    }

    /// Hijos, del primero al último o al revés.
    pub fn children(&self, id: NodeId) -> Children<'_> {
        Children { doc: self, front: self.first_child(id), back: self.last_child(id) }
    }

    /// Hijos que son elementos.
    pub fn element_children(&self, id: NodeId) -> impl DoubleEndedIterator<Item = NodeId> + '_ {
        self.children(id).filter(|&child| self.element(child).is_some())
    }

    /// Todo lo que cuelga de `id`, en orden de documento y sin contarlo a él. No entra en raíces de sombra ni en plantillas.
    pub fn descendants(&self, id: NodeId) -> Descendants<'_> {
        Descendants { doc: self, top: id, next: self.first_child(id) }
    }

    /// `id` y todo lo que cuelga de él.
    pub fn inclusive_descendants(&self, id: NodeId) -> Descendants<'_> {
        Descendants { doc: self, top: id, next: self.is_alive(id).then_some(id) }
    }

    /// Padre, abuelo y así hasta la raíz de su árbol.
    pub fn ancestors(&self, id: NodeId) -> impl Iterator<Item = NodeId> + '_ {
        std::iter::successors(self.parent(id), |&at| self.parent(at))
    }

    /// `id` y sus antecesores.
    pub fn inclusive_ancestors(&self, id: NodeId) -> impl Iterator<Item = NodeId> + '_ {
        std::iter::successors(self.is_alive(id).then_some(id), |&at| self.parent(at))
    }

    /// Padre, si es un elemento. El de `<html>` no lo es.
    pub fn parent_element(&self, id: NodeId) -> Option<NodeId> {
        self.parent(id).filter(|&parent| self.element(parent).is_some())
    }

    /// Primer hijo que es un elemento.
    pub fn first_element_child(&self, id: NodeId) -> Option<NodeId> {
        self.element_children(id).next()
    }

    /// Último hijo que es un elemento.
    pub fn last_element_child(&self, id: NodeId) -> Option<NodeId> {
        self.element_children(id).next_back()
    }

    /// Siguiente hermano que es un elemento.
    pub fn next_element_sibling(&self, id: NodeId) -> Option<NodeId> {
        std::iter::successors(self.next_sibling(id), |&at| self.next_sibling(at)).find(|&at| self.element(at).is_some())
    }

    /// Anterior hermano que es un elemento.
    pub fn previous_element_sibling(&self, id: NodeId) -> Option<NodeId> {
        std::iter::successors(self.previous_sibling(id), |&at| self.previous_sibling(at))
            .find(|&at| self.element(at).is_some())
    }

    /// Siguiente en orden de documento sin salir de `top`: el primer hijo, el hermano o el hermano de un antecesor.
    pub fn following(&self, id: NodeId, top: NodeId) -> Option<NodeId> {
        self.first_child(id).or_else(|| self.following_skipping(id, top))
    }

    /// Como [`Document::following`], pero sin entrar en los hijos de `id`.
    pub fn following_skipping(&self, id: NodeId, top: NodeId) -> Option<NodeId> {
        let mut at = id;
        while at != top {
            if let Some(next) = self.next_sibling(at) {
                return Some(next);
            }
            at = self.parent(at)?;
        }
        None
    }

    /// Anterior en orden de documento sin salir de `top`, que es el último que devuelve.
    pub fn preceding(&self, id: NodeId, top: NodeId) -> Option<NodeId> {
        if id == top {
            return None;
        }
        let Some(mut at) = self.previous_sibling(id) else { return self.parent(id) };
        while let Some(last) = self.last_child(at) {
            at = last;
        }
        Some(at)
    }

    /// Raíz de su árbol: un documento, un fragmento, una raíz de sombra o un nodo suelto.
    pub fn tree_root(&self, id: NodeId) -> NodeId {
        self.ancestors(id).last().unwrap_or(id)
    }

    /// Raíz pasando de cada raíz de sombra al árbol de su anfitrión. Es `getRootNode({ composed: true })`.
    pub fn shadow_including_root(&self, id: NodeId) -> NodeId {
        let mut root = self.tree_root(id);
        while let Some(NodeKind::ShadowRoot(shadow)) = self.kind(root) {
            root = self.tree_root(shadow.host);
        }
        root
    }

    /// De quién depende una raíz: el anfitrión de una de sombra o la plantilla de la que es contenido un fragmento.
    pub fn host(&self, id: NodeId) -> Option<NodeId> {
        match self.kind(id)? {
            NodeKind::ShadowRoot(shadow) => Some(shadow.host),
            NodeKind::Fragment(template) => *template,
            _ => None,
        }
    }

    /// Si `ancestor` es `id` o lo contiene.
    pub fn contains(&self, ancestor: NodeId, id: NodeId) -> bool {
        self.inclusive_ancestors(id).any(|at| at == ancestor)
    }

    /// `node.nodeName` de JavaScript: `"DIV"`, `"#text"`, `"svg"`…
    pub fn node_name(&self, id: NodeId) -> String {
        let Some(node) = self.get(id) else { return String::new() };
        match &node.kind {
            NodeKind::Element(element) => {
                let name = element.name().qualified();
                let is_upper = *element.namespace() == Namespace::Html
                    && self.document_info(node.owner).kind == DocumentKind::Html;
                if is_upper { name.to_ascii_uppercase() } else { name.into_owned() }
            }
            NodeKind::Document(_) => "#document".to_owned(),
            NodeKind::Doctype(doctype) => doctype.name.clone(),
            NodeKind::Text(_) if node.is_cdata() => "#cdata-section".to_owned(),
            NodeKind::Text(_) => "#text".to_owned(),
            NodeKind::Comment(_) => "#comment".to_owned(),
            NodeKind::ProcessingInstruction(instruction) => instruction.target.clone(),
            NodeKind::Fragment(_) | NodeKind::ShadowRoot(_) => "#document-fragment".to_owned(),
        }
    }

    /// Cuántos hermanos tiene delante.
    pub fn child_index(&self, id: NodeId) -> usize {
        std::iter::successors(self.previous_sibling(id), |&at| self.previous_sibling(at)).count()
    }

    /// Cuál va antes en el documento. Un antecesor va antes que sus descendientes. Nada si están en árboles distintos.
    pub fn document_order(&self, a: NodeId, b: NodeId) -> Option<Ordering> {
        if a == b {
            return self.is_alive(a).then_some(Ordering::Equal);
        }
        let depth = |id| self.ancestors(id).count();
        let (depth_a, depth_b) = (depth(a), depth(b));
        let climb = |id, levels: usize| self.inclusive_ancestors(id).nth(levels);
        let mut a = climb(a, depth_a.saturating_sub(depth_b))?;
        let mut b = climb(b, depth_b.saturating_sub(depth_a))?;
        if a == b {
            return Some(depth_a.cmp(&depth_b));
        }
        loop {
            let (up_a, up_b) = (self.parent(a)?, self.parent(b)?);
            if up_a == up_b {
                return Some(self.sibling_order(a, b));
            }
            (a, b) = (up_a, up_b);
        }
    }

    /// Orden de dos hermanos distintos. Avanza desde los dos a la vez, así que cuesta lo que dista el más cercano de los dos al otro o al
    /// final: en lo que se va añadiendo por detrás, nada.
    fn sibling_order(&self, a: NodeId, b: NodeId) -> Ordering {
        let (mut after_a, mut after_b) = (a, b);
        loop {
            match self.next_sibling(after_a) {
                None => return Ordering::Greater,
                Some(next) if next == b => return Ordering::Less,
                Some(next) => after_a = next,
            }
            match self.next_sibling(after_b) {
                None => return Ordering::Less,
                Some(next) if next == a => return Ordering::Greater,
                Some(next) => after_b = next,
            }
        }
    }

    /// `a.compareDocumentPosition(b)`: dónde está `b` visto desde `a`.
    pub fn compare_position(&self, a: NodeId, b: NodeId) -> Position {
        if a == b {
            return Position::default();
        }
        match self.document_order(a, b) {
            Some(Ordering::Less) if self.contains(a, b) => Position::CONTAINED_BY.with(Position::FOLLOWING),
            Some(Ordering::Greater) if self.contains(b, a) => Position::CONTAINS.with(Position::PRECEDING),
            Some(Ordering::Less) => Position::FOLLOWING,
            Some(_) => Position::PRECEDING,
            None => {
                let side = if b.index < a.index { Position::PRECEDING } else { Position::FOLLOWING };
                Position::DISCONNECTED.with(Position::IMPLEMENTATION_SPECIFIC).with(side)
            }
        }
    }
}

/// Hijos de un nodo. Lo crea [`Document::children`].
#[derive(Debug, Clone)]
pub struct Children<'a> {
    doc: &'a Document,
    front: Option<NodeId>,
    back: Option<NodeId>,
}

impl Iterator for Children<'_> {
    type Item = NodeId;

    fn next(&mut self) -> Option<NodeId> {
        let id = self.front?;
        if self.front == self.back {
            (self.front, self.back) = (None, None);
        } else {
            self.front = self.doc.next_sibling(id);
        }
        Some(id)
    }
}

impl DoubleEndedIterator for Children<'_> {
    fn next_back(&mut self) -> Option<NodeId> {
        let id = self.back?;
        if self.front == self.back {
            (self.front, self.back) = (None, None);
        } else {
            self.back = self.doc.previous_sibling(id);
        }
        Some(id)
    }
}

impl std::iter::FusedIterator for Children<'_> {}

/// Recorrido en orden de documento. Lo crean [`Document::descendants`] y [`Document::inclusive_descendants`].
#[derive(Debug, Clone)]
pub struct Descendants<'a> {
    doc: &'a Document,
    top: NodeId,
    next: Option<NodeId>,
}

impl Descendants<'_> {
    /// Salta lo que cuelga de `id`, que ha de ser el último que ha devuelto el iterador.
    pub fn skip_children(&mut self, id: NodeId) {
        self.next = self.doc.following_skipping(id, self.top);
    }
}

impl Iterator for Descendants<'_> {
    type Item = NodeId;

    fn next(&mut self) -> Option<NodeId> {
        let id = self.next?;
        self.next = self.doc.following(id, self.top);
        Some(id)
    }
}

impl std::iter::FusedIterator for Descendants<'_> {}
