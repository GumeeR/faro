//! Páginas que piden mucho trabajo con poco texto: ninguna puede tardar, ni hacer que falle la maquetación. Las medidas son las de Chromium.

use std::time::{Duration, Instant};

use faro_base::{Point, Size};
use faro_dom::NodeId;

#[allow(dead_code)]
mod comun;

use comun::{Fonts, Page};

/// Lo que se admite por página, sin optimizar del todo y con la máquina ocupada. Las que crecen con el cuadrado o peor no caben ni de lejos.
const PATIENCE: Duration = Duration::from_secs(5);

const BASE: &str = "<!DOCTYPE html><style>body { margin: 0; font: 10px/1 Cuadros }</style>";

fn open(html: &str) -> Page {
    comun::load(&format!("{BASE}{html}"), Size::new(400.0, 300.0), &Fonts::for_tests())
}

/// Maqueta la página y pregunta por unos cuantos sitios de ella.
fn timed(name: &str, html: &str) -> Page {
    let start = Instant::now();
    let page = open(html);
    for i in 0..40 {
        let p = Point::new(i as f32 * 10.0, i as f32 * 7.0);
        page.tree.hit_test(&page.stacking, &page.scroll, p);
    }
    let elapsed = start.elapsed();
    println!("{name}: {elapsed:?}");
    assert!(elapsed < PATIENCE, "{name} ha tardado {elapsed:?}");
    page
}

fn find(page: &Page, id: &str) -> NodeId {
    page.document.element_by_id(id).expect("está en la página")
}

/// `[x, y, ancho, alto]` del elemento con ese `id`.
fn rect(page: &Page, id: &str) -> [f32; 4] {
    let r = page.tree.bounding_rect(find(page, id), &page.scroll);
    [r.x, r.y, r.width, r.height]
}

fn nested(times: usize, open: &str, inside: &str) -> String {
    let name = open.trim_start_matches('<').split([' ', '>']).next().unwrap_or_default();
    format!("{}{inside}{}", open.repeat(times), format!("</{name}>").repeat(times))
}

#[test]
fn cajas_metidas_unas_en_otras() {
    for style in [
        "position: sticky; top: 0",
        "float: left",
        "float: left; padding: 1px",
        "columns: 2",
        "columns: 1000000000",
        "display: flex",
        "display: grid",
        "display: grid; grid-template: subgrid / subgrid",
        "display: grid; grid-template-columns: subgrid; padding: 1px",
        "display: grid; grid-template-rows: subgrid; align-items: baseline",
        "display: table",
        "display: inline-block",
        "position: relative; z-index: 1",
        "outline: 1px solid",
    ] {
        let depth = if style.starts_with("columns") { 60 } else { 250 };
        timed(style, &nested(depth, &format!("<div style='{style}'>"), "a <b style='float: left'>b</b> c"));
    }
}

#[test]
fn columnas_sin_fin() {
    timed(
        "mil millones de columnas",
        &format!("<div style='columns: 1000000000; height: 1px'>{}</div>", "a<br>".repeat(2000)),
    );
    timed("muchas cajas en columnas", &format!("<div style='columns: 3'>{}</div>", "<p>a <b>b</b>".repeat(5000)));
    timed("un alto que hay que adivinar", &format!("<div style='columns: 100'>{}</div>", "<p>a".repeat(5000)));
}

