//! Árboles de sombra: raíces, ranuras y el árbol plano que se dibuja.

use crate::document::Document;
use crate::error::DomError;
use crate::log::Mutation;
use crate::names;
use crate::namespace::Namespace;
use crate::node::{Element, NodeId, NodeKind, ShadowInit, ShadowRoot};
use crate::validate;

/// Sombra. Lo que se ve en pantalla no es el árbol del documento sino el **árbol plano**: un elemento con raíz de sombra enseña lo que
/// cuelga de ella, y sus propios hijos solo aparecen donde una `<slot>` los reclame. Quien calcula estilos y cajas ha de recorrer
/// [`Document::flat_children`] y [`Document::flat_parent`]. Sin sombras de por medio son los hijos y el padre de siempre.
impl Document {
    /// `element.attachShadow(init)`.
    ///
    /// # Errors
    ///
    /// `NotSupportedError` si el elemento no admite raíz de sombra o ya tiene una.
    pub fn attach_shadow(&mut self, host: NodeId, init: ShadowInit) -> Result<NodeId, DomError> {
        self.attach(host, init, false)
    }

    /// Lo que hace el analizador con `<template shadowrootmode>`: la raíz queda marcada para que un `attachShadow` posterior pueda
    /// vaciarla y quedársela.
    ///
    /// # Errors
    ///
    /// Los mismos que [`Document::attach_shadow`].
    pub fn attach_declarative_shadow(&mut self, host: NodeId, init: ShadowInit) -> Result<NodeId, DomError> {
        self.attach(host, init, true)
    }

    fn attach(&mut self, host: NodeId, init: ShadowInit, declarative: bool) -> Result<NodeId, DomError> {
        let element = self.element(host).ok_or_else(DomError::stale)?;
        if !can_host(element) {
            return Err(DomError::not_supported("This element does not support attachShadow"));
        }
        if let Some(existing) = element.shadow_root {
            return self.reuse_declarative(existing, init, declarative);
        }
        let root = self.create_shadow_root(host, init, declarative);
        self.version += 1;
        self.record(|| Mutation::Shadow { host });
        Ok(root)
    }

    /// Una raíz que vino en el HTML se puede reclamar una vez con `attachShadow`, que la recibe vacía.
    fn reuse_declarative(&mut self, root: NodeId, init: ShadowInit, declarative: bool) -> Result<NodeId, DomError> {
        let Some(NodeKind::ShadowRoot(existing)) = self.kind(root) else { return Err(DomError::stale()) };
        if declarative || !existing.declarative {
            return Err(DomError::not_supported(
                "Shadow root cannot be created on a host which already hosts a shadow tree.",
            ));
        }
        if existing.init.open != init.open {
            return Err(DomError::not_supported(
                "The requested mode does not match the existing declarative shadow root's mode",
            ));
        }
        self.replace_all(root, None);
        if let NodeKind::ShadowRoot(existing) = &mut self.slot(root).kind {
            existing.declarative = false;
        }
        Ok(root)
    }

    pub(crate) fn create_shadow_root(&mut self, host: NodeId, init: ShadowInit, declarative: bool) -> NodeId {
        let (owner, connected) = (self[host].owner, self[host].flags.connected);
        let root = self.create(owner, NodeKind::ShadowRoot(Box::new(ShadowRoot { host, init, declarative })));
        let flags = &mut self.slot(root).flags;
        (flags.connected, flags.in_shadow) = (connected, true);
        if let Some(element) = self.element_mut(host) {
            element.shadow_root = Some(root);
        }
        root
    }

    /// Raíz de sombra de un elemento, sea abierta o cerrada.
    pub fn shadow_root(&self, host: NodeId) -> Option<NodeId> {
        self.element(host)?.shadow_root
    }

    /// Si el nodo está en un árbol de sombra. Es más barato que [`containing_shadow_root`](Self::containing_shadow_root), que sube hasta la raíz.
    pub fn is_in_shadow(&self, id: NodeId) -> bool {
        self.get(id).is_some_and(|node| node.flags.in_shadow)
    }

    /// La raíz de sombra del árbol en el que está `id`, si está en uno.
    pub fn containing_shadow_root(&self, id: NodeId) -> Option<NodeId> {
        if !self.get(id)?.flags.in_shadow {
            return None;
        }
        Some(self.tree_root(id))
    }

