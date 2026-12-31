//! La altura de una línea y las unidades `ex`, `cap`, `ch` e `ic` de todas las familias del equipo, frente a las que da
//! Chromium.
//!
//! Los datos los genera `herramientas/fuentes_medidas.mjs`.

mod comun;

use comun::{data, family, system_fonts};
use faro_base::Json;
use faro_font::FontRequest;

/// Chromium la dibuja con imágenes de un bit que esta crate no lee, así que aquí se mide la fuente por defecto.
const UNSUPPORTED: &str = "GB18030 Bitmap";

fn numbers(json: &Json) -> Vec<f32> {
    json.as_array().expect("lista de números").iter().map(|v| v.as_f64().expect("número") as f32).collect()
}

#[test]
fn medidas() {
    let Some(fonts) = system_fonts() else { return };
    let (mut total, mut failures) = (0, Vec::new());
    for row in data("chromium-medidas.json").as_array().expect("lista de familias") {
        let row = row.as_array().expect("fila");
        let name = row[0].as_str().expect("familia").replace('"', "'");
        for (size, expected) in numbers(&row[1]).into_iter().zip(row[2].as_array().expect("medidas")) {
            let font = fonts.primary(&FontRequest::new(family(&name), size));
            let m = font.metrics();
            let height = m.ascent + m.descent + m.line_gap;
            // El espacio entre líneas se reparte arriba y abajo.
            let baseline = m.ascent + (m.line_gap / 2.0).floor();
            let mine = [height, baseline, m.x_height, m.cap_height, m.zero_width, m.ideograph_width];
            let expected = numbers(expected);
            total += 1;
            // Chromium guarda las cuatro últimas en 1/64 de píxel, medidas de cien en cien.
            if mine.iter().zip(&expected).any(|(mine, expected)| (mine - expected).abs() > 0.011) {
                failures.push(format!("{name} {size}: {mine:?}, Chromium {expected:?}"));
            }
        }
    }
    failures.retain(|line| !line.contains(UNSUPPORTED));
    assert!(failures.is_empty(), "{} de {total} mal:\n{failures:#?}", failures.len());
}
