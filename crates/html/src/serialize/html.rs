//! «Serializing HTML fragments».

use faro_dom::{Attr, Document, Element, Name, Namespace, NodeId, NodeKind, ShadowRoot, names};

use super::push_escaped;

/// El HTML de lo que hay dentro de un nodo: `element.innerHTML`.
///
/// Si es una `<template>`, lo que hay dentro es su contenido. Volver a analizar el resultado no siempre da el mismo árbol (un `<p>` dentro
/// de otro `<p>`, que un guion sí puede crear, no se puede escribir en HTML), pero no hay texto que se convierta en etiquetas.
///
/// ```
/// use faro_html::{Options, parse_document, serialize};
///
/// let doc = parse_document("<p title='\"a\" < b'>x &amp; y<br>z", Options::default());
/// let body = doc.body(doc.root()).unwrap();
/// assert_eq!(serialize(&doc, body), r#"<p title="&quot;a&quot; &lt; b">x &amp; y<br>z</p>"#);
/// ```
pub fn serialize(doc: &Document, node: NodeId) -> String {
    Serializer::default().inner(doc, node)
}

/// El HTML de un nodo con todo lo que contiene: `element.outerHTML`.
///
/// ```
/// use faro_dom::{Document, names};
///
/// let mut doc = Document::new();
/// let image = doc.create_element("img");
/// doc.set_attr(image, names::ALT, "Un faro");
/// assert_eq!(faro_html::serialize_outer(&doc, image), r#"<img alt="Un faro">"#);
/// ```
pub fn serialize_outer(doc: &Document, node: NodeId) -> String {
    Serializer::default().outer(doc, node)
}

/// Escribir HTML con opciones. Las raíces de sombra solo se escriben si se piden, como en `element.getHTML()`.
///
/// ```
/// use faro_dom::{Document, ShadowInit};
/// use faro_html::Serializer;
///
/// let mut doc = Document::new();
/// let host = doc.create_element("div");
/// let shadow = doc.attach_shadow(host, ShadowInit { open: true, ..ShadowInit::default() })?;
/// let rule = doc.create_element("hr");
/// doc.append_child(shadow, rule)?;
///
/// assert_eq!(Serializer::default().inner(&doc, host), "");
/// let with_shadow = Serializer { shadow_roots: vec![shadow], ..Serializer::default() };
/// assert_eq!(with_shadow.inner(&doc, host), r#"<template shadowrootmode="open"><hr></template>"#);
/// # Ok::<(), faro_dom::DomError>(())
/// ```
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct Serializer {
    /// Si en el documento principal se ejecutan guiones, como en [`Options::scripting`](crate::Options::scripting). Entonces lo que hay en
    /// `<noscript>` es texto que se escribe tal cual.
    pub scripting: bool,
    /// Incluye las raíces de sombra que se crearon con `serializable`.
    pub serializable_shadow_roots: bool,
    /// Incluye además estas, sean como sean.
    pub shadow_roots: Vec<NodeId>,
}

/// Lo que queda por escribir.
enum Pending<'d> {
    Node(NodeId),
    EndTag(&'d Element),
    /// La `<template>` con la que se escribe una raíz de sombra.
    EndTemplate,
}

impl Serializer {
    /// Como [`serialize`].
    pub fn inner(&self, doc: &Document, node: NodeId) -> String {
        let mut pending = Vec::new();
        match doc.element(node) {
            Some(element) if is_void(element) => {}
            Some(element) => self.push_contents(doc, node, element, &mut pending),
            None => push_children(doc, node, &mut pending),
        }
        self.write(doc, pending)
    }

    /// Como [`serialize_outer`].
    pub fn outer(&self, doc: &Document, node: NodeId) -> String {
        self.write(doc, vec![Pending::Node(node)])
    }

