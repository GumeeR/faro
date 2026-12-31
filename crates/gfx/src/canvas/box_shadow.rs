//! Sombras de caja.

use faro_base::{Affine, Color, FillRule, Path, Point, Rect, Sides};

use super::Canvas;
use crate::canvas::Layer;
use crate::filter::Filter;
use crate::soft_box::{Radii, SoftBox};
use crate::vector::Matrix;

/// Una sombra de `box-shadow` (CSS Borders and Box Decorations 4).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct BoxShadow {
    /// Cuánto se mueve respecto a la caja.
    pub offset: Point,
    /// Desviación típica del desenfoque: la mitad del radio que se escribe en CSS.
    pub sigma: f32,
    /// Cuánto crece por cada lado, o cuánto se estrecha el hueco si es interior.
    pub spread: f32,
    /// Color.
    pub color: Color,
    /// Si cae dentro de la caja, como si estuviera hundida.
    pub inset: bool,
    /// Si después se va a tapar la caja con un fondo opaco. Entonces una sombra exterior se mete un píxel por debajo, y en
    /// las esquinas suaves no asoma entre las dos un hilo del color de detrás.
    pub covered: bool,
}

impl BoxShadow {
    /// El rectángulo que proyecta la sombra (o el hueco, si es interior) y sus radios, en el espacio del usuario. `None` si
    /// se ha encogido hasta desaparecer.
    fn shape(&self, rect: Rect, radii: [(f32, f32); 4]) -> Option<(Rect, [(f32, f32); 4])> {
        let grow = if self.inset { -self.spread } else { self.spread };
        let shape = rect.translate(self.offset).outset(Sides::all(grow));
        if !(shape.width > 0.0 && shape.height > 0.0) {
            return None;
        }
        let radii = fit(rect, radii).map(|(x, y)| {
            if x > 0.0 && y > 0.0 {
                // Lo que ocupan las dos esquinas de un lado, de 0 a 1.
                let coverage = 2.0 * (x / rect.width).min(y / rect.height);
                (adjusted(x, grow, coverage), adjusted(y, grow, coverage))
            } else {
                (0.0, 0.0)
            }
        });
        Some((shape, fit(shape, radii)))
    }
}

/// El radio de una esquina cuando su caja crece `grow` por cada lado (CSS Borders 4, «outset-adjusted border radius»). Si es
/// pequeño, crece menos: así, al acercarse a cero, la esquina acaba siendo recta y no salta de golpe.
fn adjusted(radius: f32, grow: f32, coverage: f32) -> f32 {
    if radius >= grow || coverage >= 1.0 {
        return (radius + grow).max(0.0);
    }
    radius + grow * (1.0 - (1.0 - radius / grow).powi(3) * (1.0 - coverage.powi(3)))
}

/// Reduce los radios en la misma proporción hasta que quepan en sus lados (CSS Backgrounds 3 §5.5).
fn fit(rect: Rect, radii: [(f32, f32); 4]) -> [(f32, f32); 4] {
    let radii = radii.map(|(x, y)| if x > 0.0 && y > 0.0 { (x, y) } else { (0.0, 0.0) });
    let [tl, tr, br, bl] = radii;
    let ratio = |side: f32, sum: f32| if sum > side { side / sum } else { 1.0 };
    let k = ratio(rect.width, tl.0 + tr.0)
        .min(ratio(rect.width, bl.0 + br.0))
        .min(ratio(rect.height, tl.1 + bl.1))
        .min(ratio(rect.height, tr.1 + br.1));
    radii.map(|(x, y)| (x * k, y * k))
}

