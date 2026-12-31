//! Lo que ha de cumplirse dibuje lo que se dibuje.

#[path = "comun/azar.rs"]
mod azar;

use std::f32::consts::{PI, TAU};

use azar::{Dice, Drawing, Op};
use faro_base::{Affine, Color, FillRule, Path, Point, Rect, Size};
use faro_gfx::{BlendMode, Canvas, Filter, Layer, Mask, Stroke, Surface};

/// Repite una prueba con azar del razonable.
fn check(name: &str, cases: u64, property: impl Fn(&mut Dice)) {
    faro_base::rng::check(name, cases, |rng| property(&mut Dice::new(rng, 0.0)));
}

/// Quita operaciones de un dibujo mientras siga fallando, para que el que se imprima sea el más corto.
fn shrink(mut drawing: Drawing, fails: impl Fn(&Drawing) -> bool) -> Drawing {
    let mut i = 0;
    while i < drawing.ops.len() {
        let mut shorter = drawing.clone();
        shorter.ops.remove(i);
        if fails(&shorter) { drawing = shorter } else { i += 1 }
    }
    drawing
}

const WIDTH: i32 = 64;
const HEIGHT: i32 = 52;

fn whole(drawing: &Drawing) -> Surface {
    on_clear(|canvas| drawing.draw(canvas))
}

/// La mayor diferencia entre dos superficies, en niveles.
fn worst(a: &Surface, b: &Surface) -> u8 {
    a.bytes().iter().zip(b.bytes()).map(|(a, b)| a.abs_diff(*b)).max().unwrap_or(0)
}