    /// Escribe lo pendiente, empezando por el final. No es recursivo porque un guion puede crear un árbol tan hondo como quiera.
    fn write<'d>(&self, doc: &'d Document, mut pending: Vec<Pending<'d>>) -> String {
        let mut out = String::new();
        while let Some(next) = pending.pop() {
            match next {
                Pending::Node(id) => self.write_node(doc, id, &mut pending, &mut out),
                Pending::EndTag(element) => write_end_tag(element, &mut out),
                Pending::EndTemplate => out.push_str("</template>"),
            }
        }
        out
    }

    fn write_node<'d>(&self, doc: &'d Document, id: NodeId, pending: &mut Vec<Pending<'d>>, out: &mut String) {
        let Some(node) = doc.get(id) else { return };
        match node.kind() {
            NodeKind::Element(element) => {
                write_start_tag(element, out);
                if !is_void(element) {
                    pending.push(Pending::EndTag(element));
                    self.push_contents(doc, id, element, pending);
                }
            }
            NodeKind::Text(text) if node.is_cdata() => {
                out.extend(["<![CDATA[", text, "]]>"]);
            }
            NodeKind::Text(text) => {
                if node.parent().is_some_and(|parent| self.is_raw(doc, parent)) {
                    out.push_str(text);
                } else {
                    push_escaped(out, text, |c| matches!(c, '&' | '<' | '>' | '\u{a0}'), escape);
                }
            }
            NodeKind::Comment(data) => out.extend(["<!--", data, "-->"]),
            // Como en XML. La norma dice que acabe en `>`, pero lo que se lee con `<?a b?>` ha de escribirse igual.
            NodeKind::ProcessingInstruction(instruction) => {
                out.extend(["<?", &instruction.target, " ", &instruction.data, "?>"]);
            }
            // El de `<!DOCTYPE>` a secas no tiene nombre, y no hay forma de escribirlo.
            NodeKind::Doctype(doctype) if doctype.name.is_empty() => {}
            NodeKind::Doctype(doctype) => out.extend(["<!DOCTYPE ", &doctype.name, ">"]),
            NodeKind::Document(_) | NodeKind::Fragment(_) => push_children(doc, id, pending),
            NodeKind::ShadowRoot(shadow) => {
                write_shadow_tag(shadow, out);
                pending.push(Pending::EndTemplate);
                push_children(doc, id, pending);
            }
        }
    }

    /// Deja pendiente lo que hay dentro de un elemento. Su raíz de sombra, si toca escribirla, va delante de los hijos.
    fn push_contents<'d>(&self, doc: &'d Document, id: NodeId, element: &Element, pending: &mut Vec<Pending<'d>>) {
        push_children(doc, element.template_contents().unwrap_or(id), pending);
        let shadow = element.shadow_root().filter(|root| {
            let is_serializable =
                matches!(doc.kind(*root), Some(NodeKind::ShadowRoot(shadow)) if shadow.init.serializable);
            (self.serializable_shadow_roots && is_serializable) || self.shadow_roots.contains(root)
        });
        pending.extend(shadow.map(Pending::Node));
    }

    /// Si el texto que cuelga de este nodo se escribe tal cual, porque al leerlo no se interpreta nada.
    fn is_raw(&self, doc: &Document, parent: NodeId) -> bool {
        // `<h:script>` solo se puede crear con un guion, y no es de los que el analizador lee como texto.
        let name =
            doc.element(parent).filter(|element| element.name().prefix.is_none()).and_then(|_| doc.html_name(parent));
        match name {
            Some(
                &names::STYLE
                | &names::SCRIPT
                | &names::XMP
                | &names::IFRAME
                | &names::NOEMBED
                | &names::NOFRAMES
                | &names::PLAINTEXT,
            ) => true,
            // En los documentos inertes, como el de las plantillas, no hay guiones.
            Some(&names::NOSCRIPT) => self.scripting && doc.owner_document(parent) == Some(doc.root()),
            _ => false,
        }
    }
}

fn push_children<'d>(doc: &'d Document, id: NodeId, pending: &mut Vec<Pending<'d>>) {
    pending.extend(doc.children(id).rev().map(Pending::Node));
}

/// Los que no se cierran, así que tampoco se escribe nada de lo que tengan dentro.
fn is_void(element: &Element) -> bool {
    *element.namespace() == Namespace::Html && is_void_name(element.local_name())
}

pub(super) fn is_void_name(name: &Name) -> bool {
    matches!(
        *name,
        names::AREA
            | names::BASE
            | names::BASEFONT
            | names::BGSOUND
            | names::BR
            | names::COL
            | names::EMBED
            | names::FRAME
            | names::HR
            | names::IMG
            | names::INPUT
            | names::KEYGEN
            | names::LINK
            | names::META
            | names::PARAM
            | names::SOURCE
            | names::TRACK
            | names::WBR
    )
}

fn write_start_tag(element: &Element, out: &mut String) {
    out.push('<');
    push_element_name(element, out);
    for attr in element.attrs() {
        out.push(' ');
        push_attr_name(attr, out);
        out.push_str("=\"");
        push_escaped(out, attr.value(), |c| matches!(c, '&' | '<' | '>' | '"' | '\u{a0}'), escape);
        out.push('"');
    }
    out.push('>');
}

fn write_end_tag(element: &Element, out: &mut String) {
    out.push_str("</");
    push_element_name(element, out);
    out.push('>');
}

fn push_element_name(element: &Element, out: &mut String) {
    if let Some(prefix) = &element.name().prefix {
        out.extend([prefix, ":"]);
    }
    out.push_str(element.local_name());
}

/// El nombre con el que el analizador volvería a poner cada atributo en su espacio de nombres.
fn push_attr_name(attr: &Attr, out: &mut String) {
    let local = attr.local_name();
    let prefix = match attr.namespace() {
        Namespace::None => None,
        Namespace::Xml => Some("xml"),
        Namespace::XLink => Some("xlink"),
        Namespace::Xmlns => Some("xmlns").filter(|prefix| *local != **prefix),
        _ => attr.prefix().map(Name::as_str),
    };
    if let Some(prefix) = prefix {
        out.extend([prefix, ":"]);
    }
    out.push_str(local);
}

/// La etiqueta de la que saldría una raíz de sombra como esta.
fn write_shadow_tag(shadow: &ShadowRoot, out: &mut String) {
    let init = shadow.init;
    out.push_str(if init.open { "<template shadowrootmode=\"open\"" } else { "<template shadowrootmode=\"closed\"" });
    for (is_set, attribute) in [
        (init.delegates_focus, " shadowrootdelegatesfocus=\"\""),
        (init.serializable, " shadowrootserializable=\"\""),
        (init.manual_slots, " shadowrootslotassignment=\"manual\""),
        (init.clonable, " shadowrootclonable=\"\""),
    ] {
        if is_set {
            out.push_str(attribute);
        }
    }
    out.push('>');
}

fn escape(c: char) -> &'static str {
    match c {
        '&' => "&amp;",
        '<' => "&lt;",
        '>' => "&gt;",
        '"' => "&quot;",
        _ => "&nbsp;",
    }
}
