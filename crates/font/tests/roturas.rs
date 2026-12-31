//! Fuentes cortadas y con bytes cambiados al azar: se rechazan o se ven mal, pero ni fallan, ni se quedan pensando, ni
//! llenan la memoria.

mod comun;

use std::path::Path;
use std::sync::Arc;
use std::time::{Duration, Instant};

use comun::{data, invented_font, invented_ranges};
use faro_base::{Json, Rng};
use faro_font::{
    Direction, Face, FaceRule, Family, Feature, Font, FontContext, FontFile, FontRequest, Glyph, RunStyle, Script, Tag,
};

/// Fuentes pequeñas que entre todas tienen casi todas las tablas que se leen, y cuántas roturas se prueban con cada
/// una.
const SAMPLES: &[(&str, usize)] = &[
    // glyf y kern.
    ("faro-test.ttf", 400),
    // CFF.
    ("/System/Library/Fonts/Supplemental/NotoSerifYezidi-Regular.otf", 400),
    // gvar, HVAR, MVAR, avar, STAT, trak, GSUB y GPOS.
    ("/System/Library/Fonts/SFHebrew.ttf", 400),
    // morx, kerx y ankr.
    ("/System/Library/Fonts/ArialHB.ttc", 300),
    // morx y kern de Apple.
    ("/System/Library/Fonts/Supplemental/Baghdad.ttc", 300),
    // Muchas reglas con contexto.
    ("/System/Library/Fonts/Supplemental/NotoSansMongolian-Regular.ttf", 300),
    // CFF2.
    ("/System/Library/Fonts/SFIndia.ttc", 40),
    // Las reglas de una escritura índica y las del compositor universal.
    ("/System/Library/Fonts/NotoSansOriya.ttc", 150),
    ("/System/Library/Fonts/Supplemental/NotoSansJavanese-Regular.otf", 300),
    // Una marca que se estira.
    ("/System/Library/Fonts/Supplemental/NotoSansSyriac-Regular.ttf", 200),
];

const TEXTS: &[(&str, &[u8; 4], Direction)] = &[
    ("AVATAR fi office e\u{301} 1/2", b"Latn", Direction::LeftToRight),
    ("سلام عليكم اللَّه", b"Arab", Direction::RightToLeft),
    ("בְּרֵאשִׁית שלום", b"Hebr", Direction::RightToLeft),
    ("ᠮᠣᠩᠭᠣᠯ ᠪᠢᠴᠢᠭ", b"Mong", Direction::LeftToRight),
    ("क्षत्रिय र्कि", b"Deva", Direction::LeftToRight),
    ("ଶ୍ରୀ କ୍ଷେତ୍ର ର୍କି ୍", b"Orya", Direction::LeftToRight),
    ("ꦏ꧀ꦰꦺꦴꦂ ꦿꦺ", b"Java", Direction::LeftToRight),
    ("𐺀𐺁𐺂𐺫", b"Yezi", Direction::RightToLeft),
    ("\u{70f}ܐܒܓܕ ܫܠܡܐ", b"Syrc", Direction::RightToLeft),
];

/// Hace con unos bytes todo lo que se puede hacer con una fuente.
fn exercise(data: Vec<u8>, rng: &mut Rng) {
    let Ok(file) = FontFile::from_bytes(data.clone()) else { return };
    let file = Arc::new(file);
    for index in 0..file.face_count().min(2) {
        let Ok(face) = Face::new(&file, index).map(Arc::new) else { continue };
        let axes: Vec<(Tag, f32)> = face
            .axes()
            .iter()
            .map(|axis| (axis.tag, *rng.pick(&[axis.min, axis.max, axis.default / 2.0 + axis.max / 2.0])))
            .collect();
        let font = Font::new(face.clone(), 20.0, &axes);
        font.metrics();
        for _ in 0..10 {
            let glyph = rng.below(usize::from(face.glyph_count()) + 2) as u16;
            font.outline(glyph);
            font.color_glyph(glyph, 2.0);
        }
        for (text, script, direction) in TEXTS {
            let features = [Feature::new(b"smcp", 1), Feature::new(b"salt", 2)];
            let style = RunStyle {
                script: Some(Script::new(script)),
                direction: *direction,
                features: &features,
                ..RunStyle::default()
            };
            check_order(text, &font.shape_run(text, 0, text.len(), &style), *direction);
        }
    }
    let fonts = FontContext::empty();
    if fonts.add(FaceRule::new("Rota"), data).is_ok() {
        let request = FontRequest::new(Family::Named("Rota".into()), 20.0);
        fonts.primary(&request).metrics();
        fonts.shape(&request, TEXTS[0].0, 0..TEXTS[0].0.len(), Direction::LeftToRight);
    }
}

