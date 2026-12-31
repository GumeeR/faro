//! Guiones que escriben y cambian el árbol a mitad del análisis: ver `herramientas/html_escritura.mjs`.

use faro_base::Json;
use faro_dom::{Document, Name, NodeId};
use faro_html::{Options, Parser, Step, parse_fragment};

struct Page {
    doc: Document,
    parser: Parser,
    /// Lo que han apuntado los guiones.
    log: Vec<String>,
}

impl Page {
    fn new() -> Page {
        let doc = Document::new();
        let options = Options { scripting: true, declarative_shadow_roots: true, ..Options::default() };
        Page { parser: Parser::new(doc.root(), options), doc, log: Vec::new() }
    }

    /// Analiza hasta quedarse sin texto, ejecutando los guiones que salgan.
    fn advance(&mut self) {
        while let Step::Script(script) = self.parser.step(&mut self.doc) {
            self.run(script);
        }
    }

    fn write(&mut self, text: &str) {
        self.parser.write(text);
        self.advance();
    }

    fn run(&mut self, script: NodeId) {
        // Un guion que ya no está en el documento no se ejecuta.
        if !self.doc.is_connected(script) {
            return;
        }
        let source = self.doc.text_content(script).unwrap_or_default();
        let Some(orders) = source.strip_prefix("x(").and_then(|source| source.strip_suffix(')')) else { return };
        let Ok(orders) = Json::parse(orders) else { return };
        self.parser.begin_script();
        for order in orders.as_array().expect("lista de órdenes") {
            let order: Vec<&str> = order.as_array().expect("orden").iter().filter_map(Json::as_str).collect();
            match order[..] {
                ["w", text] => self.write(text),
                ["r"] => {
                    self.log.push("r".to_owned());
                    if self.log.len() > 60 {
                        break;
                    }
                    self.write(&format!("<script>{source}</script>"));
                }
                ["v"] => self.log.push(self.doc.outline(self.doc.root())),
                ["q", name] => {
                    if let Some(node) = self.last(name) {
                        self.doc.detach(node);
                    }
                }
                ["m", name, target] => {
                    if let (Some(target), Some(node)) = (self.last(target), self.last(name)) {
                        // Si no cabe se queda donde está.
                        let _ = self.doc.append_child(target, node);
                    }
                }
                ["h", name, html] => {
                    if let Some(node) = self.last(name) {
                        let fragment = parse_fragment(
                            &mut self.doc,
                            node,
                            html,
                            Options { scripting: true, ..Options::default() },
                        );
                        self.doc.replace_children(node, Some(fragment)).expect("un fragmento cabe");
                    }
                }
                _ => panic!("orden desconocida: {order:?}"),
            }
        }
        self.parser.end_script();
    }

    fn last(&self, name: &str) -> Option<NodeId> {
        let name = Name::new(name);
        self.doc
            .descendants(self.doc.root())
            .filter(|&id| self.doc.element(id).is_some_and(|e| *e.local_name() == name))
            .last()
    }
}

/// Un volcado sin el texto que cuelga de `<style>`, `<textarea>` y `<title>`.
///
/// Cuando un guion escribe otro guion que deja abierto uno de ellos, Chromium guarda el texto y no lo pone en el árbol hasta más tarde. La norma
/// dice que se pone según se lee, que es lo que hace Faro. Solo se nota mirando el árbol en ese momento: al final siempre es el mismo.
fn without_raw_text(tree: &str) -> String {
    let mut out = String::new();
    let (mut is_raw, mut is_text) = (false, false);
    for line in tree.split_inclusive('\n') {
        if let Some(line) = line.strip_prefix("| ") {
            let line = line.trim();
            is_text = is_raw && line.starts_with('"');
            is_raw = matches!(line, "<style>" | "<textarea>" | "<title>");
        }
        if !is_text {
            out.push_str(line);
        }
    }
    out
}

#[test]
fn los_guiones_escriben_y_cambian_el_arbol_como_en_chromium() {
    let cases = Json::parse(include_str!("datos/escritura.json")).expect("JSON válido");
    let mut report = Vec::new();
    for case in cases.as_array().expect("lista") {
        let case = case.as_array().expect("caso");
        let html = case[0].as_str().expect("página");
        let expected: Vec<&str> =
            case[1].as_array().expect("registro").iter().chain([&case[2]]).filter_map(Json::as_str).collect();
        let mut page = Page::new();
        // En el oráculo la página entera llega con un `document.write` desde fuera, que cuenta para el límite de escrituras anidadas.
        page.parser.begin_script();
        page.write(html);
        page.parser.end_script();
        page.parser.close();
        page.advance();
        page.log.push(page.doc.outline(page.doc.root()));
        let last = expected.len() - 1;
        let is_same = |at: usize, found: &str| {
            found == expected[at] || (at < last && without_raw_text(found) == without_raw_text(expected[at]))
        };
        assert_eq!(page.log.len(), expected.len(), "{html:?}");
        if let Some(at) = (0..=last).find(|&at| !is_same(at, &page.log[at])) {
            report.push(format!(
                "{html:?}, apunte {at} de {}\n--- Chromium\n{}--- Faro\n{}",
                expected.len(),
                expected[at],
                page.log[at]
            ));
        }
    }
    report.sort_by_key(String::len);
    assert!(report.is_empty(), "{} páginas distintas\n{}", report.len(), report.join("\n"));
}
