//! Líneas que miden casi lo mismo que su sitio. Chromium perdona un paso, 1/64 de píxel, a todo lo que va dentro de una línea: casi siempre sale de haber
//! redondeado. Lo tienen que perdonar igual quien reparte el texto y quien lo coloca; si no, una línea no cabe en ninguna parte.

use faro_base::Size;

#[allow(dead_code)]
mod comun;

/// Cómo queda una página con letras de 10 × 10 y líneas igual de altas.
fn outline(html: &str) -> String {
    let style = "<!DOCTYPE html><style>body { margin: 0; width: 300px; font: 10px/1 Cuadros }</style>";
    let page = comun::load(&format!("{style}{html}"), Size::new(400.0, 300.0), &comun::Fonts::for_tests());
    page.tree.outline(&page.document)
}

/// Una medida a la que le faltan unos pasos para `px`.
fn short(px: u32, steps: u32) -> f64 {
    f64::from(px) - f64::from(steps) / 64.0
}

#[test]
fn una_linea_justa_cabe_junto_a_un_flotante() {
    // «aaa bbb ccc» mide 110 y quedan 110 menos los pasos.
    let tops = |steps: u32| {
        let width = 300.0 - short(110, steps);
        let text = outline(&format!(
            "<p style='margin: 0'><i style='float: right; width: {width}px; height: 90px'></i>zz<br>aaa bbb ccc ddd"
        ));
        let line = text.lines().find(|line| line.contains("«aaa")).expect("está en la página").to_owned();
        line[line.find('«').unwrap_or(0)..].to_owned()
    };
    assert_eq!(tops(0), "«aaa bbb ccc» 0 10 110 10");
    assert_eq!(tops(1), "«aaa bbb ccc» 0 10 110 10");
    assert_eq!(tops(2), "«aaa bbb» 0 10 70 10");
}

#[test]
fn un_flotante_justo_cabe_detras_del_texto() {
    let top = |steps: u32| {
        let width = 190.0 + f64::from(steps) / 64.0;
        let text = outline(&format!(
            "<p style='margin: 0'>aaa bbb ccc<i style='float: right; width: {width}px; height: 9px'></i>"
        ));
        let float = text.lines().find(|line| line.ends_with("flotante")).expect("está en la página");
        float.split_whitespace().nth(3).map(str::to_owned)
    };
    assert_eq!([0, 1, 2].map(top), ["0", "0", "10"].map(|y| Some(y.to_owned())));
}

#[test]
fn a_un_texto_que_cabe_no_se_le_ponen_puntos_suspensivos() {
    let is_cut = |steps: u32| {
        let style = "overflow: hidden; white-space: nowrap; text-overflow: ellipsis";
        outline(&format!("<p style='{style}; width: {}px'>aaa bbb ccc", short(110, steps))).contains("«…»")
    };
    assert_eq!([0, 1, 2].map(is_cut), [false, false, true]);
}
