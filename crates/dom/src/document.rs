//! La arena: crear nodos, consultarlos y liberarlos.

use faro_base::hash::{HashMap, HashSet};
use std::num::NonZeroU32;
use std::ops::Index;
use std::sync::atomic::{AtomicU64, Ordering};

use crate::error::DomError;
use crate::ids::Lookups;
use crate::log::{Mutation, Recording};
use crate::name::Name;
use crate::names;
use crate::namespace::{Namespace, QualName};
use crate::node::{
    Attr, Doctype, DocumentInfo, DocumentKind, Element, Flags, Node, NodeId, NodeKind, ProcessingInstruction,
    QuirksMode,
};
use crate::validate;

/// Un documento y todos los nodos que se han creado para él, estén o no en su árbol.
///
/// Es una arena: los nodos viven aquí dentro y fuera solo circulan [`NodeId`]. Un nodo recién creado no cuelga de ningún sitio, y uno
/// que se quita del árbol tampoco desaparece: sigue existiendo hasta [`Document::free`] o [`Document::collect_garbage`], porque
/// JavaScript puede tenerlo guardado.
///
/// Además del documento principal ([`Document::root`]) puede alojar otros ([`Document::create_document`]), como los que devuelve
/// `DOMParser`. Al compartir arena, un nodo pasa de uno a otro sin cambiar de identificador.
///
/// Consultar un nodo que ya se ha liberado no es un error: no tiene padre, ni hijos, ni nombre. Solo `doc[node]` entra en pánico.
#[derive(Debug, Clone)]
pub struct Document {
    pub(crate) nodes: Vec<Node>,
    /// Huecos que se pueden reutilizar.
    free: Vec<u32>,
    root: NodeId,
    /// Por cada [`Key`](crate::ids::Key), los elementos que tienen cada valor.
    pub(crate) lookups: Lookups,
    /// Los nombres de los que se ven como `document.nombre` que han cambiado, si alguien quiere saberlo.
    pub(crate) shown_changes: Option<Vec<Box<str>>>,
    /// Lo que se ha asignado a cada `<slot>` con `slot.assign()`. Se usa tan poco que no merece un campo en cada elemento.
    pub(crate) manual_slots: HashMap<NodeId, Vec<NodeId>>,
    /// Formulario al que el analizador ha asociado un control que no está dentro de él.
    pub(crate) parsed_forms: HashMap<NodeId, NodeId>,
    pub(crate) recording: Recording,
    pub(crate) log: Vec<Mutation>,
    pub(crate) version: u64,
    /// Se ha creado alguna vez un `<base>`.
    has_base: bool,
}

const FIRST: NonZeroU32 = NonZeroU32::MIN;

/// Por dónde empieza a contar el próximo documento.
static NEXT_VERSION: AtomicU64 = AtomicU64::new(0);

impl Default for Document {
    fn default() -> Document {
        Document::new()
    }
}

impl Document {
    /// Documento HTML vacío, en el modo de la norma.
    pub fn new() -> Document {
        Document::with_kind(DocumentKind::Html)
    }

    /// Documento vacío del lenguaje indicado.
    pub fn with_kind(kind: DocumentKind) -> Document {
        let root = NodeId { index: 0, generation: FIRST };
        let mut doc = Document {
            nodes: Vec::new(),
            free: Vec::new(),
            root,
            lookups: Default::default(),
            shown_changes: None,
            manual_slots: HashMap::default(),
            parsed_forms: HashMap::default(),
            recording: Recording::default(),
            log: Vec::new(),
            version: NEXT_VERSION.fetch_add(1 << 32, Ordering::Relaxed),
            has_base: false,
        };
        let created = doc.create_document(kind);
        debug_assert_eq!(created, root);
        doc
    }

    /// El nodo del documento principal.
    pub fn root(&self) -> NodeId {
        self.root
    }

    /// Cuántos nodos hay, contando los sueltos.
    pub fn len(&self) -> usize {
        self.nodes.len() - self.free.len()
    }

    /// Nunca: siempre queda el documento.
    pub fn is_empty(&self) -> bool {
        false
    }

    /// Una cota de [`NodeId::index`]: todos los de ahora son menores.
    pub fn capacity(&self) -> usize {
        self.nodes.len()
    }

