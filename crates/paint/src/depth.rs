//! El orden de lo que está a distinta profundidad: `transform-style: preserve-3d`.
//!
//! Lo de un contexto 3D no se pinta por el orden del documento, sino de lo más lejano a lo más cercano, y si dos planos se cruzan, de cada uno se ve la
//! parte que queda delante (CSS Transforms 2 §4). Se reparten en un árbol: cada plano separa lo que tiene delante de lo que tiene detrás, y parte en dos
//! lo que lo atraviesa. Es lo que hace también Chromium.

use std::sync::Arc;

use faro_base::{Affine, Path, Rect};
use faro_css::values::Matrix4;

/// Planos que se ordenan de verdad. Comparar cada uno con los demás cuesta lo que su cuadrado: si hay más, se ponen por la profundidad de su centro.
const MAX_FLATS: usize = 400;

/// Trozos en los que pueden acabar. Con más, lo mismo.
const MAX_PIECES: usize = 2000;

/// Lo que se puede apartar un punto de un plano para contar como que está en él, en píxeles de CSS. Las caras de un cubo se tocan.
const SLACK: f64 = 0.05;

/// Lo más cerca de quien mira que se llega a ver algo, como en la lente.
const NEAREST: f64 = 1.0 / 4096.0;

/// Un rectángulo puesto en el espacio.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Flat {
    /// De sus coordenadas a las de donde empieza el contexto 3D, con la profundidad.
    pub since: Matrix4,
    /// Lo que ocupa, en las suyas.
    pub area: Rect,
}

impl Flat {
    /// Lo que ocupa visto desde donde empieza el contexto 3D. `None` si no se ve.
    pub fn seen(&self) -> Option<Rect> {
        let points = Polygon::new(0, self)?.points;
        let edge = |i: usize, pick: fn(f64, f64) -> f64| points.iter().map(|p| p[i]).reduce(pick).unwrap_or(0.0) as f32;
        Some(Rect::from_edges(edge(0, f64::min), edge(1, f64::min), edge(0, f64::max), edge(1, f64::max)))
    }
}

/// Por dónde se corta algo que atraviesa otro plano: una recta, y de qué lado se ve.
///
/// El corte no se suaviza: cada píxel es de una de las dos partes. Con dos bordes suaves, uno contra el otro, se vería por la junta lo que hay detrás.
#[derive(Clone, Copy, PartialEq, Debug)]
pub(crate) struct Cut {
    /// Los números de `a·x + b·y + c`.
    line: [f64; 3],
    /// Se ve donde la cuenta no sale negativa. Si no, donde sí.
    is_ahead: bool,
}

impl Cut {
    /// El mismo corte en otras coordenadas. `back` pasa las nuevas a las que tiene.
    fn through(&self, back: &Affine) -> Cut {
        let [a, b, c] = self.line;
        let m = [back.a, back.b, back.c, back.d, back.e, back.f].map(f64::from);
        let line = [a * m[0] + b * m[1], a * m[2] + b * m[3], a * m[4] + b * m[5] + c];
        Cut { line, ..*self }
    }

    /// Cuánto más abajo está otro, si son el mismo. `None` si no se puede saber: los de arriba abajo no se distinguen.
    pub fn lowered(&self, other: &Cut) -> Option<f32> {
        let by = (self.line[2] - other.line[2]) / self.line[1];
        (self.line[1].abs() > 1e-6).then_some(by as f32)
    }

    /// Es el mismo que otro que está `by` más abajo.
    pub fn is_lowered(&self, other: &Cut, by: f32) -> bool {
        let moved = [self.line[0], self.line[1], self.line[2] - self.line[1] * f64::from(by)];
        let is_near = moved.iter().zip(&other.line).all(|(a, b)| (a - b).abs() <= 1e-3);
        is_near && self.is_ahead == other.is_ahead
    }

