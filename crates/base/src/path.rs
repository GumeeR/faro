//! Trazados de rectas y curvas de Bézier: los comparten las fuentes, SVG, canvas y el rasterizador.

use crate::{Affine, Point, Rect};

/// Instrucción de un trazado.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum PathCmd {
    /// Empieza un subtrazado.
    MoveTo(Point),
    /// Recta hasta un punto.
    LineTo(Point),
    /// Bézier cuadrática: control y final.
    QuadTo(Point, Point),
    /// Bézier cúbica: dos controles y final.
    CubicTo(Point, Point, Point),
    /// Recta hasta el principio del subtrazado. Al trazar el borde, los extremos se unen en vez de rematarse.
    Close,
}

/// Qué se considera interior cuando un trazado se cruza consigo mismo.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
pub enum FillRule {
    /// Interior si el número de vueltas alrededor del punto no es cero.
    #[default]
    NonZero,
    /// Interior si una semirrecta cruza el borde un número impar de veces.
    EvenOdd,
}

/// Sucesión de instrucciones de dibujo.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct Path {
    cmds: Vec<PathCmd>,
}

/// Controles de la cúbica que mejor aproxima un cuarto de circunferencia; el error es del 0,03 % del radio.
const KAPPA: f32 = 0.552_284_8;

impl Path {
    /// Trazado vacío.
    pub const fn new() -> Path {
        Path { cmds: Vec::new() }
    }

    /// Las instrucciones, en orden.
    pub fn cmds(&self) -> &[PathCmd] {
        &self.cmds
    }

    /// Verdadero si no hay nada que dibujar.
    pub fn is_empty(&self) -> bool {
        self.cmds.is_empty()
    }

    /// Empieza un subtrazado.
    pub fn move_to(&mut self, p: Point) {
        self.cmds.push(PathCmd::MoveTo(p));
    }

    /// Añade una recta. Sin punto de partida, hace de `move_to`, como en canvas.
    pub fn line_to(&mut self, p: Point) {
        self.cmds.push(if self.cmds.is_empty() { PathCmd::MoveTo(p) } else { PathCmd::LineTo(p) });
    }

    /// Añade una Bézier cuadrática.
    pub fn quad_to(&mut self, control: Point, end: Point) {
        self.ensure_start(control);
        self.cmds.push(PathCmd::QuadTo(control, end));
    }

    /// Añade una Bézier cúbica.
    pub fn cubic_to(&mut self, c1: Point, c2: Point, end: Point) {
        self.ensure_start(c1);
        self.cmds.push(PathCmd::CubicTo(c1, c2, end));
    }

    /// Cierra el subtrazado actual.
    pub fn close(&mut self) {
        if !matches!(self.cmds.last(), None | Some(PathCmd::Close)) {
            self.cmds.push(PathCmd::Close);
        }
    }

    fn ensure_start(&mut self, p: Point) {
        if self.cmds.is_empty() {
            self.move_to(p);
        }
    }

    /// Añade las instrucciones de otro trazado.
    pub fn extend(&mut self, other: &Path) {
        self.cmds.extend_from_slice(&other.cmds);
    }

    /// Punto en el que está el lápiz: tras cerrar, el principio del subtrazado.
    pub fn current(&self) -> Option<Point> {
        match *self.cmds.last()? {
            PathCmd::MoveTo(p) | PathCmd::LineTo(p) | PathCmd::QuadTo(_, p) | PathCmd::CubicTo(_, _, p) => Some(p),
            PathCmd::Close => self.cmds.iter().rev().find_map(|c| match *c {
                PathCmd::MoveTo(p) => Some(p),
                _ => None,
            }),
        }
    }

    /// Un rectángulo, en el sentido de las agujas del reloj.
    pub fn rect(r: Rect) -> Path {
        let mut path = Path::new();
        path.add_rect(r);
        path
    }

