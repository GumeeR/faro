//! Los elementos del documento principal por su `id`, y por el nombre con el que se llega a ellos desde `window`.

use faro_base::hash::HashMap;
use std::cmp::Ordering;

use crate::document::Document;
use crate::name::Name;
use crate::names;
use crate::node::{Element, Node, NodeId};

/// Los elementos de cada `id`, o de cada nombre, en orden de documento. Solo los que están en el árbol del documento principal, sin entrar en árboles de
/// sombra: `getElementById` no los ve.
#[derive(Debug, Clone, Default)]
pub(crate) struct Lookup(HashMap<Box<str>, Entry>);

/// Por qué se busca un elemento.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Key {
    Id,
    /// El `name` de los que se ven como `window.nombre`. Lo tienen muy pocos, y las páginas preguntan sin parar por variables que no existen.
    Name,
}

impl Key {
    pub const ALL: [Key; 2] = [Key::Id, Key::Name];

    /// El atributo del que sale.
    pub fn of(attribute: &Name) -> Option<Key> {
        match () {
            () if *attribute == names::ID => Some(Key::Id),
            () if *attribute == names::NAME => Some(Key::Name),
            () => None,
        }
    }

    /// Lo que vale en un elemento. Nunca está vacío.
    pub fn read(self, element: &Element) -> Option<&str> {
        match self {
            Key::Id => element.id(),
            Key::Name => {
                let name = element.attr(&names::NAME).filter(|name| !name.is_empty())?;
                let tags = [&names::EMBED, &names::FORM, &names::IMG, &names::OBJECT];
                tags.iter().any(|tag| element.is_html(tag)).then_some(name)
            }
        }
    }
}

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
        self.indexed(Key::Id, id)
    }

    /// Los elementos a los que se llega como `window.nombre`, en orden: los que tienen ese `id`, y los `<embed>`, `<form>`, `<img>` y `<object>` con ese
    /// `name` (HTML §7.2.2.3). No recorre el árbol.
    pub fn elements_named(&self, name: &str) -> Vec<NodeId> {
        let (mut all, named) = (self.indexed(Key::Id, name).to_vec(), self.indexed(Key::Name, name));
        if !named.is_empty() {
            all.extend(named);
            all.sort_by(|a, b| self.document_order(*a, *b).unwrap_or(Ordering::Equal));
            all.dedup();
        }
        all
    }

    fn indexed(&self, key: Key, value: &str) -> &[NodeId] {
        self.lookups[key as usize].0.get(value).map_or(&[], Entry::nodes)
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

    /// Mete `node` en la lista de su `id` o de su nombre, si tiene.
    pub(crate) fn add_to_index(&mut self, node: NodeId, key: Key) {
        let Some(value) = self.element(node).and_then(|element| key.read(element)) else { return };
        let same = self.indexed(key, value);
        // Lo que añade el analizador va detrás de lo que había: se mira antes de buscar por mitades.
        let precedes = |&other: &NodeId| self.document_order(other, node) == Some(Ordering::Less);
        let at = if same.last().is_none_or(precedes) { same.len() } else { same.partition_point(precedes) };

        let Some(value) = self.nodes[node.index()].as_element().and_then(|element| key.read(element)) else { return };
        let index = &mut self.lookups[key as usize].0;
        match index.get_mut(value) {
            None => {
                index.insert(value.into(), Entry::One(node));
            }
            Some(Entry::Many { nodes, .. }) => nodes.insert(at, node),
            Some(entry) => {
                let mut nodes = entry.nodes().to_vec();
                nodes.insert(at, node);
                *entry = Entry::Many { nodes, purged: 0 };
            }
        }
    }

    /// Quita `node` de la lista en la que estaba con ese valor. Quien llama ya ha avanzado la versión y ha marcado como desconectados todos los nodos que
    /// se van: la primera llamada se los lleva de una vez.
    pub(crate) fn drop_from_index(&mut self, node: NodeId, key: Key, value: &str) {
        let index = &mut self.lookups[key as usize].0;
        let Some(entry) = index.get_mut(value) else { return };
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
            index.remove(value);
        }
    }
}
