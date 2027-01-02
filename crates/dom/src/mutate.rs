//! Poner, mover y quitar nodos con las reglas de la norma.

use crate::document::Document;
use crate::error::DomError;
use crate::ids::Key;
use crate::log::Mutation;
use crate::node::{Element, NodeId, NodeKind};

const CONTAINS_PARENT: &str = "The new child element contains the parent.";
const NOT_A_PARENT: &str = "This node type does not support this method.";

/// Cambios en el árbol.
///
/// Los que devuelven `Result` son los métodos de JavaScript del mismo nombre: comprueban que el resultado sea un árbol posible y, si no,
/// no tocan nada. Insertar un nodo que ya estaba en otro sitio lo mueve, e insertar un fragmento inserta sus hijos y lo deja vacío.
impl Document {
    /// Añade `child` detrás del último hijo de `parent`.
    ///
    /// # Errors
    ///
    /// Los de [`Document::insert_before`].
    pub fn append_child(&mut self, parent: NodeId, child: NodeId) -> Result<(), DomError> {
        self.insert_before(parent, child, None)
    }

    /// Pone `child` entre los hijos de `parent`, justo antes de `before`, o al final si no se da.
    ///
    /// # Errors
    ///
    /// `HierarchyRequestError` si el resultado no es un árbol posible y `NotFoundError` si `before` no es hijo de `parent`.
    pub fn insert_before(&mut self, parent: NodeId, child: NodeId, before: Option<NodeId>) -> Result<(), DomError> {
        self.check_insertion(parent, child, before, None)?;
        let before = if before == Some(child) { self.next_sibling(child) } else { before };
        if self.kind(child).is_some_and(NodeKind::is_fragment) {
            let added = self.take_for_insertion(child);
            let previous = self.before_position(parent, before);
            self.hook_all(parent, &added, before);
            if !added.is_empty() {
                self.record(|| Mutation::Children { parent, added, removed: Vec::new(), previous, next: before });
            }
        } else {
            self.detach(child);
            let previous = self.before_position(parent, before);
            self.hook(parent, child, before);
            self.record(|| Mutation::Children {
                parent,
                added: vec![child],
                removed: Vec::new(),
                previous,
                next: before,
            });
        }
        Ok(())
    }

    /// Cambia `old`, hijo de `parent`, por `new`.
    ///
    /// # Errors
    ///
    /// Los de [`Document::insert_before`].
    pub fn replace_child(&mut self, parent: NodeId, new: NodeId, old: NodeId) -> Result<(), DomError> {
        self.check_insertion(parent, new, None, Some(old))?;
        let mut next = self.next_sibling(old);
        if next == Some(new) {
            next = self.next_sibling(new);
        }
        let mut previous = self.previous_sibling(old);
        if previous == Some(new) {
            previous = self.previous_sibling(new);
        }
        let added = self.take_for_insertion(new);
        let mut removed = Vec::new();
        // Si `new` era el propio `old`, ya se ha quitado.
        if self.parent(old) == Some(parent) {
            self.unhook(old);
            removed.push(old);
        }
        self.hook_all(parent, &added, next);
        self.record(|| Mutation::Children { parent, added, removed, previous, next });
        Ok(())
    }

    /// Quita `child` de `parent`. Sigue existiendo, suelto.
    ///
    /// # Errors
    ///
    /// `NotFoundError` si no es hijo suyo.
    pub fn remove_child(&mut self, parent: NodeId, child: NodeId) -> Result<(), DomError> {
        if self.kind(parent).is_some_and(|kind| !kind.is_parent()) {
            return Err(DomError::not_found(NOT_A_PARENT));
        }
        if !self.is_alive(parent) || self.parent(child) != Some(parent) {
            return Err(DomError::not_found("The node to be removed is not a child of this node."));
        }
        self.detach(child);
        Ok(())
    }

