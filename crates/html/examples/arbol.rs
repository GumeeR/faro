//! Lee un HTML y vuelca su árbol en el mismo formato que `node herramientas/oraculo.mjs dom`.
//!
//! ```text
//! cargo run -p faro-html --example arbol -- pagina.html     o `-` para leer de la entrada estándar
//! cargo run -p faro-html --example arbol -- --lote          muchos casos de una vez, para las comparaciones
//! ```
//!
//! Con `--lote` lee de la entrada estándar una lista JSON de casos `{"data": …, "context": …, "scripting": …}` y escribe otra con lo que sale
//! de cada uno: `[árbol, serializado como HTML, serializado como XML]`. `context` es el elemento sobre el que se asignaría `innerHTML`: `"td"`,
//! `"svg path"` o `"math mi"`.

use std::io::Read;

use faro_base::Json;
use faro_dom::{Document, NodeId, QualName};
use faro_html::{Options, Serializer, parse_document, parse_fragment, serialize_xml};

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let Some(source) = std::env::args().nth(1) else {
        return Err("uso: arbol (archivo.html | - | --lote)".into());
    };
    let mut bytes = Vec::new();
    if source == "-" || source == "--lote" {
        std::io::stdin().read_to_end(&mut bytes)?;
    } else {
        bytes = std::fs::read(&source)?;
    }
    if source == "--lote" {
        let cases = Json::parse(&String::from_utf8(bytes)?)?;
        let results = cases.as_array().ok_or("se esperaba una lista")?.iter().map(|case| {
            let (doc, top) = parse(case);
            let writer = Serializer { scripting: is_scripted(case), ..Serializer::default() };
            let element = doc.document_element(top).unwrap_or(top);
            let html = if top == doc.root() { writer.outer(&doc, element) } else { writer.inner(&doc, top) };
            let contents = doc.element(top).map(|element| element.template_contents().unwrap_or(top));
            let tree =
                contents.map_or_else(|| doc.outline(top), |id| doc.children(id).map(|n| doc.outline(n)).collect());
            Json::Array([tree, html, serialize_xml(&doc, top)].map(Json::String).to_vec())
        });
        println!("{}", Json::Array(results.collect()));
    } else {
        // Un navegador lo cargaría con los guiones activados, aunque aquí no se ejecuten.
        let options = Options { scripting: true, declarative_shadow_roots: true, ..Options::default() };
        let doc = parse_document(&String::from_utf8_lossy(&bytes), options);
        print!("{}", doc.outline(doc.root()));
    }
    Ok(())
}

fn is_scripted(case: &Json) -> bool {
    case.get("scripting").and_then(Json::as_bool).unwrap_or(false)
}

/// Analiza un caso. Devuelve también el documento, o el elemento de contexto con lo analizado ya dentro.
fn parse(case: &Json) -> (Document, NodeId) {
    let text = |key: &str| case.get(key).and_then(Json::as_str);
    let scripting = is_scripted(case);
    let data = text("data").unwrap_or_default();
    let Some(context) = text("context") else {
        let options = Options { scripting, declarative_shadow_roots: scripting, ..Options::default() };
        let doc = parse_document(data, options);
        let root = doc.root();
        return (doc, root);
    };
    let mut doc = Document::new();
    let name = match context.split_once(' ') {
        Some(("svg", name)) => QualName::svg(name),
        Some(("math", name)) => QualName::mathml(name),
        _ => QualName::html(context),
    };
    let element = doc.create_element(name);
    let fragment = parse_fragment(&mut doc, element, data, Options { scripting, ..Options::default() });
    let target = doc.element(element).and_then(|element| element.template_contents()).unwrap_or(element);
    doc.append_child(target, fragment).expect("un fragmento cabe en cualquier elemento");
    (doc, element)
}