    /// `slot.assign(...nodes)`: reparte a mano. Solo cuenta si la raíz se creó con [`ShadowInit::manual_slots`]. Un nodo está asignado a una
    /// sola ranura: la última que lo pidió.
    pub fn assign_slot(&mut self, slot: NodeId, nodes: &[NodeId]) {
        if !self.element(slot).is_some_and(|element| element.is_html(&names::SLOT)) {
            return;
        }
        let mut unique = Vec::with_capacity(nodes.len());
        for &node in nodes {
            if !unique.contains(&node) {
                unique.push(node);
            }
        }
        for assigned in self.manual_slots.values_mut() {
            assigned.retain(|node| !unique.contains(node));
        }
        self.manual_slots.insert(slot, unique);
        self.version += 1;
        if let Some(host) = self.containing_shadow_root(slot).and_then(|root| self.host(root)) {
            self.record(|| Mutation::Shadow { host });
        }
    }

    /// La `<slot>` que enseña `id`, un hijo directo de un elemento con raíz de sombra. Nada si ninguna lo reclama.
    pub fn assigned_slot(&self, id: NodeId) -> Option<NodeId> {
        let root = self.shadow_root(self.parent(id)?)?;
        let wanted = self.slot_wanted(id)?;
        if self.has_manual_slots(root) {
            return self
                .descendants(root)
                .find(|slot| self.manual_slots.get(slot).is_some_and(|nodes| nodes.contains(&id)));
        }
        self.first_slot(root, wanted)
    }

    /// Los nodos que enseña una `<slot>`. Vacío si enseña su contenido de reserva.
    pub fn assigned_nodes(&self, slot: NodeId) -> Vec<NodeId> {
        let Some(root) = self.containing_shadow_root(slot) else { return Vec::new() };
        let Some(host) = self.host(root) else { return Vec::new() };
        if self.has_manual_slots(root) {
            let assigned = self.manual_slots.get(&slot).into_iter().flatten().copied();
            return assigned
                .filter(|&node| self.parent(node) == Some(host) && self.slot_wanted(node).is_some())
                .collect();
        }
        let Some(name) = self.element(slot).and_then(slot_name) else { return Vec::new() };
        // Con dos ranuras del mismo nombre, solo cuenta la primera.
        if self.first_slot(root, name) != Some(slot) {
            return Vec::new();
        }
        self.children(host).filter(|&child| self.slot_wanted(child) == Some(name)).collect()
    }

    /// Hijos en el árbol plano.
    pub fn flat_children(&self, id: NodeId) -> Vec<NodeId> {
        let Some(element) = self.element(id) else { return self.children(id).collect() };
        if let Some(shadow) = element.shadow_root {
            return self.children(shadow).collect();
        }
        if slot_name(element).is_some() {
            let assigned = self.assigned_nodes(id);
            if !assigned.is_empty() {
                return assigned;
            }
        }
        self.children(id).collect()
    }

    /// Padre en el árbol plano. Nada para el documento y para lo que no se ve: hijos de un anfitrión que ninguna ranura reclama y
    /// contenido de reserva de una ranura ocupada.
    pub fn flat_parent(&self, id: NodeId) -> Option<NodeId> {
        let parent = self.parent(id)?;
        match self.kind(parent)? {
            NodeKind::ShadowRoot(shadow) => Some(shadow.host),
            NodeKind::Element(element) if element.shadow_root.is_some() => self.assigned_slot(id),
            NodeKind::Element(element) if slot_name(element).is_some() && !self.assigned_nodes(parent).is_empty() => {
                None
            }
            _ => Some(parent),
        }
    }

    /// Nombre de la ranura que pide un hijo del anfitrión: `""` si no dice nada. Solo los elementos y los textos ocupan ranuras.
    fn slot_wanted(&self, id: NodeId) -> Option<&str> {
        match self.kind(id)? {
            NodeKind::Element(element) => Some(element.attr(&names::SLOT).unwrap_or_default()),
            NodeKind::Text(_) => Some(""),
            _ => None,
        }
    }

    fn has_manual_slots(&self, root: NodeId) -> bool {
        matches!(self.kind(root), Some(NodeKind::ShadowRoot(shadow)) if shadow.init.manual_slots)
    }

    fn first_slot(&self, root: NodeId, name: &str) -> Option<NodeId> {
        self.descendants(root).find(|&node| self.element(node).and_then(slot_name) == Some(name))
    }
}

