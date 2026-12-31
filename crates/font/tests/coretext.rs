//! Glifos, avances, dibujos y textos compuestos frente a CoreText, que es quien dibuja el texto en un Mac.
//!
//! Los datos los genera `herramientas/fuentes_coretext.swift`, que explica sus claves.

mod comun;

use std::path::Path;
use std::sync::Arc;

use comun::data;
use faro_base::{Json, Path as Outline, PathCmd, Point};
use faro_font::{Direction, Face, Font, FontFile, RunStyle, Script, Tag};

/// Una fuente a un tamaño igual a su em, o `None` con un aviso si no está o ha cambiado de versión.
fn open(entry: &Json) -> Option<Font> {
    let path = entry.get("archivo").and_then(Json::as_str).expect("archivo");
    let number = |key: &str| entry.get(key).and_then(Json::as_f64).expect("número");
    let path = Path::new(path);
    if !std::fs::metadata(path).is_ok_and(|file| file.len() as f64 == number("bytes")) {
        eprintln!("casos omitidos: {} no está o es de otra versión", path.display());
        return None;
    }
    let file = Arc::new(FontFile::open(path).expect("fuente"));
    let face = Arc::new(Face::new(&file, number("cara") as u32).expect("fuente"));
    let axis = |pair: &Json| {
        let pair = pair.as_array().expect("eje");
        let tag = pair[0].as_str().and_then(|tag| tag.as_bytes().try_into().ok()).expect("etiqueta");
        (Tag::new(tag), pair[1].as_f64().expect("valor") as f32)
    };
    let axes: Vec<(Tag, f32)> = list(entry, "ejes").iter().map(axis).collect();
    let em = face.units_per_em().into();
    Some(Font::new(face, em, &axes))
}

fn list<'a>(entry: &'a Json, key: &str) -> &'a [Json] {
    entry.get(key).and_then(Json::as_array).expect("lista")
}

fn numbers(list: &Json) -> Vec<f64> {
    list.as_array().expect("lista").iter().map(|n| n.as_f64().expect("número")).collect()
}

/// Caja de un trazo, con la y hacia arriba, y suma de las áreas de sus contornos.
fn measure(outline: &Outline) -> [f64; 5] {
    let cross = |a: Point, b: Point| f64::from(a.x) * f64::from(b.y) - f64::from(a.y) * f64::from(b.x);
    let (mut total, mut contour, mut first, mut last) = (0.0, 0.0, Point::default(), Point::default());
    for command in outline.cmds() {
        let (twice, end) = match *command {
            PathCmd::MoveTo(p) => {
                (first, contour) = (p, 0.0);
                (0.0, p)
            }
            PathCmd::LineTo(p) => (cross(last, p), p),
            PathCmd::QuadTo(c, p) => ((2.0 * cross(last, c) + 2.0 * cross(c, p) + cross(last, p)) / 3.0, p),
            PathCmd::CubicTo(a, b, p) => {
                let near = 6.0 * cross(last, a) + 3.0 * cross(a, b) + 6.0 * cross(b, p);
                ((near + 3.0 * cross(last, b) + cross(last, p) + 3.0 * cross(a, p)) / 10.0, p)
            }
            PathCmd::Close => (cross(last, first), first),
        };
        contour += twice / 2.0;
        last = end;
        if *command == PathCmd::Close {
            total += contour.abs();
        }
    }
    let bounds = outline.bounds().unwrap_or_default();
    [bounds.x.into(), (-bounds.bottom()).into(), bounds.right().into(), (-bounds.y).into(), total]
}

/// Dónde se aparta CoreText de Chromium, que compone con HarfBuzz: la fuente, el texto (o nada, si son todos) y el
/// motivo.
const KNOWN: &[(&str, &str, &str)] = &[
    (
        "Skia-Regular_",
        "",
        "CoreText varía los pares de `kern` y da a las letras acentuadas el avance de su base; Chromium, no",
    ),
    ("GeezaPro", "بِسْمِ اللَّهِ", "CoreText no junta en una ligadura las letras que llevan marcas entre medias"),
    ("ArialMT", "بِسْمِ اللَّهِ", "CoreText no junta en una ligadura las letras que llevan marcas entre medias"),
    ("Baghdad", "بِسْمِ اللَّهِ", "CoreText deja las marcas donde las dibujó la fuente y HarfBuzz las centra en su letra"),
];

