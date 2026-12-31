//! Los trazos contra referencias que no comparten código ni método: con extremos y uniones redondos, por ejemplo, un trazo
//! es todo lo que está a menos de medio grosor de la línea, y eso se mide punto por punto.

use faro_base::rng::check;
use faro_base::{Affine, Color, Path, PathCmd, Point, Rng};
use faro_gfx::{Canvas, LineCap, LineJoin, Stroke, Surface};

const SIDE: usize = 32;

/// Puntos que se miden en cada recta o curva.
const SAMPLES: usize = 160;

/// Una línea retorcida: esquinas, curvas, puntos repetidos y tramos que vuelven por donde han venido.
fn random_line(rng: &mut Rng) -> Path {
    let mut path = Path::new();
    // Con múltiplos de cuatro, los tramos que vuelven lo hacen con el rumbo exactamente opuesto.
    let step = if rng.chance(0.5) { 4.0 } else { 0.0 };
    // En las pequeñas, la línea es mucho más gruesa que lo que dibuja.
    let size = if rng.chance(0.3) { 5.0 } else { 40.0 };
    let snap = |v: f32, step: f32| if step > 0.0 { (v / step).round() * step } else { v };
    for _ in 0..1 + rng.below(2) {
        let coordinate = |rng: &mut Rng| 16.0 + snap((rng.f32() - 0.5) * size, step * size / 40.0);
        let point = |rng: &mut Rng| Point::new(coordinate(rng), coordinate(rng));
        let (mut before, mut at) = (point(rng), point(rng));
        path.move_to(at);
        for _ in 0..1 + rng.below(5) {
            let to = match rng.below(8) {
                0 => at,
                1 => before,
                2 | 3 => at.lerp(before, snap(rng.f32() * 1.5, step / 16.0)),
                _ => point(rng),
            };
            match rng.below(5) {
                0 => path.quad_to(point(rng), to),
                1 => path.cubic_to(point(rng), point(rng), to),
                _ => path.line_to(to),
            }
            (before, at) = (at, to);
        }
        if rng.chance(0.4) {
            path.close();
        }
    }
    path
}

fn random_transform(rng: &mut Rng) -> Affine {
    let mut size = || 0.5 + rng.f32() * 1.5;
    let scale = Affine::scale(size(), size());
    if rng.chance(0.4) {
        return Affine::IDENTITY;
    }
    let middle = SIDE as f32 / 2.0;
    let turn = Affine::rotate(rng.f32() * 6.3).then_inner(&scale).then_inner(&Affine::rotate(rng.f32() * 6.3));
    Affine::translate(middle, middle).then_inner(&turn).then_inner(&Affine::translate(-middle, -middle))
}

/// Las rectas y curvas de una línea, cada una con sus puntos y con la marca de si empieza un subtrazado.
fn pieces(path: &Path) -> Vec<(Vec<Point>, bool)> {
    let (mut out, mut at, mut start, mut first) = (Vec::new(), Point::default(), Point::default(), true);
    for cmd in path.cmds() {
        let to = match *cmd {
            PathCmd::MoveTo(p) => {
                (at, start, first) = (p, p, true);
                continue;
            }
            PathCmd::LineTo(p) | PathCmd::QuadTo(_, p) | PathCmd::CubicTo(_, _, p) => p,
            PathCmd::Close => start,
        };
        let between = |i: usize| {
            let t = i as f32 / SAMPLES as f32;
            match *cmd {
                PathCmd::QuadTo(c, _) => at.lerp(c, t).lerp(c.lerp(to, t), t),
                PathCmd::CubicTo(a, b, _) => {
                    let middle = a.lerp(b, t);
                    at.lerp(a, t).lerp(middle, t).lerp(middle.lerp(b.lerp(to, t), t), t)
                }
                _ => at.lerp(to, t),
            }
        };
        out.push(((0..=SAMPLES).map(between).collect(), first));
        (at, first) = (to, false);
    }
    out
}

/// Los puntos de la línea que caen en un guion y la mayor distancia entre dos seguidos.
fn on_dash(path: &Path, stroke: &Stroke) -> (Vec<Point>, f64) {
    let (mut out, mut gap, mut distance) = (Vec::new(), 0.0f64, 0.0);
    let period: f64 = stroke.dash.iter().map(|&v| f64::from(v)).sum::<f64>().max(f64::MIN_POSITIVE);
    for (points, first) in pieces(path) {
        if first {
            distance = 0.0;
        }
        for (i, &p) in points.iter().enumerate() {
            if i > 0 {
                let step = f64::from((p - points[i - 1]).length());
                gap = gap.max(step);
                distance += step;
            }
            let mut place = (distance + f64::from(stroke.dash_offset)).rem_euclid(period);
            let index = stroke.dash.iter().take_while(|&&v| {
                place -= f64::from(v);
                place >= 0.0
            });
            if index.count() % 2 == 0 {
                out.push(p);
            }
        }
    }
    (out, gap)
}

