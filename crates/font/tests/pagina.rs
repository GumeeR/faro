//! Las fuentes que trae la página: qué regla `@font-face` se elige, qué se finge y a qué caracteres llega cada una.
//!
//! Los datos los genera `herramientas/fuentes_pagina.mjs`. Nada de esto depende de las fuentes del equipo.

mod comun;

use comun::data;
use faro_base::{Affine, Color, FillRule, Json, Path, Point, Rect};
use faro_font::{
    ColorGlyph, Direction, FaceRule, FaceSlope, Family, Feature, Font, FontContext, FontRequest, MetricsOverride,
    ShapedRun, Slope, Synthesis, Tag,
};

fn font_file(name: &str) -> Vec<u8> {
    let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/datos").join(name);
    std::fs::read(path).expect("la escribe herramientas/fuentes_prueba.py")
}

fn test_font() -> Vec<u8> {
    font_file("faro-test.ttf")
}

/// `400`, `100 900`, `75%`, `50% 80%`.
fn range(text: &str) -> (f32, f32) {
    let numbers: Vec<f32> = text.split(' ').map(|n| n.trim_end_matches('%').parse().expect("número")).collect();
    (numbers[0], numbers[numbers.len() - 1])
}

/// `oblique 0deg 20deg`. Los grados que faltan son catorce.
fn degrees(text: &str) -> (f32, f32) {
    let numbers: Vec<f32> = text.split(' ').filter_map(|word| word.strip_suffix("deg")?.parse().ok()).collect();
    (*numbers.first().unwrap_or(&14.0), *numbers.last().unwrap_or(&14.0))
}

fn face_slope(style: &str) -> FaceSlope {
    match style {
        "normal" => FaceSlope::Normal,
        "italic" => FaceSlope::Italic,
        oblique => FaceSlope::Oblique(degrees(oblique).0, degrees(oblique).1),
    }
}

fn slope(style: &str) -> Slope {
    match style {
        "normal" => Slope::Normal,
        "italic" => Slope::Italic,
        oblique => Slope::Oblique(degrees(oblique).0),
    }
}

/// `'wght' 650, 'opsz' 20`.
fn axes(text: &str) -> Vec<(Tag, f32)> {
    let axis = |part: &str| {
        let (tag, value) = part.trim().split_once(' ').expect("etiqueta y valor");
        (Tag::parse(tag.trim_matches('\'')).expect("etiqueta de cuatro letras"), value.parse().expect("número"))
    };
    text.split(',').map(axis).collect()
}

fn shape(fonts: &FontContext, request: &FontRequest, text: &str) -> Vec<ShapedRun> {
    fonts.shape(request, text, 0..text.len(), Direction::LeftToRight)
}

/// Si la x, que es un cuadrado, sale más ancha que su avance, y si sale torcida.
fn looks(font: &Font) -> (bool, bool) {
    let glyph = font.face().glyph('x').expect("x");
    let path = font.outline(glyph);
    let points: Vec<_> = path
        .cmds()
        .iter()
        .filter_map(|cmd| match cmd {
            faro_base::PathCmd::MoveTo(p) | faro_base::PathCmd::LineTo(p) => Some(*p),
            _ => None,
        })
        .collect();
    let left = |is_top: bool| {
        points.iter().filter(|p| (p.y < -0.25 * font.size()) == is_top).map(|p| p.x).fold(f32::MAX, f32::min)
    };
    let right = points.iter().filter(|p| p.y > -0.25 * font.size()).map(|p| p.x).fold(f32::MIN, f32::max);
    (right - left(false) > font.size() * 1.015, (left(true) - left(false)).abs() > font.size() * 0.02)
}

