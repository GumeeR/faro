//! Compara cada página de `tests/paginas` con lo que dibuja Chromium 159, que está al lado en un PNG.
//!
//! `tolerancias.txt` dice cuántos píxeles de cada cien pueden separarse más de ocho niveles. Solo puede menguar.

mod comun;

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

use comun::{Fonts, Loaded};
use faro_base::{Image, Rect, Size};
use faro_paint::Rasterizer;

/// Diferencia entre dos canales a partir de la cual un píxel cuenta como distinto.
const LEVEL: u8 = 8;

fn pages(dir: &Path, out: &mut Vec<PathBuf>) {
    let mut entries: Vec<PathBuf> = std::fs::read_dir(dir).expect("existe").flatten().map(|e| e.path()).collect();
    entries.sort();
    for path in entries {
        if path.is_dir() {
            pages(&path, out);
        } else if path.extension().is_some_and(|e| e == "html") {
            out.push(path);
        }
    }
}

/// El tamaño de la ventana y la escala, de un comentario del principio: `<!-- ventana 320x240@2 -->`.
fn window(html: &str) -> (Size, f32) {
    let text =
        html.split_once("<!-- ventana ").and_then(|(_, rest)| rest.split_once(" -->")).map_or("800x600", |(w, _)| w);
    let (size, scale) = text.split_once('@').unwrap_or((text, "1"));
    let (width, height) = size.split_once('x').expect("ancho por alto");
    let number = |t: &str| t.parse().expect("es un número");
    (Size::new(number(width), number(height)), number(scale))
}

/// De cada cien píxeles, cuántos se separan.
fn difference(a: &Image, b: &Image) -> f64 {
    assert_eq!((a.width(), a.height()), (b.width(), b.height()), "miden distinto");
    let is_far = |(a, b): (&[u8; 4], &[u8; 4])| a[..3].iter().zip(&b[..3]).any(|(a, b)| a.abs_diff(*b) > LEVEL);
    let far = a.data().as_chunks().0.iter().zip(b.data().as_chunks().0).filter(|pair| is_far(*pair)).count();
    100.0 * far as f64 / (f64::from(a.width()) * f64::from(a.height()))
}

#[test]
fn las_paginas_se_ven_como_en_chromium() {
    let dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/paginas");
    let list = std::fs::read_to_string(dir.join("tolerancias.txt")).unwrap_or_default();
    let allowed: BTreeMap<&str, f64> = list
        .lines()
        .filter(|line| !line.starts_with('#'))
        .filter_map(|line| line.split_once(' '))
        .map(|(name, value)| (name, value.trim().parse().expect("es un número")))
        .collect();
    let mut all = Vec::new();
    pages(&dir, &mut all);
    assert!(!all.is_empty());
    let (fonts, rasterizer) = (Fonts::for_tests(), Rasterizer::new());
    let mut wrong = String::new();
    for path in all {
        let name = path.strip_prefix(&dir).expect("está dentro").with_extension("").display().to_string();
        let (size, scale) = window(&std::fs::read_to_string(&path).expect("se lee"));
        let page = Loaded::open(&path, size, scale, &fonts);
        let ours = page.draw(&page.list(&fonts), &rasterizer);
        let golden = std::fs::read(path.with_extension("png")).expect("está la captura de Chromium");
        let theirs = faro_image::decode(&golden).expect("es un PNG");
        let found = difference(&ours, theirs.image());
        let limit = allowed.get(name.as_str()).copied().unwrap_or(0.0);
        eprintln!("{name}: {found:.2} % (hasta {limit})");
        if found > limit {
            wrong += &format!("{name}: {found:.2} %, y puede llegar a {limit}\n");
        }
    }
    assert!(wrong.is_empty(), "se parecen menos que antes a Chromium:\n{wrong}");
}

#[test]
fn lo_que_se_salta_no_se_echa_en_falta() {
    let mut all = Vec::new();
    let tests = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests");
    // Las de `asoman` tienen cosas que se dibujan lejos de su sitio.
    ["paginas", "asoman"].iter().for_each(|dir| pages(&tests.join(dir), &mut all));
    let (fonts, rasterizer) = (Fonts::for_tests(), Rasterizer::new());
    let (mut whole, mut skipped) = (0, 0);
    for path in all {
        let (size, scale) = window(&std::fs::read_to_string(&path).expect("se puede leer"));
        let page = Loaded::open(&path, size, scale, &fonts);
        let list = page.list(&fonts);
        let expected = page.draw(&list, &rasterizer);
        // Como si la ventana solo dejara ver una franja, o una esquina.
        let mut bands = vec![(0.0, 0.0, 1.0, 0.1), (0.0, 0.45, 1.0, 0.1), (0.0, 0.8, 1.0, 0.2), (0.6, 0.2, 0.1, 0.3)];
        if path.components().any(|part| part.as_os_str() == "asoman") {
            bands.extend((0..60).map(|i| (0.0, i as f32 / 60.0, 1.0, 1.0 / 60.0)));
        }
        for (x, y, w, h) in bands {
            let band = Rect::new(x * size.width, y * size.height, w * size.width, h * size.height);
            let part = page.list_of(&fonts, Some(band));
            whole += list.items().len();
            skipped += list.items().len() - part.items().len();
            let found = page.draw(&part, &rasterizer);
            let at = |v: f32| (v * scale) as usize;
            for row in at(band.y)..at(band.bottom()) {
                let range = (row * found.width() as usize + at(band.x)) * 4
                    ..(row * found.width() as usize + at(band.right())) * 4;
                assert!(
                    found.data()[range.clone()] == expected.data()[range],
                    "{}, fila {row} de {band:?}",
                    path.display()
                );
            }
        }
    }
    assert!(skipped * 5 > whole, "solo se saltan {skipped} de {whole}");
}
