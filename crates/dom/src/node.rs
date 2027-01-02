//! Los nodos y lo que guarda cada clase.

use std::any::Any;
use std::fmt;
use std::num::NonZeroU32;
use std::sync::Arc;

use crate::name::Name;
use crate::names;
use crate::namespace::{Namespace, QualName};

/// Identifica un nodo dentro de su [`Document`](crate::Document). Ocupa ocho bytes, igual que `Option<NodeId>`.
///
/// Lleva la generación del hueco: si el nodo se libera y otro ocupa su sitio, el identificador antiguo deja de valer en vez de señalar
/// al nuevo. Los de un documento no significan nada en otro.
#[derive(Clone, Copy, PartialEq, Eq, Hash)]
pub struct NodeId {
    pub(crate) index: u32,
    pub(crate) generation: NonZeroU32,
}

impl NodeId {
    /// Posición en la arena, para guardar datos propios en un `Vec` paralelo. Se reutiliza cuando un nodo se libera:
    /// [`NodeMap`](crate::NodeMap) ya tiene en cuenta la generación.
    pub fn index(self) -> usize {
        self.index as usize
    }
}

impl fmt::Debug for NodeId {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "#{}", self.index)?;
        if self.generation.get() > 1 { write!(f, "v{}", self.generation) } else { Ok(()) }
    }
}

/// Un nodo: su sitio en el árbol y su contenido. Los enlaces solo los cambia [`Document`](crate::Document).
#[derive(Debug, Clone)]
pub struct Node {
    pub(crate) generation: NonZeroU32,
    pub(crate) flags: Flags,
    pub(crate) owner: NodeId,
    pub(crate) parent: Option<NodeId>,
    pub(crate) previous: Option<NodeId>,
    pub(crate) next: Option<NodeId>,
    pub(crate) first_child: Option<NodeId>,
    pub(crate) last_child: Option<NodeId>,
    pub(crate) kind: NodeKind,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub(crate) struct Flags {
    /// Se llega a un documento subiendo, aunque haya que cruzar raíces de sombra.
    pub connected: bool,
    /// La raíz de su árbol es una raíz de sombra. La propia raíz también lo lleva.
    pub in_shadow: bool,
    /// El texto viene de una sección `<![CDATA[…]]>` de XML.
    pub cdata: bool,
    /// El hueco está libre.
    pub free: bool,
}

impl Node {
    /// Contenido.
    pub fn kind(&self) -> &NodeKind {
        &self.kind
    }

    /// Padre.
    pub fn parent(&self) -> Option<NodeId> {
        self.parent
    }

    /// Hermano anterior.
    pub fn previous_sibling(&self) -> Option<NodeId> {
        self.previous
    }

    /// Hermano siguiente.
    pub fn next_sibling(&self) -> Option<NodeId> {
        self.next
    }

    /// Primer hijo.
    pub fn first_child(&self) -> Option<NodeId> {
        self.first_child
    }

    /// Último hijo.
    pub fn last_child(&self) -> Option<NodeId> {
        self.last_child
    }

    /// Los datos del elemento, si lo es.
    pub fn as_element(&self) -> Option<&Element> {
        if let NodeKind::Element(element) = &self.kind { Some(element) } else { None }
    }

    /// El texto, si es un nodo de texto. Un comentario no lo es.
    pub fn as_text(&self) -> Option<&str> {
        if let NodeKind::Text(text) = &self.kind { Some(text) } else { None }
    }

    /// Si es texto que en XML venía en una sección `<![CDATA[…]]>`.
    pub fn is_cdata(&self) -> bool {
        self.flags.cdata
    }

