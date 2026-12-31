//! Compara con Chromium las páginas de un archivo hecho por `herramientas/layout-azar.mjs`.
//!
//! ```sh
//! cargo run -p faro-layout --example comparar -- casos.json
//! ```
//!
//! Escribe una línea de JSON por cada página que no sale igual, `[número, [diferencias…]]`, y al final cuántas ha mirado.

#[path = "../tests/comun/mod.rs"]
mod comun;

use std::panic::{AssertUnwindSafe, catch_unwind};

use comun::{Fonts, compare, load};
use faro_base::Size;
use faro_base::json::Json;

fn main() {
    let path = std::env::args().nth(1).expect("falta el archivo de casos");
    let cases = Json::parse(&std::fs::read_to_string(path).expect("se lee")).expect("es JSON");
    let prefix = cases.get("antes").and_then(Json::as_str).unwrap_or_default();
    let fonts = Fonts::for_tests();
    let show_boxes = std::env::var_os("CAJAS").is_some();
    std::panic::set_hook(Box::new(|_| {}));
    let cases = cases.get("casos").and_then(Json::as_array).unwrap_or_default();
    for (i, case) in cases.iter().enumerate() {
        let html = format!("{prefix}{}", case.get("html").and_then(Json::as_str).unwrap_or_default());
        let Some(golden) = case.get("geometria") else { continue };
        let side = |key| golden.get(key).and_then(Json::as_f64).unwrap_or_default() as f32;
        let differences = catch_unwind(AssertUnwindSafe(|| {
            let page = load(&html, Size::new(side("ancho"), side("alto")), &fonts);
            if show_boxes {
                eprintln!("{}", page.tree.outline(&page.document));
            }
            compare(&page, golden).0
        }))
        .unwrap_or_else(|cause| {
            let text = cause
                .downcast_ref::<String>()
                .cloned()
                .or_else(|| cause.downcast_ref::<&str>().map(|s| (*s).to_owned()));
            vec![format!("pánico: {}", text.unwrap_or_default())]
        });
        if !differences.is_empty() {
            let list: Vec<String> = differences.iter().map(|d| quoted(d)).collect();
            println!("[{i},[{}]]", list.join(","));
        }
    }
    println!("[{},null]", cases.len());
}

/// Un texto escrito en JSON.
fn quoted(text: &str) -> String {
    let mut out = String::from("\"");
    for c in text.chars() {
        match c {
            '"' | '\\' => out.extend(['\\', c]),
            c if c.is_control() => out.push_str(&format!("\\u{:04x}", u32::from(c))),
            c => out.push(c),
        }
    }
    out + "\""
}
