//! Consultas de medios y de contenedor y condiciones de `@supports` contra Chromium.
//!
//! Los datos los escribe `herramientas/css_condiciones.mjs` a partir de `tests/casos/{medios,contenedores,soporte}.txt`.

use crate::comun::pagina::Page;
use crate::comun::{Known, Report, fields, read};
use faro_base::Size;
use faro_css::{
    ComputedStyle, Container, DeclarationBlock, Device, MediaList, ParseContext, StyleRequest, Stylesheet,
    supports_condition,
};

fn yes(holds: bool) -> &'static str {
    if holds { "sí" } else { "no" }
}

#[test]
fn medios() {
    // La ventana del oráculo, en un ordenador que prefiere los colores oscuros.
    let device = Device { dark: true, ..Device::new(Size { width: 800.0, height: 600.0 }) };
    let mut report = Report::new(Known::load("diferencias-medios.txt"));
    for line in read("medios.tsv").lines() {
        let [query, text, matches] = &fields(line)[..] else { panic!("fila incompleta: {line}") };
        let list = MediaList::parse(query);
        let own = (list.to_string(), yes(list.matches(&device)));
        let same = own.0 == *text && own.1 == matches;
        report.case(
            query,
            (!same).then(|| format!("    esperado {text} → {matches}\n    obtenido {} → {}", own.0, own.1)),
        );
    }
    report.finish("medios");
}

#[test]
fn soporte() {
    let mut report = Report::new(Known::load("diferencias-soporte.txt"));
    for line in read("soporte.tsv").lines() {
        let [condition, expected] = &fields(line)[..] else { panic!("fila incompleta: {line}") };
        let own = yes(supports_condition(condition));
        report.case(condition, (own != expected).then(|| format!("    esperado {expected}, obtenido {own}")));
    }
    report.finish("soporte");
}

/// Una caja de la página de los casos: su estilo y lo que mide.
struct Box {
    css: &'static str,
    width: f32,
    height: f32,
}

const REGISTRY: &str = "@property --medida { syntax: '<length>'; inherits: true; initial-value: 0px }
    @property --color { syntax: '<color>'; inherits: true; initial-value: blue }";

const FAR: Box = Box {
    css: "container: lejos / size; font-size: 10px; --tema: noche; --vacia:; --n: 1; --dos: a b; --lista: 1, 2;
        --texto: 'x'; --medida: 10px; --color: red",
    width: 500.0,
    height: 100.0,
};
const NEAR: Box =
    Box { css: "container: cerca lejana / inline-size; font-size: 20px; --n: 3", width: 300.0, height: 200.0 };
const MIDDLE: Box = Box { css: "container-name: medio; --otro-tema: noche", width: 300.0, height: 0.0 };
const VERTICAL: Box =
    Box { css: "container-type: inline-size; writing-mode: vertical-rl", width: 300.0, height: 150.0 };

/// Los estilos de unas cajas, cada una dentro de la anterior.
fn nested(page: &mut Page, boxes: &[Box]) -> Vec<ComputedStyle> {
    let mut out = Vec::new();
    let outside = page.parent.clone();
    for item in boxes {
        let style = page.style(&DeclarationBlock::parse(item.css, &ParseContext::default()));
        page.parent = style.clone();
        out.push(style);
    }
    page.parent = outside;
    out
}

#[test]
fn contenedores() {
    let mut page = Page::new(REGISTRY);
    let places = [vec![FAR, NEAR, MIDDLE], vec![FAR, VERTICAL]];
    let styles: Vec<Vec<ComputedStyle>> = places.iter().map(|boxes| nested(&mut page, boxes)).collect();
    let mut report = Report::new(Known::load("diferencias-contenedores.txt"));
    for line in read("contenedores.tsv").lines() {
        let [condition, text, expected @ ..] = &fields(line)[..] else { panic!("fila incompleta: {line}") };
        let css = format!("@container {condition} {{ div {{ z-index: 1 }} }}");
        page.set_css(&css);
        let sheet = Stylesheet::parse(&css, &ParseContext::default());
        let own_text = sheet.rules().first().map(|id| sheet.css_text(*id)).unwrap_or_default();
        let own_text = own_text.trim_start_matches("@container ").split(" {\n").next().unwrap_or_default();
        let own: Vec<String> = std::iter::zip(&places, &styles)
            .map(|(boxes, styles)| {
                let around: Vec<Container<'_>> = std::iter::zip(boxes, styles)
                    .map(|(item, style)| Container { style, width: Some(item.width), height: Some(item.height) })
                    .rev()
                    .collect();
                page.with_request(&DeclarationBlock::default(), |request| {
                    let request = StyleRequest { query_containers: &around, ..*request };
                    yes(page.stylist.style(&request).resolved_value("z-index", None) == "1").to_owned()
                })
            })
            .collect();
        let same = own_text == text && own == expected;
        report.case(
            condition,
            (!same).then(|| format!("    esperado {text} → {expected:?}\n    obtenido {own_text} → {own:?}")),
        );
    }
    report.finish("contenedores");
}