    /// Cambia con cada modificación del árbol, de un atributo o de un texto, y no se repite en otro documento. Sirve para saber si algo calculado antes
    /// sigue valiendo.
    pub fn version(&self) -> u64 {
        self.version
    }

    // ------------------------------------------------------------------ crear

    /// Otro documento en la misma arena, con su propio árbol. Es lo que hacen `DOMParser` y `createHTMLDocument`.
    pub fn create_document(&mut self, kind: DocumentKind) -> NodeId {
        let id = self.create(self.root, NodeKind::Document(DocumentInfo { kind, ..DocumentInfo::default() }));
        let node = self.slot(id);
        node.owner = id;
        node.flags.connected = true;
        id
    }

    /// Elemento suelto. Un texto o un [`Name`] a secas crean uno de HTML. No comprueba el nombre: para lo que venga de JavaScript
    /// están [`Document::element_name`] y [`QualName::for_element`].
    pub fn create_element(&mut self, name: impl Into<QualName>) -> NodeId {
        self.create_element_with(name, Vec::new())
    }

    /// Elemento suelto con sus atributos ya puestos. No deja rastro en el registro de cambios.
    pub fn create_element_with(&mut self, name: impl Into<QualName>, attrs: Vec<Attr>) -> NodeId {
        self.create_element_in(self.root, name.into(), attrs)
    }

    /// Elemento suelto que pertenece a `owner`, un nodo documento de esta arena.
    pub fn create_element_in(&mut self, owner: NodeId, name: QualName, attrs: Vec<Attr>) -> NodeId {
        let owner = self.owner_or_root(owner);
        let is_template = name.namespace == Namespace::Html && name.local == names::TEMPLATE;
        let id = self.create(owner, NodeKind::Element(Box::new(Element::new(name, attrs))));
        if is_template {
            let inert = self.inert_document(owner);
            let contents = self.create(inert, NodeKind::Fragment(Some(id)));
            if let Some(element) = self.element_mut(id) {
                element.contents = Some(contents);
            }
        }
        id
    }

    /// Nodo de texto suelto.
    pub fn create_text(&mut self, data: impl Into<String>) -> NodeId {
        self.create(self.root, NodeKind::Text(data.into()))
    }

    /// Sección CDATA suelta: un texto que en XML se escribe `<![CDATA[…]]>`.
    pub fn create_cdata(&mut self, data: impl Into<String>) -> NodeId {
        let id = self.create_text(data);
        self.slot(id).flags.cdata = true;
        id
    }

    /// Comentario suelto.
    pub fn create_comment(&mut self, data: impl Into<String>) -> NodeId {
        self.create(self.root, NodeKind::Comment(data.into()))
    }

    /// Instrucción de proceso suelta.
    pub fn create_processing_instruction(&mut self, target: impl Into<String>, data: impl Into<String>) -> NodeId {
        let instruction = ProcessingInstruction { target: target.into(), data: data.into() };
        self.create(self.root, NodeKind::ProcessingInstruction(Box::new(instruction)))
    }

    /// `<!DOCTYPE>` suelto.
    pub fn create_doctype(&mut self, doctype: Doctype) -> NodeId {
        self.create(self.root, NodeKind::Doctype(Box::new(doctype)))
    }

    /// Fragmento vacío.
    pub fn create_fragment(&mut self) -> NodeId {
        self.create_fragment_in(self.root)
    }

    /// Fragmento vacío de uno de los documentos de la arena.
    pub fn create_fragment_in(&mut self, owner: NodeId) -> NodeId {
        self.create(owner, NodeKind::Fragment(None))
    }

    /// El nombre que daría `document.createElement(name)`: en HTML, en minúsculas y en su espacio de nombres.
    ///
    /// # Errors
    ///
    /// `InvalidCharacterError` si el nombre no vale.
    pub fn element_name(&self, name: &str) -> Result<QualName, DomError> {
        if !validate::is_element_name(name) {
            return Err(DomError::invalid_character(format!("The tag name provided ('{name}') is not a valid name.")));
        }
        Ok(match self.document_info(self.root).kind {
            DocumentKind::Html => QualName::html(&*name.to_ascii_lowercase()),
            DocumentKind::Xml => QualName::plain(name),
        })
    }

    /// Puede haber algún `<base>`. Casi ninguna página lo usa, y así no hay que buscarlo cada vez que se completa una dirección.
    pub fn may_have_base(&self) -> bool {
        self.has_base
    }