    /// Qué píxeles de una fila se ven, desde uno hasta otro sin contarlo.
    fn span(&self, y: i32, (from, to): (i32, i32)) -> (i32, i32) {
        let [a, b, c] = self.line;
        let rest = b * (f64::from(y) + 0.5) + c;
        if a == 0.0 {
            return if (rest >= 0.0) == self.is_ahead { (from, to) } else { (from, from) };
        }
        // Dónde cambia de lado, y el primer píxel con el centro más allá. El de justo encima es del lado que no sale negativo.
        let at = -rest / a - 0.5;
        let first = if a > 0.0 { at.ceil() } else { at.floor() + 1.0 };
        let first = first.clamp(f64::from(from), f64::from(to)) as i32;
        if (a > 0.0) == self.is_ahead { (first, to) } else { (from, first) }
    }
}

/// Los píxeles de una zona que dejan ver varios cortes, como una figura sin medios píxeles. `to_device` pasa las coordenadas en las que están a los
/// píxeles.
pub(crate) fn pixels(cuts: &[Cut], to_device: &Affine, area: Rect<i32>) -> Path {
    let mut path = Path::new();
    let Some(back) = to_device.invert() else { return path };
    let cuts: Vec<Cut> = cuts.iter().map(|cut| cut.through(&back)).collect();
    let mut add = |(from, to): (i32, i32), top: i32, bottom: i32| {
        if from < to && top < bottom {
            path.add_rect(Rect::new(from, top, to - from, bottom - top).to_f32());
        }
    };
    // Las filas seguidas que dejan ver lo mismo van juntas.
    let (mut last, mut top) = ((area.x, area.x), area.y);
    for y in area.y..area.bottom() {
        let span = cuts.iter().fold((area.x, area.right()), |span, cut| cut.span(y, span));
        if span != last {
            add(last, top, y);
            (last, top) = (span, y);
        }
    }
    add(last, top, area.bottom());
    path
}

/// Algo que hay que pintar: cuál de los planos, y por dónde se corta. Sin cortes, entero.
#[derive(Clone, Debug)]
pub(crate) struct Piece {
    pub flat: usize,
    /// Los que tienen el mismo número están en el mismo plano, y lo que llevan va por el orden del documento.
    pub level: usize,
    pub cuts: Option<Arc<[Cut]>>,
}

type Vec3 = [f64; 3];

fn dot(a: &Vec3, b: &Vec3) -> f64 {
    a[0] * b[0] + a[1] * b[1] + a[2] * b[2]
}

/// Un trozo de un plano, ya visto desde donde se mira.
struct Polygon {
    flat: usize,
    points: Vec<Vec3>,
    /// Hacia quien mira.
    normal: Vec3,
    /// Lo que da la normal por cualquiera de sus puntos.
    at: f64,
    cuts: Vec<Cut>,
}

impl Polygon {
    /// `None` si queda detrás de quien mira o se ve de canto.
    fn new(index: usize, flat: &Flat) -> Option<Polygon> {
        let (m, r) = (&flat.since.0, &flat.area);
        // Algo sin tamaño también está en un plano.
        let [x, y, right, bottom] = [r.x, r.y, r.x + r.width.max(1.0), r.y + r.height.max(1.0)].map(f64::from);
        let corners = [(x, y), (right, y), (right, bottom), (x, bottom)]
            .map(|(x, y)| [0, 1, 2, 3].map(|i| m[i] * x + m[i + 4] * y + m[i + 12]));
        let mut points: Vec<Vec3> = Vec::with_capacity(5);
        for (i, to) in corners.iter().enumerate() {
            let from = &corners[(i + 3) % 4];
            let (before, after) = (from[3] - NEAREST, to[3] - NEAREST);
            let mut add = |p: [f64; 4]| points.push([p[0] / p[3], p[1] / p[3], p[2] / p[3]]);
            if (before < 0.0) != (after < 0.0) {
                let k = before / (before - after);
                add([0, 1, 2, 3].map(|i| from[i] + (to[i] - from[i]) * k));
            }
            if after >= 0.0 {
                add(*to);
            }
        }
        // La suma de lo que gira cada lado: vale aunque alguno no mida nada.
        let mut normal = [0.0; 3];
        for (i, b) in points.iter().enumerate() {
            let a = &points[(i + points.len() - 1) % points.len()];
            for (k, n) in normal.iter_mut().enumerate() {
                let (u, v) = ((k + 1) % 3, (k + 2) % 3);
                *n += (a[u] - b[u]) * (a[v] + b[v]);
            }
        }
        let size = dot(&normal, &normal).sqrt();
        if size < 1e-9 || normal[2].abs() < size * 1e-6 {
            return None;
        }
        let normal = normal.map(|n| n / size * normal[2].signum());
        let count = points.len() as f64;
        let at = points.iter().map(|p| dot(&normal, p)).sum::<f64>() / count;
        Some(Polygon { flat: index, points, normal, at, cuts: Vec::new() })
    }

