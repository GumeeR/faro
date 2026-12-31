//! Volcar un árbol como texto.

use std::fmt::Write;

use crate::document::Document;
use crate::namespace::Namespace;
use crate::node::{Element, NodeId, NodeKind};

impl Document {
    /// El árbol en el formato de las pruebas de html5lib: una línea por nodo y por atributo, con dos espacios más por nivel. Los atributos
    /// salen por orden alfabético. A los elementos de SVG y MathML y a los atributos con espacio de nombres se les antepone el suyo.
    ///
    /// Si `top` es un documento o un fragmento, salen sus hijos; si no, él mismo.
    ///
    /// ```
    /// use faro_dom::{Attr, Document};
    ///
    /// let mut doc = Document::new();
    /// let link = doc.create_element_with("a", vec![Attr::new("href", "/")]);
    /// let text = doc.create_text("inicio");
    /// doc.append_child(link, text)?;
    /// assert_eq!(doc.outline(link), "| <a>\n|   href=\"/\"\n|   \"inicio\"\n");
    /// # Ok::<(), faro_dom::DomError>(())
    /// ```
    pub fn outline(&self, top: NodeId) -> String {
        let mut out = String::new();
        // Lo que falta por escribir, lo último primero. No es recursivo porque un árbol puede ser tan hondo como se quiera.
        let mut pending: Vec<Line> =
            if self.kind(top).is_some_and(|kind| matches!(kind, NodeKind::Element(_)) || !kind.is_parent()) {
                vec![Line::Node(top, 0)]
            } else {
                self.children(top).rev().map(|child| Line::Node(child, 0)).collect()
            };
        while let Some(line) = pending.pop() {
            match line {
                Line::Label(label, depth) => write_line(&mut out, depth, label),
                Line::Node(id, depth) => {
                    self.outline_node(id, depth, &mut out);
                    pending.extend(self.children(id).rev().map(|child| Line::Node(child, depth + 1)));
                    if let Some(element) = self.element(id) {
                        let extra = [(element.contents, "content"), (element.shadow_root, "#shadow-root")];
                        for (root, label) in extra {
                            if let Some(root) = root {
                                pending.extend(self.children(root).rev().map(|child| Line::Node(child, depth + 2)));
                                pending.push(Line::Label(label, depth + 1));
                            }
                        }
                    }
                }
            }
        }
        out
    }

    fn outline_node(&self, id: NodeId, depth: usize, out: &mut String) {
        match self.kind(id) {
            Some(NodeKind::Doctype(doctype)) => {
                let ids = if doctype.public_id.is_empty() && doctype.system_id.is_empty() {
                    String::new()
                } else {
                    format!(" \"{}\" \"{}\"", doctype.public_id, doctype.system_id)
                };
                write_line(out, depth, &format!("<!DOCTYPE {}{ids}>", doctype.name));
            }
            Some(NodeKind::Comment(data)) => write_line(out, depth, &format!("<!-- {data} -->")),
            Some(NodeKind::ProcessingInstruction(pi)) => {
                write_line(out, depth, &format!("<?{} {}?>", pi.target, pi.data))
            }
            Some(NodeKind::Text(data)) => write_line(out, depth, &format!("\"{data}\"")),
            Some(NodeKind::Element(element)) => outline_element(element, depth, out),
            _ => {}
        }
    }
}

enum Line {
    Node(NodeId, usize),
    Label(&'static str, usize),
}

fn write_line(out: &mut String, depth: usize, text: &str) {
    let _ = writeln!(out, "| {:1$}{text}", "", depth * 2);
}

fn outline_element(element: &Element, depth: usize, out: &mut String) {
    let space = match element.namespace() {
        Namespace::Svg => "svg ",
        Namespace::MathMl => "math ",
        _ => "",
    };
    write_line(out, depth, &format!("<{space}{}>", element.local_name()));
    let mut attrs: Vec<(String, &str)> = element
        .attrs()
        .iter()
        .map(|attr| {
            let space = match attr.namespace() {
                Namespace::XLink => "xlink ",
                Namespace::Xml => "xml ",
                Namespace::Xmlns => "xmlns ",
                _ => "",
            };
            (format!("{space}{}", attr.local_name()), attr.value())
        })
        .collect();
    // Como ordena JavaScript: por unidades de UTF-16.
    attrs.sort_by(|a, b| a.0.encode_utf16().cmp(b.0.encode_utf16()));
    for (name, value) in attrs {
        write_line(out, depth + 1, &format!("{name}=\"{value}\""));
    }
}