    pub(crate) fn create(&mut self, owner: NodeId, kind: NodeKind) -> NodeId {
        self.has_base |= matches!(&kind, NodeKind::Element(e) if e.name().local == names::BASE);
        let node = Node {
            generation: FIRST,
            flags: Flags::default(),
            owner,
            parent: None,
            previous: None,
            next: None,
            first_child: None,
            last_child: None,
            kind,
        };
        if let Some(index) = self.free.pop() {
            let slot = &mut self.nodes[index as usize];
            let generation = slot.generation;
            *slot = Node { generation, ..node };
            return NodeId { index, generation };
        }
        let index = u32::try_from(self.nodes.len()).expect("la memoria se agota antes de crear 2³² nodos");
        self.nodes.push(node);
        NodeId { index, generation: FIRST }
    }

    fn owner_or_root(&self, owner: NodeId) -> NodeId {
        if matches!(self.kind(owner), Some(NodeKind::Document(_))) { owner } else { self.root }
    }

    // ------------------------------------------------------------------ consultar

    /// El nodo, si no se ha liberado.
    pub fn get(&self, id: NodeId) -> Option<&Node> {
        self.nodes.get(id.index()).filter(|node| node.generation == id.generation)
    }

    /// Si el nodo existe todavía.
    pub fn is_alive(&self, id: NodeId) -> bool {
        self.get(id).is_some()
    }

    /// El nodo que ocupa ahora ese sitio, que es lo que dice [`NodeId::index`].
    pub fn node_at(&self, index: usize) -> Option<NodeId> {
        let node = self.nodes.get(index).filter(|node| !node.flags.free)?;
        Some(NodeId { index: index as u32, generation: node.generation })
    }

    /// Qué es el nodo.
    pub fn kind(&self, id: NodeId) -> Option<&NodeKind> {
        self.get(id).map(|node| &node.kind)
    }

    /// Los datos del elemento, si lo es.
    pub fn element(&self, id: NodeId) -> Option<&Element> {
        self.get(id).and_then(Node::as_element)
    }

    pub(crate) fn element_mut(&mut self, id: NodeId) -> Option<&mut Element> {
        let node = self.nodes.get_mut(id.index()).filter(|node| node.generation == id.generation)?;
        if let NodeKind::Element(element) = &mut node.kind { Some(element) } else { None }
    }

    /// El texto, si es un nodo de texto.
    pub fn text(&self, id: NodeId) -> Option<&str> {
        self.get(id).and_then(Node::as_text)
    }

    /// Si es el elemento de HTML llamado así.
    pub fn is_html(&self, id: NodeId, local: &Name) -> bool {
        self.element(id).is_some_and(|element| element.is_html(local))
    }

    /// El nombre local de un elemento de HTML. Nada si es de otro espacio de nombres o no es un elemento. Pensado para un `match`:
    ///
    /// ```
    /// use faro_dom::{Document, names};
    ///
    /// let mut doc = Document::new();
    /// let cell = doc.create_element(names::TD);
    /// assert!(matches!(doc.html_name(cell), Some(&names::TD | &names::TH)));
    /// ```
    pub fn html_name(&self, id: NodeId) -> Option<&Name> {
        self.element(id).filter(|element| *element.namespace() == Namespace::Html).map(Element::local_name)
    }

    /// Nodo documento al que pertenece. El de un documento es él mismo, y el del contenido de una `<template>`, un documento inerte.
    pub fn owner_document(&self, id: NodeId) -> Option<NodeId> {
        self.get(id).map(|node| node.owner)
    }

    /// Si se llega a un documento subiendo desde él, cruzando raíces de sombra. No dice a cuál: el contenido de una `<template>` no
    /// está conectado, pero un nodo del árbol de otro [`Document::create_document`] sí.
    pub fn is_connected(&self, id: NodeId) -> bool {
        self.get(id).is_some_and(|node| node.flags.connected)
    }

    /// Si está en el árbol del documento principal, cruzando raíces de sombra.
    pub fn is_in_page(&self, id: NodeId) -> bool {
        self.get(id).is_some_and(|node| node.flags.connected && node.owner == self.root)
    }

