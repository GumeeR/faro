//! Escrituras que se componen por sílabas, con textos al azar, frente a HarfBuzz: qué glifos salen, en qué orden, de
//! qué carácter viene cada uno y dónde se puede partir la línea.
//!
//! Los datos los genera `herramientas/fuentes_silabas_casos.py`, que explica sus claves.

mod comun;

use std::path::Path;
use std::sync::Arc;

use comun::{data, invented_font};
use faro_base::Json;
use faro_font::{Direction, Face, Feature, Font, FontFile, RunStyle, Script};

/// La fuente de un grupo de casos, o `None` con un aviso si es del sistema y no está o ha cambiado de versión.
fn font(group: &Json) -> Option<Font> {
    let number = |key: &str| group.get(key).and_then(Json::as_f64).expect("número") as usize;
    let Some(path) = group.get("archivo").and_then(Json::as_str) else { return Some(open(invented_font(group), 0)) };
    match std::fs::read(Path::new(path)) {
        Ok(bytes) if bytes.len() == number("bytes") => Some(open(bytes, number("cara") as u32)),
        Ok(_) => {
            eprintln!("casos omitidos: {path} es de otra versión");
            None
        }
        Err(_) => {
            eprintln!("casos omitidos: no está {path}");
            None
        }
    }
}

fn open(bytes: Vec<u8>, face: u32) -> Font {
    let file = Arc::new(FontFile::from_bytes(bytes).expect("fuente"));
    Font::new(Arc::new(Face::new(&file, face).expect("fuente")), 1000.0, &[])
}

/// Compone un texto y lo escribe como los datos: `glifo.carácter`, con `!` si no se puede cortar antes.
fn compose(font: &Font, text: &str, style: &RunStyle) -> String {
    let index = |byte: u32| text[..byte as usize].chars().count();
    let glyphs = font.shape_run(text, 0, text.len(), style);
    let words =
        glyphs.iter().map(|g| format!("{}.{}{}", g.id, index(g.cluster), if g.safe_to_break { "" } else { "!" }));
    words.collect::<Vec<_>>().join(" ")
}

#[test]
fn silabas() {
    let (mut total, mut failures) = (0, Vec::new());
    for group in data("harfbuzz-silabas.json").as_array().expect("lista de fuentes") {
        let Some(font) = font(group) else { continue };
        let script = group.get("escritura").and_then(Json::as_str).expect("escritura");
        let is_rtl = group.get("derecha").and_then(Json::as_bool) == Some(true);
        let style = RunStyle {
            script: script.as_bytes().try_into().ok().map(Script::new),
            direction: if is_rtl { Direction::RightToLeft } else { Direction::LeftToRight },
            features: &[Feature::new(b"kern", 0)],
            ..RunStyle::default()
        };
        for case in group.get("casos").and_then(Json::as_array).expect("casos") {
            let [codes, expected] = [0, 1].map(|i| case.as_array().and_then(|c| c[i].as_str()).expect("caso"));
            let letter = |code| char::from_u32(u32::from_str_radix(code, 16).ok()?);
            let text: String = codes.split(' ').map(|code| letter(code).expect("carácter")).collect();
            let found = compose(&font, &text, &style);
            total += 1;
            if found != expected {
                let kind = group.get("archivo").and_then(Json::as_str).unwrap_or("inventada");
                failures.push(format!("{script} ({kind}) {codes}: {found} y no {expected}"));
            }
        }
    }
    println!("{total} textos");
    assert!(failures.is_empty(), "{} de {total} mal:\n{failures:#?}", failures.len());
}