fn is_known(font: &str, text: &str) -> bool {
    KNOWN.iter().any(|(name, only, _)| font.starts_with(name) && (only.is_empty() || *only == text))
}

#[test]
fn glifos() {
    let mut failures = Vec::new();
    let mut total = 0;
    for entry in data("coretext.json").as_array().expect("lista de fuentes") {
        let Some(font) = open(entry) else { continue };
        let name = entry.get("nombre").and_then(Json::as_str).expect("nombre");
        for case in list(entry, "caracteres") {
            let [c, glyph, advance] = numbers(case)[..] else { panic!("carácter, glifo y avance") };
            let c = char::from_u32(c as u32).expect("carácter");
            total += 1;
            let own = font.face().glyph(c).unwrap_or(0);
            // Las reglas de la fuente pueden cambiarlo por otro, y entonces no hay nada que medir.
            let shaped = font.shape_run(&c.to_string(), 0, c.len_utf8(), &RunStyle::default())[0];
            let same = f64::from(shaped.id) == glyph;
            if f64::from(own) != glyph && !same {
                failures.push(format!("{name} {c}: glifo {own} y no {glyph}"));
            }
            // Chromium redondea a unidades enteras los avances de las fuentes con `trak`.
            if same && glyph != 0.0 && (f64::from(shaped.advance) - advance).abs() > 0.55 && !is_known(name, "") {
                failures.push(format!("{name} {c}: avance {} y no {advance}", shaped.advance));
            }
        }
        for glyph in list(entry, "glifos") {
            let expected = numbers(glyph);
            let id = expected[0] as u16;
            let outline = font.outline(id);
            total += 1;
            if expected.len() == 1 {
                if !outline.is_empty() {
                    failures.push(format!("{name} {id}: no tiene dibujo"));
                }
                continue;
            }
            let found = measure(&outline);
            // CoreText calcula las variaciones con números de coma fija.
            let is_close =
                |i: usize| (found[i] - expected[i + 1]).abs() <= if i == 4 { 1.0 + expected[5] * 3e-4 } else { 0.06 };
            if !(0..5).all(is_close) {
                failures.push(format!("{name} {id}: {found:?} y no {:?}", &expected[1..]));
            }
        }
    }
    println!("{total} comprobaciones");
    assert!(failures.is_empty(), "{} de {total} mal:\n{}", failures.len(), failures.join("\n"));
}

#[test]
fn textos() {
    let mut failures = Vec::new();
    let mut total = 0;
    for entry in data("coretext.json").as_array().expect("lista de fuentes") {
        let Some(font) = open(entry) else { continue };
        let name = entry.get("nombre").and_then(Json::as_str).expect("nombre");
        for case in list(entry, "textos") {
            let case = case.as_array().expect("caso");
            let (text, script) = (case[0].as_str().expect("texto"), case[1].as_str().expect("escritura"));
            let is_rtl = matches!(script, "Arab" | "Hebr");
            let style = RunStyle {
                script: script.as_bytes().try_into().ok().map(Script::new),
                direction: if is_rtl { Direction::RightToLeft } else { Direction::LeftToRight },
                ..RunStyle::default()
            };
            let glyphs = font.shape_run(text, 0, text.len(), &style);
            let mut pen = 0.0;
            let place = |g: &faro_font::Glyph| {
                let at = pen + g.x;
                pen += g.advance;
                [f64::from(g.id), at.into(), (-g.y).into()]
            };
            let found: Vec<[f64; 3]> = glyphs.iter().map(place).collect();
            let expected: Vec<Vec<f64>> = case[2].as_array().expect("glifos").iter().map(numbers).collect();
            // En las fuentes con `trak` los avances van redondeados, y cada glifo suma hasta media unidad de
            // diferencia.
            let is_same = |(i, (a, b)): (usize, (&[f64; 3], &Vec<f64>))| {
                a[0] == b[0] && (a[1] - b[1]).abs() < 1.5 + 0.25 * i as f64 && (a[2] - b[2]).abs() < 1.5
            };
            total += 1;
            if is_known(name, text) {
                continue;
            }
            if found.len() != expected.len() || !found.iter().zip(&expected).enumerate().all(is_same) {
                failures.push(format!("{name} «{text}»:\n  {found:?}\n  {expected:?}"));
            }
        }
    }
    println!("{total} textos");
    assert!(failures.is_empty(), "{} de {total} mal:\n{}", failures.len(), failures.join("\n"));
}
