//! Los elementos del documento principal por su `id`, y por el nombre con el que se llega a ellos desde `window`, desde `document` y desde su formulario.

use faro_base::hash::HashMap;
use std::cmp::Ordering;

use crate::document::Document;
use crate::forms::is_listed;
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
    /// El `id` de los que se ven con él como `document.nombre`: los `<object>`, y los `<img>` que además tienen `name`.
    ShownId,
    /// El `name` de un `<iframe>`, que también se ve así. Desde `window` lo que se ve es su ventana, y de eso se encarga otro.
    Frame,
    /// El `name` de un campo de un formulario.
    Field,
}

impl Key {
    pub const ALL: [Key; 5] = [Key::Id, Key::ShownId, Key::Name, Key::Frame, Key::Field];
    const COUNT: usize = Key::ALL.len();
    /// Los que se ven como `document.nombre`.
    const SHOWN: [Key; 3] = [Key::ShownId, Key::Name, Key::Frame];

    /// Los que puede tener un elemento. Casi ninguno tiene `name`, y muchos tampoco `id`.
    pub fn of(element: &Element) -> impl Iterator<Item = Key> + use<> {
        let (has_id, has_name) = (element.id().is_some(), element.attr(&names::NAME).is_some());
        Key::ALL.into_iter().filter(move |key| if matches!(key, Key::Id | Key::ShownId) { has_id } else { has_name })
    }

    /// Alguno sale de ese atributo.
    pub fn depends_on(attribute: &Name) -> bool {
        *attribute == names::ID || *attribute == names::NAME
    }

    /// Lo que vale en un elemento. Nunca está vacío.
    pub fn read(self, element: &Element) -> Option<&str> {
        let name = || element.attr(&names::NAME).filter(|name| !name.is_empty());
        match self {
            Key::Id => element.id(),
            Key::ShownId => {
                let id = element.id()?;
                (element.is_html(&names::OBJECT) || element.is_html(&names::IMG) && name().is_some()).then_some(id)
            }
            Key::Name => {
                let name = name()?;
                let tags = [&names::EMBED, &names::FORM, &names::IMG, &names::OBJECT];
                tags.iter().any(|tag| element.is_html(tag)).then_some(name)
            }
            Key::Frame => name().filter(|_| element.is_html(&names::IFRAME)),
            Key::Field => name().filter(|_| is_listed(element)),
        }
    }
}

/// Un sitio por cada [`Key`].
pub(crate) type Lookups = [Lookup; Key::COUNT];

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
        self.indexed_by(&[Key::Id, Key::Name], name)
    }

    /// Los elementos a los que se llega como `document.nombre`, en orden: los `<embed>`, `<form>`, `<iframe>`, `<img>` y `<object>` con ese `name`, los
    /// `<object>` con ese `id` y los `<img>` que lo tengan y además tengan `name`. No recorre el árbol.
    pub fn elements_shown_as(&self, name: &str) -> Vec<NodeId> {
        self.indexed_by(&Key::SHOWN, name)
    }

    /// Hay alguno de esos.
    pub fn is_shown(&self, name: &str) -> bool {
        Key::SHOWN.iter().any(|key| !self.indexed(*key, name).is_empty())
    }

    /// Lo que es de un formulario y se llama así, por su `id` o por su `name`, en orden: campos e imágenes. No recorre el árbol, así que solo lo sabe de
    /// los formularios que están en el del documento principal. De los demás no dice nada.
    pub fn form_parts_named(&self, form: NodeId, name: &str) -> Option<Vec<NodeId>> {
        let mut all = self.is_indexed(form).then(|| self.indexed_by(&[Key::Id, Key::Name, Key::Field], name))?;
        all.retain(|node| self.form_owner(*node) == Some(form));
        Some(all)
    }

    /// Empieza a apuntar los nombres de [`Document::elements_shown_as`] que ganan o pierden algún elemento.
    pub fn watch_shown(&mut self) {
        self.shown_changes.get_or_insert_default();
    }

    /// Los que se han apuntado desde la última vez. Pueden estar repetidos.
    pub fn take_shown_changes(&mut self) -> Vec<Box<str>> {
        self.shown_changes.as_mut().map(std::mem::take).unwrap_or_default()
    }

    fn note_shown(&mut self, key: Key, value: &str) {
        if let Some(changes) = self.shown_changes.as_mut().filter(|_| Key::SHOWN.contains(&key)) {
            changes.push(value.into());
        }
    }

    fn indexed_by(&self, keys: &[Key], value: &str) -> Vec<NodeId> {
        let mut all = Vec::new();
        for key in keys {
            let found = self.indexed(*key, value);
            let is_mixed = !all.is_empty() && !found.is_empty();
            all.extend(found);
            if is_mixed {
                all.sort_by(|a, b| self.document_order(*a, *b).unwrap_or(Ordering::Equal));
                all.dedup();
            }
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
        if let Some(changes) = self.shown_changes.as_mut().filter(|_| Key::SHOWN.contains(&key)) {
            changes.push(value.into());
        }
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
        self.note_shown(key, value);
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