    /// Quita todos los hijos de `parent` y pone `child` en su lugar. Con un fragmento es `replaceChildren` con sus hijos.
    ///
    /// # Errors
    ///
    /// Los de [`Document::insert_before`].
    pub fn replace_children(&mut self, parent: NodeId, child: Option<NodeId>) -> Result<(), DomError> {
        match child {
            Some(child) => self.check_insertion(parent, child, None, None)?,
            None if !self.kind(parent).is_some_and(NodeKind::is_parent) => {
                return Err(DomError::hierarchy(NOT_A_PARENT));
            }
            None => {}
        }
        self.replace_all(parent, child);
        Ok(())
    }

    /// «Replace all»: como [`Document::replace_children`], sin comprobar nada.
    pub(crate) fn replace_all(&mut self, parent: NodeId, child: Option<NodeId>) {
        let removed: Vec<NodeId> = self.children(parent).collect();
        for &old in &removed {
            self.unhook(old);
        }
        let added = child.map_or_else(Vec::new, |child| self.take_for_insertion(child));
        self.hook_all(parent, &added, None);
        if !added.is_empty() || !removed.is_empty() {
            self.record(|| Mutation::Children { parent, added, removed, previous: None, next: None });
        }
    }

    /// Quita un nodo de su padre, si tiene. Es `node.remove()`.
    pub fn detach(&mut self, id: NodeId) {
        let Some(parent) = self.parent(id) else { return };
        let (previous, next) = (self.previous_sibling(id), self.next_sibling(id));
        self.unhook(id);
        self.record(|| Mutation::Children { parent, added: Vec::new(), removed: vec![id], previous, next });
    }

    /// Pasa `id` y todo lo que cuelga de él al documento `target` de esta misma arena, quitándolo de donde esté.
    ///
    /// # Errors
    ///
    /// `NotSupportedError` si es un documento y `HierarchyRequestError` si es una raíz de sombra.
    pub fn adopt(&mut self, target: NodeId, id: NodeId) -> Result<(), DomError> {
        match self.kind(id) {
            None => return Err(DomError::stale()),
            Some(NodeKind::Document(_)) => {
                return Err(DomError::not_supported(
                    "The node provided is of type '#document', which may not be adopted.",
                ));
            }
            Some(NodeKind::ShadowRoot(_)) => {
                return Err(DomError::hierarchy("The node provided is a shadow root, which may not be adopted."));
            }
            _ => {}
        }
        self.detach(id);
        let owner = self.owner_document(target).unwrap_or(self.root());
        self.settle(id, Place { owner, connected: false, in_shadow: false });
        Ok(())
    }

    // ------------------------------------------------------------------ comprobaciones

    /// «Ensure pre-insertion validity», y su variante para `replaceChild` si se da `replaced`.
    fn check_insertion(
        &self,
        parent: NodeId,
        node: NodeId,
        before: Option<NodeId>,
        replaced: Option<NodeId>,
    ) -> Result<(), DomError> {
        let (Some(parent_kind), Some(kind)) = (self.kind(parent), self.kind(node)) else {
            return Err(DomError::stale());
        };
        if !parent_kind.is_parent() {
            return Err(DomError::hierarchy(NOT_A_PARENT));
        }
        // Nada contiene a un documento, así que con él sobra mirarlo.
        if !matches!(parent_kind, NodeKind::Document(_)) && self.is_host_including_ancestor(node, parent) {
            return Err(DomError::hierarchy(CONTAINS_PARENT));
        }
        if before.is_some_and(|child| self.parent(child) != Some(parent)) {
            return Err(DomError::not_found(
                "The node before which the new node is to be inserted is not a child of this node.",
            ));
        }
        if replaced.is_some_and(|child| self.parent(child) != Some(parent)) {
            return Err(DomError::not_found("The node to be replaced is not a child of this node."));
        }
        match (parent_kind, kind) {
            (_, NodeKind::Document(_)) => Err(self.wrong_type(parent, node)),
            (NodeKind::Document(_), _) => self.check_document_child(parent, node, before, replaced),
            (_, NodeKind::Doctype(_)) => Err(self.wrong_type(parent, node)),
            _ => Ok(()),
        }
    }

