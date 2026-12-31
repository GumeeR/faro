//! Mira una fuente por dentro.
//!
//! ```text
//! cargo run --release -p faro-font --example fuente -- contornos archivo.ttf [índice] [wght=700,opsz=17]
//! ```
//!
//! `contornos` escribe una línea por glifo con la caja de sus puntos y su área, lo que basta para comparar con otro
//! lector.
//!
//! `componer archivo.ttf índice tamaño ejes casos.txt` compone cada línea
//! `escritura|idioma|sentido|características|códigos`, con el sentido `l` o `r` y los códigos en hexadecimal, y escribe
//! los glifos en unidades de la fuente: `glifo carácter avance x y no_cortar`.
//!
//! `elegir FAMILIAS PESO IDIOMA TEXTO` dice con qué fuentes del equipo se compone un texto, y `color TAMAÑO TEXTO
//! CARPETA` guarda en la carpeta las imágenes de sus emoji.

use std::path::Path as FilePath;
use std::sync::Arc;

use faro_base::{PathCmd, Point};
use faro_font::{
    ColorGlyph, Direction, Face, Family, Feature, Font, FontContext, FontFile, FontRequest, GenericFamily, RunStyle,
    Script, Tag,
};

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let args: Vec<&str> = args.iter().map(String::as_str).collect();
    match args[..] {
        ["contornos", path, ref rest @ ..] => {
            let index = rest.first().map_or(Ok(0), |i| i.parse())?;
            let face = Face::new(&Arc::new(FontFile::open(FilePath::new(path))?), index)?;
            let coords = face.normalize(&settings(rest.get(1).copied().unwrap_or("")));
            outlines(&face, &coords);
            Ok(())
        }
        ["componer", path, index, size, axes, cases] => {
            let face = Face::new(&Arc::new(FontFile::open(FilePath::new(path))?), index.parse()?)?;
            shape(&Font::new(Arc::new(face), size.parse()?, &settings(axes)), &std::fs::read_to_string(cases)?);
            Ok(())
        }
        ["color", size, text, folder] => save_images(size.parse()?, text, FilePath::new(folder)),
        ["elegir", families, weight, language, text] => {
            choose(families, weight.parse()?, language, text);
            Ok(())
        }
        _ => Err("uso: fuente contornos ARCHIVO [ÍNDICE] [EJES] | fuente componer ARCHIVO ÍNDICE TAMAÑO EJES CASOS | \
                  fuente elegir FAMILIAS PESO IDIOMA TEXTO | fuente color TAMAÑO TEXTO CARPETA"
            .into()),
    }
}

/// Con qué fuentes del equipo se compone un texto a 16 píxeles.
fn choose(families: &str, weight: f32, language: &str, text: &str) {
    let family = |name: &str| match name {
        "serif" => Family::Generic(GenericFamily::Serif),
        "sans-serif" => Family::Generic(GenericFamily::SansSerif),
        "monospace" => Family::Generic(GenericFamily::Monospace),
        "system-ui" => Family::Generic(GenericFamily::SystemUi),
        _ => Family::Named(name.into()),
    };
    let request = FontRequest {
        families: families.split(',').map(family).collect(),
        weight,
        language: Some(language).filter(|l| !l.is_empty()).map(Into::into),
        ..FontRequest::default()
    };
    for run in FontContext::system().shape(&request, text, 0..text.len(), Direction::LeftToRight) {
        println!("{}", run.font.name());
        for g in &run.glyphs {
            println!("    {:5} {:3} {:8.4} {:8.4} {:8.4}", g.id, g.cluster, g.advance, g.x, g.y);
        }
    }
}

/// Guarda las imágenes de los emoji de un texto y dice dónde va cada una.
fn save_images(size: f32, text: &str, folder: &FilePath) -> Result<(), Box<dyn std::error::Error>> {
    let request = FontRequest::new(Family::Generic(GenericFamily::Serif), size);
    for run in FontContext::system().shape(&request, text, 0..text.len(), Direction::LeftToRight) {
        for glyph in &run.glyphs {
            if let Some(ColorGlyph::Image(image)) = run.font.color_glyph(glyph.id, 1.0) {
                std::fs::write(folder.join(format!("{}.png", glyph.id)), &image.png)?;
                println!("{} {:?}", glyph.id, image.transform);
            }
        }
    }
    Ok(())
}

