//! Trazos: el contorno de una línea con grosor.
//!
//! El contorno se calcula en el espacio del usuario y se transforma después. Así la pluma es un círculo antes de
//! transformar y, si la transformación estira o inclina, el grosor se deforma con ella, como en canvas y en SVG.

mod bends;
mod dash;
mod line;
mod outline;

use faro_base::{Affine, Path, PathCmd, Point};

use crate::raster::{Cubic, TOLERANCE, View, is_finite, tolerance};
use crate::rect::enclosing;
use crate::vector::{Matrix, Vec2, up_to};
use bends::Bends;
use dash::Dashes;
use line::{Polyline, Segment};
use outline::Outliner;

/// Cómo acaba una línea abierta.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
pub enum LineCap {
    /// A ras del último punto.
    #[default]
    Butt,
    /// Con medio círculo.
    Round,
    /// Con medio cuadrado.
    Square,
}

/// Cómo se unen dos tramos.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
pub enum LineJoin {
    /// Prolongando los bordes hasta que se cortan. Si el pico pasa del límite, como [`Bevel`](Self::Bevel).
    #[default]
    Miter,
    /// Con un arco.
    Round,
    /// Cortando la esquina.
    Bevel,
}

/// Aspecto de una línea. Las medidas están en el espacio del usuario.
#[derive(Debug, Clone, PartialEq)]
pub struct Stroke {
    /// Grosor. Con cero, negativo o `NaN` no se dibuja nada.
    pub width: f32,
    /// Extremos de las líneas abiertas y de cada guion.
    pub cap: LineCap,
    /// Uniones.
    pub join: LineJoin,
    /// Lo más que puede medir un pico, en grosores.
    pub miter_limit: f32,
    /// Longitudes alternas de guion y hueco. Si son impares, se repiten para que cuadren. Vacía, si alguna es negativa o
    /// si suman cero, la línea es continua.
    pub dash: Vec<f32>,
    /// Punto del patrón en que empieza cada subtrazado.
    pub dash_offset: f32,
}

impl Default for Stroke {
    /// Los valores iniciales de un canvas. En SVG, el límite de inglete inicial es 4 y no 10.
    fn default() -> Self {
        Stroke {
            width: 1.0,
            cap: LineCap::Butt,
            join: LineJoin::Miter,
            miter_limit: 10.0,
            dash: Vec::new(),
            dash_offset: 0.0,
        }
    }
}

impl Stroke {
    /// Línea continua de un grosor, con lo demás como en [`default`](Self::default).
    pub fn new(width: f32) -> Stroke {
        Stroke { width, ..Stroke::default() }
    }

    /// El contorno de la línea como trazado, para rellenarlo con la regla `NonZero`. `scale` es lo que se va a ampliar
    /// después: decide con cuántas rectas se imita una curva.
    ///
    /// Para dibujar es más directo [`Canvas::stroke_path`](crate::Canvas::stroke_path), y para saber si un punto cae sobre
    /// la línea, [`contains`](Self::contains). Esto sirve para combinarla con otras figuras. Si la línea tiene más de
    /// 65 536 guiones, sale continua.
    ///
    /// ```
    /// use faro_base::{FillRule, Path, Point};
    /// use faro_gfx::Stroke;
    /// let mut path = Path::new();
    /// path.move_to(Point::new(0.0, 0.0));
    /// path.line_to(Point::new(100.0, 0.0));
    /// let outline = Stroke::new(10.0).outline(&path, 1.0);
    /// assert!(outline.contains(Point::new(50.0, 4.9), FillRule::NonZero));
    /// assert!(!outline.contains(Point::new(50.0, 5.1), FillRule::NonZero));
    /// ```
    pub fn outline(&self, path: &Path, scale: f32) -> Path {
        let scale = f64::from(scale);
        let m = Matrix { a: scale, b: 0.0, c: 0.0, d: scale, e: 0.0, f: 0.0 };
        let mut out = Path::new();
        outline(path, self, &m, &View::unlimited(), MAX_LISTED_DASHES, |contour| {
            for (i, p) in contour.iter().enumerate() {
                if i == 0 { out.move_to(p.to_point()) } else { out.line_to(p.to_point()) }
            }
            out.close();
        });
        out
    }