#[test]
fn reglas_elegidas_y_estilos_fingidos() {
    let (mut total, mut failures) = (0, Vec::new());
    for case in data("chromium-pagina.json").get("reglas").and_then(Json::as_array).expect("lista") {
        let [rules, requests] = [0, 1].map(|i| case.as_array().expect("fila")[i].as_array().expect("lista"));
        let fonts = FontContext::empty();
        for (i, rule) in rules.iter().enumerate() {
            let [weight, style, stretch] =
                [0, 1, 2].map(|i| rule.as_array().expect("regla")[i].as_str().expect("texto"));
            let rule = FaceRule {
                weight: range(weight),
                stretch: range(stretch),
                slope: face_slope(style),
                size_adjust: 1.0 - i as f32 / 10.0,
                ..FaceRule::new("F")
            };
            fonts.add(rule, test_font()).expect("la fuente de pruebas");
        }
        for wanted in requests {
            let wanted = wanted.as_array().expect("petición");
            let number = |i: usize| wanted[i].as_f64().expect("número") as f32;
            let request = FontRequest {
                weight: number(0),
                stretch: number(2),
                slope: slope(wanted[1].as_str().expect("estilo")),
                ..FontRequest::new(Family::Named("f".into()), 100.0)
            };
            let font = fonts.primary(&request);
            let (is_bold, is_oblique) = looks(&font);
            let result = [(10.0 - font.size() / 10.0).round(), f32::from(is_bold), f32::from(is_oblique)];
            total += 1;
            if result != [3, 4, 5].map(number) {
                failures.push(format!("{rules:?}: {wanted:?} da {result:?}"));
            }
        }
    }
    assert!(failures.is_empty(), "{} de {total} mal:\n{failures:#?}", failures.len());
    println!("{total} casos");
}

/// Cada letra de `faro-variable.ttf` mide lo que diga un eje.
#[test]
fn ejes_de_una_fuente_variable() {
    let file = font_file("faro-variable.ttf");
    let (mut total, mut failures) = (0, Vec::new());
    for row in data("chromium-pagina.json").get("ejes").and_then(Json::as_array).expect("lista") {
        let [rule, wanted, widths] = [0, 1, 2].map(|i| &row.as_array().expect("fila")[i]);
        let text = |json: &'_ Json, key: &str| json.get(key).and_then(Json::as_str).map(str::to_owned);
        let number = |json: &Json, key: &str| json.get(key).and_then(Json::as_f64).map(|v| v as f32);
        let fonts = FontContext::empty();
        let rule = FaceRule {
            weight: text(rule, "w").map_or((400.0, 400.0), |w| range(&w)),
            stretch: text(rule, "st").map_or((100.0, 100.0), |st| range(&st)),
            slope: text(rule, "i").map_or(FaceSlope::Normal, |i| face_slope(&i)),
            size_adjust: number(rule, "sa").unwrap_or(100.0) / 100.0,
            variations: text(rule, "fv").map(|fv| axes(&fv)).unwrap_or_default(),
            ..FaceRule::new("V")
        };
        fonts.add(rule, file.clone()).expect("la fuente de pruebas");
        let mut variations = Vec::new();
        if text(wanted, "o").is_some() {
            variations.push((Tag::new(b"opsz"), f32::NAN));
        }
        variations.extend(text(wanted, "fv").map(|fv| axes(&fv)).unwrap_or_default());
        let request = FontRequest {
            weight: number(wanted, "w").unwrap_or(400.0),
            stretch: number(wanted, "st").unwrap_or(100.0),
            slope: text(wanted, "i").map_or(Slope::Normal, |i| slope(&i)),
            variations: variations.into(),
            ..FontRequest::new(Family::Named("V".into()), number(wanted, "s").unwrap_or(100.0))
        };
        let glyphs: Vec<_> = shape(&fonts, &request, "abcde").into_iter().flat_map(|run| run.glyphs).collect();
        for (glyph, width) in glyphs.iter().zip(widths.as_array().expect("anchuras")) {
            total += 1;
            // En la página las anchuras van redondeadas a 1/64 de píxel, y en los datos, a milésimas de em.
            let em = request.size / 1000.0;
            let expected = width.as_f64().expect("número") as f32 * em;
            if (glyph.advance - expected).abs() > 0.5 * em + 1.0 / 64.0 {
                failures.push(format!("{row}: la letra {} mide {} y no {expected}", glyph.cluster, glyph.advance));
            }
        }
    }
    assert!(failures.is_empty(), "{} de {total} mal:\n{failures:#?}", failures.len());
    println!("{total} letras");
}