    /// Añade un rectángulo.
    pub fn add_rect(&mut self, r: Rect) {
        self.move_to(Point::new(r.x, r.y));
        self.line_to(Point::new(r.right(), r.y));
        self.line_to(Point::new(r.right(), r.bottom()));
        self.line_to(Point::new(r.x, r.bottom()));
        self.close();
    }

    /// Rectángulo con esquinas redondeadas. Radios en el orden de CSS: arriba a la izquierda y en el sentido del reloj.
    pub fn rounded_rect(r: Rect, radii: [f32; 4]) -> Path {
        Path::elliptical_rect(r, radii.map(|v| (v, v)))
    }

    /// Como [`rounded_rect`](Self::rounded_rect), con radios horizontal y vertical distintos. Si dos radios vecinos no
    /// caben en su lado, se reducen todos en la misma proporción (CSS Backgrounds 3 §5.5).
    pub fn elliptical_rect(r: Rect, radii: [(f32, f32); 4]) -> Path {
        let radii = radii.map(|(x, y)| if x > 0.0 && y > 0.0 { (x, y) } else { (0.0, 0.0) });
        let [tl, tr, br, bl] = radii;
        let fit = |side: f32, sum: f32| if sum > side { side / sum } else { 1.0 };
        let k = fit(r.width, tl.0 + tr.0)
            .min(fit(r.width, bl.0 + br.0))
            .min(fit(r.height, tl.1 + bl.1))
            .min(fit(r.height, tr.1 + br.1));
        let [tl, tr, br, bl] = radii.map(|(x, y)| (x * k, y * k));
        let (l, t, rt, b) = (r.x, r.y, r.right(), r.bottom());
        let mut path = Path::new();
        let c = 1.0 - KAPPA;
        path.move_to(Point::new(l + tl.0, t));
        let mut corner = |line: Point, c1: Point, c2: Point, end: Point, radius: (f32, f32)| {
            path.line_to(line);
            if radius.0 > 0.0 {
                path.cubic_to(c1, c2, end);
            }
        };
        let p = Point::new;
        corner(p(rt - tr.0, t), p(rt - tr.0 * c, t), p(rt, t + tr.1 * c), p(rt, t + tr.1), tr);
        corner(p(rt, b - br.1), p(rt, b - br.1 * c), p(rt - br.0 * c, b), p(rt - br.0, b), br);
        corner(p(l + bl.0, b), p(l + bl.0 * c, b), p(l, b - bl.1 * c), p(l, b - bl.1), bl);
        corner(p(l, t + tl.1), p(l, t + tl.1 * c), p(l + tl.0 * c, t), p(l + tl.0, t), tl);
        path.close();
        path
    }

    /// Una elipse entera.
    pub fn ellipse(center: Point, rx: f32, ry: f32) -> Path {
        let mut path = Path::new();
        path.arc(center, rx, ry, 0.0, 0.0, std::f32::consts::TAU);
        path.close();
        path
    }

    /// Añade un arco de elipse de `start` a `start + sweep` radianes, con los ejes girados `rotation`. Si ya había un
    /// subtrazado abierto, lo une con una recta, como `arc()` de canvas.
    pub fn arc(&mut self, center: Point, rx: f32, ry: f32, rotation: f32, start: f32, sweep: f32) {
        let frame = Affine::translate(center.x, center.y)
            .then_inner(&Affine::rotate(rotation))
            .then_inner(&Affine::scale(rx, ry));
        let at = |angle: f32| frame.apply(Point::new(angle.cos(), angle.sin()));
        if matches!(self.cmds.last(), None | Some(PathCmd::Close)) {
            self.move_to(at(start));
        } else {
            self.line_to(at(start));
        }
        if !sweep.is_finite() || sweep == 0.0 {
            return;
        }
        // Cada cúbica cubre como mucho un cuarto de vuelta: más allá el error se notaría.
        let steps = (sweep.abs() / std::f32::consts::FRAC_PI_2 - 1e-4).ceil().clamp(1.0, 64.0);
        let step = sweep / steps;
        let k = 4.0 / 3.0 * (step / 4.0).tan();
        for i in 0..steps as u32 {
            let (a0, a1) = (start + step * i as f32, start + step * (i + 1) as f32);
            let (p0, p1) = (Point::new(a0.cos(), a0.sin()), Point::new(a1.cos(), a1.sin()));
            let c1 = Point::new(p0.x - k * p0.y, p0.y + k * p0.x);
            let c2 = Point::new(p1.x + k * p1.y, p1.y - k * p1.x);
            self.cubic_to(frame.apply(c1), frame.apply(c2), frame.apply(p1));
        }
    }