impl Canvas<'_> {
    /// Dibuja la sombra de una caja de esquinas redondeadas, solo por fuera de ella (o solo por dentro, si es interior). Los
    /// radios van en el orden de CSS, cada uno con su parte horizontal y su parte vertical.
    ///
    /// Se calcula directamente en los píxeles visibles, por grande que sea la caja o el desenfoque. Con una transformación
    /// que gire o incline se recurre a una capa desenfocada.
    ///
    /// ```
    /// use faro_base::{Color, Point, Rect};
    /// use faro_gfx::{BoxShadow, Canvas, Surface};
    /// let mut surface = Surface::new(60, 60);
    /// let shadow = BoxShadow {
    ///     offset: Point::new(0.0, 4.0),
    ///     sigma: 5.0,
    ///     spread: 0.0,
    ///     color: Color::BLACK,
    ///     inset: false,
    ///     covered: false,
    /// };
    /// Canvas::new(&mut surface).draw_box_shadow(Rect::new(20.0, 20.0, 20.0, 20.0), [(4.0, 4.0); 4], &shadow);
    /// assert_eq!(surface.pixel(30, 30), Some([0, 0, 0, 0]), "bajo la caja no hay sombra");
    /// assert!(surface.pixel(30, 42) > surface.pixel(30, 17), "debajo hay más que encima");
    /// ```
    pub fn draw_box_shadow(&mut self, rect: Rect, radii: [(f32, f32); 4], shadow: &BoxShadow) {
        self.save();
        if shadow.inset {
            self.clip_rounded_rect(rect, radii);
        } else {
            let scale = Matrix::from(&self.state.transform).max_scale() as f32;
            let inset = if shadow.covered && scale > 0.0 { 1.0 / scale } else { 0.0 };
            let hole = rect.outset(Sides::all(-inset));
            if hole.width > 0.0 && hole.height > 0.0 {
                let radii = radii.map(|(x, y)| ((x - inset).max(0.0), (y - inset).max(0.0)));
                self.clip_out(&Path::elliptical_rect(hole, radii), FillRule::NonZero);
            }
        }
        match shadow.shape(rect, radii) {
            Some((shape, radii)) => self.cast(shape, radii, shadow),
            None if shadow.inset => self.fill(shadow.color),
            None => {}
        }
        self.restore();
    }

    /// Dibuja la sombra de una forma, o la de su hueco, sin recortarla.
    fn cast(&mut self, shape: Rect, radii: [(f32, f32); 4], shadow: &BoxShadow) {
        let m = Matrix::from(&self.state.transform);
        let sigma = f64::from(shadow.sigma);
        let edges = m.apply_rect(&shape);
        if m.is_axis_aligned() && sigma > 0.0 && edges.iter().all(|v| v.is_finite()) {
            let sigma = [sigma * m.a.hypot(m.c), sigma * m.b.hypot(m.d)];
            let mut soft = SoftBox::new(edges, device_radii(&m, radii), sigma, shadow.inset, self.rows());
            return self.draw(&mut soft, shadow.color.into());
        }
        let mut path = Path::elliptical_rect(shape, radii);
        if shadow.inset {
            // Todo menos el hueco, hasta más allá de donde llega el desenfoque de lo de fuera.
            let reach = 4.0 * shadow.sigma.max(1.0) * m.max_scale() as f32;
            path.add_rect(shape.union(&self.user_view(reach)));
        }
        let blur = Filter::Blur { x: shadow.sigma, y: shadow.sigma };
        let filters = if shadow.sigma > 0.0 { vec![blur] } else { Vec::new() };
        let layered = !filters.is_empty();
        if layered {
            self.push_layer(&Layer { filters, blend: self.state.blend, ..Layer::default() });
        }
        self.fill_path(&path, FillRule::EvenOdd, shadow.color);
        if layered {
            self.pop_layer();
        }
    }

    /// Rectángulo del espacio del usuario que contiene toda la superficie y lo que la rodea hasta `margin` píxeles. No solo
    /// la baldosa: la figura ha de ser la misma en todas.
    fn user_view(&self, margin: f32) -> Rect {
        let inverse = self.state.transform.invert().unwrap_or(Affine::IDENTITY);
        inverse.apply_rect(&self.scope.limits.to_f32().outset(Sides::all(margin)))
    }
}

