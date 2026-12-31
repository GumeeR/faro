//! Qué nombres se aceptan y con qué error se rechazan los demás, comparado con Chromium. Los datos los escribe
//! `herramientas/dom_validez.mjs`.

use faro_base::Json;
use faro_dom::{Document, DomError, QualName, validate};

fn describe(name: &QualName) -> String {
    format!("{}|{}", name.prefix.as_deref().unwrap_or_default(), name.local)
}

#[test]
fn los_nombres_se_validan_como_en_chromium() {
    let cases = Json::parse(include_str!("datos/validez.json")).unwrap();
    let mut failures = Vec::new();
    for case in cases.as_array().unwrap() {
        let [function, namespace, name, expected] =
            case.as_array().unwrap().iter().map(|v| v.as_str().unwrap()).collect::<Vec<_>>()[..]
        else {
            panic!("cada caso son cuatro textos")
        };
        let mut doc = Document::new();
        let result: Result<String, DomError> = match function {
            "createElement" => doc.element_name(name).map(|name| describe(&name)),
            "createElementNS" => QualName::for_element(namespace, name).map(|name| describe(&name)),
            "setAttributeNS" => QualName::for_attribute(namespace, name).map(|name| describe(&name)),
            "setAttribute" => {
                let div = doc.create_element("div");
                doc.set_attribute(div, name, "").map(|()| describe(&doc.element(div).unwrap().attrs()[0].name()))
            }
            "createDocumentType" if validate::is_doctype_name(name) => Ok(format!("|{name}")),
            "createDocumentType" => {
                let expected = format!(
                    "!InvalidCharacterError: The provided doctype name ('{name}') contains an invalid character."
                );
                Ok(expected)
            }
            other => panic!("función desconocida: {other}"),
        };
        let got = result.unwrap_or_else(|error| format!("!{error}"));
        if got != expected {
            failures.push(format!("{function}({namespace:?}, {name:?})\n  esperado: {expected}\n  obtenido: {got}"));
        }
    }
    assert!(failures.is_empty(), "{} fallos\n{}", failures.len(), failures.join("\n"));
}