    /// Un documento solo admite un `<!DOCTYPE>`, un elemento detrás y, donde sea, comentarios e instrucciones de proceso.
    fn check_document_child(
        &self,
        parent: NodeId,
        node: NodeId,
        before: Option<NodeId>,
        replaced: Option<NodeId>,
    ) -> Result<(), DomError> {
        let is_element = |id: &NodeId| self.element(*id).is_some();
        let is_doctype = |id: &NodeId| matches!(self.kind(*id), Some(NodeKind::Doctype(_)));
        let incoming: Vec<NodeId> = match self.kind(node) {
            Some(kind) if kind.is_fragment() => self.children(node).collect(),
            _ => vec![node],
        };
        if let Some(&text) = incoming.iter().find(|&&id| self.text(id).is_some()) {
            return Err(self.wrong_type(parent, text));
        }
        // Los hijos que quedarán a cada lado del sitio en el que entra, sin contar el sustituido.
        let children: Vec<NodeId> = self.children(parent).collect();
        let place = before.or(replaced).and_then(|at| children.iter().position(|&child| child == at));
        let (left, right) = children.split_at(place.unwrap_or(children.len()));
        let right = &right[usize::from(replaced.is_some())..];
        let count = |wanted: &dyn Fn(&NodeId) -> bool| {
            [left, right, &incoming].iter().flat_map(|l| l.iter()).filter(|id| wanted(id)).count()
        };

        if incoming.iter().any(is_element) && right.iter().any(is_doctype) {
            Err(DomError::hierarchy("Can't insert an element before a doctype."))
        } else if incoming.iter().any(is_doctype) && left.iter().any(is_element) {
            Err(DomError::hierarchy("Can't insert a doctype after the root element."))
        } else if incoming.iter().any(is_element) && count(&is_element) > 1 {
            Err(DomError::hierarchy("Only one element on document allowed."))
        } else if incoming.iter().any(is_doctype) && count(&is_doctype) > 1 {
            Err(DomError::hierarchy("Only one doctype on document allowed."))
        } else {
            Ok(())
        }
    }

    /// «Host-including inclusive ancestor»: sube también por raíces de sombra y del contenido de una plantilla a la plantilla.
    fn is_host_including_ancestor(&self, ancestor: NodeId, id: NodeId) -> bool {
        // Un nodo vacío solo se contiene a sí mismo. Ahorra subir hasta la raíz por cada nodo que pone el analizador.
        let is_childless = self.first_child(ancestor).is_none()
            && self.element(ancestor).is_none_or(|e: &Element| e.contents.is_none() && e.shadow_root.is_none());
        if ancestor == id || is_childless {
            return ancestor == id;
        }
        std::iter::successors(Some(id), |&at| self.parent(at).or_else(|| self.host(at))).any(|at| at == ancestor)
    }

    fn wrong_type(&self, parent: NodeId, node: NodeId) -> DomError {
        let (node, parent) = (self.node_name(node), self.node_name(parent));
        DomError::hierarchy(format!("Nodes of type '{node}' may not be inserted inside nodes of type '{parent}'."))
    }

    // ------------------------------------------------------------------ enlaces

    /// Suelta lo que se va a insertar: el propio nodo, o los hijos si es un fragmento.
    fn take_for_insertion(&mut self, node: NodeId) -> Vec<NodeId> {
        if !self.kind(node).is_some_and(NodeKind::is_fragment) {
            self.detach(node);
            return vec![node];
        }
        let nodes: Vec<NodeId> = self.children(node).collect();
        for &child in &nodes {
            self.unhook(child);
        }
        if !nodes.is_empty() {
            let removed = nodes.clone();
            self.record(|| Mutation::Children { parent: node, added: Vec::new(), removed, previous: None, next: None });
        }
        nodes
    }

    /// El nodo tras el que quedará lo que se inserte delante de `before`.
    fn before_position(&self, parent: NodeId, before: Option<NodeId>) -> Option<NodeId> {
        match before {
            Some(before) => self.previous_sibling(before),
            None => self.last_child(parent),
        }
    }