/// `wght=700,opsz=17`.
fn settings(text: &str) -> Vec<(Tag, f32)> {
    text.split(',')
        .filter_map(|s| s.split_once('='))
        .filter_map(|(t, v)| Some((Tag::parse(t)?, v.parse().ok()?)))
        .collect()
}

/// `smcp,liga=0,-kern`.
fn features(text: &str) -> Vec<Feature> {
    text.split(',')
        .filter_map(|s| {
            let (tag, value) = match (s.strip_prefix('-'), s.split_once('=')) {
                (Some(tag), _) => (tag, 0),
                (None, Some((tag, value))) => (tag, value.parse().ok()?),
                (None, None) => (s, 1),
            };
            Some(Feature { tag: Tag::parse(tag)?, value })
        })
        .collect()
}

fn shape(font: &Font, cases: &str) {
    use std::io::Write;
    let mut out = std::io::BufWriter::new(std::io::stdout().lock());
    let units = f32::from(font.face().units_per_em()) / font.size();
    for (i, case) in cases.lines().enumerate() {
        let fields: Vec<&str> = case.split('|').collect();
        let [script, language, direction, list, codes] = fields[..] else { continue };
        let chars: Vec<char> =
            codes.split(' ').filter_map(|c| char::from_u32(u32::from_str_radix(c, 16).ok()?)).collect();
        let text: String = chars.iter().collect();
        let style = RunStyle {
            script: script.as_bytes().first_chunk().map(Script::new),
            language: Some(language).filter(|l| !l.is_empty()),
            direction: if direction == "r" { Direction::RightToLeft } else { Direction::LeftToRight },
            features: &features(list),
        };
        let _ = writeln!(out, "#{i}");
        for g in font.shape_run(&text, 0, text.len(), &style) {
            let char_index = text[..g.cluster as usize].chars().count();
            let [advance, x, y] = [g.advance, g.x, -g.y].map(|v| v * units);
            let _ = writeln!(out, "{} {char_index} {advance:.2} {x:.2} {y:.2} {}", g.id, u8::from(!g.safe_to_break));
        }
    }
}

fn outlines(face: &Face, coords: &[f32]) {
    use std::io::Write;
    let mut out = std::io::BufWriter::new(std::io::stdout().lock());
    for glyph in 0..face.glyph_count() {
        let path = face.outline(glyph, coords);
        let (mut lo, mut hi) = ([f64::MAX; 2], [f64::MIN; 2]);
        let mut area = 0.0;
        let (mut start, mut last) = (Point::default(), Point::default());
        let mut add = |points: &[Point]| {
            for p in points {
                let p = [f64::from(p.x), f64::from(p.y)];
                (lo, hi) = ([lo[0].min(p[0]), lo[1].min(p[1])], [hi[0].max(p[0]), hi[1].max(p[1])]);
            }
        };
        for cmd in path.cmds() {
            // Integral de x·dy − y·dx: exacta para rectas y curvas.
            let cross = |a: Point, b: Point| f64::from(a.x) * f64::from(b.y) - f64::from(b.x) * f64::from(a.y);
            match *cmd {
                PathCmd::MoveTo(p) => {
                    add(&[p]);
                    (start, last) = (p, p);
                }
                PathCmd::LineTo(p) => {
                    add(&[p]);
                    area += cross(last, p) / 2.0;
                    last = p;
                }
                PathCmd::QuadTo(c, p) => {
                    add(&[c, p]);
                    area += (2.0 * cross(last, c) + 2.0 * cross(c, p) + cross(last, p)) / 6.0;
                    last = p;
                }
                PathCmd::CubicTo(a, b, p) => {
                    add(&[a, b, p]);
                    area += (6.0 * cross(last, a)
                        + 3.0 * cross(last, b)
                        + cross(last, p)
                        + 3.0 * cross(a, b)
                        + 3.0 * cross(a, p)
                        + 6.0 * cross(b, p))
                        / 20.0;
                    last = p;
                }
                PathCmd::Close => area += cross(last, start) / 2.0,
            }
        }
        if path.is_empty() {
            let _ = writeln!(out, "{glyph} vacío");
        } else {
            let _ = writeln!(out, "{glyph} {:.1} {:.1} {:.1} {:.1} {:.0}", lo[0], lo[1], hi[0], hi[1], area);
        }
    }
}