    /// Añade el arco `A` de los trazados SVG (SVG 2, apéndice B.2): va del punto actual a `end` por una elipse de radios
    /// dados, girada `rotation` radianes, eligiendo entre los cuatro arcos posibles con las dos banderas.
    pub fn svg_arc_to(&mut self, rx: f32, ry: f32, rotation: f32, large: bool, clockwise: bool, end: Point) {
        let Some(from) = self.current() else { return self.move_to(end) };
        let (mut rx, mut ry) = (rx.abs(), ry.abs());
        if from == end {
            return;
        }
        if !(rx > 0.0 && ry > 0.0 && rx.is_finite() && ry.is_finite()) {
            return self.line_to(end);
        }
        let (sin, cos) = rotation.sin_cos();
        let half = (from - end) * 0.5;
        let p = Point::new(cos * half.x + sin * half.y, -sin * half.x + cos * half.y);
        // Si los radios no llegan de un punto al otro, se agrandan lo justo.
        let lambda = (p.x / rx).powi(2) + (p.y / ry).powi(2);
        if lambda > 1.0 {
            rx *= lambda.sqrt();
            ry *= lambda.sqrt();
        }
        let den = (rx * p.y).powi(2) + (ry * p.x).powi(2);
        let num = ((rx * ry).powi(2) - den).max(0.0);
        let k = (num / den).sqrt() * if large == clockwise { -1.0 } else { 1.0 };
        let c = Point::new(k * rx * p.y / ry, -k * ry * p.x / rx);
        let mid = (from + end) * 0.5;
        let center = Point::new(cos * c.x - sin * c.y + mid.x, sin * c.x + cos * c.y + mid.y);
        let start = ((p.y - c.y) / ry).atan2((p.x - c.x) / rx);
        let stop = ((-p.y - c.y) / ry).atan2((-p.x - c.x) / rx);
        let mut sweep = stop - start;
        if clockwise && sweep < 0.0 {
            sweep += std::f32::consts::TAU;
        } else if !clockwise && sweep > 0.0 {
            sweep -= std::f32::consts::TAU;
        }
        let count = self.cmds.len();
        self.arc(center, rx, ry, rotation, start, sweep);
        // `arc` empieza con una recta de longitud nula y acaba en un punto recalculado: se quita una y se fija el otro.
        if self.cmds.len() > count + 1 {
            self.cmds.remove(count);
        }
        if let Some(PathCmd::CubicTo(_, _, last)) = self.cmds.last_mut() {
            *last = end;
        }
    }

    /// El trazado transformado.
    pub fn transform(&self, m: &Affine) -> Path {
        let cmds = self.cmds.iter().map(|c| match *c {
            PathCmd::MoveTo(p) => PathCmd::MoveTo(m.apply(p)),
            PathCmd::LineTo(p) => PathCmd::LineTo(m.apply(p)),
            PathCmd::QuadTo(c, p) => PathCmd::QuadTo(m.apply(c), m.apply(p)),
            PathCmd::CubicTo(c1, c2, p) => PathCmd::CubicTo(m.apply(c1), m.apply(c2), m.apply(p)),
            PathCmd::Close => PathCmd::Close,
        });
        Path { cmds: cmds.collect() }
    }

