//! «XML serialization», de la norma «DOM Parsing and Serialization».
//!
//! Lo difícil son los espacios de nombres. Un guion puede crear elementos y atributos en el que quiera, con el prefijo que quiera, y sin los
//! `xmlns` que harían falta: hay que poner los que falten y cambiar los prefijos que choquen.

use faro_dom::{Attr, Doctype, Document, Element, Name, Namespace, NodeId, NodeKind};

use super::html::is_void_name;
use super::push_escaped;

/// Escribe un nodo como XML: `new XMLSerializer().serializeToString(node)`.
///
/// No comprueba que el resultado esté bien formado: un comentario con `--` dentro o un carácter de control, que XML prohíbe, se escriben tal
/// cual, igual que en los navegadores. Un documento sale sin la declaración `<?xml …?>`.
///
/// ```
/// use faro_html::{Options, parse_document, serialize_xml};
///
/// let doc = parse_document("<svg viewBox='0 0 9 9'><use xlink:href='#a'/></svg>", Options::default());
/// let svg = doc.first_child(doc.body(doc.root()).unwrap()).unwrap();
/// assert_eq!(serialize_xml(&doc, svg), "<svg xmlns=\"http://www.w3.org/2000/svg\" viewBox=\"0 0 9 9\">\
///     <use xmlns:xlink=\"http://www.w3.org/1999/xlink\" xlink:href=\"#a\"/></svg>");
/// ```
pub fn serialize_xml(doc: &Document, node: NodeId) -> String {
    let mut writer = Writer { doc, out: String::new(), bindings: Vec::new(), generated: 0 };
    writer.bindings.push(("xml".into(), Namespace::Xml));
    let mut pending = vec![Pending::Node(node, Namespace::None)];
    while let Some(next) = pending.pop() {
        match next {
            Pending::Node(id, inherited) => writer.write_node(id, &inherited, &mut pending),
            Pending::EndTag(name, bindings) => {
                writer.out.extend(["</", &name, ">"]);
                writer.bindings.truncate(bindings);
            }
        }
    }
    writer.out
}

enum Pending {
    /// Un nodo, y el espacio de nombres que tiene ahí un elemento sin prefijo.
    Node(NodeId, Namespace),
    /// La etiqueta de cierre, y cuántos prefijos seguían declarados antes de la de apertura.
    EndTag(String, usize),
}

struct Writer<'d> {
    doc: &'d Document,
    out: String,
    /// Los prefijos declarados hasta aquí. Si uno se repite, vale el último.
    bindings: Vec<(String, Namespace)>,
    /// Prefijos inventados: `ns1`, `ns2`…
    generated: usize,
}