/// Los radios en píxeles, cada uno en la esquina en la que acaba después de una transformación que puede reflejar la caja o
/// girarla un cuarto de vuelta.
fn device_radii(m: &Matrix, radii: [(f32, f32); 4]) -> [Radii; 4] {
    // Las esquinas en el orden de CSS, como (derecha, abajo).
    const CORNERS: [(bool, bool); 4] = [(false, false), (true, false), (true, true), (false, true)];
    let turned = m.a == 0.0 && m.d == 0.0;
    let mut out = [[0.0; 2]; 4];
    for ((right, below), (rx, ry)) in CORNERS.into_iter().zip(radii) {
        let (rx, ry) = (f64::from(rx), f64::from(ry));
        let (corner, radii) = if turned {
            ((below ^ (m.c < 0.0), right ^ (m.b < 0.0)), [ry * m.c.abs(), rx * m.b.abs()])
        } else {
            ((right ^ (m.a < 0.0), below ^ (m.d < 0.0)), [rx * m.a.abs(), ry * m.d.abs()])
        };
        let i = CORNERS.iter().position(|c| *c == corner).expect("están las cuatro");
        out[i] = radii;
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::surface::Surface;

    const CORNERS: [(f32, f32); 4] = [(4.0, 9.0), (0.0, 0.0), (12.0, 6.0), (7.0, 3.0)];

    fn shadow(inset: bool) -> BoxShadow {
        let (offset, color) = (Point::new(3.0, -2.0), Color::BLACK);
        BoxShadow { offset, sigma: 3.0, spread: 2.0, color, inset, covered: false }
    }

    fn drawn(m: Affine, rect: Rect, radii: [(f32, f32); 4], shadow: &BoxShadow) -> Surface {
        let mut surface = Surface::new(80, 80);
        let mut canvas = Canvas::new(&mut surface);
        canvas.set_transform(m);
        canvas.draw_box_shadow(rect, radii, shadow);
        surface
    }

    #[test]
    fn girada_o_reflejada_es_la_misma_sombra() {
        // La misma caja dicha de otra forma: los radios y el desplazamiento cambian de sitio.
        let rect = Rect::new(20.0, 24.0, 36.0, 30.0);
        let [tl, tr, br, bl] = CORNERS;
        let swap = |(x, y): (f32, f32)| (y, x);
        for inset in [false, true] {
            let expected = drawn(Affine::IDENTITY, rect, CORNERS, &shadow(inset));
            let mirrored = BoxShadow { offset: Point::new(-3.0, -2.0), ..shadow(inset) };
            let flip = Affine::new(-1.0, 0.0, 0.0, 1.0, 80.0, 0.0);
            let from = Rect::new(80.0 - rect.right(), rect.y, rect.width, rect.height);
            assert!(drawn(flip, from, [tr, tl, bl, br], &mirrored) == expected, "reflejada, {inset}");
            // Un cuarto de vuelta: x sale de la y, e y de la x cambiada de signo.
            let turned = BoxShadow { offset: Point::new(2.0, 3.0), ..shadow(inset) };
            let turn = Affine::new(0.0, -1.0, 1.0, 0.0, 0.0, 80.0);
            let from = Rect::new(80.0 - rect.bottom(), rect.x, rect.height, rect.width);
            let radii = [bl, tl, tr, br].map(swap);
            assert!(drawn(turn, from, radii, &turned) == expected, "girada, {inset}");
        }
    }

    #[test]
    fn el_camino_de_la_capa_da_casi_lo_mismo() {
        // Un giro inapreciable obliga a desenfocar en una capa: tres cajas en vez de la gaussiana exacta.
        let rect = Rect::new(20.0, 24.0, 36.0, 30.0);
        for inset in [false, true] {
            let exact = drawn(Affine::IDENTITY, rect, CORNERS, &shadow(inset));
            let layered = drawn(Affine::new(1.0, 1e-6, -1e-6, 1.0, 0.0, 0.0), rect, CORNERS, &shadow(inset));
            let worst = exact.bytes().iter().zip(layered.bytes()).map(|(a, b)| a.abs_diff(*b)).max();
            assert!(worst <= Some(8), "{worst:?}");
        }
    }

    #[test]
    fn lo_que_rodea_a_la_vista_tambien_da_sombra() {
        // Con una transformación que casi aplasta el plano, los píxeles a los que llega el desenfoque fuera de la vista son
        // muchísimos en el espacio de la caja.
        let squash = Affine::new(1.7, 0.5, -1.4, -0.35, 40.0, 40.0);
        let shadow = BoxShadow { sigma: 6.0, ..shadow(true) };
        let seen = |layered: bool| {
            let mut surface = Surface::new(80, 80);
            let mut canvas = Canvas::new(&mut surface);
            canvas.clip_rect(Rect::new(30.0, 34.0, 12.0, 8.0));
            if layered {
                // Una capa no tiene más vista que lo que deja ver el recorte.
                canvas.push_layer(&Layer::default());
            }
            canvas.set_transform(squash);
            canvas.draw_box_shadow(Rect::new(-40.0, -40.0, 80.0, 80.0), CORNERS, &shadow);
            canvas.pop_layer();
            surface
        };
        let (part, whole) = (seen(true), seen(false));
        assert!(whole.bytes().iter().any(|v| *v > 100), "la sombra llega a la vista");
        let worst = part.bytes().iter().zip(whole.bytes()).map(|(a, b)| a.abs_diff(*b)).max();
        assert!(worst <= Some(1), "{worst:?}");
    }

    #[test]
    fn los_radios_crecen_con_la_caja_y_las_esquinas_rectas_siguen_rectas() {
        assert_eq!(adjusted(10.0, 5.0, 0.5), 15.0);
        assert_eq!(adjusted(10.0, -12.0, 0.5), 0.0);
        // Con un radio pequeño y mucha extensión crece menos que ella, y con cero, nada.
        let small = adjusted(1.0, 20.0, 0.1);
        assert!(small > 1.0 && small < 21.0, "{small}");
        assert!(adjusted(1e-4, 20.0, 0.0) < 1e-2);
        let rect = Rect::new(0.0, 0.0, 100.0, 100.0);
        let spread = BoxShadow { spread: 20.0, offset: Point::default(), ..shadow(false) };
        let (shape, radii) =
            spread.shape(rect, [(0.0, 0.0), (30.0, 30.0), (0.0, 9.0), (90.0, 90.0)]).expect("queda caja");
        assert_eq!(shape, Rect::new(-20.0, -20.0, 140.0, 140.0));
        assert_eq!((radii[0], radii[2]), ((0.0, 0.0), (0.0, 0.0)));
        // Los que no caben en la caja se reducen antes de crecer.
        assert_eq!((radii[1].0, radii[3].0), (50.0, 110.0));
    }

    #[test]
    fn una_sombra_que_se_encoge_del_todo_desaparece() {
        let rect = Rect::new(20.0, 20.0, 30.0, 10.0);
        let empty = drawn(Affine::IDENTITY, rect, CORNERS, &BoxShadow { spread: -5.0, ..shadow(false) });
        assert!(empty.bytes().iter().all(|v| *v == 0));
        // La interior, al contrario: si el hueco desaparece, lo llena todo.
        let full = drawn(Affine::IDENTITY, rect, [(0.0, 0.0); 4], &BoxShadow { spread: 5.0, ..shadow(true) });
        assert_eq!(full.pixels().iter().filter(|p| p[3] == 255).count(), 300);
    }
}
