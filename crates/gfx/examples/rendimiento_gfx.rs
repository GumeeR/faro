//! Mide en un hilo las operaciones que más pesan al dibujar una página.
//!
//! `cargo run --release -p faro-gfx --example rendimiento_gfx`

use std::f32::consts::TAU;
use std::hint::black_box;
use std::time::Instant;

use faro_base::{Affine, Color, FillRule, Path, Point, Rect};
use faro_gfx::{
    BlendMode, BoxShadow, Canvas, Extend, Filter, Gradient, ImageOptions, Layer, Mask, Pattern, Sampling, Stop, Stroke,
    Surface,
};

/// La mediana de varias repeticiones, en milisegundos.
fn report(name: &str, mut work: impl FnMut()) {
    let mut times: Vec<f64> = (0..21)
        .map(|_| {
            let start = Instant::now();
            work();
            start.elapsed().as_secs_f64() * 1e3
        })
        .collect();
    times.sort_by(f64::total_cmp);
    println!("{name:<56}{:>9.3} ms   (mínimo {:.3})", times[times.len() / 2], times[0]);
}

fn main() {
    let mut screen = Surface::new(1920, 1080);
    let all = Rect::new(0.0, 0.0, 1920.0, 1080.0);
    let red = Color::rgba(1.0, 0.0, 0.0, 0.5);

    println!("-- rellenos en 1920×1080");
    report("rectángulo opaco", || Canvas::new(&mut screen).fill_rect(all, Color::WHITE));
    report("rectángulo con alfa", || Canvas::new(&mut screen).fill_rect(all, red));
    let circle = Path::ellipse(Point::new(960.0, 540.0), 500.0, 500.0);
    report("círculo de radio 500", || Canvas::new(&mut screen).fill_path(&circle, FillRule::NonZero, red));
    report("trazo de 3 px del mismo círculo", || {
        Canvas::new(&mut screen).stroke_path(&circle, &Stroke::new(3.0), red)
    });
    let mut multiply = |mode: BlendMode, name: &str| {
        report(name, || {
            let mut canvas = Canvas::new(&mut screen);
            canvas.set_blend(mode);
            canvas.fill_rect(all, red);
        });
    };
    multiply(BlendMode::Multiply, "rectángulo con mezcla multiply");
    multiply(BlendMode::Luminosity, "rectángulo con mezcla luminosity");

    println!("-- texto");
    let mut letter = Path::ellipse(Point::new(4.0, -4.0), 3.8, 4.1);
    letter.extend(&Path::ellipse(Point::new(4.0, -4.0), 2.4, 3.0));
    report("rasterizar 1000 letras de 8×10", || {
        for _ in 0..1000 {
            black_box(Mask::from_path(black_box(&letter), FillRule::EvenOdd, &Affine::IDENTITY));
        }
    });
    let mask = Mask::from_path(&letter, FillRule::EvenOdd, &Affine::IDENTITY);
    let places: Vec<Point<i32>> = (0..10_000).map(|i| Point::new(i % 200 * 9, 12 + i / 200 * 20)).collect();
    let text = |color: Color, screen: &mut Surface| {
        Canvas::new(screen).draw_masks(places.iter().map(|&p| (&mask, p)), color);
    };
    report("10 000 letras negras", || text(Color::BLACK, &mut screen));
    report("10 000 letras con alfa", || text(red, &mut screen));

    println!("-- pinturas en 1920×1080");
    let stops = [Stop::new(0.0, Color::BLACK), Stop::new(0.4, red), Stop::new(1.0, Color::WHITE)];
    let (corner, center) = (Point::new(1920.0, 1080.0), Point::new(960.0, 540.0));
    let linear = Gradient::linear(Point::default(), corner, &stops);
    report("degradado lineal", || Canvas::new(&mut screen).fill_rect(all, &linear));
    let radial = Gradient::radial(center, 0.0, center, 900.0, &stops);
    report("degradado radial", || Canvas::new(&mut screen).fill_rect(all, &radial));
    let focal = Gradient::radial(Point::new(800.0, 500.0), 10.0, center, 900.0, &stops);
    report("degradado radial de dos círculos", || Canvas::new(&mut screen).fill_rect(all, &focal));
    let conic = Gradient::conic(center, 0.3, TAU, &stops);
    report("degradado cónico", || Canvas::new(&mut screen).fill_rect(all, &conic));
    let mut photo = Surface::new(1200, 800);
    Canvas::new(&mut photo).fill_rect(all, &radial);
    let image = |src: Rect, dst: Rect, sampling: Sampling, screen: &mut Surface| {
        Canvas::new(screen).draw_image(&photo, src, dst, &ImageOptions { sampling, strict: false });
    };
    let source = Rect::new(0.0, 0.0, 1200.0, 800.0);
    report("imagen de 1200×800 a su tamaño", || image(source, source, Sampling::Smooth, &mut screen));
    report("imagen ampliada a 1920×1080, bilineal", || image(source, all, Sampling::Bilinear, &mut screen));
    let small = Rect::new(0.0, 0.0, 500.0, 333.0);
    report("imagen reducida a 500×333", || image(source, small, Sampling::Smooth, &mut screen));
    let mut turned = Pattern::new(&photo);
    turned.transform = Affine::rotate(0.4);
    turned.extend_x = Extend::Repeat;
    turned.extend_y = Extend::Repeat;
    report("motivo girado y repetido", || Canvas::new(&mut screen).fill_rect(all, turned));

    println!("-- filtros en 1000×1000");
    let square = Rect::new(100.0, 100.0, 1000.0, 1000.0);
    let mut picture = Surface::new(1000, 1000);
    Canvas::new(&mut picture).fill_rect(all, &radial);
    let mut filter = |name: &str, filter: Filter| report(name, || filter.apply(&mut picture));
    filter("desenfoque de radio 2", Filter::Blur { x: 2.0, y: 2.0 });
    filter("desenfoque de radio 20", Filter::Blur { x: 20.0, y: 20.0 });
    filter("desenfoque de radio 200", Filter::Blur { x: 200.0, y: 200.0 });
    filter("sombra de radio 20", Filter::drop_shadow(Point::new(3.0, 4.0), 20.0, Color::BLACK));
    filter("sepia", Filter::sepia(0.7));
    report("capa translúcida", || {
        let mut canvas = Canvas::new(&mut screen);
        canvas.clip_rect(square);
        canvas.push_layer(&Layer::with_opacity(0.5));
        canvas.fill_rect(square, red);
        canvas.pop_layer();
    });

    println!("-- sombras de caja");
    let mut shadow = |name: &str, rect: Rect, sigma: f32| {
        let shadow =
            BoxShadow { offset: Point::new(0.0, 4.0), sigma, spread: 0.0, color: red, inset: false, covered: false };
        report(name, || Canvas::new(&mut screen).draw_box_shadow(rect, [(12.0, 12.0); 4], &shadow));
    };
    shadow("tarjeta de 300×200, desenfoque 10", Rect::new(200.0, 200.0, 300.0, 200.0), 10.0);
    shadow("tarjeta de 1500×800, desenfoque 60", Rect::new(200.0, 100.0, 1500.0, 800.0), 60.0);
    black_box(&screen);
}