    /// Verdadero si un punto cae sobre la línea o en su mismo borde: el `isPointInStroke()` de canvas. `m` es la
    /// transformación que se le aplica al trazado y al grosor, y el punto está en el espacio de después.
    ///
    /// ```
    /// use faro_base::{Affine, Path, Point};
    /// use faro_gfx::Stroke;
    /// let mut path = Path::new();
    /// path.move_to(Point::new(0.0, 0.0));
    /// path.line_to(Point::new(100.0, 0.0));
    /// let stroke = Stroke { dash: vec![10.0, 10.0], ..Stroke::new(10.0) };
    /// let m = Affine::translate(0.0, 50.0);
    /// assert!(stroke.contains(&path, &m, Point::new(5.0, 54.9)));
    /// assert!(!stroke.contains(&path, &m, Point::new(15.0, 50.0)), "en un hueco");
    /// ```
    pub fn contains(&self, path: &Path, m: &Affine, point: Point) -> bool {
        let (m, at) = (Matrix::from(m), Vec2::from(point));
        if !at.is_finite() {
            return false;
        }
        // Se cuentan las vueltas que dan los contornos alrededor del punto, sin guardar ninguno. Los que le pasan por encima
        // no se pueden contar, porque quedarían a un lado o al otro según el redondeo; tampoco hace falta, porque el punto es
        // entonces de la línea. No es raro: en una esquina, el borde de dentro puede pasar por el propio vértice.
        let (mut winding, mut touched) = (0, false);
        let view = View::new(&enclosing([at.x, at.y, at.x, at.y]), 1.0);
        outline(path, self, &m, &view, MAX_DASHES, |contour| {
            let Some(last) = contour.last() else { return };
            let mut from = m.apply(*last);
            for p in contour {
                let to = m.apply(*p);
                let (edge, away) = (to - from, at - from);
                touched |= (edge * up_to(1.0, away.dot(edge) / edge.dot(edge)) - away).length() <= NEAR;
                if (from.y <= at.y) != (to.y <= at.y) {
                    let right = edge.cross(away) > 0.0;
                    winding += match (from.y <= at.y, right) {
                        (true, false) => 1,
                        (false, true) => -1,
                        _ => 0,
                    };
                }
                from = to;
            }
        });
        touched || winding != 0
    }

    /// Guiones con los que se da por continua al dibujarla a una escala en una vista.
    pub(crate) fn most_dashes(&self, scale: f64, view: &View) -> usize {
        let [_, top, _, bottom] = view.edges();
        let rows = (f64::from(self.width) * scale).min(bottom - top).max(1.0);
        let lines = if self.cap == LineCap::Round { 20.0 } else { 4.0 };
        MAX_DASHES.min((MAX_WORK / (lines * rows)) as usize)
    }

    /// Lo que se aleja el contorno de la línea en cualquier punto que no sea una esquina.
    fn reach(&self) -> f64 {
        let cap = if self.cap == LineCap::Square { std::f64::consts::SQRT_2 } else { 1.0 };
        f64::from(self.width) / 2.0 * cap
    }
}

/// Separación, en píxeles, a partir de la cual dos puntos son distintos.
const NEAR: f64 = 1.0 / 4096.0;

/// Guiones visibles de un trazo. Una línea con más sale continua, como en Chromium, que tiene el mismo tope.
const MAX_DASHES: usize = 1_000_000;

/// Rectas por filas de píxeles que pueden sumar los guiones de un trazo. Solo rebaja el tope anterior con líneas de cientos
/// de píxeles de grosor y decenas de miles de guiones, que llevarían minutos.
const MAX_WORK: f64 = (1 << 26) as f64;

/// Los que se guardan en un trazado.
const MAX_LISTED_DASHES: usize = 1 << 16;

/// Cortes que se dan, como mucho, a las curvas de un trazo.
const MAX_CUTS: f64 = (1 << 19) as f64;