    /// Caja ajustada, con los extremos de las curvas y no sus puntos de control. `None` si está vacío.
    pub fn bounds(&self) -> Option<Rect> {
        let (mut lo, mut hi) =
            (Point::new(f32::INFINITY, f32::INFINITY), Point::new(f32::NEG_INFINITY, f32::NEG_INFINITY));
        let mut add = |p: Point| {
            lo = Point::new(lo.x.min(p.x), lo.y.min(p.y));
            hi = Point::new(hi.x.max(p.x), hi.y.max(p.y));
        };
        let mut at = Point::default();
        for cmd in &self.cmds {
            match *cmd {
                PathCmd::MoveTo(p) | PathCmd::LineTo(p) => {
                    add(p);
                    at = p;
                }
                PathCmd::QuadTo(c, p) => {
                    add(p);
                    for axis in [|p: Point| p.x, |p: Point| p.y] {
                        let den = axis(at) - 2.0 * axis(c) + axis(p);
                        let t = (axis(at) - axis(c)) / den;
                        if t > 0.0 && t < 1.0 {
                            add(quad_at(at, c, p, t));
                        }
                    }
                    at = p;
                }
                PathCmd::CubicTo(c1, c2, p) => {
                    add(p);
                    for axis in [|p: Point| p.x, |p: Point| p.y] {
                        let (p0, p1, p2, p3) = (axis(at), axis(c1), axis(c2), axis(p));
                        let (a, b, c) = (p3 - 3.0 * p2 + 3.0 * p1 - p0, 2.0 * (p2 - 2.0 * p1 + p0), p1 - p0);
                        for t in quadratic_roots(a, b, c) {
                            if t > 0.0 && t < 1.0 {
                                add(cubic_at(at, c1, c2, p, t));
                            }
                        }
                    }
                    at = p;
                }
                PathCmd::Close => at = self.current().unwrap_or(at),
            }
        }
        (lo.x <= hi.x).then(|| Rect::from_edges(lo.x, lo.y, hi.x, hi.y))
    }

    /// Reduce el trazado a rectas que no se separan de la curva más que `tolerance`. Llama a `line(desde, hasta)` por cada
    /// segmento, y cierra cada subtrazado aunque esté abierto, que es lo que pide el relleno.
    pub fn flatten(&self, tolerance: f32, mut line: impl FnMut(Point, Point)) {
        let (mut start, mut at) = (Point::default(), Point::default());
        for cmd in &self.cmds {
            match *cmd {
                PathCmd::MoveTo(p) => {
                    if at != start {
                        line(at, start);
                    }
                    (start, at) = (p, p);
                }
                PathCmd::LineTo(p) => {
                    line(at, p);
                    at = p;
                }
                PathCmd::QuadTo(..) | PathCmd::CubicTo(..) => {
                    let from = at;
                    flatten_curve(from, cmd, tolerance, |p| {
                        line(at, p);
                        at = p;
                    });
                }
                PathCmd::Close => {
                    if at != start {
                        line(at, start);
                    }
                    at = start;
                }
            }
        }
        if at != start {
            line(at, start);
        }
    }

    /// Como [`flatten`](Self::flatten), pero sin cerrar lo que está abierto: son las rectas que se recorren al seguir la línea.
    pub fn walk(&self, tolerance: f32, mut line: impl FnMut(Point, Point)) {
        let (mut start, mut at) = (Point::default(), Point::default());
        for cmd in &self.cmds {
            match *cmd {
                PathCmd::MoveTo(p) => (start, at) = (p, p),
                PathCmd::LineTo(p) => {
                    line(at, p);
                    at = p;
                }
                PathCmd::QuadTo(..) | PathCmd::CubicTo(..) => {
                    flatten_curve(at, cmd, tolerance, |p| {
                        line(at, p);
                        at = p;
                    });
                }
                PathCmd::Close => {
                    if at != start {
                        line(at, start);
                    }
                    at = start;
                }
            }
        }
    }

