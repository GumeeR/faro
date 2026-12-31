//! Entradas hechas para hacer daño: ni pánicos, ni cuelgues, ni árboles desmesurados.

use std::time::{Duration, Instant};

use faro_base::rng;
use faro_dom::{Document, names};
use faro_html::encoding::{Encoding, PageDecoder};
use faro_html::{Options, Parser, Step, parse_document, parse_fragment, serialize, serialize_xml};

/// Cada una escribe unos `n` bytes de lo que peor le puede sentar a alguna parte del analizador.
const ATTACKS: [(&str, fn(usize) -> String); 28] = [
    ("anidar", |n| "<div>".repeat(n / 5)),
    ("anidar formato", |n| "<b>".repeat(n / 3)),
    ("formatos distintos", |n| numbered(n, |i| format!("<b a={i}>"))),
    ("formatos distintos y párrafos", |n| numbered(n / 2, |i| format!("<b a={i}>")) + &"<p>x".repeat(n / 8)),
    ("formatos con mucho texto", |n| format!("<b a={}>", "x".repeat(n / 4)) + &"<p>x".repeat(n / 6)),
    ("agencia con mucho texto", |n| format!("<b a={}>", "x".repeat(n / 4)) + &"<div></b>".repeat(n / 12)),
    ("cerrar en otro orden", |n| "<b><i><p></b></i>".repeat(n / 17)),
    ("agencia de adopción honda", |n| "<a>".to_owned() + &"<div>".repeat(n / 10) + &"</a><a>".repeat(n / 14)),
    ("agencia con bloques", |n| "<b><div>".repeat(n / 16) + &"</b>".repeat(n / 8)),
    ("enlaces en tablas", |n| "<a><table>".repeat(n / 10)),
    ("tablas anidadas", |n| "<table><tr><td>".repeat(n / 15)),
    ("texto fuera de la tabla", |n| "<table>".to_owned() + &"x<b>".repeat(n / 4)),
    ("cierres sin nada", |n| "<p>".to_owned() + &"</x></b></table>".repeat(n / 16)),
    ("cierres con mucho abierto", |n| "<x>".repeat(n / 6) + &"</y>".repeat(n / 8)),
    ("muchos atributos", |n| format!("<p {}>", numbered(n, |i| format!("a{i} ")))),
    ("un atributo muchas veces", |n| format!("<p {}>", "a ".repeat(n / 2))),
    ("html repetido", |n| numbered(n, |i| format!("<html a{i}>"))),
    ("ids repetidos", |n| "<p id=a>".repeat(n / 8)),
    ("clases", |n| format!("<p class='{}'>", "a ".repeat(n / 2))),
    ("comentario sin fin", |n| "<!--".to_owned() + &"-".repeat(n)),
    ("CDATA sin fin", |n| "<svg><![CDATA[".to_owned() + &"]".repeat(n)),
    ("guion con comentarios", |n| "<script>".to_owned() + &"<!--<script>".repeat(n / 12)),
    ("ampersands", |n| "&".repeat(n)),
    ("referencias a medias", |n| "&CounterClockwiseContourIntegra".repeat(n / 31)),
    ("opciones que se copian", |n| {
        "<select>".to_owned()
            + &"<selectedcontent></selectedcontent>".repeat(20)
            + "<option>"
            + &"<i>x</i>".repeat(n / 8)
    }),
    ("huecos", |n| "<div><?start name=\"a\"?>".repeat(n / 46) + &"<template for=b></template>".repeat(n / 54)),
    ("plantillas", |n| "<template>".repeat(n / 10)),
    ("formularios", |n| "<form><input></form><div>".repeat(n / 25)),
];

fn numbered(bytes: usize, item: impl Fn(usize) -> String) -> String {
    let mut out = String::new();
    for i in 0.. {
        if out.len() >= bytes {
            break;
        }
        out.push_str(&item(i));
    }
    out
}

#[test]
fn nada_cuesta_mas_de_la_cuenta() {
    let options = Options { scripting: true, declarative_shadow_roots: true, ..Options::default() };
    for (name, attack) in ATTACKS {
        let html = attack(64_000);
        let start = Instant::now();
        let doc = parse_document(&html, options);
        let written = serialize(&doc, doc.root()).len() + serialize_xml(&doc, doc.root()).len();
        let elapsed = start.elapsed();
        // Cada uno tarda menos de 0,2 s. El margen es para una máquina muy ocupada: lo que se quiere cazar son los minutos.
        assert!(elapsed < Duration::from_secs(5), "{name}: {elapsed:?}");
        // Hasta 100 000 copias de elementos de formato, y el resto en proporción a lo escrito.
        assert!(doc.len() < 110_000 + html.len(), "{name}: {} nodos", doc.len());
        assert!(written < 100 * html.len() + 5_000_000, "{name}: {written} bytes");
    }
}

