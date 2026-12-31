//! Entradas sin sentido: nada de esto puede hacer que el programa falle, se desborde o tarde una eternidad.

#[path = "comun/azar.rs"]
mod azar;

use std::time::{Duration, Instant};

use azar::{Dice, Drawing};
use faro_base::rng::{Rng, check};
use faro_base::{Affine, Color, FillRule, Image, Path, Point, Rect, Size};
use faro_gfx::{
    BoxShadow, Canvas, Filter, Gradient, ImageOptions, Layer, LineCap, LineJoin, Mask, Pattern, Stop, Stroke, Surface,
};

/// Lo que se admite para cada caso. En `debug` y con la máquina ocupada tarda diez veces más que de verdad.
const LIMIT: Duration = Duration::from_secs(4);

fn timed(name: &str, work: impl FnOnce()) {
    let start = Instant::now();
    work();
    let elapsed = start.elapsed();
    assert!(elapsed < LIMIT, "{name} tarda {elapsed:?}");
}

#[test]
fn numeros_disparatados_en_cualquier_sitio() {
    check("disparates", 1500, |rng| {
        let mut dice = Dice::new(rng, 0.12);
        let drawing = Drawing::random(&mut dice);
        let mut surface = Surface::new(64, 52);
        let start = Instant::now();
        drawing.draw(&mut Canvas::new(&mut surface));
        assert!(start.elapsed() < LIMIT, "tarda {:?}: {:?}", start.elapsed(), drawing.ops);
        assert!(surface.pixels().iter().all(|p| p[0].max(p[1]).max(p[2]) <= p[3]), "{:?}", drawing.ops);
    });
}

#[test]
fn lo_que_lleva_nan_o_infinitos_no_se_dibuja() {
    let mut surface = Surface::new(20, 20);
    let mut canvas = Canvas::new(&mut surface);
    for bad in [f32::NAN, f32::INFINITY, f32::NEG_INFINITY] {
        let mut path = Path::rect(Rect::new(0.0, 0.0, 20.0, 20.0));
        path.line_to(Point::new(5.0, bad));
        canvas.fill_path(&path, FillRule::NonZero, Color::BLACK);
        canvas.stroke_path(&path, &Stroke::new(5.0), Color::BLACK);
        canvas.fill_rect(Rect::new(0.0, bad, 20.0, 20.0), Color::BLACK);
        canvas.stroke_path(&Path::rect(Rect::new(0.0, 0.0, 9.0, 9.0)), &Stroke::new(bad), Color::BLACK);
        canvas.save();
        canvas.set_transform(Affine::new(1.0, 0.0, 0.0, 1.0, bad, 0.0));
        canvas.fill_rect(Rect::new(0.0, 0.0, 20.0, 20.0), Color::BLACK);
        canvas.fill_path(&Path::ellipse(Point::new(9.0, 9.0), 5.0, 5.0), FillRule::NonZero, Color::BLACK);
        canvas.restore();
        let stops = [Stop::new(0.0, Color::BLACK), Stop::new(1.0, Color::WHITE)];
        canvas.fill(&Gradient::linear(Point::new(bad, 0.0), Point::new(9.0, 9.0), &stops));
        canvas.fill(&Gradient::radial(Point::new(0.0, 0.0), 1.0, Point::new(9.0, 9.0), bad, &stops));
    }
    assert!(surface.pixels().iter().all(|p| *p == [0; 4]));
}

#[test]
fn transformaciones_que_aplastan_el_plano() {
    let image = Surface::new(4, 4);
    let mut surface = Surface::new(20, 20);
    let mut canvas = Canvas::new(&mut surface);
    let circle = Path::ellipse(Point::new(5.0, 5.0), 4.0, 4.0);
    for m in [
        Affine::scale(0.0, 0.0),
        Affine::scale(1.0, 0.0),
        Affine::new(1.0, 1.0, 1.0, 1.0, 0.0, 0.0),
        Affine::scale(1e-30, 1e30),
        Affine::scale(1e-45, 1e-45),
    ] {
        canvas.set_transform(m);
        canvas.fill_path(&circle, FillRule::NonZero, Color::BLACK);
        canvas.stroke_path(&circle, &Stroke::new(1.0), Color::BLACK);
        canvas.fill_rect(Rect::new(1.0, 1.0, 5.0, 5.0), Pattern::new(&image));
        canvas.draw_image(&image, image.rect().to_f32(), Rect::new(0.0, 0.0, 9.0, 9.0), &ImageOptions::default());
        let blur = Filter::Blur { x: 3.0, y: 3.0 };
        canvas.push_layer(&Layer { filters: vec![blur], ..Layer::default() });
        canvas.fill(Color::BLACK);
        canvas.pop_layer();
        canvas.clear_rect(Rect::new(0.0, 0.0, 1e30, 1e30));
    }
}