    /// Verdadero si el punto cae dentro. Sirve para saber qué se ha pulsado.
    pub fn contains(&self, p: Point, rule: FillRule) -> bool {
        let mut winding = 0i32;
        self.flatten(0.1, |a, b| {
            let (up, down) = (a.y <= p.y && b.y > p.y, b.y <= p.y && a.y > p.y);
            if (up || down) && (a.x + (p.y - a.y) / (b.y - a.y) * (b.x - a.x)) > p.x {
                winding += if up { 1 } else { -1 };
            }
        });
        match rule {
            FillRule::NonZero => winding != 0,
            FillRule::EvenOdd => winding % 2 != 0,
        }
    }
}

/// Reduce una curva que sale de `from` a puntos sucesivos (sin incluir `from`). No hace nada con las demás instrucciones.
///
/// El número de tramos sale de acotar la segunda derivada: el error de una cuerda es como mucho `|f''|·h²/8`.
pub(crate) fn flatten_curve(from: Point, cmd: &PathCmd, tolerance: f32, mut point: impl FnMut(Point)) {
    let steps = |bend: f32| (bend / (8.0 * tolerance.max(1e-4))).sqrt().ceil().clamp(1.0, 512.0) as u32;
    match *cmd {
        PathCmd::QuadTo(c, p) => {
            let n = steps((from - c * 2.0 + p).length() * 2.0);
            (1..n).for_each(|i| point(quad_at(from, c, p, i as f32 / n as f32)));
            point(p);
        }
        PathCmd::CubicTo(c1, c2, p) => {
            let bend = (from - c1 * 2.0 + c2).length().max((c1 - c2 * 2.0 + p).length());
            let n = steps(bend * 6.0);
            (1..n).for_each(|i| point(cubic_at(from, c1, c2, p, i as f32 / n as f32)));
            point(p);
        }
        _ => {}
    }
}

fn quad_at(p0: Point, p1: Point, p2: Point, t: f32) -> Point {
    let u = 1.0 - t;
    p0 * (u * u) + p1 * (2.0 * u * t) + p2 * (t * t)
}

fn cubic_at(p0: Point, p1: Point, p2: Point, p3: Point, t: f32) -> Point {
    let u = 1.0 - t;
    p0 * (u * u * u) + p1 * (3.0 * u * u * t) + p2 * (3.0 * u * t * t) + p3 * (t * t * t)
}

