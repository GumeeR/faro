//! Textos en muchos idiomas, fuentes y estilos: con qué fuentes se componen y dónde cae cada letra, frente a Chromium.
//!
//! Los datos los genera `herramientas/fuentes_textos.mjs`.

mod comun;

use std::collections::{BTreeMap, BTreeSet};
use std::ops::Range;

use comun::{data, family, font_name, system_fonts};
use faro_base::Json;
use faro_font::{Caps, Direction, Feature, FontContext, FontRequest, Slope, Synthesis, Tag};

/// `'liga' 0, 'ss01'`.
fn settings(text: &str) -> Vec<(Tag, f32)> {
    let setting = |part: &str| {
        let mut words = part.split_whitespace();
        let tag = Tag::parse(words.next().expect("etiqueta").trim_matches('\'')).expect("etiqueta de cuatro letras");
        (tag, words.next().map_or(1.0, |value| value.parse().expect("valor")))
    };
    text.split(',').map(setting).collect()
}

/// El estilo de un caso, con las claves que explica el generador.
fn request(style: &Json, language: &str) -> FontRequest {
    let text = |key: &str| style.get(key).and_then(Json::as_str);
    let number = |key: &str| style.get(key).and_then(Json::as_f64).map(|v| v as f32);
    let features = text("ff").map(settings).unwrap_or_default();
    FontRequest {
        weight: number("w").unwrap_or(400.0),
        stretch: number("st").unwrap_or(100.0),
        slope: if text("i") == Some("italic") { Slope::Italic } else { Slope::Normal },
        features: features.into_iter().map(|(tag, value)| Feature { tag, value: value as u32 }).collect(),
        variations: text("fv").map(settings).unwrap_or_default().into(),
        caps: match text("c") {
            Some("small-caps") => Caps::Small,
            Some("all-small-caps") => Caps::AllSmall,
            Some("petite-caps") => Caps::Petite,
            Some("all-petite-caps") => Caps::AllPetite,
            Some("unicase") => Caps::Unicase,
            Some("titling-caps") => Caps::Titling,
            _ => Caps::Normal,
        },
        language: Some(language).filter(|language| !language.is_empty()).map(Into::into),
        synthesis: Synthesis { small_caps: text("y").is_none(), ..Synthesis::default() },
        ..FontRequest::new(family(text("f").expect("familias")), number("s").unwrap_or(16.0))
    }
}

/// Los trozos de un texto que van en un sentido, de izquierda a derecha. No es el algoritmo de Unicode, pero basta para
/// estas frases: en las que van de derecha a izquierda solo hay números y letras latinas sueltas.
fn directional_runs(text: &str, direction: Direction) -> Vec<(Range<usize>, Direction)> {
    if direction == Direction::LeftToRight {
        return vec![(0..text.len(), direction)];
    }
    let is_ltr = |c: char| c.is_ascii_alphanumeric() || ('۰'..='۹').contains(&c);
    let mut runs: Vec<(Range<usize>, Direction)> = Vec::new();
    for (i, c) in text.char_indices() {
        let direction = if is_ltr(c) { Direction::LeftToRight } else { Direction::RightToLeft };
        let end = i + c.len_utf8();
        match runs.last_mut() {
            Some(run) if run.1 == direction => run.0.end = end,
            _ => runs.push((i..end, direction)),
        }
    }
    runs.reverse();
    runs
}

/// Un texto compuesto, en 1/64 de píxel.
#[derive(Default)]
struct Line {
    fonts: BTreeSet<String>,
    width: f32,
    /// Dónde empieza y dónde acaba cada grupo de letras, por el byte del texto donde empieza.
    groups: BTreeMap<usize, (f32, f32)>,
    /// En cuántos trozos de un solo sentido se divide. Chromium redondea hacia arriba la anchura de cada uno.
    run_count: usize,
}

