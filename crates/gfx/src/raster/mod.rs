//! De un trazado a la cobertura de cada píxel.

mod flatten;
mod scan;

use std::ops::Range;

use faro_base::{FillRule, Path, Rect};

pub(crate) use flatten::{Cubic, TOLERANCE, View, is_finite, tolerance};
pub(crate) use scan::Scanner;

use crate::coverage::{Row, Shape};
use crate::stroke::{self, Stroke};
use crate::vector::Matrix;

/// El contorno del interior de un trazado transformado. Un trazado con coordenadas que no son números queda vacío.
pub(crate) fn fill<'a>(path: &'a Path, m: &'a Matrix, view: &'a View) -> impl Fn(&mut Scanner) + 'a {
    move |scanner| {
        if m.is_finite() && is_finite(path) {
            flatten::flatten(path, m, view, |a, b| scanner.add(a, b));
        }
    }
}

/// El contorno de un trazo.
pub(crate) fn stroke<'a>(
    path: &'a Path,
    stroke: &'a Stroke,
    m: &'a Matrix,
    view: &'a View,
) -> impl Fn(&mut Scanner) + 'a {
    move |scanner| {
        let dashes = stroke.most_dashes(m.max_scale(), view);
        stroke::outline(path, stroke, m, view, dashes, |contour| {
            let Some(last) = contour.last() else { return };
            let mut from = m.apply(*last);
            for p in contour {
                let to = m.apply(*p);
                scanner.add(from, to);
                from = to;
            }
        });
    }
}

/// La figura que encierra un contorno, en una zona. Se carga de una vez en el escáner; solo si es complicadísima y la zona
/// enorme se va cargando por franjas, según se piden las filas.
pub(crate) struct Trace<'a, L> {
    scanner: &'a mut Scanner,
    /// Añade al escáner todas las rectas del contorno.
    outline: L,
    area: Rect<i32>,
    view: View,
    rule: FillRule,
    /// Primera fila de la zona que no está cargada.
    pending: i32,
}

impl<'a, L: Fn(&mut Scanner)> Trace<'a, L> {
    pub fn new(scanner: &'a mut Scanner, outline: L, rule: FillRule, area: Rect<i32>, view: &View) -> Trace<'a, L> {
        let mut trace = Trace { scanner, outline, area, view: *view, rule, pending: area.y };
        trace.load(area);
        trace
    }

    /// Carga una zona, si cabe.
    fn load(&mut self, area: Rect<i32>) {
        self.scanner.begin(area, &self.view, self.rule);
        (self.outline)(self.scanner);
        self.scanner.finish();
        self.pending = if self.scanner.fits() { area.bottom() } else { area.y };
    }

    /// Rectángulo que contiene la figura entera, aunque se salga de la zona.
    pub fn extent(&self) -> Rect<i32> {
        self.scanner.extent()
    }
}

impl<L: Fn(&mut Scanner)> Shape for Trace<'_, L> {
    fn rows(&self) -> Range<i32> {
        if self.pending < self.area.bottom() { self.area.y..self.area.bottom() } else { self.scanner.rows() }
    }

    fn row(&mut self, y: i32, left: i32, right: i32, out: &mut Row) {
        if y >= self.pending {
            let rows = self.scanner.most_rows().min(self.area.bottom() - y);
            self.load(Rect { y, height: rows, ..self.area });
        }
        self.scanner.row(y, left, right, out);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use faro_base::{Affine, Point, Rng};
    use scan::Limits;

    const WHOLE: Rect<i32> = Rect::new(0, 0, 90, 70);

    fn point(rng: &mut Rng) -> Point {
        Point::new(rng.f32() * 140.0 - 20.0, rng.f32() * 110.0 - 20.0)
    }

    /// La cobertura de una zona con unos topes de memoria.
    fn cover(path: &Path, rule: FillRule, area: Rect<i32>, limits: Limits) -> Vec<Vec<u8>> {
        let mut scanner = Scanner::default();
        scanner.limits = limits;
        let (m, view) = (Matrix::from(&Affine::IDENTITY), View::new(&WHOLE, 0.0));
        let mut shape = Trace::new(&mut scanner, fill(path, &m, &view), rule, area, &view);
        let rows = shape.rows();
        let row = |y| {
            let (mut row, mut out) = (Row::default(), Vec::new());
            if rows.contains(&y) {
                shape.row(y, area.x, area.right(), &mut row);
            }
            row.view().expand(area.x, area.right(), &mut out);
            out
        };
        (area.y..area.bottom()).map(row).collect()
    }

    #[test]
    fn un_trazado_abarrotado_se_parece_al_exacto() {
        let mut circle = Path::new();
        circle.arc(Point::new(45.0, 35.0), 30.0, 25.0, 0.0, 0.0, std::f32::consts::TAU);
        circle.arc(Point::new(45.0, 35.0), 10.0, 10.0, 0.0, 0.0, std::f32::consts::TAU);
        for rule in [FillRule::NonZero, FillRule::EvenOdd] {
            let exact = cover(&circle, rule, WHOLE, Limits::default());
            let crowded = cover(&circle, rule, WHOLE, Limits { edges: 5, ..Limits::default() });
            let worst = exact.concat().iter().zip(crowded.concat()).map(|(a, b)| a.abs_diff(b)).max();
            assert!(worst <= Some(1), "sin solapes es lo mismo, y se separa {worst:?}");
        }
    }

    #[test]
    fn un_trazado_abarrotado_sale_igual_por_franjas_y_en_cada_baldosa() {
        faro_base::rng::check("trazado abarrotado", 40, |rng| {
            let mut path = Path::new();
            for _ in 0..30 {
                match rng.below(4) {
                    0 => path.move_to(point(rng)),
                    1 => path.quad_to(point(rng), point(rng)),
                    _ => path.line_to(point(rng)),
                }
            }
            let rule = if rng.chance(0.5) { FillRule::NonZero } else { FillRule::EvenOdd };
            let edges = 10;
            let whole = cover(&path, rule, WHOLE, Limits { edges, cells: 1 << 20 });
            // Con sitio para siete filas cada vez.
            let bands = cover(&path, rule, WHOLE, Limits { edges, cells: 91 * 7 });
            assert_eq!(whole, bands);
            let tile = Rect::new(rng.below(40) as i32, rng.below(30) as i32, 1 + rng.below(50) as i32, 40);
            let part = cover(&path, rule, tile, Limits { edges, cells: 1 << 20 });
            for (row, y) in part.iter().zip(tile.y..) {
                assert_eq!(row[..], whole[y as usize][tile.x as usize..tile.right() as usize], "fila {y} de {tile:?}");
            }
        });
    }
}