/// Nombre de una `<slot>`, que es `""` si no lleva `name`. Nada si el elemento no lo es.
fn slot_name(element: &Element) -> Option<&str> {
    element.is_html(&names::SLOT).then(|| element.attr(&names::NAME).unwrap_or_default())
}

/// Los elementos corrientes que admiten raíz de sombra, además de los personalizados.
fn can_host(element: &Element) -> bool {
    *element.namespace() == Namespace::Html
        && (matches!(
            *element.local_name(),
            names::ARTICLE
                | names::ASIDE
                | names::BLOCKQUOTE
                | names::BODY
                | names::DIV
                | names::FOOTER
                | names::H1
                | names::H2
                | names::H3
                | names::H4
                | names::H5
                | names::H6
                | names::HEADER
                | names::MAIN
                | names::NAV
                | names::P
                | names::SECTION
                | names::SPAN
        ) || validate::is_custom_element_name(element.local_name()))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{Attr, ErrorKind, QualName, Recording};

    const OPEN: ShadowInit =
        ShadowInit { open: true, delegates_focus: false, manual_slots: false, clonable: false, serializable: false };

    fn child(doc: &mut Document, parent: NodeId, name: &str, attr: Option<(&str, &str)>) -> NodeId {
        let attrs = attr.map(|(name, value)| Attr::new(name, value)).into_iter().collect();
        let id = doc.create_element_with(name, attrs);
        doc.append_child(parent, id).unwrap();
        id
    }

    fn text(doc: &mut Document, parent: NodeId, data: &str) -> NodeId {
        let id = doc.create_text(data);
        doc.append_child(parent, id).unwrap();
        id
    }

    #[test]
    fn que_elementos_admiten_sombra() {
        let mut doc = Document::new();
        let mut attach = |name: QualName| {
            let host = doc.create_element(name);
            doc.attach_shadow(host, OPEN).map_err(|error| error.kind)
        };
        for name in ["div", "span", "h3", "x-boton", "p", "section"] {
            assert!(attach(name.into()).is_ok(), "{name}");
        }
        for name in ["a", "button", "font-face", "DIV", "table", "slot", "xboton", "x-Boton"] {
            assert_eq!(attach(name.into()), Err(ErrorKind::NotSupported), "{name}");
        }
        assert_eq!(attach(QualName::svg("div")), Err(ErrorKind::NotSupported));
    }

    #[test]
    fn las_ranuras_se_reparten_por_nombre() {
        let mut doc = Document::new();
        let host = doc.create_element("div");
        let first = child(&mut doc, host, "b", Some(("slot", "x")));
        let plain = child(&mut doc, host, "i", None);
        let loose = text(&mut doc, host, "txt");
        let comment = doc.create_comment("c");
        doc.append_child(host, comment).unwrap();
        let unclaimed = child(&mut doc, host, "u", Some(("slot", "y")));
        let second = child(&mut doc, host, "b", Some(("slot", "x")));

        let root = doc.attach_shadow(host, OPEN).unwrap();
        let x = child(&mut doc, root, "slot", Some(("name", "x")));
        let fallback_x = text(&mut doc, x, "res");
        let p = child(&mut doc, root, "p", None);
        let default = child(&mut doc, p, "slot", None);
        let repeated = child(&mut doc, p, "slot", Some(("name", "x")));
        let empty = child(&mut doc, p, "slot", Some(("name", "z")));
        let fallback_z = text(&mut doc, empty, "reserva");

        assert_eq!(doc.assigned_nodes(x), [first, second]);
        assert_eq!(doc.assigned_nodes(default), [plain, loose]);
        assert!(doc.assigned_nodes(repeated).is_empty() && doc.assigned_nodes(empty).is_empty());
        assert_eq!(doc.assigned_slot(second), Some(x));
        assert_eq!((doc.assigned_slot(comment), doc.assigned_slot(unclaimed)), (None, None));

        assert_eq!(doc.flat_children(host), [x, p]);
        assert_eq!(doc.flat_children(x), [first, second]);
        assert_eq!(doc.flat_children(empty), [fallback_z]);
        assert_eq!(doc.flat_children(p), [default, repeated, empty]);
        assert_eq!((doc.flat_parent(x), doc.flat_parent(first)), (Some(host), Some(x)));
        assert_eq!((doc.flat_parent(unclaimed), doc.flat_parent(fallback_x)), (None, None));
        assert_eq!((doc.flat_parent(fallback_z), doc.flat_parent(default)), (Some(empty), Some(p)));
    }

    #[test]
    fn las_ranuras_se_pueden_asignar_a_mano() {
        let mut doc = Document::new();
        doc.set_recording(Recording::Changes);
        let host = doc.create_element("div");
        let one = child(&mut doc, host, "b", Some(("slot", "x")));
        let two = child(&mut doc, host, "i", None);
        let three = text(&mut doc, host, "txt");
        let root = doc.attach_shadow(host, ShadowInit { manual_slots: true, ..OPEN }).unwrap();
        let x = child(&mut doc, root, "slot", Some(("name", "x")));
        let other = child(&mut doc, root, "slot", None);
        assert!(doc.assigned_nodes(x).is_empty() && doc.assigned_nodes(other).is_empty());

        doc.take_mutations();
        doc.assign_slot(x, &[two, one, two]);
        assert_eq!(doc.take_mutations(), [Mutation::Shadow { host }]);
        assert_eq!(doc.assigned_nodes(x), [two, one]);
        doc.assign_slot(other, &[three, two]);
        assert_eq!((doc.assigned_nodes(x), doc.assigned_nodes(other)), (vec![one], vec![three, two]));
        assert_eq!((doc.assigned_slot(two), doc.flat_parent(one)), (Some(other), Some(x)));
        // Uno que deja de ser hijo del anfitrión ya no se enseña.
        doc.detach(one);
        assert!(doc.assigned_nodes(x).is_empty() && doc.assigned_slot(one).is_none());
    }

    #[test]
    fn la_raiz_que_vino_en_el_html_se_puede_reclamar_una_vez() {
        let mut doc = Document::new();
        let host = doc.create_element("div");
        let root = doc.attach_declarative_shadow(host, OPEN).unwrap();
        text(&mut doc, root, "x");
        assert!(doc.attach_shadow(host, ShadowInit { open: false, ..OPEN }).is_err());
        assert!(doc.attach_declarative_shadow(host, OPEN).is_err());
        assert_eq!(doc.attach_shadow(host, OPEN), Ok(root));
        assert_eq!(doc.first_child(root), None);
        assert!(doc.attach_shadow(host, OPEN).is_err());
    }

    #[test]
    fn clonar_solo_copia_las_raices_clonables() {
        let mut doc = Document::new();
        for clonable in [false, true] {
            let host = doc.create_element("div");
            text(&mut doc, host, "luz");
            let root = doc.attach_shadow(host, ShadowInit { clonable, ..OPEN }).unwrap();
            child(&mut doc, root, "b", None);
            let copy = doc.clone_node(host, false).unwrap();
            assert_eq!(doc.first_child(copy), None);
            let copied = doc.shadow_root(copy).map(|root| doc.outline(root));
            assert_eq!(copied.as_deref(), clonable.then_some("| <b>\n"));
        }
    }

    #[test]
    fn la_sombra_se_conecta_y_se_desconecta_con_su_anfitrion() {
        let mut doc = Document::new();
        let document = doc.root();
        let host = child(&mut doc, document, "div", None);
        let root = doc.attach_shadow(host, OPEN).unwrap();
        let inner = child(&mut doc, root, "p", Some(("id", "dentro")));
        let nested_host = child(&mut doc, inner, "span", None);
        let nested_root = doc.attach_shadow(nested_host, OPEN).unwrap();
        let deep = text(&mut doc, nested_root, "hondo");

        assert!([root, inner, nested_root, deep].iter().all(|&id| doc.is_connected(id)));
        assert_eq!(doc.shadow_including_root(deep), doc.root());
        assert_eq!((doc.tree_root(inner), doc.containing_shadow_root(deep)), (root, Some(nested_root)));
        // Desde fuera no se ven los `id` de dentro.
        assert_eq!((doc.element_by_id("dentro"), doc.element_by_id_in(root, "dentro")), (None, Some(inner)));
        doc.detach(host);
        assert!(![host, root, inner, nested_root, deep].iter().any(|&id| doc.is_connected(id)));
        assert_eq!(doc.shadow_including_root(deep), host);
        doc.free(host);
        assert!(![host, root, inner, nested_root, deep].iter().any(|&id| doc.is_alive(id)));
        assert_eq!(doc.len(), 1);
    }
}