    /// `Node.nodeType` de JavaScript.
    pub fn node_type(&self) -> u16 {
        match &self.kind {
            NodeKind::Element(_) => 1,
            NodeKind::Text(_) if self.flags.cdata => 4,
            NodeKind::Text(_) => 3,
            NodeKind::ProcessingInstruction(_) => 7,
            NodeKind::Comment(_) => 8,
            NodeKind::Document(_) => 9,
            NodeKind::Doctype(_) => 10,
            NodeKind::Fragment(_) | NodeKind::ShadowRoot(_) => 11,
        }
    }
}

/// Qué es un nodo.
#[derive(Debug, Clone)]
pub enum NodeKind {
    /// Un documento.
    Document(DocumentInfo),
    /// `<!DOCTYPE html>`.
    Doctype(Box<Doctype>),
    /// Un elemento.
    Element(Box<Element>),
    /// Texto, venga o no de una sección CDATA.
    Text(String),
    /// Comentario.
    Comment(String),
    /// `<?destino datos?>`.
    ProcessingInstruction(Box<ProcessingInstruction>),
    /// Fragmento. Si es el contenido de una `<template>`, lleva cuál.
    Fragment(Option<NodeId>),
    /// Raíz de un árbol de sombra.
    ShadowRoot(Box<ShadowRoot>),
}

impl NodeKind {
    /// Si al insertarlo se insertan sus hijos en su lugar.
    pub(crate) fn is_fragment(&self) -> bool {
        matches!(self, NodeKind::Fragment(_) | NodeKind::ShadowRoot(_))
    }

    /// Si puede tener hijos.
    pub(crate) fn is_parent(&self) -> bool {
        self.is_fragment() || matches!(self, NodeKind::Document(_) | NodeKind::Element(_))
    }
}

/// Lenguaje de un documento. Decide, entre otras cosas, si los nombres se pasan a minúsculas.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum DocumentKind {
    /// `text/html`.
    #[default]
    Html,
    /// Cualquier tipo de XML.
    Xml,
}

/// Modo de maquetación que pide el `<!DOCTYPE>`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum QuirksMode {
    /// El de la norma.
    #[default]
    NoQuirks,
    /// «Limited quirks»: solo cambia la altura de las líneas dentro de las celdas.
    LimitedQuirks,
    /// Imita los errores de los navegadores de los noventa.
    Quirks,
}

/// Datos de un nodo documento.
#[derive(Debug, Clone, Default)]
pub struct DocumentInfo {
    /// Lenguaje.
    pub kind: DocumentKind,
    /// Modo de maquetación.
    pub quirks: QuirksMode,
    /// Documento inerte al que pertenece el contenido de sus plantillas. Se crea con la primera, y es su propio documento inerte.
    pub(crate) inert: Option<NodeId>,
}

/// `<!DOCTYPE nombre PUBLIC "público" "sistema">`.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct Doctype {
    /// Nombre: casi siempre `html`.
    pub name: String,
    /// Identificador público.
    pub public_id: String,
    /// Identificador de sistema.
    pub system_id: String,
}

/// Instrucción de proceso.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ProcessingInstruction {
    /// A quién va dirigida.
    pub target: String,
    /// Lo que se le dice.
    pub data: String,
}

/// Opciones de `attachShadow`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct ShadowInit {
    /// Si `element.shadowRoot` la enseña.
    pub open: bool,
    /// Si al enfocar el elemento se enfoca lo primero que pueda dentro.
    pub delegates_focus: bool,
    /// Si las ranuras se rellenan llamando a `slot.assign()` y no por el atributo `slot`.
    pub manual_slots: bool,
    /// Si se copia al clonar el elemento.
    pub clonable: bool,
    /// Si `getHTML({ serializableShadowRoots: true })` la incluye.
    pub serializable: bool,
}

/// Datos de una raíz de sombra.
#[derive(Debug, Clone)]
pub struct ShadowRoot {
    /// Elemento del que cuelga.
    pub host: NodeId,
    /// Cómo se creó.
    pub init: ShadowInit,
    /// Si viene de una `<template shadowrootmode>`: entonces `attachShadow` puede vaciarla y quedársela.
    pub declarative: bool,
}

/// Un atributo.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Attr {
    local: Name,
    /// Casi ninguno tiene espacio de nombres. Con él aparte, los demás ocupan la mitad.
    space: Option<Box<(Namespace, Option<Name>)>>,
    pub(crate) value: String,
}

impl Attr {
    /// Atributo corriente, sin espacio de nombres.
    pub fn new(name: impl Into<Name>, value: impl Into<String>) -> Attr {
        Attr { local: name.into(), space: None, value: value.into() }
    }