fn compose(fonts: &FontContext, request: &FontRequest, text: &str, direction: Direction) -> Line {
    let mut line = Line::default();
    for (range, direction) in directional_runs(text, direction) {
        line.run_count += 1;
        for run in fonts.shape(request, text, range.clone(), direction) {
            line.fonts.insert(font_name(run.font.name()));
            for glyph in &run.glyphs {
                let group = line.groups.entry(glyph.cluster as usize).or_insert((line.width, line.width));
                line.width += glyph.advance * 64.0;
                group.1 = line.width;
            }
        }
    }
    line
}

fn integers(json: &Json) -> Vec<i32> {
    json.as_array().expect("lista de números").iter().map(|v| v.as_f64().expect("número") as i32).collect()
}

/// El borde izquierdo de cada grafema según Chromium, por el byte donde empieza.
fn expected_lefts(text: &str, cuts: &Json, steps: &Json) -> BTreeMap<usize, f32> {
    // De unidades de UTF-16 a bytes.
    let mut byte_of = Vec::new();
    for (i, c) in text.char_indices() {
        byte_of.extend(std::iter::repeat_n(i, c.len_utf16()));
    }
    let ends = if cuts.as_array().is_some() { integers(cuts) } else { (1..=byte_of.len() as i32).collect() };
    let starts = std::iter::once(0).chain(ends).map(|end| end as usize);
    let mut left = 0;
    let edge = |step| {
        left += step;
        left as f32
    };
    starts.map_while(|start| byte_of.get(start).copied()).zip(integers(steps).into_iter().map(edge)).collect()
}

/// El primer grupo de letras que no está donde debe, si hay alguno.
fn misplaced(line: &Line, expected: &BTreeMap<usize, f32>, margin: f32) -> Option<String> {
    let mut groups = line.groups.iter().peekable();
    while let Some((start, edges)) = groups.next() {
        // Una ligadura es un solo grupo, y Chromium la reparte entre sus letras.
        let end = groups.peek().map_or(usize::MAX, |(next, _)| **next);
        let theirs = expected.range(start..&end).map(|(_, left)| *left).fold(f32::MAX, f32::min);
        // Alguna fuente da avances negativos a caracteres invisibles, así que el final puede quedar a la izquierda.
        let left = edges.0.min(edges.1);
        if theirs != f32::MAX && (left - theirs).abs() > margin {
            return Some(format!("lo que empieza en el byte {start} está en {left} y no en {theirs}"));
        }
    }
    None
}

#[test]
fn textos() {
    let Some(fonts) = system_fonts() else { return };
    let (mut total, mut failures) = (0, Vec::new());
    for row in data("chromium-textos.json").as_array().expect("lista de casos") {
        let row = row.as_array().expect("fila");
        let string = |i: usize| row[i].as_str().expect("texto");
        let (language, text) = (string(2), string(4));
        let direction = if string(3) == "rtl" { Direction::RightToLeft } else { Direction::LeftToRight };
        let line = compose(&fonts, &request(&row[1], language), text, direction);
        let mut problems = Vec::new();
        let used = row[5].as_array().expect("fuentes").iter().filter_map(|font| font.as_array()?[0].as_str());
        let used: BTreeSet<String> = used.map(font_name).collect();
        if used != line.fonts {
            problems.push(format!("usa {:?} y no {used:?}", line.fonts));
        }
        let width = row[6].as_f64().expect("anchura") as f32;
        let margin = 0.6 + line.run_count as f32;
        if (line.width - width).abs() > margin {
            problems.push(format!("mide {} y no {width}", line.width));
        }
        problems.extend(misplaced(&line, &expected_lefts(text, &row[7], &row[8]), margin));
        total += 1;
        if !problems.is_empty() {
            failures.push(format!("{} [{language}] {} {text:?}: {}", string(0), row[1], problems.join("; ")));
        }
    }
    println!("{total} casos");
    assert!(failures.is_empty(), "{} de {total} mal:\n{failures:#?}", failures.len());
}
