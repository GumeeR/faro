//! Compara con Chromium las páginas al azar de `tests/azar`, una lista por tema, hechas con `herramientas/layout-azar.mjs guardar`.
//!
//! Las que se sabe que no salen igual están en `tests/azar/diferencias.txt`. La prueba falla si aparece otra, y también si una de esas ya sale bien
//! y nadie la ha quitado de la lista: así solo puede menguar. `ACTUALIZA_AZAR=1` la vuelve a escribir.

mod comun;

use std::collections::BTreeSet;
use std::fmt::Write as _;
use std::path::Path;

use comun::{Fonts, compare, load};
use faro_base::Size;
use faro_base::json::Json;

const HEADER: &str = "\
# Páginas al azar que no salen igual que en Chromium: tema y número. La lista solo puede menguar.
# Los motivos que se conocen están en docs/PRUEBAS.md, en «Maquetación».
";

#[test]
fn las_paginas_al_azar_salen_como_en_chromium() {
    let dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/azar");
    let list = dir.join("diferencias.txt");
    let known: BTreeSet<String> = std::fs::read_to_string(&list)
        .unwrap_or_default()
        .lines()
        .filter(|line| !line.starts_with('#') && !line.is_empty())
        .map(str::to_owned)
        .collect();
    let mut files: Vec<_> = std::fs::read_dir(&dir).expect("existe").flatten().map(|e| e.path()).collect();
    files.retain(|path| path.extension().is_some_and(|e| e == "json"));
    files.sort();
    assert!(!files.is_empty(), "no hay ninguna lista en {}", dir.display());

    let fonts = Fonts::for_tests();
    let (mut different, mut report) = (BTreeSet::new(), String::new());
    for path in files {
        let theme = path.file_stem().unwrap_or_default().to_string_lossy().into_owned();
        let data = Json::parse(&std::fs::read_to_string(&path).expect("se lee")).expect("es JSON");
        let prefix = data.get("antes").and_then(Json::as_str).unwrap_or_default();
        let cases = data.get("casos").and_then(Json::as_array).unwrap_or_default();
        let mut equal = 0;
        for (i, case) in cases.iter().enumerate() {
            let own = case.get("html").and_then(Json::as_str).unwrap_or_default();
            let Some(golden) = case.get("geometria") else { continue };
            let side = |key| golden.get(key).and_then(Json::as_f64).unwrap_or_default() as f32;
            let page = load(&format!("{prefix}{own}"), Size::new(side("ancho"), side("alto")), &fonts);
            let (differences, _) = compare(&page, golden);
            let name = format!("{theme} {i}");
            if differences.is_empty() {
                equal += 1;
                continue;
            }
            if !known.contains(&name) {
                let _ = writeln!(report, "{name}: {own}");
                for difference in differences.iter().take(4) {
                    let _ = writeln!(report, "    {difference}");
                }
            }
            different.insert(name);
        }
        eprintln!("{theme}: {equal} de {} iguales", cases.len());
    }
    if std::env::var_os("ACTUALIZA_AZAR").is_some() {
        let lines: String = different.iter().map(|name| format!("{name}\n")).collect();
        std::fs::write(&list, format!("{HEADER}{lines}")).expect("se escribe");
        return;
    }
    let fixed: Vec<&String> = known.difference(&different).collect();
    assert!(report.is_empty(), "páginas que han dejado de salir igual:\n{report}");
    assert!(fixed.is_empty(), "ya salen igual, quitadlas de la lista: {fixed:?}");
}
