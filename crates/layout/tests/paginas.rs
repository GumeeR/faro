//! Compara la maquetación de cada página de `tests/paginas` con la de Chromium: rectángulos de todos los elementos y de todos los textos,
//! `offset*`, `client*`, `scroll*` y qué elemento hay en cada punto de una cuadrícula.
//!
//! Con `PAGINAS=flex` solo se prueban las que tienen eso en la ruta, y se ven todas sus diferencias. Las respuestas de Chromium se generan con
//! `node herramientas/oraculo.mjs dorar geometria crates/layout/tests/paginas`.

mod comun;

use std::fmt::Write as _;
use std::path::{Path, PathBuf};

use comun::{Fonts, compare, load};
use faro_base::Size;
use faro_base::json::Json;

/// Páginas que se sabe que no salen igual, con el motivo.
const KNOWN: &[(&str, &str)] =
    &[("arial/lineas", "Chromium no cuenta en `scrollHeight` lo que baja el texto de un `<select>`; aquí sí")];

fn pages(dir: &Path, out: &mut Vec<PathBuf>) {
    let mut entries: Vec<PathBuf> = std::fs::read_dir(dir).into_iter().flatten().flatten().map(|e| e.path()).collect();
    entries.sort();
    for path in entries {
        if path.is_dir() {
            pages(&path, out);
        } else if path.extension().is_some_and(|e| e == "html") && path.with_extension("json").exists() {
            out.push(path);
        }
    }
}

#[test]
fn las_paginas_salen_como_en_chromium() {
    let dir = std::env::var_os("PAGINAS_DIR")
        .map_or_else(|| Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/paginas"), PathBuf::from);
    let filter = std::env::var("PAGINAS").ok();
    let mut all = Vec::new();
    pages(&dir, &mut all);
    let fonts = Fonts::for_tests();
    let (mut total, mut wrong, mut report) = (0, 0, String::new());
    let mut unexpected = Vec::new();
    for path in all {
        let name = path.strip_prefix(&dir).unwrap_or(&path).with_extension("").display().to_string();
        if filter.as_ref().is_some_and(|f| !name.contains(f.as_str())) {
            continue;
        }
        let html = std::fs::read_to_string(&path).expect("se lee");
        let golden =
            Json::parse(&std::fs::read_to_string(path.with_extension("json")).expect("se lee")).expect("es JSON");
        let side = |key| golden.get(key).and_then(Json::as_f64).unwrap_or_default() as f32;
        let page = load(&html, Size::new(side("ancho"), side("alto")), &fonts);
        let (differences, checked) = compare(&page, &golden);
        if std::env::var_os("CAJAS").is_some() {
            eprintln!("{}", page.tree.outline(&page.document));
        }
        total += checked;
        wrong += differences.len();
        let known = KNOWN.iter().any(|(k, _)| *k == name);
        if !differences.is_empty() || known {
            let shown = if std::env::var_os("TODO").is_some() {
                usize::MAX
            } else {
                if filter.is_some() { usize::MAX } else { 3 }
            };
            let _ =
                writeln!(report, "{name}: {} de {checked}{}", differences.len(), if known { " (se sabe)" } else { "" });
            differences.iter().take(shown).for_each(|d| {
                let _ = writeln!(report, "    {d}");
            });
        }
        if known == differences.is_empty() {
            unexpected.push(name);
        }
    }
    eprintln!("{report}{wrong} diferencias en {total} comprobaciones");
    assert!(unexpected.is_empty(), "{} páginas no salen como se esperaba", unexpected.len());
}
