//! Las fuentes de las pruebas.

use faro_css::{ComputedStyle, FontMetrics};
use faro_font::{FaceRule, FontContext};
use faro_layout::unit_metrics;
use faro_style::Host;

/// Las fuentes, también para resolver `ex` y `ch`.
pub struct Fonts(pub FontContext);

impl Fonts {
    /// Las del sistema, y además «Cuadros», cuyas letras son rectángulos de medidas redondas.
    pub fn for_tests() -> Fonts {
        let fonts = FontContext::system();
        let data = include_bytes!("../../../../recursos/fuentes/faro-cuadros.ttf");
        fonts.add(FaceRule::new("Cuadros"), data.to_vec()).expect("la fuente de las pruebas es buena");
        Fonts(fonts)
    }
}

impl Host for Fonts {
    fn font_metrics(&self, style: &ComputedStyle) -> FontMetrics {
        unit_metrics(&self.0, style)
    }
}
