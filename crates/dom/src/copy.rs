//! Clonar, importar y comparar nodos.

use crate::document::Document;
use crate::error::DomError;
use crate::node::{Element, Flags, NodeId, NodeKind};

impl Document {
    /// `node.cloneNode(deep)`: una copia suelta, con todo lo que cuelga de él si `deep`.
    ///
    /// # Errors
    ///
    /// `NotSupportedError` si es una raíz de sombra.
    pub fn clone_node(&mut self, id: NodeId, deep: bool) -> Result<NodeId, DomError> {
        match self.kind(id) {
            None => Err(DomError::stale()),
            Some(NodeKind::ShadowRoot(_)) => Err(DomError::not_supported("ShadowRoot nodes are not clonable.")),
            _ => Ok(self.copy(None, id, deep, self[id].owner)),
        }
    }

    /// `document.importNode(node, deep)`: copia un nodo de otro [`Document`] en este. Para pasar uno de un documento a otro de la misma
    /// arena sin copiarlo está [`Document::adopt`].
    ///
    /// # Errors
    ///
    /// `NotSupportedError` si es un documento o una raíz de sombra.
    pub fn import_node(&mut self, from: &Document, id: NodeId, deep: bool) -> Result<NodeId, DomError> {
        match from.kind(id) {
            None => Err(DomError::stale()),
            Some(NodeKind::Document(_)) => {
                Err(DomError::not_supported("The node provided is a document, which may not be imported."))
            }
            Some(NodeKind::ShadowRoot(_)) => {
                Err(DomError::not_supported("The node provided is a shadow root, which may not be imported."))
            }
            _ => Ok(self.copy(Some(from), id, deep, self.root())),
        }
    }

    /// Copia `id`, que está en `from` o en este mismo documento. No es recursiva: JavaScript puede anidar tanto como quiera.
    fn copy(&mut self, from: Option<&Document>, id: NodeId, deep: bool, owner: NodeId) -> NodeId {
        let copy = self.copy_one(from, id, owner);
        let mut pending = vec![(id, copy, deep)];
        while let Some((source, copy, deep)) = pending.pop() {
            if deep {
                let children: Vec<NodeId> = from.unwrap_or(self).children(source).collect();
                let owner = self[copy].owner;
                for child in children {
                    let child_copy = self.copy_one(from, child, owner);
                    self.hook(copy, child_copy, None);
                    pending.push((child, child_copy, true));
                }
            }
            let Some(element) = from.unwrap_or(self).element(source) else { continue };
            let (contents, shadow) = (element.contents, element.shadow_root);
            if let (true, Some(contents), Some(target)) = (deep, contents, self.element(copy).and_then(|e| e.contents))
            {
                pending.push((contents, target, true));
            }
            // Una raíz de sombra clonable se copia entera aunque la copia del anfitrión no sea profunda.
            let Some(NodeKind::ShadowRoot(root)) = shadow.and_then(|root| from.unwrap_or(self).kind(root)) else {
                continue;
            };
            if root.init.clonable {
                let root = root.clone();
                let target = self.create_shadow_root(copy, root.init, root.declarative);
                pending.extend(shadow.map(|shadow| (shadow, target, true)));
            }
        }
        copy
    }

    /// Copia un nodo sin hijos, sin contenido y sin raíz de sombra.
    fn copy_one(&mut self, from: Option<&Document>, id: NodeId, owner: NodeId) -> NodeId {
        let source = &from.unwrap_or(self)[id];
        let cdata = source.flags.cdata;
        let kind = match &source.kind {
            NodeKind::Document(info) => {
                let (kind, quirks) = (info.kind, info.quirks);
                let copy = self.create_document(kind);
                self.set_quirks(copy, quirks);
                return copy;
            }
            NodeKind::Element(element) => {
                let (name, attrs) = (element.name.clone(), element.attrs.clone());
                let (already_started, force_async) = (element.already_started, element.force_async || from.is_none());
                let style = element.style.clone();
                let copy = self.create_element_in(owner, name, attrs);
                if let Some(element) = self.element_mut(copy) {
                    element.style = style;
                }
                self.set_already_started(copy, already_started);
                self.set_force_async(copy, force_async);
                return copy;
            }
            NodeKind::Fragment(_) | NodeKind::ShadowRoot(_) => NodeKind::Fragment(None),
            other => other.clone(),
        };
        let copy = self.create(owner, kind);
        self.slot(copy).flags = Flags { cdata, ..Flags::default() };
        copy
    }

    /// `a.isEqualNode(b)`: misma clase, mismo contenido y mismos hijos. El orden de los atributos no cuenta.
    pub fn is_equal_node(&self, a: NodeId, b: NodeId) -> bool {
        let mut pending = vec![(a, b)];
        while let Some((a, b)) = pending.pop() {
            if a == b {
                continue;
            }
            if !self.is_equal_shallow(a, b) {
                return false;
            }
            let (mut children_a, mut children_b) = (self.children(a), self.children(b));
            loop {
                match (children_a.next(), children_b.next()) {
                    (Some(a), Some(b)) => pending.push((a, b)),
                    (None, None) => break,
                    _ => return false,
                }
            }
        }
        true
    }

    fn is_equal_shallow(&self, a: NodeId, b: NodeId) -> bool {
        let (Some(a), Some(b)) = (self.get(a), self.get(b)) else { return false };
        match (&a.kind, &b.kind) {
            (NodeKind::Document(_), NodeKind::Document(_)) => true,
            (NodeKind::Doctype(a), NodeKind::Doctype(b)) => a == b,
            (NodeKind::Element(a), NodeKind::Element(b)) => a.name == b.name && has_same_attributes(a, b),
            (NodeKind::Text(x), NodeKind::Text(y)) => x == y && a.flags.cdata == b.flags.cdata,
            (NodeKind::Comment(a), NodeKind::Comment(b)) => a == b,
            (NodeKind::ProcessingInstruction(a), NodeKind::ProcessingInstruction(b)) => a == b,
            (a, b) => a.is_fragment() && b.is_fragment(),
        }
    }
}

/// Un elemento no puede tener dos atributos con el mismo espacio de nombres y nombre local, así que basta mirar en un sentido.
fn has_same_attributes(a: &Element, b: &Element) -> bool {
    a.attrs.len() == b.attrs.len()
        && a.attrs.iter().all(|attr| b.attr_ns(attr.namespace(), attr.local_name()) == Some(attr.value()))
}