/// Da los contornos cerrados de una línea, en el espacio del usuario. Hay que rellenarlos con la regla `NonZero`.
///
/// `m` es la transformación con la que se van a dibujar y `view` la zona visible, ambas para no trabajar de más.
/// `most_dashes` son los guiones con los que la línea se da por continua.
pub(crate) fn outline(
    path: &Path,
    stroke: &Stroke,
    m: &Matrix,
    view: &View,
    most_dashes: usize,
    mut emit: impl FnMut(&[Vec2]),
) {
    let radius = f64::from(stroke.width) / 2.0;
    let scale = m.max_scale();
    let sane = radius > 0.0 && radius.is_finite() && scale > 0.0 && m.is_finite() && is_finite(path);
    if !sane {
        return;
    }
    let near = NEAR / scale;
    // De lo que no asoma basta con los extremos, que son los que deciden cómo se une a lo demás.
    let view = view.grow(stroke.reach() * scale);
    let mut dashes = Dashes::new(stroke, m, view, near, most_dashes);
    let flatness = tolerance(path, m, &view, MAX_CUTS);
    let slack = TOLERANCE / scale;
    let mut outliner = Outliner::new(stroke, slack);
    let mut bends = Bends::new(radius, scale, near, dashes.is_some());
    let mut finish = |line: &Polyline, drawn: bool| {
        // Un `move_to` suelto no dibuja nada; en cambio, una línea de longitud cero deja la marca de sus extremos.
        if drawn {
            match &mut dashes {
                Some(dashes) => dashes.split(line, |piece| outliner.run(piece, &mut emit)),
                None => outliner.run(line, &mut emit),
            }
        }
    };

    let mut line = Polyline::dot(Vec2::default(), Vec2::new(1.0, 0.0));
    let (mut at, mut drawn) = (line.start, false);
    for cmd in path.cmds() {
        match *cmd {
            PathCmd::MoveTo(p) => {
                finish(&line, drawn);
                line.restart(p.into());
                at = line.start;
                drawn = false;
                continue;
            }
            PathCmd::LineTo(p) => {
                line.push(Segment::new(at, p.into()), near);
                at = p.into();
            }
            PathCmd::QuadTo(..) | PathCmd::CubicTo(..) => {
                let curve = Cubic::from_cmd(at, cmd).expect("solo llegan curvas");
                bends.add(&curve, m, flatness, &view, &mut line);
                at = curve.0[3];
            }
            PathCmd::Close => {
                line.push(Segment::new(at, line.start), near);
                // Puede quedar una sola recta: la de una curva que no se ve y vuelve a su principio.
                line.closed = !line.segments.is_empty();
                finish(&line, true);
                line.restart(line.start);
                at = line.start;
                drawn = false;
                continue;
            }
        }
        drawn = true;
    }
    finish(&line, drawn);
}

#[cfg(test)]
mod tests {
    use super::*;
    use faro_base::{FillRule, Rect};

    fn area(path: &Path) -> f64 {
        let mut sum = 0.0;
        path.flatten(0.01, |a, b| sum += f64::from(a.cross(b)));
        (sum / 2.0).abs()
    }

    fn line(points: &[(f32, f32)]) -> Path {
        let mut path = Path::new();
        points.iter().for_each(|&(x, y)| path.line_to(Point::new(x, y)));
        path
    }

    #[test]
    fn area_de_los_extremos() {
        let path = line(&[(0.0, 0.0), (10.0, 0.0)]);
        let with = |cap| area(&Stroke { width: 4.0, cap, ..Stroke::default() }.outline(&path, 10.0));
        assert!((with(LineCap::Butt) - 40.0).abs() < 1e-3);
        assert!((with(LineCap::Square) - 56.0).abs() < 1e-3);
        assert!((with(LineCap::Round) - 40.0 - 4.0 * std::f64::consts::PI).abs() < 0.02);
    }

