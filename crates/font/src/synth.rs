//! Negrita y cursiva fingidas, para las familias que no las tienen.

use faro_base::{Path, PathCmd, Point};

/// Cuánto se desplaza a la derecha un punto por cada píxel que sube: unos catorce grados.
pub(crate) const SLANT: f32 = 0.25;
/// Cuánto engorda una letra, en proporción a su tamaño. La mitad por cada lado.
const EXTRA: f32 = 1.0 / 32.0;
/// Una punta más afilada que esto se corta en lugar de alargarse. Es el `miter-limit` con el que dibuja Chromium.
const MITER_LIMIT: f32 = 4.0;

/// Engorda un trazado moviendo sus puntos hacia fuera, que es lo mismo que pintarle encima su borde. El avance del
/// glifo no cambia.
pub(crate) fn embolden(path: &Path, size: f32) -> Path {
    let contours = contours(path);
    let radius = size * EXTRA / 2.0;
    // El relleno queda a un lado u otro según el sentido en que esté dibujada la letra, y eso cambia de un formato a
    // otro. Los agujeros van al revés que el borde, así que con mirar la suma de las áreas basta para todos.
    let is_positive = contours.iter().map(Contour::area).sum::<f32>() > 0.0;
    let mut out = Path::new();
    for contour in &contours {
        contour.offset(if is_positive { radius } else { -radius }, &mut out);
    }
    out
}

/// Un contorno cerrado. Cada punto dice si cierra un trozo o si solo tira de una curva.
#[derive(Default)]
struct Contour {
    points: Vec<Point>,
    is_control: Vec<bool>,
}

fn contours(path: &Path) -> Vec<Contour> {
    let mut list: Vec<Contour> = Vec::new();
    for cmd in path.cmds() {
        if let PathCmd::MoveTo(p) = cmd {
            list.push(Contour { points: vec![*p], is_control: vec![false] });
            continue;
        }
        let Some(contour) = list.last_mut() else { continue };
        let mut add = |p: &Point, is_control| {
            contour.points.push(*p);
            contour.is_control.push(is_control);
        };
        match cmd {
            PathCmd::MoveTo(_) | PathCmd::Close => {}
            PathCmd::LineTo(p) => add(p, false),
            PathCmd::QuadTo(c, p) => {
                add(c, true);
                add(p, false);
            }
            PathCmd::CubicTo(a, b, p) => {
                add(a, true);
                add(b, true);
                add(p, false);
            }
        }
    }
    for contour in &mut list {
        // El último punto suele repetir el primero. Se deja solo uno, salvo que entre los dos haya una curva.
        while contour.points.len() > 1 && contour.points.last() == contour.points.first() && !contour.ends_in_curve() {
            contour.points.pop();
            contour.is_control.pop();
        }
    }
    list
}

impl Contour {
    fn ends_in_curve(&self) -> bool {
        self.is_control.len() > 1 && self.is_control[self.is_control.len() - 2]
    }

    /// Área con signo del polígono de sus puntos.
    fn area(&self) -> f32 {
        let next = self.points.iter().cycle().skip(1);
        self.points.iter().zip(next).map(|(a, b)| a.x * b.y - b.x * a.y).sum::<f32>() / 2.0
    }

    /// Añade a `out` el contorno separado `radius` hacia fuera.
    fn offset(&self, radius: f32, out: &mut Path) {
        let moved = self.moved(radius);
        let Some((_, start)) = moved.first() else { return };
        out.move_to(*start);
        let mut controls = Vec::with_capacity(2);
        // Se da la vuelta entera para acabar en el primer punto.
        for i in (1..moved.len()).chain([0]) {
            let (arrive, leave) = moved[i];
            if self.is_control[i] {
                controls.push(arrive);
                continue;
            }
            match controls[..] {
                [c] => out.quad_to(c, arrive),
                [a, b] => out.cubic_to(a, b, arrive),
                _ => out.line_to(arrive),
            }
            controls.clear();
            if leave != arrive {
                out.line_to(leave);
            }
        }
        out.close();
    }

    /// Dónde va a parar cada punto. Son dos sitios si la punta se corta: donde acaba un lado y donde empieza el
    /// siguiente.
    fn moved(&self, radius: f32) -> Vec<(Point, Point)> {
        let n = self.points.len();
        let edges: Vec<Option<(Point, f32)>> = (0..n)
            .map(|i| {
                let edge = self.points[(i + 1) % n] - self.points[i];
                let length = edge.length();
                (length > 0.0).then(|| (edge * (1.0 / length), length))
            })
            .collect();
        // Los puntos repetidos toman la dirección del lado más cercano que la tenga.
        let mut before = edges.iter().rev().copied().flatten().next();
        let mut after = edges.iter().copied().flatten().next();
        let mut outgoing = vec![None; n];
        for i in (0..n).rev() {
            after = edges[i].or(after);
            outgoing[i] = after;
        }
        (0..n)
            .map(|i| {
                let p = self.points[i];
                let sides = before.zip(outgoing[i]);
                before = edges[i].or(before);
                sides.map_or((p, p), |(a, b)| corner(p, a, b, radius, self.is_control[i]))
            })
            .collect()
    }
}