    /// Atributo con su nombre completo, como `xlink:href`.
    pub fn with_name(name: QualName, value: impl Into<String>) -> Attr {
        let QualName { namespace, prefix, local } = name;
        let space = (namespace != Namespace::None).then(|| Box::new((namespace, prefix)));
        Attr { local, space, value: value.into() }
    }

    /// Nombre local.
    pub fn local_name(&self) -> &Name {
        &self.local
    }

    /// Espacio de nombres: casi siempre, ninguno.
    pub fn namespace(&self) -> &Namespace {
        self.space.as_ref().map_or(&Namespace::None, |space| &space.0)
    }

    /// Prefijo.
    pub fn prefix(&self) -> Option<&Name> {
        self.space.as_ref().and_then(|space| space.1.as_ref())
    }

    /// Nombre completo.
    pub fn name(&self) -> QualName {
        let (namespace, prefix) = self.space.as_deref().cloned().unwrap_or_default();
        QualName { namespace, prefix, local: self.local.clone() }
    }

    /// Valor.
    pub fn value(&self) -> &str {
        &self.value
    }

    /// Si no tiene espacio de nombres y se llama así.
    pub(crate) fn is_plain(&self, name: &Name) -> bool {
        self.local == *name && self.space.is_none()
    }

    /// Si es el atributo `local` de `namespace`. El prefijo no cuenta.
    pub(crate) fn is(&self, namespace: &Namespace, local: &str) -> bool {
        self.local == local && self.namespace() == namespace
    }

    /// Si se escribe así, prefijo incluido.
    pub(crate) fn is_qualified(&self, text: &str) -> bool {
        match self.prefix() {
            Some(prefix) => text.strip_prefix(&**prefix).and_then(|t| t.strip_prefix(':')) == Some(&*self.local),
            None => self.local == text,
        }
    }
}

/// Lo que quiere decir un atributo, ya entendido por quien lo ha escrito. El documento no sabe qué es: solo lo guarda mientras el texto no cambie.
pub type Meaning = Arc<dyn Any + Send + Sync>;

/// Datos de un elemento.
#[derive(Debug, Clone)]
pub struct Element {
    pub(crate) name: QualName,
    pub(crate) attrs: Vec<Attr>,
    /// Trozos del valor de `class`. Partirlo aquí una vez evita hacerlo en cada comparación de cada selector.
    pub(crate) classes: Box<[(u32, u32)]>,
    pub(crate) style: Option<Meaning>,
    pub(crate) contents: Option<NodeId>,
    pub(crate) shadow_root: Option<NodeId>,
    pub(crate) already_started: bool,
    pub(crate) force_async: bool,
}

impl Element {
    pub(crate) fn new(name: QualName, attrs: Vec<Attr>) -> Element {
        let mut element = Element {
            name,
            attrs,
            classes: Box::default(),
            style: None,
            contents: None,
            shadow_root: None,
            already_started: false,
            force_async: true,
        };
        element.split_classes();
        element
    }

    /// Nombre completo.
    pub fn name(&self) -> &QualName {
        &self.name
    }

    /// Nombre local, con las mayúsculas que tenga.
    pub fn local_name(&self) -> &Name {
        &self.name.local
    }

    /// Espacio de nombres.
    pub fn namespace(&self) -> &Namespace {
        &self.name.namespace
    }

    /// Si es el elemento de HTML llamado así.
    pub fn is_html(&self, local: &Name) -> bool {
        self.name.namespace == Namespace::Html && self.name.local == *local
    }

    /// Si es el elemento de SVG llamado así.
    pub fn is_svg(&self, local: &Name) -> bool {
        self.name.namespace == Namespace::Svg && self.name.local == *local
    }

    /// Atributos, en el orden en que se pusieron.
    pub fn attrs(&self) -> &[Attr] {
        &self.attrs
    }

    /// Valor del atributo sin espacio de nombres llamado así. Es la forma barata: compara enteros.
    pub fn attr(&self, name: &Name) -> Option<&str> {
        self.attrs.iter().find(|a| a.is_plain(name)).map(|a| &*a.value)
    }