    #[test]
    fn area_de_las_uniones() {
        let path = line(&[(0.0, 0.0), (10.0, 0.0), (10.0, 10.0)]);
        let with = |join| area(&Stroke { width: 4.0, join, ..Stroke::default() }.outline(&path, 10.0));
        // Dos brazos de 10×4 que comparten un cuarto de la esquina, y la esquina de fuera según la unión.
        assert!((with(LineJoin::Bevel) - (80.0 - 4.0 + 2.0)).abs() < 1e-3, "{}", with(LineJoin::Bevel));
        assert!((with(LineJoin::Miter) - (80.0 - 4.0 + 4.0)).abs() < 1e-3);
        assert!((with(LineJoin::Round) - (80.0 - 4.0 + std::f64::consts::PI)).abs() < 0.02);
    }

    #[test]
    fn el_limite_de_inglete_corta_el_pico() {
        // En una V de 60°, el pico mide el doble del grosor.
        let path = line(&[(0.0, 0.0), (10.0, 17.320_508), (20.0, 0.0)]);
        let bottom = |miter_limit| {
            let stroke = Stroke { width: 2.0, miter_limit, ..Stroke::default() };
            stroke.outline(&path, 1.0).bounds().unwrap().bottom()
        };
        assert!((bottom(2.01) - 19.320_508).abs() < 1e-3, "{}", bottom(2.01));
        assert!(bottom(1.99) < 18.0, "{}", bottom(1.99));
    }

    #[test]
    fn un_rectangulo_cerrado_deja_hueco() {
        let path = Path::rect(Rect::new(10.0, 10.0, 20.0, 20.0));
        let outline = Stroke::new(4.0).outline(&path, 1.0);
        assert_eq!(outline.bounds(), Some(Rect::new(8.0, 8.0, 24.0, 24.0)));
        assert!(outline.contains(Point::new(9.0, 9.0), FillRule::NonZero));
        assert!(!outline.contains(Point::new(20.0, 20.0), FillRule::NonZero));
    }

    #[test]
    fn los_puntos_sueltos_solo_dejan_marca_con_extremos() {
        let mut dot = Path::new();
        dot.move_to(Point::new(5.0, 5.0));
        let stroke = |cap| Stroke { width: 2.0, cap, ..Stroke::default() };
        assert!(stroke(LineCap::Round).outline(&dot, 1.0).is_empty(), "un `move_to` solo no dibuja");
        dot.line_to(Point::new(5.0, 5.0));
        assert!(stroke(LineCap::Butt).outline(&dot, 1.0).is_empty());
        assert_eq!(stroke(LineCap::Square).outline(&dot, 1.0).bounds(), Some(Rect::new(4.0, 4.0, 2.0, 2.0)));
        assert!((area(&stroke(LineCap::Round).outline(&dot, 100.0)) - std::f64::consts::PI).abs() < 1e-3);
    }

    #[test]
    fn los_bordes_y_los_vertices_son_de_la_linea() {
        // Todo esto es lo que contesta `isPointInStroke()` en Chromium.
        let check = |stroke: &Stroke, path: &Path, inside: &[(f32, f32)], outside: &[(f32, f32)]| {
            for (points, expected) in [(inside, true), (outside, false)] {
                for &(x, y) in points {
                    let got = stroke.contains(path, &Affine::IDENTITY, Point::new(x, y));
                    assert_eq!(got, expected, "({x}, {y}) en {stroke:?} de {path:?}");
                }
            }
        };
        let straight = line(&[(20.0, 50.0), (120.0, 50.0)]);
        let ends = [(20.0, 50.0), (120.0, 50.0), (20.0, 45.0), (120.0, 45.0), (20.0, 55.0), (120.0, 55.0)];
        let beyond = [(60.0, 44.99), (60.0, 55.01), (19.99, 50.0), (120.01, 50.0)];
        check(&Stroke::new(10.0), &straight, &ends, &beyond);
        check(&Stroke::new(10.0), &straight, &[(60.0, 50.0), (60.0, 45.0), (60.0, 55.0)], &[]);
        let dashed = Stroke { dash: vec![10.0, 10.0], ..Stroke::new(10.0) };
        check(
            &dashed,
            &straight,
            &[(20.0, 50.0), (30.0, 50.0), (40.0, 50.0), (30.0, 45.0), (40.0, 55.0)],
            &[(35.0, 50.0)],
        );
        for join in [LineJoin::Miter, LineJoin::Round, LineJoin::Bevel] {
            for closed in [false, true] {
                // En la primera, los brazos son más cortos que el grosor y el borde de dentro pasa por el vértice.
                let mut short = line(&[(40.0, 40.0), (50.0, 50.0), (40.0, 58.0)]);
                let mut long = line(&[(40.0, 40.0), (80.0, 40.0), (80.0, 80.0)]);
                if closed {
                    [&mut short, &mut long].into_iter().for_each(Path::close);
                }
                check(&Stroke { join, ..Stroke::new(30.0) }, &short, &[(40.0, 40.0), (50.0, 50.0), (40.0, 58.0)], &[]);
                let on_edge = [(80.0, 40.0), (75.0, 45.0), (85.0, 40.0), (80.0, 35.0)];
                let tip = [(85.0, 35.0)];
                let (tip_in, tip_out) = if join == LineJoin::Miter { (&tip[..], &[][..]) } else { (&[][..], &tip[..]) };
                check(&Stroke { join, ..Stroke::new(10.0) }, &long, &[&on_edge, tip_in].concat(), tip_out);
            }
        }
    }