/// Por mal que esté la fuente, cada glifo sigue siendo de algún carácter, y van en orden.
fn check_order(text: &str, glyphs: &[Glyph], direction: Direction) {
    assert!(glyphs.iter().all(|glyph| text.is_char_boundary(glyph.cluster as usize)));
    let is_ordered = |a: u32, b: u32| if direction == Direction::LeftToRight { a <= b } else { a >= b };
    assert!(glyphs.windows(2).all(|pair| is_ordered(pair[0].cluster, pair[1].cluster)), "{text}: {glyphs:?}");
}

/// Dónde empieza cada tabla y cuánto mide.
fn tables(data: &[u8]) -> Vec<(usize, usize)> {
    let number = |at: usize| u32::from_be_bytes(data[at..at + 4].try_into().unwrap()) as usize;
    let start = if data.starts_with(b"ttcf") { number(12) } else { 0 };
    let count = usize::from(u16::from_be_bytes([data[start + 4], data[start + 5]]));
    (0..count).map(|i| (number(start + 20 + i * 16), number(start + 24 + i * 16))).collect()
}

fn break_font(data: &mut Vec<u8>, tables: &[(usize, usize)], rng: &mut Rng) {
    if rng.chance(0.1) {
        data.truncate(rng.below(data.len()));
        return;
    }
    for _ in 0..1 + rng.below(6) {
        let (start, len) = *rng.pick(tables);
        // Las cabeceras son lo que más daño hace.
        let within = if rng.chance(0.6) { len.min(64) } else { len };
        let at = start + rng.below(within.max(1));
        let any = rng.below(256) as u8;
        let value = *rng.pick(&[0, 1, 0x7f, 0x80, 0xff, any]);
        for byte in data.iter_mut().skip(at).take(1 + rng.below(2)) {
            *byte = value;
        }
    }
}

#[test]
fn fuentes_rotas() {
    let own = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/datos");
    for (name, count) in SAMPLES {
        let Ok(data) = std::fs::read(own.join(name)) else {
            eprintln!("prueba omitida: no está {name}");
            continue;
        };
        let tables = tables(&data);
        let start = std::time::Instant::now();
        faro_base::rng::check(name, *count as u64, |rng| {
            let mut broken = data.clone();
            break_font(&mut broken, &tables, rng);
            exercise(broken, rng);
        });
        println!("{name}: {count} en {:?}", start.elapsed());
    }
}

/// Las fuentes inventadas de cada escritura que va por sílabas, con el estilo que les toca y sus letras.
fn syllabic_fonts() -> Vec<(Vec<u8>, RunStyle<'static>, Vec<char>)> {
    let fonts = data("harfbuzz-silabas.json");
    let own = fonts.as_array().expect("lista de fuentes").iter().filter(|font| font.get("archivo").is_none());
    own.map(|font| {
        let script = font.get("escritura").and_then(Json::as_str).expect("escritura");
        let is_rtl = font.get("derecha").and_then(Json::as_bool) == Some(true);
        let style = RunStyle {
            script: script.as_bytes().try_into().ok().map(Script::new),
            direction: if is_rtl { Direction::RightToLeft } else { Direction::LeftToRight },
            ..RunStyle::default()
        };
        let letters =
            invented_ranges(font).into_iter().flat_map(|(first, last)| first..=last).filter_map(char::from_u32);
        (invented_font(font), style, letters.collect())
    })
    .collect()
}

fn random_text(letters: &[char], count: usize, rng: &mut Rng) -> String {
    (0..count).map(|_| *rng.pick(letters)).collect()
}

#[test]
fn silabas_con_reglas_rotas() {
    let fonts = syllabic_fonts();
    faro_base::rng::check("silabas_con_reglas_rotas", 4000, |rng| {
        let (data, style, letters) = rng.pick(&fonts);
        let mut broken = data.clone();
        break_font(&mut broken, &tables(data), rng);
        let Ok(file) = FontFile::from_bytes(broken) else { return };
        let Ok(face) = Face::new(&Arc::new(file), 0) else { return };
        let count = 1 + rng.below(40);
        let text = random_text(letters, count, rng);
        check_order(
            &text,
            &Font::new(Arc::new(face), 20.0, &[]).shape_run(&text, 0, text.len(), style),
            style.direction,
        );
    });
}

/// Una sola palabra de miles de signos sin sentido. El tiempo no puede crecer con el cuadrado de su longitud.
#[test]
fn palabras_interminables() {
    let mut rng = Rng::new(1);
    for (data, style, letters) in syllabic_fonts() {
        let face = Arc::new(Face::new(&Arc::new(FontFile::from_bytes(data).expect("fuente")), 0).expect("fuente"));
        let font = Font::new(face, 20.0, &[]);
        let few = [*rng.pick(&letters), *rng.pick(&letters)];
        for letters in [&letters[..], &few] {
            let text = random_text(letters, 10_000, &mut rng);
            let start = Instant::now();
            check_order(&text, &font.shape_run(&text, 0, text.len(), &style), style.direction);
            assert!(
                start.elapsed() < Duration::from_secs(1),
                "{:?} con {letters:?}: {:?}",
                style.script,
                start.elapsed()
            );
        }
    }
}