    /// Cuánto queda por delante de este plano un punto.
    fn ahead(&self, p: &Vec3) -> f64 {
        dot(&self.normal, p) - self.at
    }

    fn depth(&self) -> f64 {
        self.points.iter().map(|p| p[2]).sum::<f64>() / self.points.len().max(1) as f64
    }

    /// Por dónde lo corta otro plano, y lo que queda delante y detrás de él.
    fn split(self, by: &Polygon) -> [Polygon; 2] {
        // Su profundidad en cada punto de la pantalla sale de su propio plano.
        let k = by.normal[2] / self.normal[2];
        let line = [by.normal[0] - self.normal[0] * k, by.normal[1] - self.normal[1] * k, self.at * k - by.at];
        [true, false].map(|is_ahead| {
            let mut points = Vec::with_capacity(self.points.len() + 1);
            let side = |p: &Vec3| if is_ahead { by.ahead(p) } else { -by.ahead(p) };
            for (i, to) in self.points.iter().enumerate() {
                let from = &self.points[(i + self.points.len() - 1) % self.points.len()];
                let (before, after) = (side(from), side(to));
                if (before < 0.0) != (after < 0.0) {
                    let k = before / (before - after);
                    points.push([0, 1, 2].map(|i| from[i] + (to[i] - from[i]) * k));
                }
                if after >= 0.0 {
                    points.push(*to);
                }
            }
            let mut cuts = self.cuts.clone();
            cuts.push(Cut { line, is_ahead });
            Polygon { flat: self.flat, points, normal: self.normal, at: self.at, cuts }
        })
    }
}

/// En qué orden se pinta lo que está en varios planos, que llegan en el del documento. `None` si están todos en el mismo.
pub(crate) fn sort(flats: &[Flat]) -> Option<Vec<Piece>> {
    // Casi siempre no hay profundidad ninguna: solo se ha pedido por si acaso.
    if flats.iter().all(|flat| [2, 6, 14].iter().all(|i| flat.since.0[*i] == 0.0)) {
        return None;
    }
    let polygons = || flats.iter().enumerate().filter_map(|(i, flat)| Polygon::new(i, flat)).collect::<Vec<_>>();
    let mut out = Vec::new();
    let mut left = MAX_PIECES;
    if flats.len() > MAX_FLATS || !arrange(polygons(), &mut left, &mut out) {
        let mut all: Vec<(f64, usize)> = polygons().iter().map(|p| (p.depth(), p.flat)).collect();
        all.sort_by(|a, b| a.0.total_cmp(&b.0));
        out = all.into_iter().map(|(_, flat)| Piece { flat, level: flat, cuts: None }).collect();
    }
    let has_order = out.windows(2).any(|pair| pair[0].level != pair[1].level);
    has_order.then_some(out)
}

