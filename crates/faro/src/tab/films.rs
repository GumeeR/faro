//! Los vídeos de una página, que la ventana enseña por su cuenta.

use std::sync::Arc;

use faro_base::Rect;
use faro_web::Screen;
use faro_window::Film;

/// Un vídeo y el hueco que le ha dejado la página. La ventana pone en él cada imagen según sale, sin esperar a la página.
#[derive(Clone, PartialEq, Debug)]
pub(crate) struct Floating {
    pub screen: Screen,
    /// Lo que medía la imagen al dejarle el hueco.
    size: (u32, u32),
    /// Izquierda, arriba, anchura y altura, en píxeles desde la esquina de la página.
    rect: [f64; 4],
}

impl Floating {
    pub fn new(film: &Arc<dyn faro_paint::Film>, rect: Rect, scale: f32) -> Option<Floating> {
        let rect = [rect.x, rect.y, rect.width, rect.height].map(|v| f64::from(v) * f64::from(scale));
        Some(Floating { screen: Screen::of(film)?, size: film.size(), rect })
    }

    /// Lo que hay que enseñar ahora, con la página a `top` píxeles del borde.
    pub fn now(&self, top: f64) -> Option<Film> {
        let frame = self.screen.latest()?;
        let [x, y, w, h] = fitted(self.rect, self.size, (frame.width, frame.height));
        Some(Film { frame, rect: [x, y + top, w, h] })
    }
}

/// El sitio de una imagen de otra forma en el hueco de la anterior, mientras la página no le haga el suyo: entera y sin deformarla.
fn fitted([x, y, w, h]: [f64; 4], old: (u32, u32), new: (u32, u32)) -> [f64; 4] {
    let shape = |(width, height): (u32, u32)| f64::from(width) / f64::from(height);
    let change = shape(new) / shape(old);
    // Las calidades de un mismo vídeo se redondean, y no son exactamente igual de anchas para su altura.
    if !change.is_normal() || (change - 1.0).abs() < 0.02 {
        return [x, y, w, h];
    }
    let (width, height) = (w * change.min(1.0), h / change.max(1.0));
    [x + (w - width) / 2.0, y + (h - height) / 2.0, width, height]
}

#[cfg(test)]
mod tests {
    use super::fitted;

    #[test]
    fn una_imagen_de_otra_forma_cabe_sin_deformarse() {
        let hole = [100.0, 50.0, 640.0, 360.0];
        // La misma forma en otra calidad, y una que se ha redondeado.
        assert_eq!(fitted(hole, (640, 360), (1920, 1080)), hole);
        assert_eq!(fitted(hole, (1920, 1080), (852, 480)), hole);
        // Más alta: bandas a los lados. Más ancha: arriba y abajo.
        assert_eq!(fitted(hole, (640, 360), (360, 360)), [240.0, 50.0, 360.0, 360.0]);
        assert_eq!(fitted(hole, (640, 360), (1280, 360)), [100.0, 140.0, 640.0, 180.0]);
        // Sin medidas no hay nada que ajustar.
        assert_eq!(fitted(hole, (0, 0), (640, 360)), hole);
        assert_eq!(fitted(hole, (640, 360), (640, 0)), hole);
    }
}
