//! El árbol que construye el analizador frente al de Chromium: ver `herramientas/html_casos.mjs`.

use std::fmt::Write;
use std::path::Path;

use faro_base::{Json, Rng};
use faro_dom::{Document, NodeId, QualName, QuirksMode};
use faro_html::{Options, Parser, Step, parse_document, parse_fragment, serialize, serialize_outer};

/// Casos en los que lo que contesta Chromium no es lo que hay que hacer. Los tres primeros están también con los guiones activados, y ahí coinciden.
const KNOWN: [(&str, &str); 4] = [
    // `DOMParser` tiene una vía rápida para los documentos sencillos que no hace lo mismo que el analizador que se usa con las páginas: conserva
    // los espacios del principio si están escritos como referencias, y toma `&#x;` por una.
    ("&#9;&#10;&#12;&#13;x", "vía rápida de DOMParser"),
    ("&#x0D;&#x0A;", "vía rápida de DOMParser"),
    ("&#x;", "vía rápida de DOMParser"),
    // Sí que crea la raíz de sombra, pero un guion no puede ver las cerradas.
    ("<div><template shadowrootmode=closed><p>a</template>b</div>", "raíz de sombra cerrada"),
];

struct Case {
    theme: String,
    data: String,
    context: Option<String>,
    scripting: bool,
    expected: String,
}

impl Case {
    fn options(&self) -> Options {
        // `innerHTML` no crea raíces de sombra.
        let declarative_shadow_roots = self.scripting && self.context.is_none();
        Options { scripting: self.scripting, declarative_shadow_roots, ..Options::default() }
    }

    fn is_known(&self) -> bool {
        // Con los guiones activados no hay vía rápida, y sin ellos no hay raíces de sombra.
        KNOWN.iter().any(|&(data, why)| data == self.data && self.scripting == (why != "vía rápida de DOMParser"))
    }

    fn describe(&self) -> String {
        let context = self.context.as_ref().map(|context| format!(" en <{context}>")).unwrap_or_default();
        format!("{}: {:?}{context}{}", self.theme, self.data, if self.scripting { " con guiones" } else { "" })
    }
}

/// Lee los archivos `.dat`.
fn cases() -> Vec<Case> {
    let folder = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/datos/arbol");
    let mut files: Vec<_> =
        std::fs::read_dir(folder).expect("carpeta").map(|entry| entry.expect("archivo").path()).collect();
    files.sort();
    let mut cases = Vec::new();
    for file in files {
        let text = std::fs::read_to_string(&file).expect("UTF-8");
        for block in format!("\n\n{text}").split("\n\n#data\n").skip(1) {
            let (data, tree) = block.split_once("\n#document\n").expect("#document");
            let (data, scripting) = data.strip_suffix("\n#script-on").map_or((data, false), |data| (data, true));
            let (data, context) = match data.rsplit_once("\n#document-fragment\n") {
                Some((data, context)) => (data, Some(context.to_owned())),
                None => (data, None),
            };
            cases.push(Case {
                theme: file.file_stem().unwrap_or_default().to_string_lossy().into_owned(),
                data: data.to_owned(),
                context,
                scripting,
                expected: format!("{}\n", tree.trim_end_matches('\n')),
            });
        }
    }
    cases
}

/// El elemento de contexto: `td`, `svg path` o `math mi`.
fn context_element(doc: &mut Document, name: &str) -> NodeId {
    doc.create_element(match name.split_once(' ') {
        Some(("svg", name)) => QualName::svg(name),
        Some(("math", name)) => QualName::mathml(name),
        _ => QualName::html(name),
    })
}

fn tree_of(case: &Case) -> String {
    let Some(context) = &case.context else {
        let doc = parse_document(&case.data, case.options());
        return doc.outline(doc.root());
    };
    let mut doc = Document::new();
    let context = context_element(&mut doc, context);
    let fragment = parse_fragment(&mut doc, context, &case.data, case.options());
    doc.outline(fragment)
}

#[test]
fn los_arboles_son_los_de_chromium() {
    let cases = cases();
    assert!(cases.len() > 900, "faltan casos: {}", cases.len());
    let mut report = String::new();
    let mut wrong = 0;
    for case in &cases {
        let found = tree_of(case);
        let is_equal = found.trim_end_matches('\n') == case.expected.trim_end_matches('\n');
        if is_equal == case.is_known() {
            wrong += 1;
            let _ = writeln!(report, "{}\n--- Chromium\n{}--- Faro\n{found}", case.describe(), case.expected);
        }
    }
    assert!(wrong == 0, "{wrong} de {} distintos\n{report}", cases.len());
}

/// Analiza un documento que llega partido por esos sitios.
fn parse_in_pieces(html: &str, options: Options, mut next_size: impl FnMut() -> usize) -> Document {
    let mut doc = Document::new();
    let mut parser = Parser::new(doc.root(), options);
    let mut rest = html;
    while !rest.is_empty() {
        let mut size = next_size().min(rest.len());
        while !rest.is_char_boundary(size) {
            size += 1;
        }
        let (piece, after) = rest.split_at(size);
        parser.feed(piece);
        while let Step::Script(_) = parser.step(&mut doc) {}
        rest = after;
    }
    parser.close();
    while parser.step(&mut doc) != Step::Finished {}
    doc
}