/// Pone lo de detrás del primero, lo que está en su mismo plano y lo de delante. Devuelve `false` si salen demasiados trozos.
fn arrange(polygons: Vec<Polygon>, left: &mut usize, out: &mut Vec<Piece>) -> bool {
    let mut polygons = polygons.into_iter();
    let Some(first) = polygons.next() else { return true };
    let (mut behind, mut ahead, mut level) = (Vec::new(), Vec::new(), Vec::new());
    for polygon in polygons {
        let sides = polygon.points.iter().map(|p| first.ahead(p));
        let (low, high) = sides.fold((0.0f64, 0.0f64), |(low, high), v| (low.min(v), high.max(v)));
        match (low < -SLACK, high > SLACK) {
            (false, false) => level.push(polygon),
            (false, true) => ahead.push(polygon),
            (true, false) => behind.push(polygon),
            (true, true) => {
                let [front, back] = polygon.split(&first);
                ahead.push(front);
                behind.push(back);
            }
        }
    }
    let here = 1 + level.len();
    if *left < here + behind.len() + ahead.len() {
        return false;
    }
    *left -= here;
    if !arrange(behind, left, out) {
        return false;
    }
    let start = out.len();
    let piece = |p: Polygon| Piece { flat: p.flat, level: start, cuts: (!p.cuts.is_empty()).then(|| p.cuts.into()) };
    out.extend(std::iter::once(first).chain(level).map(piece));
    arrange(ahead, left, out)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn flat(since: Matrix4) -> Flat {
        Flat { since, area: Rect::new(-50.0, -50.0, 100.0, 100.0) }
    }

    fn turned(degrees: f64) -> Matrix4 {
        let (sin, cos) = degrees.to_radians().sin_cos();
        let mut m = Matrix4::IDENTITY;
        (m.0[0], m.0[2], m.0[8], m.0[10]) = (cos, -sin, sin, cos);
        m
    }

    fn order(pieces: &[Piece]) -> Vec<(usize, bool)> {
        pieces.iter().map(|piece| (piece.flat, piece.cuts.is_some())).collect()
    }

    #[test]
    fn lo_lejano_va_antes() {
        let at = |z: f64| flat(Matrix4::translate(0.0, 0.0, z));
        let pieces = sort(&[at(0.0), at(30.0), at(-10.0), at(0.0)]).expect("cambia el orden");
        assert_eq!(order(&pieces), [(2, false), (0, false), (3, false), (1, false)]);
        let together: Vec<bool> = pieces.windows(2).map(|pair| pair[0].level == pair[1].level).collect();
        assert_eq!(together, [false, true, false], "los del mismo plano van juntos");
        assert!(sort(&[at(0.0), at(0.0)]).is_none());
    }

    #[test]
    fn lo_que_se_cruza_se_parte() {
        let pieces = sort(&[flat(Matrix4::IDENTITY), flat(turned(40.0))]).expect("se cruzan");
        assert_eq!(order(&pieces), [(1, true), (0, false), (1, true)]);
        // Entre las dos partes tapan todos los píxeles, y cada uno una sola vez.
        let area = Rect::new(-8, -3, 20, 7);
        let size = |piece: &Piece| {
            let path = pixels(piece.cuts.as_deref().expect("tiene corte"), &Affine::IDENTITY, area);
            let bounds = path.bounds().expect("se ve algo");
            (bounds.x, bounds.right(), bounds.height)
        };
        // Girado así, lo de la izquierda se acerca.
        assert_eq!((size(&pieces[0]), size(&pieces[2])), ((0.0, 12.0, 7.0), (-8.0, 0.0, 7.0)));
    }

    #[test]
    fn un_cubo_no_se_corta() {
        let out = Matrix4::translate(0.0, 0.0, 50.0);
        let faces: Vec<Flat> =
            [0.0, 90.0, 180.0, 270.0].iter().map(|a| flat(turned(20.0 + a).then_inner(&out))).collect();
        let pieces = sort(&faces).expect("cambia el orden");
        assert!(pieces.iter().all(|piece| piece.cuts.is_none()), "{pieces:?}");
        // La que mira hacia delante es la última de las que la tocan.
        let place = |flat: usize| pieces.iter().position(|piece| piece.flat == flat);
        assert!(place(0) > place(2));
    }
}