/// Mueve la esquina de dos lados, cada uno con su dirección y su longitud.
fn corner(
    p: Point,
    (a, a_len): (Point, f32),
    (b, b_len): (Point, f32),
    radius: f32,
    is_control: bool,
) -> (Point, Point) {
    let normal = |d: Point| Point::new(d.y, -d.x) * radius;
    let (na, nb) = (normal(a), normal(b));
    let cos = a.x * b.x + a.y * b.y;
    // Positivo si la esquina sobresale.
    let turn = (a.x * b.y - a.y * b.x) * radius.signum();
    if turn < 0.0 {
        // En una esquina hacia dentro los lados se cortan antes de llegar, pero nunca más allá de lo que miden.
        let limit = a_len.min(b_len) / radius.abs();
        let reach = ((1.0 - cos) / (1.0 + cos).max(1e-6)).sqrt();
        let scale = if reach > limit { limit / reach } else { 1.0 };
        let moved = p + (na + nb) * (scale / (1.0 + cos).max(1e-6));
        return (moved, moved);
    }
    // La punta mide 1/cos(mitad del giro) veces el radio.
    let miter = (2.0 / (1.0 + cos).max(1e-6)).sqrt();
    if miter <= MITER_LIMIT {
        let moved = p + (na + nb) * (1.0 / (1.0 + cos));
        (moved, moved)
    } else if is_control {
        let moved = p + (na + nb) * 0.5;
        (moved, moved)
    } else {
        (p + na, p + nb)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn polygon(points: &[(f32, f32)]) -> Path {
        let mut path = Path::new();
        path.move_to(Point::new(points[0].0, points[0].1));
        points[1..].iter().for_each(|(x, y)| path.line_to(Point::new(*x, *y)));
        path.close();
        path
    }

    fn bounds(path: &Path) -> [f32; 4] {
        path.bounds().map(|r| [r.x, r.y, r.right(), r.bottom()]).unwrap()
    }

    #[test]
    fn un_cuadrado_crece_por_los_cuatro_lados() {
        // Con 64 píxeles, uno por cada lado, en cualquiera de los dos sentidos.
        let points = [(0.0, 0.0), (10.0, 0.0), (10.0, 20.0), (0.0, 20.0)];
        let mut reversed = points;
        reversed.reverse();
        for points in [points, reversed] {
            assert_eq!(bounds(&embolden(&polygon(&points), 64.0)), [-1.0, -1.0, 11.0, 21.0]);
        }
    }

    #[test]
    fn los_agujeros_se_cierran() {
        let mut ring = polygon(&[(0.0, 0.0), (30.0, 0.0), (30.0, 30.0), (0.0, 30.0)]);
        ring.extend(&polygon(&[(10.0, 10.0), (10.0, 20.0), (20.0, 20.0), (20.0, 10.0)]));
        let bold = embolden(&ring, 64.0);
        let hole = Contour::area(&contours(&bold)[1]).abs();
        assert_eq!((bounds(&bold), hole), ([-1.0, -1.0, 31.0, 31.0], 64.0));
    }

    #[test]
    fn las_puntas_muy_afiladas_se_cortan() {
        let needle = polygon(&[(0.0, 0.0), (100.0, 2.0), (0.0, 4.0)]);
        let bold = bounds(&embolden(&needle, 64.0));
        assert!((100.0..101.1).contains(&bold[2]), "{bold:?}");
    }

    #[test]
    fn las_curvas_siguen_siendo_curvas_y_los_puntos_repetidos_no_estorban() {
        let mut path = Path::new();
        path.move_to(Point::new(0.0, 0.0));
        path.quad_to(Point::new(10.0, 0.0), Point::new(10.0, 10.0));
        path.line_to(Point::new(10.0, 10.0));
        path.cubic_to(Point::new(5.0, 10.0), Point::new(0.0, 5.0), Point::new(0.0, 0.0));
        path.close();
        let bold = embolden(&path, 64.0);
        let kinds =
            |p: &Path| p.cmds().iter().filter(|c| matches!(c, PathCmd::QuadTo(..) | PathCmd::CubicTo(..))).count();
        assert_eq!(kinds(&bold), 2);
        let [left, top, right, bottom] = bounds(&bold);
        assert!(left < 0.0 && top < 0.0 && right > 10.5 && bottom > 10.5, "{:?}", bounds(&bold));
        assert!(bold.cmds().iter().all(|c| !format!("{c:?}").contains("NaN")));
    }

    #[test]
    fn un_trazado_sin_area_no_falla() {
        for points in [&[(1.0, 1.0)][..], &[(1.0, 1.0), (1.0, 1.0)], &[(0.0, 0.0), (5.0, 0.0)]] {
            embolden(&polygon(points), 16.0);
        }
        assert!(embolden(&Path::new(), 16.0).is_empty());
    }
}