fn draw(path: &Path, stroke: &Stroke, transform: &Affine) -> Vec<u8> {
    let mut surface = Surface::new(SIDE as u32, SIDE as u32);
    let mut canvas = Canvas::new(&mut surface);
    canvas.set_transform(*transform);
    canvas.stroke_path(path, stroke, Color::BLACK);
    surface.pixels().iter().map(|p| p[3]).collect()
}

#[test]
fn un_trazo_redondo_es_lo_que_esta_cerca_de_la_linea() {
    check("trazos redondos", 400, |rng| {
        let (path, transform) = (random_line(rng), random_transform(rng));
        let dash = if rng.chance(0.5) {
            (0..2 * (1 + rng.below(2))).map(|_| 0.5 + rng.f32() * 12.0).collect()
        } else {
            vec![]
        };
        let (width, dash_offset) = (0.5 + rng.f32() * 16.0, rng.f32() * 40.0 - 20.0);
        let stroke =
            Stroke { width, cap: LineCap::Round, join: LineJoin::Round, dash, dash_offset, ..Stroke::default() };
        let (points, gap) = on_dash(&path, &stroke);
        let got = draw(&path, &stroke, &transform);

        // Lo más que puede alejarse un punto de un píxel de su centro, medido en el espacio de la línea.
        let m = transform;
        let [a, b, c, d] = [m.a, m.b, m.c, m.d].map(f64::from);
        let (squares, area) = (a * a + b * b + c * c + d * d, (a * d - b * c).abs());
        let narrow = ((squares - (squares * squares - 4.0 * area * area).max(0.0).sqrt()) / 2.0).sqrt();
        let margin = (std::f64::consts::FRAC_1_SQRT_2 + 0.1) / narrow + gap;
        let back = transform.invert().expect("no aplasta el plano");
        for (i, &alpha) in got.iter().enumerate() {
            let (x, y) = (i % SIDE, i / SIDE);
            let center = back.apply(Point::new(x as f32 + 0.5, y as f32 + 0.5));
            let nearest = points.iter().map(|&p| (p - center).dot(p - center)).fold(f32::INFINITY, f32::min);
            let inside = f64::from(width) / 2.0 - f64::from(nearest).sqrt();
            let right = if inside > margin { alpha >= 254 } else { inside > -margin || alpha == 0 };
            assert!(
                right,
                "píxel ({x}, {y}), {inside:.2} hacia dentro: sale {alpha}\n{path:?}\n{stroke:?}\n{transform:?}"
            );
        }
    });
}

#[test]
fn un_trazo_tapa_lo_de_cada_una_de_sus_partes() {
    check("trazos por partes", 400, |rng| {
        let (path, transform) = (random_line(rng), random_transform(rng));
        let part = Stroke::new(0.5 + rng.f32() * 16.0);
        let whole = Stroke {
            cap: *rng.pick(&[LineCap::Butt, LineCap::Round, LineCap::Square]),
            join: *rng.pick(&[LineJoin::Miter, LineJoin::Round, LineJoin::Bevel]),
            miter_limit: 1.0 + rng.f32() * 20.0,
            ..part.clone()
        };
        let all = draw(&path, &whole, &transform);
        let mut at = Point::default();
        let mut start = at;
        for cmd in path.cmds() {
            let mut single = Path::new();
            single.move_to(at);
            match *cmd {
                PathCmd::MoveTo(p) => (at, start) = (p, p),
                PathCmd::LineTo(p) => single.line_to(p),
                PathCmd::QuadTo(c, p) => single.quad_to(c, p),
                PathCmd::CubicTo(a, b, p) => single.cubic_to(a, b, p),
                PathCmd::Close => single.line_to(start),
            }
            at = if matches!(cmd, PathCmd::MoveTo(_)) { at } else { single.current().unwrap_or(at) };
            for (i, (&all, &one)) in all.iter().zip(&draw(&single, &part, &transform)).enumerate() {
                let (x, y) = (i % SIDE, i / SIDE);
                assert!(
                    all.saturating_add(3) >= one,
                    "píxel ({x}, {y}): {all} y no {one}\n{cmd:?} de {path:?}\n{whole:?}\n{transform:?}"
                );
            }
        }
    });
}

#[test]
fn un_punto_esta_en_el_trazo_si_se_pinta() {
    // Para saber si un punto está en el trazo solo se mira lo que lo rodea, y casi todas las curvas quedan fuera de la
    // vista; al pintarlo se ven enteras.
    check("puntos de un trazo", 400, |rng| {
        let (path, transform) = (random_line(rng), random_transform(rng));
        let stroke = Stroke {
            width: 0.5 + rng.f32() * 12.0,
            cap: *rng.pick(&[LineCap::Butt, LineCap::Round, LineCap::Square]),
            join: *rng.pick(&[LineJoin::Miter, LineJoin::Round, LineJoin::Bevel]),
            miter_limit: 1.0 + rng.f32() * 20.0,
            dash: (0..2 * rng.below(3)).map(|_| 0.5 + rng.f32() * 12.0).collect(),
            dash_offset: rng.f32() * 40.0 - 20.0,
        };
        let painted = draw(&path, &stroke, &transform);
        for _ in 0..40 {
            let (x, y) = (rng.below(SIDE), rng.below(SIDE));
            let inside = stroke.contains(&path, &transform, Point::new(x as f32 + 0.5, y as f32 + 0.5));
            let alpha = painted[y * SIDE + x];
            assert!(
                if inside { alpha > 0 } else { alpha < 255 },
                "píxel ({x}, {y}): sale {alpha} y dentro es {inside}\n{path:?}\n{stroke:?}\n{transform:?}"
            );
        }
    });
}