#[test]
fn cien_mil_segmentos() {
    let mut rng = Rng::new(5);
    let mut scribble = Path::new();
    (0..100_000).for_each(|_| scribble.line_to(Point::new(rng.f32() * 300.0, rng.f32() * 300.0)));
    let mut wave = Path::new();
    (0..100_000).for_each(|i| wave.line_to(Point::new(i as f32 * 0.003, 150.0 + (i as f32 * 0.9).sin() * 140.0)));
    let mut surface = Surface::new(300, 300);
    let mut canvas = Canvas::new(&mut surface);
    timed("relleno enredado", || canvas.fill_path(&scribble, FillRule::EvenOdd, Color::BLACK));
    timed("trazo enredado", || canvas.stroke_path(&scribble, &Stroke::new(1.5), Color::BLACK));
    timed("relleno de una onda", || canvas.fill_path(&wave, FillRule::NonZero, Color::BLACK));
    let dashed = Stroke { dash: vec![0.5, 0.5], join: LineJoin::Round, cap: LineCap::Round, ..Stroke::new(4.0) };
    timed("onda con guiones", || canvas.stroke_path(&wave, &dashed, Color::BLACK));
    timed("recorte enredado", || canvas.clip_path(&scribble, FillRule::NonZero));
}

#[test]
fn trazados_que_se_pierden_de_vista() {
    let far = 3e9;
    let mut path = Path::new();
    path.move_to(Point::new(-far, 10.0));
    path.cubic_to(Point::new(0.0, -far), Point::new(0.0, far), Point::new(far, 10.0));
    path.line_to(Point::new(far, far));
    path.quad_to(Point::new(-far, far), Point::new(-far, 10.0));
    let mut surface = Surface::new(200, 200);
    let mut canvas = Canvas::new(&mut surface);
    timed("relleno", || canvas.fill_path(&path, FillRule::NonZero, Color::BLACK));
    timed("trazo", || canvas.stroke_path(&path, &Stroke::new(3.0), Color::BLACK));
    let dashed = Stroke { dash: vec![1.0, 2.0], ..Stroke::new(3.0) };
    timed("guiones", || canvas.stroke_path(&path, &dashed, Color::BLACK));
    timed("trazo gigantesco", || canvas.stroke_path(&path, &Stroke::new(1e9), Color::BLACK));
    let mut line = Path::new();
    line.move_to(Point::new(0.0, 100.0));
    line.line_to(Point::new(1e7, 100.0));
    let tiny = Stroke { dash: vec![1e-7, 1e-7], cap: LineCap::Round, ..Stroke::new(3.0) };
    timed("guiones infinitesimales", || canvas.stroke_path(&line, &tiny, Color::BLACK));
}

#[test]
fn sombras_y_desenfoques_desmesurados() {
    let mut surface = Surface::new(200, 200);
    let mut canvas = Canvas::new(&mut surface);
    for (size, sigma, spread) in [(1e9, 1e9, 0.0), (1e-3, 1e4, 1e6), (50.0, 5e4, -1e9), (1e30, 1e-30, 1e30)] {
        for inset in [false, true] {
            let shadow =
                BoxShadow { offset: Point::new(1e6, -1e6), sigma, spread, color: Color::BLACK, inset, covered: false };
            timed("sombra de caja", || {
                canvas.draw_box_shadow(Rect::new(-5.0, -5.0, size, size), [(size, size); 4], &shadow);
            });
        }
    }
    timed("desenfoque", || {
        canvas.push_layer(&Layer { filters: vec![Filter::Blur { x: 1e9, y: 1e9 }], ..Layer::default() });
        canvas.fill_rect(Rect::new(50.0, 50.0, 9.0, 9.0), Color::BLACK);
        canvas.pop_layer();
    });
}