    /// Valor de un atributo con espacio de nombres, como `xlink:href`.
    pub fn attr_ns(&self, namespace: &Namespace, local: &str) -> Option<&str> {
        self.attrs.iter().find(|a| a.is(namespace, local)).map(|a| &*a.value)
    }

    /// Si tiene ese atributo, valga lo que valga.
    pub fn has_attr(&self, name: &Name) -> bool {
        self.attr(name).is_some()
    }

    /// Su `id`. Un `id=""` es como no tenerlo.
    pub fn id(&self) -> Option<&str> {
        self.attr(&names::ID).filter(|id| !id.is_empty())
    }

    /// Sus clases, en orden y tal como están escritas: si una se repite, sale repetida.
    pub fn classes(&self) -> impl Iterator<Item = &str> + Clone {
        let value = if self.classes.is_empty() { "" } else { self.attr(&names::CLASS).unwrap_or_default() };
        self.classes.iter().map(move |&(start, end)| &value[start as usize..end as usize])
    }

    /// Si tiene esa clase, distinguiendo mayúsculas.
    pub fn has_class(&self, class: &str) -> bool {
        self.classes().any(|c| c == class)
    }

    /// Lo que quiere decir su atributo `style`, si lo puso [`Document::set_style`](crate::Document::set_style) y nadie lo ha cambiado después.
    pub fn style(&self) -> Option<&Meaning> {
        self.style.as_ref()
    }

    /// Contenido, si es una `<template>` de HTML.
    pub fn template_contents(&self) -> Option<NodeId> {
        self.contents
    }

    /// Raíz de sombra, sea abierta o cerrada. JavaScript solo debe ver las abiertas.
    pub fn shadow_root(&self) -> Option<NodeId> {
        self.shadow_root
    }

    /// «Already started»: es un `<script>` que ya se ha ejecutado, o que no debe ejecutarse porque llegó con `innerHTML`.
    pub fn already_started(&self) -> bool {
        self.already_started
    }

    /// La marca «force async» de un `<script>`: no espera a nadie aunque no lleve el atributo. La tienen los que no ha puesto el analizador, hasta que
    /// alguien ponga o quite `async`.
    pub fn force_async(&self) -> bool {
        self.force_async
    }

    pub(crate) fn split_classes(&mut self) {
        let mut spans = Vec::new();
        // Un valor de más de 4 GiB no cabe en los trozos: se queda sin clases.
        if let Some(value) = self.attr(&names::CLASS).filter(|value| u32::try_from(value.len()).is_ok()) {
            let mut start = None;
            for (i, b) in value.bytes().enumerate() {
                if is_space(b) {
                    spans.extend(start.take().map(|s| (s, i as u32)));
                } else if start.is_none() {
                    start = Some(i as u32);
                }
            }
            spans.extend(start.map(|s| (s, value.len() as u32)));
        }
        self.classes = spans.into();
    }
}

/// «ASCII whitespace»: los espacios que cuentan para separar clases. La tabulación vertical no está.
fn is_space(b: u8) -> bool {
    matches!(b, b'\t' | b'\n' | b'\x0c' | b'\r' | b' ')
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn las_clases_se_separan_por_espacios_de_html() {
        let classes = |value: &str| {
            let element = Element::new("p".into(), vec![Attr::new("class", value)]);
            element.classes().map(str::to_owned).collect::<Vec<_>>()
        };
        assert_eq!(classes(" a\tb\n\x0cc\r d a "), ["a", "b", "c", "d", "a"]);
        assert_eq!(classes("ñandú\u{a0}x y"), ["ñandú\u{a0}x", "y"]);
        assert_eq!(classes("a\u{b}b"), ["a\u{b}b"]);
        assert!(classes("").is_empty() && classes(" \n ").is_empty());
        assert_eq!(Element::new("p".into(), vec![]).classes().count(), 0);
    }

    #[test]
    fn los_nodos_son_compactos() {
        assert_eq!(size_of::<NodeId>(), 8);
        assert_eq!(size_of::<Option<NodeId>>(), 8);
        assert_eq!(size_of::<Node>(), 88);
        assert_eq!(size_of::<Attr>(), 48);
    }
}