/// Dibuja sobre transparente en una superficie de 64×52.
fn on_clear(draw: impl FnOnce(&mut Canvas<'_>)) -> Surface {
    let mut surface = Surface::new(WIDTH as u32, HEIGHT as u32);
    draw(&mut Canvas::new(&mut surface));
    surface
}

/// El primer píxel que sale distinto al dibujar por baldosas cortadas en esas columnas y filas.
fn tiled_difference(drawing: &Drawing, columns: &[i32], rows: &[i32]) -> Option<String> {
    let expected = whole(drawing);
    let mut joined = Surface::new(WIDTH as u32, HEIGHT as u32);
    for y in rows.windows(2) {
        for x in columns.windows(2) {
            let mut tile = Surface::new((x[1] - x[0]) as u32, (y[1] - y[0]) as u32);
            let at = Point::new(x[0], y[0]);
            drawing.draw(&mut Canvas::on(tile.as_tile_of(at, Size::new(WIDTH, HEIGHT))));
            joined.copy_from(&tile, at);
        }
    }
    let i = joined.pixels().iter().zip(expected.pixels()).position(|(a, b)| a != b)?;
    let (x, y) = (i as i32 % WIDTH, i as i32 / WIDTH);
    Some(format!("({x}, {y}): {:?} a trozos y {:?} entero", joined.pixels()[i], expected.pixels()[i]))
}

#[test]
fn a_trozos_sale_exactamente_lo_mismo() {
    check("baldosas", 700, tiles_match);
}

#[test]
fn los_topes_de_memoria_son_los_mismos_en_todas_las_baldosas() {
    // Con números disparatados se alcanzan casi todos, y han de decidirse igual se dibuje lo que se dibuje cada vez.
    faro_base::rng::check("baldosas con disparates", 150, |rng| tiles_match(&mut Dice::new(rng, 0.1)));
}

/// Comprueba que un dibujo al azar es el mismo entero que por baldosas.
fn tiles_match(rng: &mut Dice) {
    let drawing = Drawing::random(rng);
    let mut cuts = |side: i32| {
        let mut at: Vec<i32> = (0..rng.below(3)).map(|_| rng.between(1, i64::from(side) - 1) as i32).collect();
        at.extend([0, side]);
        at.sort_unstable();
        at.dedup();
        at
    };
    let (columns, rows) = (cuts(WIDTH), cuts(HEIGHT));
    if tiled_difference(&drawing, &columns, &rows).is_some() {
        let least = shrink(drawing, |d| tiled_difference(d, &columns, &rows).is_some());
        let difference = tiled_difference(&least, &columns, &rows).unwrap();
        let ops: String = least.ops.iter().map(|op| format!("\n  {op:?}")).collect();
        panic!("{difference}, con cortes en {columns:?} y {rows:?}:{ops}");
    }
}

#[test]
fn el_color_nunca_pasa_del_alfa() {
    check("premultiplicado", 400, |rng| {
        let drawing = Drawing::random(rng);
        let valid = |d: &Drawing| whole(d).pixels().iter().all(|p| p[0].max(p[1]).max(p[2]) <= p[3]);
        if !valid(&drawing) {
            let least = shrink(drawing, |d| !valid(d));
            let ops: String = least.ops.iter().map(|op| format!("\n  {op:?}")).collect();
            panic!("sale un píxel con más color que alfa:{ops}");
        }
    });
}

#[test]
fn una_capa_neutra_no_cambia_nada() {
    check("capa neutra", 300, |rng| {
        let mut drawing = Drawing::random(rng);
        // Sin cierres de más, que cerrarían la capa de fuera.
        let mut depth = 0;
        drawing.ops.retain(|op| match op {
            Op::PushLayer(_) => {
                depth += 1;
                true
            }
            Op::PopLayer if depth == 0 => false,
            Op::PopLayer => {
                depth -= 1;
                true
            }
            _ => true,
        });
        let plain = whole(&drawing);
        let mut layered = drawing.clone();
        layered.ops.insert(0, Op::PushLayer(Layer::default()));
        assert_eq!(worst(&plain, &whole(&layered)), 0, "{:?}", drawing.ops);
    });
}

#[test]
fn con_alfa_cero_no_cambia_nada() {
    check("alfa cero", 60, |rng| {
        let background = azar::noise(rng, WIDTH as u32, HEIGHT as u32);
        let (path, stroke) = (azar::path(rng), azar::stroke(rng));
        let ink = azar::ink(rng);
        for name in azar::MODES {
            let mode = BlendMode::from_name(name).unwrap();
            let clear = Color::rgba(rng.f32(), rng.f32(), rng.f32(), 0.0);
            let mut surface = background.clone();
            let mut canvas = Canvas::new(&mut surface);
            canvas.set_blend(mode);
            // Con estos seis, un hueco en la fuente borra el fondo: es lo que los distingue.
            if ["source-in", "source-out", "destination-in", "destination-atop", "copy", "clear"].contains(&name) {
                canvas.clip_rect(Rect::new(0.0, 0.0, 10.0, 10.0));
                canvas.fill_path(&path, FillRule::NonZero, clear);
                assert!(surface.pixels()[..10].iter().all(|p| *p == [0; 4]), "{name}");
                assert_eq!(surface.pixels()[10..64], background.pixels()[10..64], "{name} fuera del recorte");
                continue;
            }
            canvas.fill_path(&path, FillRule::NonZero, clear);
            canvas.fill(clear);
            canvas.push_layer(&Layer { blend: mode, ..Layer::default() });
            canvas.pop_layer();
            canvas.set_opacity(0.0);
            canvas.fill_path(&path, FillRule::EvenOdd, ink.paint(&background));
            canvas.stroke_path(&path, &stroke, ink.paint(&background));
            assert_eq!(worst(&surface, &background), 0, "{name}");
        }
    });
}

#[test]
fn el_area_se_conserva() {
    check("área", 200, |rng| {
        // Un polígono sin cruces: los vértices van en orden alrededor del centro.
        let mut angles: Vec<f32> = (0..3 + rng.below(9)).map(|_| rng.f32() * TAU).collect();
        angles.sort_by(f32::total_cmp);
        let center = Point::new(azar::range(rng, 30.0, 34.0), azar::range(rng, 24.0, 28.0));
        let points: Vec<Point> = angles
            .iter()
            .map(|a| {
                let radius = azar::range(rng, 1.0, 22.0);
                center + Point::new(a.cos() * radius, a.sin() * radius)
            })
            .collect();
        let mut path = Path::new();
        points.iter().for_each(|&p| path.line_to(p));
        // Dando la vuelta entera alrededor del centro el área es la suma de los triángulos, todos del mismo signo.
        let turns = angles.windows(2).all(|a| a[1] - a[0] < 3.1) && angles[0] + TAU - angles[angles.len() - 1] < 3.1;
        if !turns {
            return;
        }
        let next = |i: usize| points[(i + 1) % points.len()] - center;
        let exact: f32 = (0..points.len()).map(|i| (points[i] - center).cross(next(i)) / 2.0).sum();
        let drawn = on_clear(|canvas| canvas.fill_path(&path, FillRule::NonZero, Color::BLACK));
        let area: f32 = drawn.pixels().iter().map(|p| f32::from(p[3]) / 255.0).sum();
        assert!((area - exact).abs() < 0.12, "{area} en vez de {exact}: {points:?}");
    });
    // Con curvas faltan los segmentos que quedan entre cada una y sus cuerdas.
    let circle = Path::ellipse(Point::new(32.3, 26.1), 20.0, 20.0);
    let drawn = on_clear(|canvas| canvas.fill_path(&circle, FillRule::NonZero, Color::BLACK));
    let area: f32 = drawn.pixels().iter().map(|p| f32::from(p[3]) / 255.0).sum();
    let exact = PI * 400.0;
    assert!((0.0..1.5).contains(&(exact - area)), "{area} en vez de {exact}");
}

#[test]
fn reflejar_el_dibujo_refleja_los_pixeles() {
    check("simetría", 200, |rng| {
        let mut path = Path::new();
        for _ in 0..3 + rng.below(6) {
            if rng.chance(0.3) {
                path.quad_to(azar::point(rng), azar::point(rng));
            } else {
                path.line_to(azar::point(rng));
            }
        }
        let (rule, stroke) = (azar::rule(rng), azar::stroke(rng));
        let outlined = rng.chance(0.4);
        let draw = |m: Affine, width: i32, height: i32| {
            let mut surface = Surface::new(width as u32, height as u32);
            let mut canvas = Canvas::new(&mut surface);
            canvas.set_transform(m);
            if outlined {
                canvas.stroke_path(&path, &stroke, Color::BLACK);
            } else {
                canvas.fill_path(&path, rule, Color::BLACK);
            }
            surface
        };
        let plain = draw(Affine::IDENTITY, WIDTH, HEIGHT);
        let across = draw(Affine::new(-1.0, 0.0, 0.0, 1.0, WIDTH as f32, 0.0), WIDTH, HEIGHT);
        let down = draw(Affine::new(1.0, 0.0, 0.0, -1.0, 0.0, HEIGHT as f32), WIDTH, HEIGHT);
        let turned = draw(Affine::new(0.0, 1.0, 1.0, 0.0, 0.0, 0.0), HEIGHT, WIDTH);
        for y in 0..HEIGHT as u32 {
            for x in 0..WIDTH as u32 {
                let expected = plain.pixel(x, y).unwrap()[3];
                let mirrors = [
                    ("horizontal", across.pixel(WIDTH as u32 - 1 - x, y)),
                    ("vertical", down.pixel(x, HEIGHT as u32 - 1 - y)),
                    ("en diagonal", turned.pixel(y, x)),
                ];
                for (name, mirror) in mirrors {
                    let got = mirror.unwrap()[3];
                    let detail = if outlined { format!("{stroke:?}") } else { format!("{rule:?}") };
                    // Unos guiones muy cortos se solapan tanto que sus bordes se aproximan.
                    let limit = if outlined { 4 } else { 2 };
                    assert!(
                        got.abs_diff(expected) <= limit,
                        "({x}, {y}) {name}: {got} y no {expected}\n{path:?}\n{detail}"
                    );
                }
            }
        }
    });
}

#[test]
fn recortar_y_rellenar_es_lo_mismo_que_dibujar() {
    check("recorte", 200, |rng| {
        let (path, rule, color) = (azar::path(rng), azar::rule(rng), azar::color(rng));
        let m = azar::transform(rng);
        let filled = on_clear(|canvas| {
            canvas.set_transform(m);
            canvas.fill_path(&path, rule, color);
        });
        let clipped = on_clear(|canvas| {
            canvas.set_transform(m);
            canvas.clip_path(&path, rule);
            canvas.fill(color);
        });
        assert_eq!(worst(&filled, &clipped), 0, "{path:?}");
        // Por dentro y por fuera a la vez no queda nada; por separado, entre los dos lo cubren todo.
        let outside = on_clear(|canvas| {
            canvas.set_transform(m);
            canvas.clip_out(&path, rule);
            canvas.fill(Color::BLACK);
        });
        let inside = on_clear(|canvas| {
            canvas.set_transform(m);
            canvas.clip_path(&path, rule);
            canvas.fill(Color::BLACK);
        });
        assert!(inside.pixels().iter().zip(outside.pixels()).all(|(a, b)| a[3] + b[3] == 255), "{path:?}");
    });
}

#[test]
fn lo_que_no_se_ve_de_un_trazo_no_cambia_lo_que_se_ve() {
    // Una capa solo tiene sitio para lo que deja ver el recorte, y ahí el trazo se ahorra casi todo lo de fuera. Sin ella
    // se dibuja como si se viera la superficie entera.
    check("trazos a medio ver", 600, |rng| {
        let (path, stroke, m) = (azar::path(rng), azar::stroke(rng), azar::transform(rng));
        let mut side = |most: usize| rng.below(most) as f32;
        let window = Rect::new(side(60), side(48), 1.0 + side(20), 1.0 + side(20));
        let drawn = |layered: bool| {
            on_clear(|canvas| {
                canvas.clip_rect(window);
                if layered {
                    canvas.push_layer(&Layer::default());
                }
                canvas.set_transform(m);
                canvas.stroke_path(&path, &stroke, Color::BLACK);
                canvas.pop_layer();
            })
        };
        assert!(worst(&drawn(true), &drawn(false)) <= 1, "{window:?}\n{path:?}\n{stroke:?}\n{m:?}");
    });
}

#[test]
fn una_mascara_es_el_relleno_de_su_trazado() {
    check("máscara", 200, |rng| {
        let mut path = Path::new();
        for _ in 0..3 + rng.below(9) {
            let p = |rng: &mut Dice| Point::new(rng.f32() * 14.0 - 2.0, rng.f32() * 14.0 - 12.0);
            if rng.chance(0.5) { path.quad_to(p(rng), p(rng)) } else { path.line_to(p(rng)) }
        }
        let (at, ink) = (Point::new(rng.between(-5, 60) as i32, rng.between(-5, 60) as i32), azar::ink(rng));
        let image = azar::noise(rng, 9, 7);
        let mode = azar::blend(rng);
        let fraction = Affine::translate(rng.f32(), rng.f32());
        let mask = Mask::from_path(&path, FillRule::NonZero, &fraction);
        let masked = on_clear(|canvas| {
            canvas.fill(Color::rgba(0.3, 0.5, 0.9, 0.6));
            canvas.set_blend(mode);
            canvas.draw_mask(&mask, at, ink.paint(&image));
        });
        let filled = on_clear(|canvas| {
            canvas.fill(Color::rgba(0.3, 0.5, 0.9, 0.6));
            canvas.set_blend(mode);
            // La pintura no se mueve con la figura, así que se traslada solo el trazado.
            let moved = path.transform(&Affine::translate(at.x as f32, at.y as f32).then_inner(&fraction));
            canvas.fill_path(&moved, FillRule::NonZero, ink.paint(&image));
        });
        // El redondeo a `f32` de las coordenadas ya trasladadas mueve los bordes una millonésima.
        assert!(worst(&masked, &filled) <= 1, "{:?} {path:?} en {at:?}", mode.name());
    });
}

#[test]
fn un_filtro_de_capa_es_el_mismo_sobre_una_superficie() {
    check("filtro", 150, |rng| {
        let shape = Path::ellipse(Point::new(32.0, 26.0), azar::range(rng, 1.0, 9.0), azar::range(rng, 1.0, 9.0));
        let (filter, ink) = (azar::filter(rng), azar::ink(rng));
        let image = azar::noise(rng, 9, 7);
        let layered = on_clear(|canvas| {
            canvas.push_layer(&Layer { filters: vec![filter.clone()], ..Layer::default() });
            canvas.fill_path(&shape, FillRule::NonZero, ink.paint(&image));
            canvas.pop_layer();
        });
        let mut direct = on_clear(|canvas| canvas.fill_path(&shape, FillRule::NonZero, ink.paint(&image)));
        filter.apply(&mut direct);
        let zone = |s: &Surface| s.pixels()[12 * 64..40 * 64].to_vec();
        assert_eq!(zone(&layered), zone(&direct), "{filter:?}");
    });
}

#[test]
fn el_estado_se_recupera_entero() {
    check("guardar y recuperar", 100, |rng| {
        let (mut drawing, ink) = (Drawing::random(rng), azar::ink(rng));
        drawing.ops.retain(|op| !matches!(op, Op::Restore));
        let path = azar::path(rng);
        let setup =
            [Op::Transform(azar::transform(rng)), Op::ClipPath(azar::path(rng), FillRule::NonZero), Op::Opacity(0.7)];
        let finish = |canvas: &mut Canvas<'_>| canvas.stroke_path(&path, &Stroke::new(3.0), ink.paint(&drawing.image));
        let expected = on_clear(|canvas| {
            setup.iter().for_each(|op| op.apply(canvas, &drawing.image));
            finish(canvas);
        });
        let restored = on_clear(|canvas| {
            setup.iter().for_each(|op| op.apply(canvas, &drawing.image));
            let depth = 1 + drawing.ops.iter().filter(|op| matches!(op, Op::Save)).count();
            canvas.save();
            drawing.draw(canvas);
            (0..depth).for_each(|_| canvas.restore());
            // Lo dibujado se borra sin tocar el estado: solo se compara lo que se dibuja después.
            canvas.save();
            canvas.set_transform(Affine::IDENTITY);
            canvas.push_layer(&Layer { blend: BlendMode::Clear, ..Layer::default() });
            canvas.pop_layer();
            canvas.restore();
            finish(canvas);
        });
        let clip = on_clear(|canvas| {
            setup.iter().for_each(|op| op.apply(canvas, &drawing.image));
            canvas.set_opacity(1.0);
            canvas.fill(Color::BLACK);
        });
        // Donde el recorte tapa entero, borrar dentro de él deja la superficie limpia.
        for ((a, b), c) in restored.pixels().iter().zip(expected.pixels()).zip(clip.pixels()) {
            assert!(c[3] < 255 || a == b, "{a:?} y no {b:?}");
        }
    });
}

#[test]
fn desenfocar_conserva_la_cantidad() {
    let mut surface = on_clear(|canvas| canvas.fill_rect(Rect::new(24.0, 20.0, 16.0, 12.0), Color::BLACK));
    let total = |s: &Surface| s.pixels().iter().map(|p| f64::from(p[3])).sum::<f64>();
    let before = total(&surface);
    Filter::Blur { x: 4.0, y: 3.0 }.apply(&mut surface);
    assert!((total(&surface) / before - 1.0).abs() < 0.002, "{} de {before}", total(&surface));
}