#[test]
fn los_atributos_enormes_no_se_copian_sin_fin() {
    // Cada `<p>x` tendría que copiar 100 KB.
    let html = format!("<b a={}>{}", "x".repeat(100_000), "</p><p>x".repeat(20_000));
    let doc = parse_document(&html, Options::default());
    let total: usize = doc.descendants(doc.root()).filter_map(|id| doc.attr(id, &names::A)).map(str::len).sum();
    assert!(total < 20_000_000, "{total} bytes en atributos");
    assert_eq!(doc.children(doc.body(doc.root()).expect("body")).count(), 1);

    let html = format!("<b a={}>{}", "x".repeat(100_000), "<div></b>y".repeat(20_000));
    let doc = parse_document(&html, Options::default());
    let total: usize = doc
        .descendants(doc.root())
        .filter_map(|id| doc.element(id))
        .flat_map(|e| e.attrs())
        .map(|a| a.value().len())
        .sum();
    assert!(total < 20_000_000, "{total} bytes en atributos");
}

/// Trozos de los que salen etiquetas, comentarios y referencias a medio escribir.
const SCRAPS: [&str; 48] = [
    "<",
    ">",
    "</",
    "/>",
    "<!--",
    "-->",
    "--!>",
    "<!",
    "<?",
    "?>",
    "<![CDATA[",
    "]]>",
    "&",
    "&#",
    "&#x",
    ";",
    "&amp",
    "=",
    "\"",
    "'",
    " ",
    "\n",
    "\r",
    "\0",
    "\u{c}",
    "script",
    "style",
    "title",
    "textarea",
    "table",
    "tr",
    "td",
    "select",
    "option",
    "template",
    "svg",
    "math",
    "mi",
    "desc",
    "b",
    "a",
    "p",
    "form",
    "frameset",
    "body",
    "html",
    "é😀",
    "\u{feff}",
];

#[test]
fn la_basura_no_rompe_nada() {
    rng::check("basura", 3000, |rng| {
        let html: String = (0..rng.below(60)).map(|_| *rng.pick(&SCRAPS)).collect();
        let options = Options {
            scripting: rng.chance(0.5),
            declarative_shadow_roots: rng.chance(0.5),
            iframe_srcdoc: rng.chance(0.2),
        };
        let whole = parse_document(&html, options);
        let mut doc = Document::new();
        let mut parser = Parser::new(doc.root(), options);
        let mut rest = html.as_str();
        while !rest.is_empty() {
            let (piece, after) = rest.split_at(rest.ceil_char_boundary(1 + rng.below(9)));
            parser.feed(piece);
            while let Step::Script(_) = parser.step(&mut doc) {}
            rest = after;
        }
        parser.close();
        while parser.step(&mut doc) != Step::Finished {}
        assert_eq!(doc.outline(doc.root()), whole.outline(whole.root()), "{html:?} a trozos");
        serialize_xml(&doc, doc.root());

        let context = doc.create_element(*rng.pick(&["div", "td", "select", "template", "script", "frameset", "html"]));
        let fragment = parse_fragment(&mut doc, context, &html, options);
        serialize(&doc, fragment);
    });
}

#[test]
fn los_bytes_al_azar_se_leen_con_cualquier_codificacion() {
    let encodings = [
        "utf-8",
        "utf-16le",
        "utf-16be",
        "windows-1252",
        "shift_jis",
        "euc-jp",
        "iso-2022-jp",
        "euc-kr",
        "big5",
        "gbk",
        "gb18030",
    ];
    rng::check("bytes", 2000, |rng| {
        let size = rng.below(300);
        let bytes = rng.bytes(size);
        let http = rng.chance(0.8).then(|| Encoding::for_label(rng.pick(&encodings)).expect("conocida"));
        let mut page = PageDecoder::new(http);
        let mut text = String::new();
        for piece in bytes.chunks(1 + rng.below(40)) {
            text.push_str(&page.push(piece));
        }
        text.push_str(&page.finish());
        assert_eq!(text, faro_html::encoding::decode_page(&bytes, http).0);
        parse_document(&text, Options::default());
    });
}

#[test]
fn un_guion_puede_vaciar_el_documento_y_liberar_nodos() {
    let mut doc = Document::new();
    let mut parser = Parser::new(doc.root(), Options { scripting: true, ..Options::default() });
    parser.feed("<body><b><i><p>uno<table><tr><td><script></script>dos</table><script></script>tres</b>cuatro<form><script></script><input>");
    parser.close();
    while let Step::Script(_) = parser.step(&mut doc) {
        while let Some(child) = doc.first_child(doc.root()) {
            doc.detach(child);
        }
        let retained: Vec<_> = parser.retained().collect();
        doc.collect_garbage(|id| retained.contains(&id));
    }
    assert_eq!(doc.outline(doc.root()), "");
    // Y aunque se liberen justo los que tiene abiertos.
    let mut doc = Document::new();
    let mut parser = Parser::new(doc.root(), Options { scripting: true, ..Options::default() });
    parser.feed("<body><b><i><p>uno<table><tr><td><script></script>dos</table>tres</b>cuatro<form><input>");
    parser.close();
    while let Step::Script(_) = parser.step(&mut doc) {
        let html = doc.document_element(doc.root()).expect("html");
        doc.free(html);
    }
    assert_eq!(doc.outline(doc.root()), "");
}
