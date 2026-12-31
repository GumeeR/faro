//! El analizador de XML frente al `DOMParser` de Chromium: ver `herramientas/html_xml.mjs`.

use faro_base::{Json, rng};
use faro_html::{parse_xml, serialize_xml};

#[test]
fn se_lee_y_se_rechaza_lo_mismo_que_en_chromium() {
    let cases = Json::parse(include_str!("datos/xml.json")).expect("JSON válido");
    let mut wrong = Vec::new();
    for case in cases.as_array().expect("lista") {
        let case = case.as_array().expect("caso");
        let xml = case[0].as_str().expect("texto");
        let found = parse_xml(xml);
        let tree = found.as_ref().map(|doc| doc.outline(doc.root()));
        if tree.as_deref().ok() != case[1].as_str() {
            wrong.push(format!(
                "{xml:?}\n--- Chromium\n{}\n--- Faro\n{}",
                case[1].as_str().unwrap_or("error"),
                tree.unwrap_or_else(|e| e.to_string())
            ));
            continue;
        }
        // Lo que se escribe se lee igual, también con las entidades ya resueltas. Menos un `&#13;`, que se escribe sin escapar y se lee como `\n`.
        if let Some(doc) = found.ok().filter(|_| !xml.contains("&#13;")) {
            let written = serialize_xml(&doc, doc.document_element(doc.root()).expect("hay raíz"));
            let again = parse_xml(&written).unwrap_or_else(|e| panic!("{written}: {e}"));
            assert_eq!(serialize_xml(&again, again.root()), written);
        }
    }
    wrong.sort_by_key(String::len);
    assert!(wrong.is_empty(), "{} distintos\n{}", wrong.len(), wrong.join("\n"));
}

#[test]
fn los_errores_dicen_donde() {
    for (xml, line, column, message) in [
        ("<a>\n  <b>\n</a>", 3, 1, "se esperaba </b>"),
        ("<a b='1' b='2'/>", 1, 17, "el atributo b está repetido"),
        ("<a>&nbsp;</a>", 1, 10, "&nbsp; no está declarada"),
        ("<ñ>\né<x:y/></ñ>", 2, 8, "el prefijo x no está declarado"),
    ] {
        let error = parse_xml(xml).expect_err(xml);
        assert_eq!((error.line, error.column, &*error.message), (line, column, message), "{xml}");
    }
}

#[test]
fn las_entidades_no_se_desbocan() {
    // Diez niveles, cada uno diez veces el anterior: mil millones de «ja».
    let mut xml = "<!DOCTYPE a [<!ENTITY e0 'ja'>".to_owned();
    for i in 1..10 {
        xml += &format!("<!ENTITY e{i} '{}'>", format!("&e{};", i - 1).repeat(10));
    }
    for body in ["]><a>&e9;</a>", "]><a b='&e9;'/>"] {
        let error = parse_xml(&(xml.clone() + body)).expect_err("no cabe");
        assert!(error.message.ends_with("las entidades ocupan demasiado"), "{error}");
    }
    let cycle = "<!DOCTYPE a [<!ENTITY x '&y;'><!ENTITY y '&x;'>]><a>&x;</a>";
    assert!(parse_xml(cycle).expect_err("no acaba").message.contains("unas dentro de otras"));
    let deep = |n: usize| parse_xml(&("<a>".repeat(n) + &"</a>".repeat(n)));
    assert!(deep(512).is_ok() && deep(513).is_err() && deep(20_000).is_err());
}

#[test]
fn la_basura_no_rompe_nada() {
    const SCRAPS: [&str; 34] = [
        "<",
        ">",
        "</",
        "/>",
        "<a",
        "<a>",
        "</a>",
        "<!--",
        "-->",
        "<?",
        "?>",
        "<![CDATA[",
        "]]>",
        "<!DOCTYPE a",
        "[",
        "]",
        "<!ENTITY",
        " x ",
        "\"",
        "'",
        "=",
        "&",
        "&x;",
        "&#",
        ";",
        "xmlns",
        ":",
        "p",
        "%",
        "<!ATTLIST",
        "#FIXED",
        "(",
        "\r\n",
        "é😀",
    ];
    rng::check("xml", 5000, |rng| {
        let start = if rng.chance(0.5) { "<!DOCTYPE a [<!ENTITY x '<a>'>" } else { "<a xmlns:p='u'>" };
        let xml: String = std::iter::once(start).chain((0..rng.below(40)).map(|_| *rng.pick(&SCRAPS))).collect();
        let _ = parse_xml(&xml);
    });
}