#[test]
fn a_trozos_sale_lo_mismo() {
    let mut rng = Rng::new(7);
    for case in cases().iter().filter(|case| case.context.is_none()) {
        let tree = |doc: &Document| doc.outline(doc.root());
        let whole = tree_of(case);
        for size in [1, 2, 3, 7] {
            let doc = parse_in_pieces(&case.data, case.options(), || size);
            assert_eq!(tree(&doc), whole, "{} de {size} en {size}", case.describe());
        }
        let doc = parse_in_pieces(&case.data, case.options(), || 1 + rng.below(12));
        assert_eq!(tree(&doc), whole, "{} partido al azar", case.describe());
    }
}

#[test]
fn el_modo_de_maquetacion_sale_del_doctype() {
    let cases = Json::parse(include_str!("datos/modos.json")).expect("JSON válido");
    let wrong: Vec<&str> = cases
        .as_array()
        .expect("lista")
        .iter()
        .filter_map(|case| {
            let [html, mode] = [0, 1].map(|i| case.as_array().expect("caso")[i].as_str().expect("texto"));
            let is_quirks = parse_document(html, Options::default()).quirks() == QuirksMode::Quirks;
            (is_quirks != (mode == "BackCompat")).then_some(html)
        })
        .collect();
    assert!(wrong.is_empty(), "{wrong:#?}");
    // `compatMode` no distingue el modo casi estándar del normal: estos salen de la norma.
    for (public_id, system_id, expected) in [
        ("-//W3C//DTD XHTML 1.0 Transitional//EN", "", QuirksMode::LimitedQuirks),
        ("-//W3C//DTD XHTML 1.0 Frameset//EN", "s", QuirksMode::LimitedQuirks),
        ("-//W3C//DTD HTML 4.01 Transitional//EN", "http://www.w3.org/TR/html4/loose.dtd", QuirksMode::LimitedQuirks),
        ("-//W3C//DTD HTML 4.01//EN", "http://www.w3.org/TR/html4/strict.dtd", QuirksMode::NoQuirks),
    ] {
        let html = format!("<!DOCTYPE html PUBLIC \"{public_id}\" \"{system_id}\">");
        assert_eq!(parse_document(&html, Options::default()).quirks(), expected, "{html}");
        let srcdoc = Options { iframe_srcdoc: true, ..Options::default() };
        assert_eq!(parse_document("<p>", srcdoc).quirks(), QuirksMode::NoQuirks);
    }
}

#[test]
fn a_partir_de_512_niveles_se_aplana() {
    let cases = Json::parse(include_str!("datos/hondos.json")).expect("JSON válido");
    for case in cases.as_array().expect("lista") {
        let case = case.as_array().expect("caso");
        let text = |i: usize| case[i].as_str().expect("texto");
        let times = case[1].as_f64().expect("número") as usize;
        let doc = parse_document(&(text(0).repeat(times) + text(2)), Options::default());
        let lines = doc.outline(doc.root());
        let lines = lines.lines().skip(3 + times).map(|line| {
            let line = line.strip_prefix("| ").unwrap_or(line);
            let content = line.trim_start_matches(' ');
            format!("{}{content}", (line.len() - content.len()) / 2)
        });
        assert_eq!(lines.collect::<Vec<_>>().join(" "), text(3), "{} x {times} y {}", text(0), text(2));
    }
}

/// Escribir un árbol y volver a leerlo no siempre da el mismo, pero lo que sale la segunda vez ya no cambia más.
#[test]
fn serializar_y_analizar_se_estabiliza() {
    // Con dos excepciones que vienen de la norma: nada puede cerrar un `<plaintext>`, y el `<noscript>` de una plantilla se lee como texto pero se
    // escribe como si no lo fuera.
    let grows = |case: &Case| {
        case.data.contains("<plaintext") || (case.scripting && case.data.contains("<template><noscript>"))
    };
    let mut unstable = Vec::new();
    for case in cases().iter().filter(|case| case.context.is_none() && !grows(case)) {
        let write = |html: &str| {
            let doc = parse_document(html, case.options());
            let writer = faro_html::Serializer { scripting: case.scripting, ..Default::default() };
            let html = doc.children(doc.root()).map(|child| writer.outer(&doc, child)).collect::<String>();
            (html, doc)
        };
        let (first, _) = write(&case.data);
        let (second, _) = write(&first);
        let (third, _) = write(&second);
        if second != third {
            unstable.push(format!("{}\n  1 {first}\n  2 {second}\n  3 {third}", case.describe()));
        }
    }
    assert!(unstable.is_empty(), "{} no se estabilizan\n{}", unstable.len(), unstable.join("\n"));
}

#[test]
fn lo_que_se_puede_escribir_en_html_se_lee_igual() {
    for html in [
        "<p>a<b>b</b><!--c-->d</p><ul><li>e</li><li>f</li></ul>",
        "<table><caption>a</caption><colgroup><col></colgroup><tbody><tr><td>b</td></tr></tbody></table>",
        "<svg viewBox=\"0 0 1 1\"><linearGradient xlink:href=\"#a\"></linearGradient><desc><p>a</p></desc></svg>",
        "<p></p><template><tr><td>a</td></tr></template><textarea>&lt;b&gt;</textarea><script>a<b></script>",
        "<a href=\"?a&amp;b=&quot;&nbsp;&lt;\">&amp;lt;&nbsp;</a>",
        "<select><option selected=\"\">a</option><optgroup><option>b</option></optgroup></select>",
    ] {
        let doc = parse_document(html, Options::default());
        let body = doc.body(doc.root()).expect("body");
        assert_eq!(serialize(&doc, body), html);
        assert_eq!(serialize_outer(&doc, body), format!("<body>{html}</body>"));
    }
}