/// Raíces reales de `a·t² + b·t + c`. Las que no existen salen como `NaN`, que no está en ningún intervalo.
fn quadratic_roots(a: f32, b: f32, c: f32) -> [f32; 2] {
    if a.abs() < 1e-6 {
        return [-c / b, f32::NAN];
    }
    let root = (b * b - 4.0 * a * c).sqrt();
    // Se suma con el mismo signo para no restar dos números casi iguales.
    let q = -0.5 * (b + root.copysign(b));
    [q / a, c / q]
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::f32::consts::{FRAC_PI_2, TAU};

    fn area(path: &Path) -> f32 {
        let mut sum = 0.0;
        path.flatten(0.001, |a, b| sum += a.cross(b));
        sum / 2.0
    }

    #[test]
    fn el_area_de_una_elipse() {
        let e = Path::ellipse(Point::new(50.0, 50.0), 40.0, 20.0);
        let exact = std::f32::consts::PI * 40.0 * 20.0;
        assert!((area(&e) - exact).abs() / exact < 1e-3, "{}", area(&e));
        let b = e.bounds().unwrap();
        assert!((b.x - 10.0).abs() < 1e-3 && (b.width - 80.0).abs() < 1e-2 && (b.height - 40.0).abs() < 1e-2, "{b:?}");
    }

    #[test]
    fn los_radios_que_no_caben_se_reducen() {
        let circle = Path::rounded_rect(Rect::new(0.0, 0.0, 10.0, 10.0), [100.0; 4]);
        assert!((area(&circle) - std::f32::consts::PI * 25.0).abs() < 0.1);
        let square = Path::rounded_rect(Rect::new(0.0, 0.0, 10.0, 10.0), [0.0; 4]);
        assert_eq!(area(&square), 100.0);
    }

    #[test]
    fn los_cuatro_arcos_de_svg() {
        // Del (0,0) al (10,10) con radio 10: el centro cae en una de las otras dos esquinas del cuadrado.
        for (large, clockwise, x, y) in [
            (false, true, 7.07, 2.93),
            (false, false, 2.93, 7.07),
            (true, true, 17.07, -7.07),
            (true, false, -7.07, 17.07),
        ] {
            let mut path = Path::new();
            path.move_to(Point::new(0.0, 0.0));
            path.svg_arc_to(10.0, 10.0, 0.0, large, clockwise, Point::new(10.0, 10.0));
            let mut nearest = f32::MAX;
            let mut at = Point::default();
            for cmd in &path.cmds()[1..] {
                flatten_curve(at, cmd, 0.001, |p| nearest = nearest.min((p - Point::new(x, y)).length()));
                if let PathCmd::CubicTo(_, _, p) = *cmd {
                    at = p;
                }
            }
            assert!(nearest < 0.2, "{large} {clockwise}: el arco pasa a {nearest} de ({x}, {y})");
            assert_eq!(path.current(), Some(Point::new(10.0, 10.0)));
        }
    }

    #[test]
    fn contiene_segun_la_regla() {
        // Dos cuadrados concéntricos en el mismo sentido.
        let mut path = Path::rect(Rect::new(0.0, 0.0, 30.0, 30.0));
        path.add_rect(Rect::new(10.0, 10.0, 10.0, 10.0));
        let (hole, ring, out) = (Point::new(15.0, 15.0), Point::new(5.0, 15.0), Point::new(35.0, 15.0));
        assert!(path.contains(hole, FillRule::NonZero) && !path.contains(hole, FillRule::EvenOdd));
        assert!(path.contains(ring, FillRule::NonZero) && path.contains(ring, FillRule::EvenOdd));
        assert!(!path.contains(out, FillRule::NonZero) && !path.contains(out, FillRule::EvenOdd));
    }

    #[test]
    fn aplanar_respeta_la_tolerancia() {
        crate::rng::check("aplanar", 300, |rng| {
            let mut p = || Point::new(rng.f32() * 200.0, rng.f32() * 200.0);
            let (p0, c1, c2, p3) = (p(), p(), p(), p());
            let (mut at, mut worst) = (p0, 0.0f32);
            let mut points = vec![p0];
            flatten_curve(p0, &PathCmd::CubicTo(c1, c2, p3), 0.25, |q| points.push(q));
            let n = points.len() - 1;
            for (i, &q) in points[1..].iter().enumerate() {
                let mid = cubic_at(p0, c1, c2, p3, (i as f32 + 0.5) / n as f32);
                let chord = q - at;
                let distance = if chord.length() > 1e-3 { (chord.cross(mid - at) / chord.length()).abs() } else { 0.0 };
                worst = worst.max(distance);
                at = q;
            }
            assert!(worst <= 0.27, "{worst}");
        });
    }

    #[test]
    fn un_arco_abierto_se_une_con_una_recta() {
        let mut path = Path::new();
        path.move_to(Point::new(0.0, 0.0));
        path.arc(Point::new(20.0, 0.0), 5.0, 5.0, 0.0, 0.0, FRAC_PI_2);
        assert_eq!(path.cmds()[1], PathCmd::LineTo(Point::new(25.0, 0.0)));
        let mut empty = Path::new();
        empty.arc(Point::default(), 5.0, 5.0, 0.0, 0.0, TAU);
        assert_eq!(empty.cmds().len(), 5, "un `move_to` y cuatro cuartos");
    }

    #[test]
    fn cerrar_devuelve_el_lapiz_al_principio() {
        let mut path = Path::rect(Rect::new(3.0, 4.0, 5.0, 6.0));
        assert_eq!(path.current(), Some(Point::new(3.0, 4.0)));
        path.close();
        assert_eq!(path.cmds().iter().filter(|c| **c == PathCmd::Close).count(), 1);
    }
}