/// `font-optical-sizing: none` quita el ajuste automático, pero no lo que diga la regla ni lo que diga el texto. Son las anchuras de Chromium.
#[test]
fn sin_tamano_optico_automatico() {
    let width = |rule: &[f32], wanted: &[f32]| {
        let opsz = |values: &[f32]| values.iter().map(|v| (Tag::new(b"opsz"), *v)).collect::<Vec<_>>();
        let fonts = FontContext::empty();
        let rule = FaceRule { variations: opsz(rule), ..FaceRule::new("V") };
        fonts.add(rule, font_file("faro-variable.ttf")).expect("la fuente de pruebas");
        let request =
            FontRequest { variations: opsz(wanted).into(), ..FontRequest::new(Family::Named("V".into()), 50.0) };
        shape(&fonts, &request, "d")[0].glyphs[0].advance.round()
    };
    let none = f32::NAN;
    assert_eq!([width(&[], &[]), width(&[], &[none])], [68.0, 50.0]);
    assert_eq!([width(&[90.0], &[]), width(&[90.0], &[none])], [88.0, 88.0]);
    assert_eq!([width(&[90.0], &[20.0]), width(&[90.0], &[none, 20.0]), width(&[90.0], &[20.0, none])], [53.0; 3]);
}

/// Lo que un glifo en color deja en cada píxel, dibujado sin suavizar los bordes.
#[test]
fn glifos_en_color() {
    let mut failures = Vec::new();
    for row in data("chromium-pagina.json").get("colores").and_then(Json::as_array).expect("lista") {
        let row = row.as_array().expect("fila");
        let [size, scale] = [2, 3].map(|i| row[i].as_f64().expect("número") as f32);
        let fonts = FontContext::empty();
        fonts
            .add(FaceRule::new("C"), font_file(&format!("{}.ttf", row[0].as_str().expect("fuente"))))
            .expect("la fuente de pruebas");
        let font = fonts.primary(&FontRequest::new(Family::Named("C".into()), size));
        let glyph =
            font.face().glyph(row[1].as_str().and_then(|letter| letter.chars().next()).expect("letra")).expect("glifo");
        assert!(font.has_color());
        let (mut bounds, mut layers) = (None::<Rect>, Vec::new());
        match font.color_glyph(glyph, scale).expect("un glifo en color") {
            ColorGlyph::Layers(list) => {
                layers.extend(list.iter().map(|layer| (layer.path.clone(), layer.color.unwrap_or(Color::BLACK))))
            }
            ColorGlyph::Image(image) => {
                let side = |at: usize| u32::from_be_bytes(image.png[at..at + 4].try_into().expect("cabecera")) as f32;
                let path = Path::rect(Rect::new(0.0, 0.0, side(16), side(20))).transform(&image.transform);
                // Las imágenes son de un solo color, y cuál es se sabe por su tamaño.
                let color = if [side(16), side(20)].iter().all(|side| [40.0, 28.0, 12.0].contains(side)) {
                    [0, 128, 0]
                } else {
                    [255, 0, 0]
                };
                layers.push((path, Color::from_rgba8(color[0], color[1], color[2], 255)));
            }
        }
        let to_screen = Affine::new(scale, 0.0, 0.0, scale, 0.0, 0.0);
        for (path, _) in &mut layers {
            *path = path.transform(&to_screen);
            let box_ = path.bounds().expect("no está vacío");
            bounds = Some(bounds.map_or(box_, |bounds| bounds.union(&box_)));
        }
        let bounds = bounds.expect("alguna capa");
        let expected: Vec<f32> =
            row[4].as_array().expect("caja").iter().map(|v| v.as_f64().expect("número") as f32).collect();
        // Chromium lleva las imágenes a píxeles enteros.
        let edges = [bounds.x, bounds.y, bounds.right(), bounds.bottom()];
        if edges.iter().zip(&expected).any(|(ours, theirs)| (ours - theirs).abs() > 1.0) {
            failures.push(format!("{row:?}: la caja es {edges:?}"));
        }
        for point in row[5].as_array().expect("puntos") {
            let numbers: Vec<f32> =
                point.as_array().expect("punto").iter().map(|v| v.as_f64().expect("número") as f32).collect();
            let place = Point::new(numbers[0] + 0.5, numbers[1] + 0.5);
            let mut pixel = [0.0; 4];
            for (path, color) in &layers {
                if path.contains(place, FillRule::NonZero) {
                    let [r, g, b, a] = color.to_rgba8().map(f32::from);
                    pixel = [r, g, b, 255.0]
                        .map(|v| v * a / 255.0)
                        .iter()
                        .zip(pixel)
                        .map(|(over, under)| over + under * (1.0 - a / 255.0))
                        .collect::<Vec<_>>()
                        .try_into()
                        .expect("cuatro");
                }
            }
            if pixel.iter().zip(&numbers[2..]).any(|(ours, theirs)| (ours - theirs).abs() > 2.0) {
                failures.push(format!("{row:?}: en {place:?} hay {pixel:?}"));
            }
        }
    }
    assert!(failures.is_empty(), "{} mal:\n{failures:#?}", failures.len());
}

