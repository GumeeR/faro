//! La cobertura contra una referencia que no comparte código ni método: muchas rebanadas horizontales infinitamente
//! finas, cada una con sus cruces calculados y ordenados por separado.

use faro_base::rng::check;
use faro_base::{Affine, Color, FillRule, Path, Point, Rect, Rng};
use faro_gfx::{Canvas, Surface};

const SIDE: usize = 14;
/// Rebanadas por fila de píxeles.
const SLICES: usize = 512;

/// Cobertura exacta en horizontal y con `SLICES` muestras en vertical.
fn reference(points: &[Vec<Point>], rule: FillRule) -> Vec<f64> {
    let mut out = vec![0.0; SIDE * SIDE];
    for slice in 0..SIDE * SLICES {
        let y = (slice as f64 + 0.5) / SLICES as f64;
        let mut hits: Vec<(f64, i32)> = Vec::new();
        for contour in points {
            for (i, a) in contour.iter().enumerate() {
                let b = contour[(i + 1) % contour.len()];
                let [ax, ay, bx, by] = [a.x, a.y, b.x, b.y].map(f64::from);
                if (ay <= y) != (by <= y) {
                    hits.push((ax + (y - ay) / (by - ay) * (bx - ax), if by > ay { 1 } else { -1 }));
                }
            }
        }
        hits.sort_by(|a, b| a.0.total_cmp(&b.0));
        let mut winding = 0;
        for pair in hits.windows(2) {
            winding += pair[0].1;
            let inside = match rule {
                FillRule::NonZero => winding != 0,
                FillRule::EvenOdd => winding % 2 != 0,
            };
            if inside {
                for x in 0..SIDE {
                    let overlap = pair[1].0.min(x as f64 + 1.0) - pair[0].0.max(x as f64);
                    out[slice / SLICES * SIDE + x] += overlap.max(0.0) / SLICES as f64;
                }
            }
        }
    }
    out
}

fn draw(points: &[Vec<Point>], rule: FillRule) -> Vec<u8> {
    let mut path = Path::new();
    for contour in points {
        path.move_to(contour[0]);
        contour[1..].iter().for_each(|&p| path.line_to(p));
        path.close();
    }
    let mut surface = Surface::new(SIDE as u32, SIDE as u32);
    Canvas::new(&mut surface).fill_path(&path, rule, Color::BLACK);
    surface.pixels().iter().map(|p| p[3]).collect()
}

fn compare(points: &[Vec<Point>], rule: FillRule, tolerance: f64) {
    let (expected, got) = (reference(points, rule), draw(points, rule));
    for (i, (e, g)) in expected.iter().zip(&got).enumerate() {
        let difference = (e * 255.0 - f64::from(*g)).abs();
        assert!(
            difference <= tolerance,
            "píxel ({}, {}) con {rule:?}: se esperaba {:.2} y sale {g}\n{points:?}",
            i % SIDE,
            i / SIDE,
            e * 255.0
        );
    }
}

fn random_points(rng: &mut Rng, snap: f32) -> Vec<Vec<Point>> {
    let contours = 1 + rng.below(3);
    let coordinate = |rng: &mut Rng| {
        let v = rng.f32() * (SIDE as f32 + 4.0) - 2.0;
        if snap > 0.0 { (v / snap).round() * snap } else { v }
    };
    (0..contours)
        .map(|_| (0..3 + rng.below(7)).map(|_| Point::new(coordinate(rng), coordinate(rng))).collect())
        .collect()
}

#[test]
fn poligonos_al_azar_que_se_cruzan() {
    check("polígonos", 400, |rng| {
        let points = random_points(rng, 0.0);
        compare(&points, FillRule::NonZero, 1.6);
        compare(&points, FillRule::EvenOdd, 1.6);
    });
}

#[test]
fn vertices_en_las_juntas_de_los_pixeles() {
    // Con coordenadas redondas abundan las rectas que coinciden, los vértices sobre otras rectas y las horizontales.
    for snap in [1.0, 0.5, 0.25] {
        check("vértices redondos", 200, |rng| {
            let points = random_points(rng, snap);
            compare(&points, FillRule::NonZero, 1.6);
            compare(&points, FillRule::EvenOdd, 1.6);
        });
    }
}

#[test]
fn figuras_diminutas_dentro_de_un_pixel() {
    check("diminutas", 300, |rng| {
        let (x, y) = (rng.f32() * 10.0 + 1.0, rng.f32() * 10.0 + 1.0);
        let points: Vec<Vec<Point>> =
            (0..3).map(|_| (0..4).map(|_| Point::new(x + rng.f32() * 1.5, y + rng.f32() * 1.5)).collect()).collect();
        compare(&points, FillRule::NonZero, 1.6);
        compare(&points, FillRule::EvenOdd, 1.6);
    });
}

#[test]
fn un_rectangulo_da_lo_mismo_como_trazado() {
    check("rectángulo", 200, |rng| {
        let (x, y) = (rng.f32() * 6.0, rng.f32() * 6.0);
        let r = Rect::new(x, y, rng.f32() * 8.0, rng.f32() * 8.0);
        let (mut direct, mut path) = (Surface::new(16, 16), Surface::new(16, 16));
        Canvas::new(&mut direct).fill_rect(r, Color::BLACK);
        Canvas::new(&mut path).fill_path(&Path::rect(r), FillRule::NonZero, Color::BLACK);
        for (a, b) in direct.pixels().iter().zip(path.pixels()) {
            assert!(a[3].abs_diff(b[3]) <= 1, "{r:?}: {a:?} y {b:?}");
        }
    });
}

#[test]
fn el_area_se_conserva_al_mover_la_figura() {
    let circle = Path::ellipse(Point::new(0.0, 0.0), 11.3, 7.9);
    let exact = std::f64::consts::PI * 11.3 * 7.9;
    check("área", 100, |rng| {
        let mut surface = Surface::new(40, 40);
        let mut canvas = Canvas::new(&mut surface);
        let place = Affine::translate(18.0 + rng.f32() * 4.0, 18.0 + rng.f32() * 4.0);
        canvas.set_transform(place.then_inner(&Affine::rotate(rng.f32() * 6.3)));
        canvas.fill_path(&circle, FillRule::NonZero, Color::BLACK);
        let area = surface.pixels().iter().map(|p| f64::from(p[3])).sum::<f64>() / 255.0;
        assert!((area - exact).abs() < exact * 2e-3, "{area:.3} en vez de {exact:.3}");
    });
}