    fn hook_all(&mut self, parent: NodeId, nodes: &[NodeId], before: Option<NodeId>) {
        for &node in nodes {
            self.hook(parent, node, before);
        }
    }

    /// Enlaza un nodo suelto. No anota nada en el registro.
    pub(crate) fn hook(&mut self, parent: NodeId, node: NodeId, before: Option<NodeId>) {
        self.version += 1;
        let previous = self.before_position(parent, before);
        let slot = self.slot(node);
        (slot.parent, slot.previous, slot.next) = (Some(parent), previous, before);
        match previous {
            Some(previous) => self.slot(previous).next = Some(node),
            None => self.slot(parent).first_child = Some(node),
        }
        match before {
            Some(before) => self.slot(before).previous = Some(node),
            None => self.slot(parent).last_child = Some(node),
        }
        self.settle(node, self.place(parent));
    }

    /// Desenlaza un nodo de su padre. No anota nada en el registro.
    fn unhook(&mut self, node: NodeId) {
        self.version += 1;
        let slot = self.slot(node);
        let (parent, previous, next) = (slot.parent.take(), slot.previous.take(), slot.next.take());
        let owner = slot.owner;
        match previous {
            Some(previous) => self.slot(previous).next = next,
            None => {
                if let Some(parent) = parent {
                    self.slot(parent).first_child = next;
                }
            }
        }
        match next {
            Some(next) => self.slot(next).previous = previous,
            None => {
                if let Some(parent) = parent {
                    self.slot(parent).last_child = previous;
                }
            }
        }
        self.settle(node, Place { owner, connected: false, in_shadow: false });
    }

    /// Pone al día lo que un árbol sabe de su sitio después de moverlo: documento al que pertenece, si está conectado e índices.
    pub(crate) fn settle(&mut self, root: NodeId, place: Place) {
        let mut pending = vec![(root, place)];
        // Los que salen del índice se quitan al final, cuando ya se sabe cuáles se han ido todos.
        let mut leaving = Vec::new();
        while let Some((top, place)) = pending.pop() {
            if self.place(top) == place {
                continue;
            }
            let mut next = Some(top);
            while let Some(id) = next {
                let was_indexed = self.is_indexed(id);
                let old_owner = std::mem::replace(&mut self.slot(id).owner, place.owner);
                let flags = &mut self.slot(id).flags;
                (flags.connected, flags.in_shadow) = (place.connected, place.in_shadow);
                if let Some(element) = self.element(id) {
                    if let Some(shadow) = element.shadow_root {
                        pending.push((shadow, Place { in_shadow: true, ..place }));
                    }
                    if let Some(contents) = element.contents.filter(|_| old_owner != place.owner) {
                        let owner = self.inert_document(place.owner);
                        pending.push((contents, Place { owner, connected: false, in_shadow: false }));
                    }
                }
                match (was_indexed, self.is_indexed(id)) {
                    (false, true) => {
                        if let Some(keys) = self.element(id).map(Key::of) {
                            keys.for_each(|key| self.add_to_index(id, key));
                        }
                    }
                    (true, false) => leaving.push(id),
                    _ => {}
                }
                next = self.following(id, top);
            }
        }
        for id in leaving {
            for key in self.element(id).map(Key::of).into_iter().flatten() {
                if let Some(value) = self.element(id).and_then(|element| key.read(element)).map(str::to_owned) {
                    self.drop_from_index(id, key, &value);
                }
            }
        }
    }

    fn place(&self, id: NodeId) -> Place {
        let node = &self.nodes[id.index()];
        Place { owner: node.owner, connected: node.flags.connected, in_shadow: node.flags.in_shadow }
    }
}

/// Lo que comparten todos los nodos de un árbol: los hijos lo heredan del padre.
#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) struct Place {
    pub owner: NodeId,
    pub connected: bool,
    pub in_shadow: bool,
}