/// Dos signos chinos seguidos se juntan, lo haga el navegador con `halt` o la fuente con `chws`.
#[test]
fn signos_chinos_seguidos() {
    let json = data("chromium-pagina.json");
    let seconds: Vec<char> = json.get("pares").and_then(Json::as_str).expect("texto").chars().collect();
    let (mut total, mut failures) = (0, Vec::new());
    for row in json.get("signos").and_then(Json::as_array).expect("lista") {
        let row = row.as_array().expect("fila");
        let [font, settings, first] = [0, 1, 2].map(|i| row[i].as_str().expect("texto"));
        let fonts = FontContext::empty();
        fonts.add(FaceRule::new("S"), font_file(&format!("{font}.ttf"))).expect("la fuente de pruebas");
        let features = settings.split_once(' ').map(|(tag, value)| Feature {
            tag: Tag::parse(tag.trim_matches('"')).expect("etiqueta de cuatro letras"),
            value: value.parse().expect("número"),
        });
        let request = FontRequest {
            features: features.into_iter().collect(),
            ..FontRequest::new(Family::Named("S".into()), 100.0)
        };
        for (second, width) in seconds.iter().zip(row[3].as_array().expect("anchuras")) {
            let text = format!("{first}{second}");
            let ours: f32 =
                shape(&fonts, &request, &text).iter().flat_map(|run| &run.glyphs).map(|glyph| glyph.advance).sum();
            total += 1;
            if ours.round() != width.as_f64().expect("número") as f32 {
                failures.push(format!("{font} {settings} {text}: {ours} y no {width}"));
            }
        }
    }
    assert!(failures.is_empty(), "{} de {total} mal:\n{failures:#?}", failures.len());
}

#[test]
fn lo_que_no_se_puede_fingir_no_se_finge() {
    let fonts = FontContext::empty();
    fonts.add(FaceRule::new("F"), test_font()).expect("la fuente de pruebas");
    let none = Synthesis { weight: false, style: false, small_caps: false };
    let request = FontRequest {
        weight: 900.0,
        slope: Slope::Italic,
        synthesis: none,
        ..FontRequest::new(Family::Named("F".into()), 100.0)
    };
    assert_eq!(looks(&fonts.primary(&request)), (false, false));
    let bold_only = FontRequest { synthesis: Synthesis { weight: true, ..none }, ..request };
    assert_eq!(looks(&fonts.primary(&bold_only)), (true, false));
}

