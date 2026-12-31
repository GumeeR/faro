//! El árbol de cajas escrito como texto, para pruebas y para las herramientas de desarrollo.

use std::fmt::Write as _;

use faro_base::{Lu, Rect};
use faro_dom::{Document, NodeId};

use crate::tree::{BoxId, BoxKind, LayoutTree, LineItem, Source, TextRole};

impl LayoutTree {
    /// Cada caja en una línea, con lo que es, de dónde sale y su rectángulo en las coordenadas de su contenedor. Debajo, sus líneas de texto.
    ///
    /// ```text
    /// bloque div#a 8 8 784 20
    ///   | línea 0 0 784 20 base 15
    ///   |   texto «hola» 0 1 30.25 17
    ///   texto
    /// ```
    pub fn outline(&self, document: &Document) -> String {
        let mut out = String::new();
        let mut pending = vec![(self.root(), 0)];
        while let Some((id, depth)) = pending.pop() {
            let b = &self[id];
            let indent = "  ".repeat(depth);
            let _ = write!(out, "{indent}{}{}", kind_name(&b.kind), source_name(document, b.source));
            if !b.is_fragmented() {
                let _ = write!(out, " {}", rect(&b.rect));
            }
            if b.float.is_some() {
                out.push_str(" flotante");
            }
            if b.is_out_of_flow() {
                out.push_str(" fuera del flujo");
            }
            out.push('\n');
            for line in &b.lines {
                let _ = writeln!(out, "{indent}  | línea {} base {}", rect(&line.rect), line.baseline);
                for (item, hidden) in
                    line.items.iter().map(|i| (i, "")).chain(line.concealed.iter().map(|i| (i, " (tapado)")))
                {
                    let text = match item {
                        LineItem::Text(text) => {
                            format!("texto «{}» {}", self.shown(text.id, &text.range, text.role), rect(&text.rect))
                        }
                        LineItem::Inline(f) => {
                            format!("en línea{} {}", source_name(document, self[f.id].source), rect(&f.rect))
                        }
                        LineItem::Atomic(id) => format!("caja{}", source_name(document, self[*id].source)),
                    };
                    let _ = writeln!(out, "{indent}  |   {text}{hidden}");
                }
            }
            pending.extend(b.children().iter().rev().map(|c| (*c, depth + 1)));
        }
        out
    }

    fn shown(&self, id: BoxId, range: &std::ops::Range<u32>, role: TextRole) -> &str {
        match (role, &self[id].kind) {
            (TextRole::Hyphen, _) => "‐",
            (TextRole::Ellipsis, _) => "…",
            (TextRole::Content, BoxKind::Text(data)) => {
                data.text.get(range.start as usize..range.end as usize).unwrap_or("?")
            }
            _ => "",
        }
    }
}

fn rect(r: &Rect<Lu>) -> String {
    let number = |v: Lu| format!("{}", (v.to_f32() * 1000.0).round() / 1000.0);
    [r.x, r.y, r.width, r.height].map(number).join(" ")
}

fn kind_name(kind: &BoxKind) -> &'static str {
    match kind {
        BoxKind::Block => "bloque",
        BoxKind::Inline => "en línea",
        BoxKind::Text(_) => "texto",
        BoxKind::LineBreak => "salto",
        BoxKind::WordBreak => "corte",
        BoxKind::Flex => "flex",
        BoxKind::Grid => "rejilla",
        BoxKind::Table(_) => "tabla",
        BoxKind::TableCaption => "título",
        BoxKind::TableColumnGroup => "grupo de columnas",
        BoxKind::TableColumn => "columna",
        BoxKind::TableRowGroup => "grupo de filas",
        BoxKind::TableRow => "fila",
        BoxKind::TableCell(_) => "celda",
        BoxKind::Replaced(_) => "contenido",
        BoxKind::Marker(_) => "viñeta",
    }
}

fn source_name(document: &Document, source: Source) -> String {
    let element = |node: NodeId| {
        let Some(e) = document.element(node) else { return String::new() };
        let id = e.id().map_or_else(String::new, |id| format!("#{id}"));
        format!(" {}{id}", e.local_name().as_str())
    };
    match source {
        Source::Element(node) => element(node),
        Source::Pseudo(node, which) => format!("{}::{which:?}", element(node)),
        Source::Viewport(_) => " ventana".to_owned(),
        Source::Text(_) | Source::Generated(_) => String::new(),
        Source::Anonymous => " anónima".to_owned(),
    }
}