#[test]
fn rejillas_enormes() {
    timed(
        "densa",
        &format!(
            "<div style='display: grid; grid-auto-flow: dense; grid-template-columns: repeat(100, 1px)'>{}</div>",
            "<i></i><i style='grid-column: span 60'></i>".repeat(4000)
        ),
    );
    timed(
        "muy lejos",
        "<div style='display: grid'><i style='grid-area: 999999999 / 999999999 / span 999999999 / span 999999999'></i><i style='grid-row: -999999999'></i></div>",
    );
    timed(
        "muchas pistas",
        "<div style='display: grid; grid-template: repeat(99999999, 1px) / repeat(99999999, 1px)'><i></i></div>",
    );
    let lent = "display: grid; grid-area: 1 / 1 / -1 / -1; grid-template: subgrid / subgrid";
    timed(
        "pistas prestadas a muchas",
        &format!(
            "<div style='display: grid; grid-template: repeat(300, auto) / repeat(300, auto)'>{}</div>",
            format!("<div style='{lent}'><i style='grid-column: span 2'>a</i></div>").repeat(300)
        ),
    );
    timed(
        "muchas líneas con nombre prestadas",
        &format!(
            "<div style='display: grid; grid-template-columns: repeat(9999, [a] 1px [b])'>{}</div>",
            "<div style='display: grid; grid-column: 1 / -1; grid-template-columns: subgrid repeat(99999999, [c] [d])'></div>"
                .repeat(50)
        ),
    );
}

#[test]
fn muchas_cosas_seguidas() {
    timed("flotantes", &"<i style='float: left; width: 3px; height: 3px'></i>".repeat(10_000));
    timed("filas alineadas por su línea base", &format!("<table>{}</table>", "<tr><td>a<td>b".repeat(6000)));
    timed("una línea larguísima", &format!("<p style='white-space: nowrap'>{}", "palabra ".repeat(60_000)));
    timed(
        "una palabra larguísima que se parte",
        &format!("<p style='overflow-wrap: anywhere'>{}", "a".repeat(200_000)),
    );
    timed("cajas en una línea", &format!("<p>{}", "<b>a</b> ".repeat(20_000)));
}

/// Las columnas que solo existen en un `<col>` no tienen celdas ni bordes.
#[test]
fn una_tabla_con_bordes_juntos_y_columnas_de_mas() {
    let page = open(
        "<table id=t style='border-collapse: collapse; border: 4px solid'><col><col span=1000><tr><td style='padding: 0'>a</table>",
    );
    assert_eq!(rect(&page, "t")[3], 18.0);
    open(
        "<table style='border-collapse: collapse'><colgroup style='border: 9px solid'><col style='border: 5px solid'><col><col></colgroup><tr><td>a</table>",
    );
}

/// El flotante baja con su línea: esquivarlo a él la mandaría abajo una y otra vez, sin final.
#[test]
fn una_linea_no_esquiva_el_flotante_que_lleva_dentro() {
    let page =
        open("<div id=a style='width: 30px'>a <i style='float: left; width: 25px; height: 10px'></i>bbbbb</div>");
    let [_, _, _, height] = rect(&page, "a");
    assert!(height <= 30.0, "mide {height}");
}

/// Las letras de otra fuente solo hacen más alta la línea en la que están.
#[test]
fn una_letra_de_otra_fuente_solo_cambia_su_linea() {
    let page =
        open("<p style='margin: 0; line-height: normal'><span id=a>a</span><br><span>b</span><br><span id=c>c</span>");
    let plain = rect(&page, "c")[1] - rect(&page, "a")[1];
    let page = open(
        "<p style='margin: 0; line-height: normal'><span id=a>a</span><br><span id=b>b</span><br><span id=c>\u{4E2D}</span>",
    );
    assert_eq!(rect(&page, "b")[1] - rect(&page, "a")[1], plain / 2.0);
}

/// Media letra no existe: preguntar por un trozo de ella da la letra entera.
#[test]
fn los_rectangulos_son_de_letras_enteras() {
    let page = open("<p id=a style='margin: 0'>ae\u{301}b");
    let text = page.document.first_child(find(&page, "a")).expect("tiene texto");
    let rects = |range| page.tree.text_rects(text, range, &page.scroll);
    let whole = rects(1..4);
    assert_eq!(whole.len(), 1);
    assert_eq!(rects(1..2), whole);
    assert_eq!(rects(2..4), whole);
    assert_eq!(rects(0..1)[0].x, 0.0);
    assert_eq!(rects(4..5)[0].x, whole[0].x + whole[0].width);
}