/// Casillas en que se divide cada píxel, por lado, para ver qué tapa una curva.
const FINE: usize = 16;

/// Separación de los puntos que se miran, en casillas.
const SPACING: f64 = 0.35;

/// Casillas de cada píxel por cuyo centro, poco más o menos, pasa la perpendicular a una curva mientras la recorre.
fn swept(points: [Point; 4], radius: f64) -> Vec<usize> {
    type Vector = [f64; 2];
    let points = points.map(|p| [p.x, p.y].map(f64::from));
    let mix = |a: Vector, b: Vector, t: f64| [0, 1].map(|i| a[i] + (b[i] - a[i]) * t);
    // Los dos extremos de la perpendicular en un punto de la curva.
    let bar = |t: f64| {
        let [a, b, c] = [0, 1, 2].map(|i| mix(points[i], points[i + 1], t));
        let (d, e) = (mix(a, b, t), mix(b, c, t));
        let (v, middle) = ([e[0] - d[0], e[1] - d[1]], mix(d, e, t));
        let size = radius / v[0].hypot(v[1]).max(f64::MIN_POSITIVE);
        [-size, size].map(|s| [middle[0] - v[1] * s, middle[1] + v[0] * s])
    };
    let spacing = SPACING / FINE as f64;
    let mut cells = vec![false; (SIDE * FINE).pow(2)];
    // De primeras se parte en unos cuantos trozos, porque la perpendicular puede ir y volver a donde estaba.
    let mut stack: Vec<_> = (0..64).map(|i| (f64::from(i) / 64.0, f64::from(i + 1) / 64.0, 0)).collect();
    while let Some((from, to, depth)) = stack.pop() {
        let (a, b) = (bar(from), bar(to));
        if depth < 40 && [0, 1].iter().any(|&i| (a[i][0] - b[i][0]).hypot(a[i][1] - b[i][1]) > spacing) {
            let middle = (from + to) / 2.0;
            stack.extend([(from, middle, depth + 1), (middle, to, depth + 1)]);
            continue;
        }
        let steps = (radius * 2.0 / spacing).ceil() as usize;
        for i in 0..=steps {
            let [x, y] = mix(a[0], a[1], i as f64 / steps as f64).map(|v| v * FINE as f64);
            let center = |v: f64| (0.0..(SIDE * FINE) as f64).contains(&v) && (0.25..0.75).contains(&v.fract());
            if center(x) && center(y) {
                cells[y as usize * SIDE * FINE + x as usize] = true;
            }
        }
    }
    let count = |x: usize, y: usize| {
        let row = |j: usize| &cells[(y * FINE + j) * SIDE * FINE + x * FINE..][..FINE];
        (0..FINE).map(|j| row(j).iter().filter(|&&cell| cell).count()).sum()
    };
    (0..SIDE * SIDE).map(|i| count(i % SIDE, i / SIDE)).collect()
}

#[test]
fn un_trazo_es_lo_que_barre_su_perpendicular() {
    check("perpendiculares", 200, |rng| {
        let size = *rng.pick(&[1.0, 3.0, 10.0, 40.0]);
        let mut coordinate = || 16.0 + (rng.f32() - 0.5) * size;
        let points = [0; 4].map(|_| Point::new(coordinate(), coordinate()));
        let mut path = Path::new();
        path.move_to(points[0]);
        path.cubic_to(points[1], points[2], points[3]);
        let stroke = Stroke::new(1.0 + rng.f32() * 20.0);
        let got = draw(&path, &stroke, &Affine::IDENTITY);
        let swept = swept(points, f64::from(stroke.width) / 2.0);
        let full = |i: usize| swept.get(i).is_none_or(|&cells| cells == FINE * FINE);
        for (i, &alpha) in got.iter().enumerate() {
            let excess = f64::from(alpha) / 255.0 - swept[i] as f64 / (FINE * FINE) as f64;
            let deep = [i, i + 1, i.wrapping_sub(1), i + SIDE, i.wrapping_sub(SIDE)].into_iter().all(full);
            let range = if deep { -0.1..0.01 } else { -0.12..0.1 };
            let (x, y, cells) = (i % SIDE, i / SIDE, swept[i]);
            assert!(range.contains(&excess), "píxel ({x}, {y}): {alpha} y {cells} casillas\n{path:?}\n{stroke:?}");
        }
    });
}