#[test]
fn cada_caracter_a_la_regla_que_lo_cubre() {
    let fonts = FontContext::empty();
    let rule = |size_adjust, unicode_range| FaceRule { size_adjust, unicode_range, ..FaceRule::new("F") };
    // La última regla gana donde se solapan.
    fonts.add(rule(1.0, std::iter::once(0x20..=0x7f).collect()), test_font()).expect("la fuente de pruebas");
    let second = fonts.add(rule(0.5, vec![0x61..=0x63, 0x394..=0x394]), test_font()).expect("la fuente de pruebas");
    let request = FontRequest::new(Family::Named("F".into()), 20.0);
    let sizes = |text: &str| {
        shape(&fonts, &request, text).iter().map(|run| (run.font.size(), run.glyphs.len())).collect::<Vec<_>>()
    };
    assert_eq!(sizes("zabc dΔ"), [(20.0, 1), (10.0, 3), (20.0, 2), (10.0, 1)]);
    // La que da las medidas de la línea es la que tiene el espacio.
    assert_eq!(fonts.primary(&request).size(), 20.0);
    assert!(fonts.remove(second));
    assert!(!fonts.remove(second), "ya no está");
    assert_eq!(sizes("zabc d"), [(20.0, 6)]);
}

#[test]
fn medidas_de_la_regla() {
    let fonts = FontContext::empty();
    let metrics = MetricsOverride { ascent: Some(1.5), descent: None, line_gap: Some(0.25) };
    fonts.add(FaceRule { metrics, size_adjust: 2.0, ..FaceRule::new("F") }, test_font()).expect("la fuente de pruebas");
    let font = fonts.primary(&FontRequest::new(Family::Named("F".into()), 10.0));
    let measured = font.metrics();
    // `size-adjust` agranda la letra y también estas medidas.
    assert_eq!([measured.ascent, measured.descent, measured.line_gap], [30.0, 4.0, 5.0]);
    assert_eq!(font.size(), 20.0);
}

#[test]
fn anchuras_de_la_fuente_de_pruebas() {
    let fonts = FontContext::empty();
    fonts.add(FaceRule::new("Faro Test"), test_font()).expect("la fuente de pruebas");
    let request = FontRequest::new(Family::Named("Faro Test".into()), 10.0);
    let width = |text: &str| {
        shape(&fonts, &request, text).iter().flat_map(|run| &run.glyphs).map(|glyph| glyph.advance).sum::<f32>()
    };
    for (text, expected) in [
        ("a", 10.0),
        ("0", 6.0),
        ("il", 10.0),
        ("m", 15.0),
        (" ", 10.0),
        ("e\u{301}", 10.0),
        ("AV", 18.0),
        ("漢字", 20.0),
    ] {
        assert_eq!(width(text), expected, "{text}");
    }
    let metrics = *fonts.primary(&request).metrics();
    assert_eq!(
        [metrics.ascent, metrics.descent, metrics.line_gap, metrics.x_height, metrics.zero_width],
        [8.0, 2.0, 0.0, 5.0, 6.0]
    );
}

#[test]
fn sin_ninguna_fuente_queda_la_de_ultimo_recurso() {
    let fonts = FontContext::empty();
    let request = FontRequest::new(Family::Named("no existe".into()), 10.0);
    let runs = shape(&fonts, &request, "añ 漢");
    let glyphs: Vec<_> = runs.iter().flat_map(|run| &run.glyphs).collect();
    assert_eq!(glyphs.iter().map(|glyph| glyph.cluster).collect::<Vec<_>>(), [0, 1, 3, 4]);
    // El cuadro de carácter desconocido se ve, y el espacio no.
    let is_drawn = |i: usize| !runs[0].font.outline(glyphs[i].id).is_empty();
    assert_eq!([0, 1, 2, 3].map(is_drawn), [true, true, false, true]);
}

#[test]
fn errores_al_anadir() {
    use faro_font::Error;
    let fonts = FontContext::empty();
    let add = |bytes: &[u8]| fonts.add(FaceRule::new("F"), bytes.to_vec()).unwrap_err();
    assert_eq!(add(b""), Error::NotAFont);
    assert_eq!(add(b"<!DOCTYPE html><title>404</title>"), Error::NotAFont);
    assert!(matches!(add(b"wOF2\0\x01\0\0"), Error::Packed(_)));
    assert!(add(&test_font()[..200]).to_string().contains("tabla"));
    assert_eq!(fonts.add_local(FaceRule::new("F"), "Arial"), None, "sin fuentes del equipo no hay `local()`");
}
