//! Índice de `id` del documento principal.

use faro_base::hash::HashMap;
use std::cmp::Ordering;

use crate::document::Document;
use crate::node::{Element, Node, NodeId};

/// Los elementos de cada `id`, en orden de documento. Solo los que están en el árbol del documento principal, sin entrar en árboles de
/// sombra: `getElementById` no los ve.
#[derive(Debug, Clone, Default)]
pub(crate) struct IdIndex(HashMap<Box<str>, Entry>);

/// Casi todos los `id` son únicos: para esos no hace falta una lista.
#[derive(Debug, Clone)]
enum Entry {
    One(NodeId),
    Many {
        nodes: Vec<NodeId>,
        /// Versión del documento en la que se quitaron los que ya no están. Sin ella, vaciar un padre con miles de `id` iguales
        /// recorrería la lista entera una vez por cada uno.
        purged: u64,
    },
}

impl Entry {
    fn nodes(&self) -> &[NodeId] {
        match self {
            Entry::One(node) => std::slice::from_ref(node),
            Entry::Many { nodes, .. } => nodes,
        }
    }
}

impl Document {
    /// El primer elemento con ese `id` en el árbol del documento principal. No recorre el árbol.
    pub fn element_by_id(&self, id: &str) -> Option<NodeId> {
        self.elements_by_id(id).first().copied()
    }

    /// Todos los elementos con ese `id` en el árbol del documento principal, en orden.
    pub fn elements_by_id(&self, id: &str) -> &[NodeId] {
        self.ids.0.get(id).map_or(&[], Entry::nodes)
    }

    /// El primero dentro de `top`, que puede ser un fragmento, una raíz de sombra u otro documento. Recorre el árbol salvo si `top` es el
    /// documento principal.
    pub fn element_by_id_in(&self, top: NodeId, id: &str) -> Option<NodeId> {
        if top == self.root() || id.is_empty() {
            return self.element_by_id(id);
        }
        self.descendants(top).find(|&node| self.element(node).and_then(Element::id) == Some(id))
    }

    /// Si a sus elementos les corresponde estar en el índice.
    pub(crate) fn is_indexed(&self, node: NodeId) -> bool {
        self.get(node).is_some_and(|n| n.flags.connected && !n.flags.in_shadow && n.owner == self.root())
    }

    /// Mete `node` en la lista de su `id`, si tiene.
    pub(crate) fn index_id(&mut self, node: NodeId) {
        let Some(id) = self.element(node).and_then(Element::id) else { return };
        let same = self.elements_by_id(id);
        // Lo que añade el analizador va detrás de lo que había: se mira antes de buscar por mitades.
        let precedes = |&other: &NodeId| self.document_order(other, node) == Some(Ordering::Less);
        let at = if same.last().is_none_or(precedes) { same.len() } else { same.partition_point(precedes) };

        let Some(id) = self.nodes[node.index()].as_element().and_then(Element::id) else { return };
        match self.ids.0.get_mut(id) {
            None => {
                self.ids.0.insert(id.into(), Entry::One(node));
            }
            Some(Entry::Many { nodes, .. }) => nodes.insert(at, node),
            Some(entry) => {
                let mut nodes = entry.nodes().to_vec();
                nodes.insert(at, node);
                *entry = Entry::Many { nodes, purged: 0 };
            }
        }
    }

    /// Quita `node` de la lista de `id`. Quien llama ya ha avanzado la versión y ha marcado como desconectados todos los nodos que se van:
    /// la primera llamada se los lleva de una vez.
    pub(crate) fn unindex_id(&mut self, node: NodeId, id: &str) {
        let Some(entry) = self.ids.0.get_mut(id) else { return };
        let is_empty = match entry {
            Entry::One(only) => *only == node,
            Entry::Many { nodes, purged } => {
                if *purged != self.version {
                    *purged = self.version;
                    let stays =
                        |other: &NodeId| self.nodes.get(other.index()).is_some_and(|n: &Node| n.flags.connected);
                    nodes.retain(|other| *other != node && stays(other));
                }
                nodes.is_empty()
            }
        };
        if is_empty {
            self.ids.0.remove(id);
        }
    }
}