impl Writer<'_> {
    fn write_node(&mut self, id: NodeId, inherited: &Namespace, pending: &mut Vec<Pending>) {
        let doc = self.doc;
        let Some(node) = doc.get(id) else { return };
        match node.kind() {
            NodeKind::Element(element) => self.write_element(id, element, inherited, pending),
            NodeKind::Text(text) if node.is_cdata() => self.out.extend(["<![CDATA[", text, "]]>"]),
            NodeKind::Text(text) => {
                push_escaped(&mut self.out, text, |c| matches!(c, '&' | '<' | '>'), escape);
            }
            NodeKind::Comment(data) => self.out.extend(["<!--", data, "-->"]),
            NodeKind::ProcessingInstruction(instruction) => {
                self.out.extend(["<?", &instruction.target, " ", &instruction.data, "?>"]);
            }
            NodeKind::Doctype(doctype) => self.write_doctype(doctype),
            NodeKind::Document(_) | NodeKind::Fragment(_) | NodeKind::ShadowRoot(_) => {
                pending.extend(doc.children(id).rev().map(|child| Pending::Node(child, inherited.clone())));
            }
        }
    }

    fn write_doctype(&mut self, doctype: &Doctype) {
        if doctype.name.is_empty() {
            return;
        }
        self.out.extend(["<!DOCTYPE ", &doctype.name]);
        if !doctype.public_id.is_empty() {
            self.out.extend([" PUBLIC \"", &doctype.public_id, "\""]);
        } else if !doctype.system_id.is_empty() {
            self.out.push_str(" SYSTEM");
        }
        if !doctype.system_id.is_empty() {
            self.out.extend([" \"", &doctype.system_id, "\""]);
        }
        self.out.push('>');
    }

    fn write_element(&mut self, id: NodeId, element: &Element, inherited: &Namespace, pending: &mut Vec<Pending>) {
        let outer_bindings = self.bindings.len();
        let declared_default = self.declare_from_attributes(element);
        let namespace = element.namespace();
        self.out.push('<');

        // Con qué nombre se escribe, qué espacio de nombres heredan sus hijos y si su atributo `xmlns` miente y no se puede escribir.
        let start = self.out.len();
        let mut children_inherit = declared_default.clone().unwrap_or_else(|| inherited.clone());
        let mut skip_default = false;
        if inherited == namespace {
            if *namespace == Namespace::Xml {
                self.out.push_str("xml:");
            }
            self.out.push_str(element.local_name());
            skip_default = declared_default.as_ref().is_some_and(|default| default != namespace);
            children_inherit = inherited.clone();
        } else if element.name().prefix.is_none() && declared_default.as_ref() == Some(namespace) {
            // Aunque haya algún prefijo que también valga, ya está bien como está.
            self.out.push_str(element.local_name());
        } else if let Some(prefix) = self.prefix_for(element.name().prefix.as_ref(), namespace) {
            self.out.extend([&prefix, ":", element.local_name()]);
        } else if let Some(prefix) = &element.name().prefix {
            let is_taken = self.bindings[outer_bindings..].iter().any(|(taken, _)| *taken == **prefix);
            let prefix = if is_taken { self.new_prefix() } else { prefix.to_string() };
            self.out.extend([&prefix, ":", element.local_name()]);
            self.write_declaration(prefix, namespace);
        } else {
            self.out.push_str(element.local_name());
            self.out.push_str(" xmlns=\"");
            push_attr_value(&mut self.out, namespace.url().unwrap_or_default());
            self.out.push('"');
            skip_default = true;
            children_inherit = namespace.clone();
        }
        let name = self.out[start..].split(' ').next().unwrap_or_default().to_owned();

        for attr in element.attrs() {
            self.write_attribute(attr, skip_default);
        }
        let contents = element.template_contents().unwrap_or(id);
        if self.doc.first_child(contents).is_none() {
            let is_html = *namespace == Namespace::Html;
            // Así lo que se lea como HTML también se entiende: `<br/>` valdría, pero `<p/>` abriría un párrafo.
            match (is_html, is_void_name(element.local_name())) {
                (false, _) => self.out.push_str("/>"),
                (true, true) => self.out.push_str(" />"),
                (true, false) => self.out.extend(["></", &name, ">"]),
            }
            self.bindings.truncate(outer_bindings);
            return;
        }
        self.out.push('>');
        pending.push(Pending::EndTag(name, outer_bindings));
        let children = self.doc.children(contents).rev();
        pending.extend(children.map(|child| Pending::Node(child, children_inherit.clone())));
    }

    /// Apunta los prefijos que declara un elemento con sus propios `xmlns:…`, y devuelve el espacio de nombres de su `xmlns`.
    fn declare_from_attributes(&mut self, element: &Element) -> Option<Namespace> {
        let mut default = None;
        for attr in element.attrs().iter().filter(|attr| *attr.namespace() == Namespace::Xmlns) {
            let namespace = Namespace::from_url(attr.value());
            if attr.prefix().is_none() {
                default = Some(namespace);
            } else if namespace != Namespace::Xml {
                self.bindings.push((attr.local_name().to_string(), namespace));
            }
        }
        default
    }

    fn write_attribute(&mut self, attr: &Attr, skip_default: bool) {
        let namespace = attr.namespace();
        let prefix = match namespace {
            Namespace::None => None,
            Namespace::Xmlns => {
                if attr.prefix().is_none() && skip_default {
                    return;
                }
                attr.prefix().map(|_| "xmlns".to_owned())
            }
            _ => Some(self.attribute_prefix(attr)),
        };
        self.out.push(' ');
        if let Some(prefix) = prefix {
            self.out.extend([&prefix, ":"]);
        }
        self.out.extend([attr.local_name(), "=\""]);
        push_attr_value(&mut self.out, attr.value());
        self.out.push('"');
    }

    /// Un prefijo que valga para el espacio de nombres de un atributo. Si no hay ninguno, lo declara.
    fn attribute_prefix(&mut self, attr: &Attr) -> String {
        if let Some(prefix) = self.prefix_for(attr.prefix(), attr.namespace()) {
            return prefix;
        }
        // Al contrario que en un elemento, aquí tampoco vale tapar un prefijo que venga de más arriba.
        let prefix = attr.prefix().filter(|prefix| !self.is_bound(prefix));
        let prefix = prefix.map_or_else(|| self.new_prefix(), Name::to_string);
        self.write_declaration(prefix.clone(), attr.namespace());
        prefix
    }

    /// Un prefijo ya declarado para `namespace`: el que se pide, si lo está, o si no el último.
    fn prefix_for(&self, wanted: Option<&Name>, namespace: &Namespace) -> Option<String> {
        if *namespace == Namespace::None {
            return None;
        }
        let is_current = |prefix: &str| {
            self.bindings.iter().rev().find(|(name, _)| name == prefix).is_some_and(|(_, bound)| bound == namespace)
        };
        if let Some(wanted) = wanted.filter(|wanted| is_current(wanted)) {
            return Some(wanted.to_string());
        }
        self.bindings.iter().rev().map(|(prefix, _)| prefix).find(|prefix| is_current(prefix)).cloned()
    }

    fn is_bound(&self, prefix: &str) -> bool {
        self.bindings.iter().any(|(bound, _)| bound == prefix)
    }

    fn new_prefix(&mut self) -> String {
        loop {
            self.generated += 1;
            let prefix = format!("ns{}", self.generated);
            if !self.is_bound(&prefix) {
                return prefix;
            }
        }
    }

    fn write_declaration(&mut self, prefix: String, namespace: &Namespace) {
        self.out.extend([" xmlns:", &prefix, "=\""]);
        push_attr_value(&mut self.out, namespace.url().unwrap_or_default());
        self.out.push('"');
        self.bindings.push((prefix, namespace.clone()));
    }
}

fn push_attr_value(out: &mut String, value: &str) {
    push_escaped(out, value, |c| matches!(c, '&' | '<' | '>' | '"' | '\t' | '\n' | '\r'), escape);
}

fn escape(c: char) -> &'static str {
    match c {
        '&' => "&amp;",
        '<' => "&lt;",
        '>' => "&gt;",
        '"' => "&quot;",
        '\t' => "&#9;",
        '\n' => "&#10;",
        _ => "&#13;",
    }
}