    /// Datos del documento `id`, o del principal si `id` no lo es.
    pub fn document_info(&self, id: NodeId) -> &DocumentInfo {
        match (self.kind(id), &self.nodes[0].kind) {
            (Some(NodeKind::Document(info)), _) | (_, NodeKind::Document(info)) => info,
            _ => unreachable!("el primer nodo siempre es el documento"),
        }
    }

    /// Modo de maquetación del documento principal.
    pub fn quirks(&self) -> QuirksMode {
        self.document_info(self.root).quirks
    }

    /// Cambia el modo de maquetación de un documento.
    pub fn set_quirks(&mut self, document: NodeId, quirks: QuirksMode) {
        if let NodeKind::Document(info) = &mut self.slot(document).kind {
            info.quirks = quirks;
        }
    }

    /// El elemento raíz de `document`: casi siempre `<html>`.
    pub fn document_element(&self, document: NodeId) -> Option<NodeId> {
        self.first_element_child(document)
    }

    /// `document.head`: el primer `<head>` de un `<html>`.
    pub fn head(&self, document: NodeId) -> Option<NodeId> {
        self.html_child(document, |element| element.is_html(&names::HEAD))
    }

    /// `document.body`: el primer `<body>` o `<frameset>` de un `<html>`.
    pub fn body(&self, document: NodeId) -> Option<NodeId> {
        self.html_child(document, |element| element.is_html(&names::BODY) || element.is_html(&names::FRAMESET))
    }

    fn html_child(&self, document: NodeId, wanted: impl Fn(&Element) -> bool) -> Option<NodeId> {
        let html = self.document_element(document).filter(|&html| self.is_html(html, &names::HTML))?;
        self.children(html).find(|&child| self.element(child).is_some_and(&wanted))
    }

    /// El hueco de un nodo que se sabe vivo. Con uno liberado daría el hueco de otro: por eso no es público.
    pub(crate) fn slot(&mut self, id: NodeId) -> &mut Node {
        let node = &mut self.nodes[id.index()];
        debug_assert_eq!(node.generation, id.generation, "se ha usado un nodo liberado");
        node
    }

    /// El documento inerte de `owner`, creándolo si aún no existe («appropriate template contents owner document»).
    pub(crate) fn inert_document(&mut self, owner: NodeId) -> NodeId {
        let info = self.document_info(owner);
        if let Some(inert) = info.inert {
            return inert;
        }
        let inert = self.create_document(info.kind);
        for document in [inert, owner] {
            if let NodeKind::Document(info) = &mut self.slot(document).kind {
                info.inert = Some(inert);
            }
        }
        inert
    }

    // ------------------------------------------------------------------ guiones

    /// Marca un `<script>` como ya ejecutado (o quita la marca). Clonarlo la copia.
    pub fn set_already_started(&mut self, id: NodeId, value: bool) {
        if let Some(element) = self.element_mut(id) {
            element.already_started = value;
        }
    }

    /// Pone o quita [`Element::force_async`](crate::Element::force_async).
    pub fn set_force_async(&mut self, id: NodeId, value: bool) {
        if let Some(element) = self.element_mut(id) {
            element.force_async = value;
        }
    }

    // ------------------------------------------------------------------ liberar

    /// Saca un nodo del árbol y lo destruye con todo lo que cuelga de él, incluidos raíces de sombra y contenido de plantillas. Sus
    /// identificadores dejan de valer. El documento principal no se puede liberar.
    pub fn free(&mut self, id: NodeId) {
        if id == self.root || !self.is_alive(id) {
            return;
        }
        self.detach(id);
        self.free_tree(id);
    }

    /// Libera un árbol que ya no cuelga de ningún sitio, y dice qué nodos eran.
    fn free_tree(&mut self, root: NodeId) -> Vec<NodeId> {
        let (mut pending, mut freed) = (vec![root], Vec::new());
        while let Some(id) = pending.pop() {
            pending.extend(self.children(id));
            if let Some(element) = self.element(id) {
                pending.extend(element.contents.into_iter().chain(element.shadow_root));
            }
            self.manual_slots.remove(&id);
            self.parsed_forms.remove(&id);
            let node = self.slot(id);
            node.kind = NodeKind::Text(String::new());
            node.flags = Flags { free: true, ..Flags::default() };
            (node.parent, node.previous, node.next, node.first_child, node.last_child) = (None, None, None, None, None);
            // Quien guardara el identificador antiguo ya no casa con el hueco. Uno que agota sus generaciones no se reutiliza.
            if let Some(next) = node.generation.checked_add(1) {
                node.generation = next;
                self.free.push(id.index);
            }
            freed.push(id);
        }
        freed
    }