    #[test]
    fn el_pico_de_una_curva_que_no_se_ve_sale_igual() {
        // La curva queda debajo de la vista, y de la esquina en la que acaba solo asoma el pico. En la segunda, la esquina es
        // la que hace consigo misma al cerrarse.
        let p = Point::new;
        let mut open = Path::new();
        open.move_to(p(74.616, 59.633));
        open.quad_to(p(30.745, 47.452), p(35.03, 25.767));
        open.line_to(p(3.642, 56.581));
        let mut drop = Path::new();
        drop.move_to(p(35.0, 26.0));
        drop.cubic_to(p(40.0, 45.0), p(30.0, 45.0), p(35.0, 26.0));
        drop.close();
        for path in [open, drop] {
            let stroke = Stroke::new(3.9);
            let (whole, mut inside) = (stroke.outline(&path, 1.0), 0);
            for i in 0..400 {
                let at = p(30.25 + 0.5 * (i % 20) as f32, 13.25 + 0.5 * (i / 20) as f32);
                let seen = stroke.contains(&path, &Affine::IDENTITY, at);
                assert_eq!(seen, whole.contains(at, FillRule::NonZero), "{at:?} en {path:?}");
                inside += i32::from(seen && at.y < 23.0);
            }
            assert!(inside > 5, "asoma el pico");
        }
    }

    #[test]
    fn grosores_sin_sentido_no_dibujan() {
        let path = line(&[(0.0, 0.0), (10.0, 0.0)]);
        for width in [0.0, -1.0, f32::NAN, f32::INFINITY] {
            assert!(Stroke::new(width).outline(&path, 1.0).is_empty(), "{width}");
        }
        assert!(Stroke::new(1.0).outline(&path, 0.0).is_empty());
    }

    #[test]
    fn a_escalas_enormes_el_contorno_no_va_y_viene() {
        let p = Point::new;
        let mut path = Path::new();
        path.move_to(p(9.0, 56.0));
        path.quad_to(p(-8.0, 15.0), p(75.0, -4.0));
        path.cubic_to(p(40.0, 5.0), p(49.0, 56.0), p(3.5e6, 6e6));
        let view = View::new(&Rect::new(0, 0, 64, 52), 0.0);
        for scale in [1e3, 1e5, 1e7, 2e8, 2e9] {
            let m = Matrix { a: 0.5, b: 0.0, c: -0.9, d: scale, e: 20.0, f: 9.0 };
            let mut crossings = 0;
            outline(&path, &Stroke::new(9.0), &m, &view, 0, |contour| {
                let below: Vec<bool> = contour.iter().map(|p| m.apply(*p).y > 20.0).collect();
                crossings += (0..below.len()).filter(|&i| below[i] != below[(i + 1) % below.len()]).count();
            });
            assert!(crossings <= 12, "{crossings} rectas cruzan la fila 20 a escala {scale}");
        }
    }
}
