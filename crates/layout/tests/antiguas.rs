//! Páginas que no empiezan por `<!DOCTYPE html>`: el modo de compatibilidad (Quirks Mode). Las medidas son las de Chromium.

use faro_base::Size;

#[allow(dead_code)]
mod comun;

/// Letras de 10 × 10 y líneas igual de altas.
const BASE: &str = "<style>body { margin: 0; font: 10px/1 Cuadros }</style>";

/// `[x, y, ancho, alto]` del primer elemento con ese nombre, en una ventana de 400 × 300.
fn rect(html: &str, name: &str) -> [f32; 4] {
    let fonts = comun::Fonts::for_tests();
    let page = comun::load(html, Size::new(400.0, 300.0), &fonts);
    let document = &page.document;
    let node = document
        .inclusive_descendants(document.root())
        .find(|node| document.element(*node).is_some_and(|e| e.local_name().as_str() == name))
        .expect("está en la página");
    let r = page.tree.bounding_rect(node, &page.scroll);
    [r.x, r.y, r.width, r.height]
}

#[test]
fn html_y_body_llenan_la_ventana() {
    let of = |rest: &str, name: &str| rect(&format!("<style>body {{ font: 10px/1 Cuadros }}</style>{rest}"), name);
    assert_eq!(of("<div>x", "html"), [0.0, 0.0, 400.0, 300.0]);
    assert_eq!(of("<div>x", "body"), [8.0, 8.0, 384.0, 284.0]);
    assert_eq!(of("<body style='height: 100px'><div>x", "body"), [8.0, 8.0, 384.0, 100.0]);
    assert_eq!(of("<body style='max-height: 100px'><div>x", "body"), [8.0, 8.0, 384.0, 100.0]);
    assert_eq!(of("<body style='float: left'><div>x", "body"), [8.0, 8.0, 10.0, 10.0]);
    assert_eq!(of("<body style='position: absolute'><div>x", "html"), [0.0, 0.0, 400.0, 300.0]);
    assert_eq!(of("<body style='overflow: auto'><div style='margin: 50px'>x", "body"), [8.0, 50.0, 384.0, 200.0]);
    // Con `<!DOCTYPE html>` miden lo que su contenido.
    assert_eq!(rect("<!DOCTYPE html><div>x", "body")[3], rect("<!DOCTYPE html><div>x", "div")[3]);
}

#[test]
fn un_margen_que_atraviesa_todo_el_body_no_cuenta_dos_veces() {
    assert_eq!(rect(&format!("{BASE}<div style='margin: 10px'></div>"), "body"), [0.0, 10.0, 400.0, 290.0]);
    assert_eq!(rect(&format!("{BASE}<div style='margin: -10px'></div>"), "body"), [0.0, -10.0, 400.0, 310.0]);
}

#[test]
fn los_porcentajes_de_altura_atraviesan_lo_que_no_dice_la_suya() {
    let height = |rest: &str| rect(&format!("{BASE}{rest}"), "p")[3];
    let p = "<p style='height: 50%; margin: 0'>x</p>";
    assert_eq!(height(p), 150.0);
    assert_eq!(height(&format!("<div><div>{p}</div></div>")), 150.0);
    assert_eq!(height(&format!("<div style='height: 100px'><div>{p}</div></div>")), 50.0);
    // Los que no son bloques corrientes sí los paran; a un elemento flexible ya medido se le conoce la altura.
    assert_eq!(height(&format!("<div style='position: absolute'>{p}</div>")), 10.0);
    assert_eq!(height(&format!("<div style='display: flex'><div>{p}</div></div>")), 5.0);
    assert_eq!(rect(&format!("<!DOCTYPE html>{BASE}<div>{p}</div>"), "p")[3], 10.0);
}

#[test]
fn el_margen_de_un_parrafo_no_separa_del_borde() {
    let of = |rest: &str, name: &str| rect(&format!("{BASE}{rest}"), name);
    assert_eq!(of("<p>a", "p")[1], 0.0);
    assert_eq!(of("<p style='margin-top: 1em'>a", "p")[1], 10.0, "el que pone la página sí cuenta");
    assert_eq!(of("<p style='margin: revert'>a", "p")[1], 0.0);
    assert_eq!(of("<figure>a</figure>", "figure")[1], 10.0);
    assert_eq!(of("<div style='margin-top: 9px'><p>a</div>", "p")[1], 9.0);
    assert_eq!(of("<div style='float: left'><p>a</div>", "p")[1], 10.0);

    // Las celdas llevan un píxel de relleno, y dentro la letra vuelve a ser la de siempre: aquí se pone otra vez.
    let cell =
        |rest: &str| of(&format!("<style>td {{ font: 10px/1 Cuadros }}</style><table><td>{rest}</table>"), "td")[3];
    assert_eq!(cell("<p>a"), 12.0);
    assert_eq!(cell("<p>a<p>b"), 32.0);
    assert_eq!(cell("x<p>a"), 32.0);
    assert_eq!(cell("<p></p>"), 2.0);
    assert_eq!(cell("<ul></ul>"), 2.0);
    assert_eq!(cell("<ul style='margin-left: 0'>a</ul>"), 22.0, "el de abajo de una lista sí separa");
    assert_eq!(cell("<div style='margin-bottom: 20px'><p>a</div>"), 32.0);
}

#[test]
fn la_altura_de_una_celda_cuenta_su_relleno() {
    let height = |style: &str| rect(&format!("{BASE}<table><td style='{style}'>a</table>"), "td")[3];
    assert_eq!(height("height: 40px; padding: 5px"), 40.0);
    assert_eq!(height("height: 40px; padding: 5px; border: 2px solid"), 40.0);
    assert_eq!(height("height: 40px; padding: 5px; box-sizing: border-box"), 40.0);
    assert_eq!(
        rect(&format!("{BASE}<div style='display: table-cell; height: 40px; padding: 5px'>a</div>"), "div")[3],
        40.0
    );
    assert_eq!(rect("<!DOCTYPE html><table><td style='height: 40px; padding: 5px'>a</table>", "td")[3], 50.0);
}

#[test]
fn una_tabla_sin_filas_no_ocupa_nada() {
    assert_eq!(rect(&format!("{BASE}<table style='height: 50px'></table>"), "table")[3], 0.0);
    assert_eq!(rect(&format!("{BASE}<table style='height: 50px'><tr></tr></table>"), "table")[3], 50.0);
    assert_eq!(rect("<!DOCTYPE html><table style='height: 50px'></table>", "table")[3], 50.0);
}

#[test]
fn una_linea_sin_texto_mide_lo_que_lleva() {
    let of =
        |rest: &str| rect(&format!("<style>body {{ margin: 0; font: 10px/20px Cuadros }}</style>{rest}"), "div")[3];
    let block = "<i style='display: inline-block; width: 5px; height: 5px'></i>";
    assert_eq!(of(&format!("<div>{block}</div>")), 5.0);
    assert_eq!(of(&format!("<div>{block}<wbr></div>")), 5.0);
    assert_eq!(of("<div><b style='border: 1px solid'><p style='margin: 0'>x</p></b></div>"), 60.0);
    // En los elementos de lista, con viñeta o sin ella, no se hace.
    assert_eq!(of(&format!("<div style='display: list-item; list-style: none'>{block}</div>")), 20.0);
}