    /// Para ir preguntando de qué árbol suelto es cada nodo.
    pub fn trees(&self) -> Trees<'_> {
        Trees { document: self, roots: Vec::new() }
    }

    /// Libera los árboles sueltos de los que nadie guarda nada, y dice qué nodos eran.
    ///
    /// `keep` contesta si alguien de fuera (JavaScript, el analizador) tiene ese nodo. Basta con que tenga uno para que se quede el árbol
    /// entero, porque desde él se llega a todos los demás. Por los que están en la página no pregunta. Recorre la arena completa: conviene llamarla de
    /// tarde en tarde.
    pub fn collect_garbage(&mut self, mut keep: impl FnMut(NodeId) -> bool) -> Vec<NodeId> {
        let mut trees = self.trees();
        let (mut all, mut kept) = (Vec::new(), HashSet::default());
        for id in (0..self.nodes.len()).filter_map(|index| self.node_at(index)) {
            let Some(root) = trees.loose_root(id) else { continue };
            if id == root {
                all.push(root);
            }
            if kept.contains(&root) || !keep(id) {
                continue;
            }
            let mut pending = vec![root];
            while let Some(root) = pending.pop() {
                if kept.insert(root) {
                    pending.extend(trees.carried(root));
                }
            }
        }
        all.retain(|root| !kept.contains(root));
        all.into_iter().flat_map(|root| self.free_tree(root)).collect()
    }
}

/// De qué árbol es cada nodo, recordando lo ya mirado: en uno muy hondo, subir desde todos hasta arriba sería eterno.
///
/// Un árbol es todo lo que vive junto: las raíces de sombra van con su anfitrión, y el contenido de una plantilla, con la plantilla.
pub struct Trees<'d> {
    document: &'d Document,
    /// Adónde se llega desde cada nodo.
    roots: Vec<Option<NodeId>>,
}

impl Trees<'_> {
    /// La raíz del árbol suelto en el que está un nodo. Ninguna si vive con la página: si está en ella, en una de sus plantillas, o si es el documento
    /// al que pertenece lo que llevan dentro.
    pub fn loose_root(&mut self, id: NodeId) -> Option<NodeId> {
        if self.document.is_in_page(id) {
            return None;
        }
        let root = self.root(id);
        Some(root).filter(|root| !self.is_permanent(*root))
    }

    /// Los demás árboles sueltos que se quedan mientras se quede el que tiene esa raíz: el de su documento. Al revés no, porque de un documento no se
    /// llega a lo que se ha creado con él.
    pub fn carried(&self, root: NodeId) -> impl Iterator<Item = NodeId> + use<> {
        let inert = match self.document.kind(root) {
            Some(NodeKind::Document(info)) => info.inert,
            _ => None,
        };
        let owner = self.document.owner_document(root);
        [owner, inert]
            .map(|other| other.filter(|other| *other != root && !self.is_permanent(*other)))
            .into_iter()
            .flatten()
    }

    fn is_permanent(&self, root: NodeId) -> bool {
        let main = self.document.root;
        root == main || self.document.document_info(main).inert == Some(root)
    }

    /// Sube hasta que no hay más, y lo apunta en todos por los que pasa.
    fn root(&mut self, id: NodeId) -> NodeId {
        let document = self.document;
        self.roots.resize(document.nodes.len(), None);
        let up = |node: NodeId| document.parent(node).or_else(|| document.host(node));
        let mut root = id;
        while let Some(next) = self.roots[root.index()].filter(|known| *known != root).or_else(|| up(root)) {
            root = next;
        }
        let mut at = Some(id);
        while let Some(node) = at.filter(|node| self.roots[node.index()].is_none()) {
            self.roots[node.index()] = Some(root);
            at = up(node);
        }
        root
    }
}

impl Index<NodeId> for Document {
    type Output = Node;

    /// # Panics
    ///
    /// Si el nodo se ha liberado. Con uno que venga de fuera es mejor [`Document::get`].
    fn index(&self, id: NodeId) -> &Node {
        self.get(id).unwrap_or_else(|| panic!("el nodo {id:?} ya no existe"))
    }
}