#[test]
fn capas_y_estados_descompensados() {
    let mut surface = Surface::new(30, 30);
    let mut canvas = Canvas::new(&mut surface);
    canvas.pop_layer();
    canvas.restore();
    canvas.save();
    canvas.push_layer(&Layer::with_opacity(0.5));
    // Lo que se guardó fuera de la capa no se puede recuperar dentro.
    canvas.restore();
    canvas.fill(Color::BLACK);
    (0..300).for_each(|_| canvas.push_layer(&Layer::default()));
    canvas.fill(Color::BLACK);
    (0..400).for_each(|_| canvas.pop_layer());
    drop(canvas);
    assert_eq!(surface.pixel(3, 3), Some([0, 0, 0, 128]));
    // Una capa que no se cierra no se ve.
    let mut canvas = Canvas::new(&mut surface);
    canvas.push_layer(&Layer::default());
    canvas.fill(Color::WHITE);
    drop(canvas);
    assert_eq!(surface.pixel(3, 3), Some([0, 0, 0, 128]));
}

#[test]
fn superficies_y_zonas_en_los_limites() {
    for (width, height) in [(0, 0), (0, 5), (5, 0), (1, 1), (3000, 1), (1, 3000)] {
        let mut surface = Surface::new(width, height);
        let drawing = Drawing::random(&mut Dice::new(&mut Rng::new(1), 0.0));
        drawing.draw(&mut Canvas::new(&mut surface));
        assert_eq!(surface.bands(7).count(), if width == 0 { 0 } else { height.div_ceil(7) as usize });
        assert_eq!(Surface::from_image(&surface.to_image()).rect(), surface.rect());
        let mut other = Surface::new(9, 9);
        Canvas::new(&mut other).draw_surface(&surface, Point::new(1.0, 1.0));
        Canvas::new(&mut other).fill(Pattern::new(&surface));
        surface.read(Rect::new(i32::MIN, i32::MAX, 3, 3)).unwrap();
    }
    assert!(Surface::try_new(1 << 21, 1).is_none());
    assert!(Surface::try_new(1 << 20, 1 << 10).is_none());
    let mut surface = Surface::new(4, 4);
    assert!(surface.read(Rect::new(0, 0, i32::MAX, i32::MAX)).is_none());
    let image = Image::new(3, 3);
    for at in [i32::MIN, -1, 3, i32::MAX] {
        surface.write(&image, Point::new(at, at), None);
        surface.write(&image, Point::new(at, 0), Some(Rect::new(i32::MIN, 0, i32::MAX, 5)));
        surface.copy_from(&Surface::new(2, 2), Point::new(at, at));
        let mask = Mask::new(Rect::new(-1, -1, 2, 2), vec![255; 4]).unwrap();
        Canvas::new(&mut surface).draw_mask(&mask, Point::new(at, at), Color::BLACK);
    }
    // Una baldosa que ni siquiera está en la superficie de la que dice formar parte.
    let tile = surface.as_tile_of(Point::new(i32::MAX - 10, i32::MIN), Size::new(5, 5));
    Canvas::on(tile).fill(Color::BLACK);
}

#[test]
fn mascaras_que_no_salen() {
    let square = |size: f32| Path::rect(Rect::new(0.0, 0.0, size, size));
    let empty = |path: &Path, m: &Affine| Mask::from_path(path, FillRule::NonZero, m).rect().is_empty();
    assert!(empty(&Path::new(), &Affine::IDENTITY));
    assert!(empty(&square(1e6), &Affine::IDENTITY), "demasiado grande");
    assert!(empty(&square(f32::NAN), &Affine::IDENTITY));
    assert!(empty(&square(1.0), &Affine::translate(1e30, 0.0)));
    assert!(empty(&square(1.0), &Affine::scale(0.0, 1.0)));
    assert!(!empty(&square(1.0), &Affine::IDENTITY));
    assert!(Mask::new(Rect::new(0, 0, 2, 2), vec![0; 3]).is_none());
    assert!(Mask::new(Rect::new(0, 0, -2, -2), vec![0; 4]).is_none());
}
