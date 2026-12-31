//! Dibuja una lámina con una muestra de cada cosa y la guarda como PPM, sin comprimir.
//!
//! ```text
//! cargo run --release -p faro-gfx --example lamina -- lamina.ppm
//! sips -s format png lamina.ppm --out lamina.png
//! ```
//!
//! Se dibuja por franjas en varios hilos, como una página: cada hilo repite la lámina entera sobre su trozo.

use std::f32::consts::{PI, TAU};

use faro_base::{Affine, Color, FillRule, Path, Point, Rect};
use faro_gfx::{
    BlendMode, BoxShadow, Canvas, Filter, Gradient, ImageOptions, Layer, LineCap, LineJoin, Mask, Pattern, Sampling,
    Shadow, Spread, Stop, Stroke, Surface,
};

const WIDTH: u32 = 1000;
const HEIGHT: u32 = 800;

/// Lado de cada ficha y separación entre ellas.
const CARD: f32 = 220.0;
const GAP: f32 = 24.0;

const INK: Color = Color::from_hex(0x1f2937);
const PAPER: Color = Color::from_hex(0xf3f4f6);
const CORAL: Color = Color::from_hex(0xf0592b);
const SKY: Color = Color::from_hex(0x2b7de9);
const LEAF: Color = Color::from_hex(0x2ba86a);
const SUN: Color = Color::from_hex(0xf7b32b);

fn main() {
    let Some(file) = std::env::args().nth(1) else {
        eprintln!("uso: lamina SALIDA.ppm");
        std::process::exit(2);
    };
    let assets = Assets::new();
    let mut sheet = Surface::new(WIDTH, HEIGHT);
    std::thread::scope(|threads| {
        for tile in sheet.bands(HEIGHT / 4) {
            let assets = &assets;
            threads.spawn(move || draw_sheet(&mut Canvas::on(tile), assets));
        }
    });
    let mut out = format!("P6 {WIDTH} {HEIGHT} 255\n").into_bytes();
    out.extend(sheet.pixels().iter().flat_map(|p| [p[0], p[1], p[2]]));
    if let Err(error) = std::fs::write(&file, out) {
        eprintln!("no se puede escribir {file}: {error}");
        std::process::exit(1);
    }
}

/// Lo que se prepara una vez y usan todos los hilos.
struct Assets {
    /// Un cuadro de damas de 8×8 con los colores de la lámina.
    checks: Surface,
    /// Las letras de «Faro», cada una con el sitio de su origen.
    title: Vec<(Mask, Point<i32>)>,
}

impl Assets {
    fn new() -> Assets {
        let mut checks = Surface::new(8, 8);
        let mut canvas = Canvas::new(&mut checks);
        canvas.fill(SUN);
        for (i, color) in [CORAL, SKY, LEAF, INK].into_iter().enumerate() {
            let at = Point::new((i % 2) as f32 * 4.0, (i / 2) as f32 * 4.0);
            canvas.fill_rect(Rect::new(at.x, at.y, 2.0, 2.0), color);
            canvas.fill_rect(Rect::new(at.x + 2.0, at.y + 2.0, 2.0, 2.0), color);
        }
        Assets { checks, title: title() }
    }
}

/// «Faro» como máscaras, igual que se dibuja el texto. No hay fuentes en esta crate, así que las letras son trazos.
fn title() -> Vec<(Mask, Point<i32>)> {
    let pen = Stroke { cap: LineCap::Round, join: LineJoin::Round, ..Stroke::new(7.0) };
    let bowl = |path: &mut Path| path.arc(Point::new(14.0, -14.0), 13.0, 14.0, 0.0, 0.0, TAU);
    let letters = ["F", "a", "r", "o"].map(|letter| {
        let mut path = Path::new();
        match letter {
            "F" => {
                path = polyline(&[(26.0, -42.0), (3.0, -42.0), (3.0, 0.0)]);
                path.extend(&polyline(&[(3.0, -22.0), (21.0, -22.0)]));
            }
            "a" => {
                bowl(&mut path);
                path.extend(&polyline(&[(27.0, -28.0), (27.0, 0.0)]));
            }
            "r" => {
                path = polyline(&[(3.0, -28.0), (3.0, 0.0)]);
                path.move_to(Point::new(3.0, -16.0));
                path.quad_to(Point::new(4.0, -29.0), Point::new(17.0, -28.0));
            }
            _ => bowl(&mut path),
        }
        path
    });
    let mut x = GAP as i32 + 4;
    let mut place = |(path, advance): (Path, i32)| {
        let outline = pen.outline(&path, 1.0);
        let mask = Mask::from_path(&outline, FillRule::NonZero, &Affine::IDENTITY);
        x += advance;
        (mask, Point::new(x - advance, 68))
    };
    letters.into_iter().zip([36, 42, 28, 40]).map(&mut place).collect()
}

fn polyline(points: &[(f32, f32)]) -> Path {
    let mut path = Path::new();
    for (i, (x, y)) in points.iter().enumerate() {
        let p = Point::new(*x, *y);
        if i == 0 { path.move_to(p) } else { path.line_to(p) }
    }
    path
}

/// Una estrella de `points` puntas que se cruza consigo misma: cada lado salta `skip` vértices.
fn star(center: Point, radius: f32, points: usize, skip: usize) -> Path {
    let vertex = |i: usize| {
        let angle = (i * skip) as f32 * TAU / points as f32 - PI / 2.0;
        (center.x + radius * angle.cos(), center.y + radius * angle.sin())
    };
    let mut path = polyline(&(0..points).map(vertex).collect::<Vec<_>>());
    path.close();
    path
}

fn draw_sheet(canvas: &mut Canvas<'_>, assets: &Assets) {
    canvas.fill(PAPER);
    let width = Point::new(WIDTH as f32, 0.0);
    let sunset = Gradient::linear(Point::default(), width, &[Stop::new(0.0, CORAL), Stop::new(0.25, SUN)]);
    canvas.draw_masks(assets.title.iter().map(|(mask, at)| (mask, *at)), &sunset);

    let cards: [fn(&mut Canvas<'_>, &Assets); 12] =
        [fills, strokes, dashes, gradients, images, blends, clips, turns, filters, shadows, boxes, masks];
    for (i, content) in cards.into_iter().enumerate() {
        let (column, row) = ((i % 4) as f32, (i / 4) as f32);
        let at = Point::new(GAP + column * (CARD + GAP), 92.0 + row * (CARD + GAP - 8.0));
        let card = Rect::new(at.x, at.y, CARD, CARD - 8.0);
        let shadow = BoxShadow {
            offset: Point::new(0.0, 3.0),
            sigma: 5.0,
            spread: 0.0,
            color: INK.fade(0.25),
            inset: false,
            covered: true,
        };
        let radii = [(14.0, 14.0); 4];
        canvas.draw_box_shadow(card, radii, &shadow);
        canvas.fill_rounded_rect(card, radii, Color::WHITE);
        canvas.save();
        canvas.clip_rounded_rect(card, radii);
        canvas.concat(&Affine::translate(at.x, at.y));
        content(canvas, assets);
        canvas.restore();
    }
}

/// Las dos reglas de relleno, curvas, y figuras de menos de un píxel.
fn fills(canvas: &mut Canvas<'_>, _: &Assets) {
    canvas.fill_path(&star(Point::new(58.0, 62.0), 46.0, 5, 2), FillRule::NonZero, CORAL);
    canvas.fill_path(&star(Point::new(160.0, 62.0), 46.0, 5, 2), FillRule::EvenOdd, SKY);
    canvas.fill_path(&star(Point::new(58.0, 158.0), 42.0, 9, 4), FillRule::EvenOdd, INK);
    for i in 0..30 {
        let (angle, radius) = (i as f32 * 0.55, 3.0 + i as f32 * 1.3);
        let center = Point::new(160.0 + radius * angle.cos(), 158.0 + radius * angle.sin());
        canvas.fill_path(&Path::ellipse(center, i as f32 * 0.17, i as f32 * 0.17), FillRule::NonZero, LEAF);
    }
}

/// Extremos y uniones, con el esqueleto por encima.
fn strokes(canvas: &mut Canvas<'_>, _: &Assets) {
    let pairs =
        [(LineCap::Butt, LineJoin::Miter), (LineCap::Round, LineJoin::Round), (LineCap::Square, LineJoin::Bevel)];
    for (i, (cap, join)) in pairs.into_iter().enumerate() {
        let y = 62.0 + i as f32 * 48.0;
        let line = polyline(&[(26.0, y), (62.0, y - 30.0), (98.0, y)]);
        canvas.stroke_path(&line, &Stroke { cap, join, ..Stroke::new(16.0) }, SKY);
        canvas.stroke_path(&line, &Stroke::new(1.0), Color::WHITE);
    }
    let mut curve = Path::new();
    curve.move_to(Point::new(140.0, 180.0));
    curve.cubic_to(Point::new(300.0, 40.0), Point::new(60.0, 40.0), Point::new(196.0, 180.0));
    canvas.stroke_path(&curve, &Stroke { cap: LineCap::Round, ..Stroke::new(9.0) }, CORAL);
}

/// Guiones, y un abanico de líneas cada vez más finas.
fn dashes(canvas: &mut Canvas<'_>, _: &Assets) {
    let ring = |radius: f32| Path::ellipse(Point::new(66.0, 66.0), radius, radius);
    let dashed = |width: f32, cap: LineCap, dash: &[f32]| Stroke { cap, dash: dash.to_vec(), ..Stroke::new(width) };
    canvas.stroke_path(&ring(46.0), &dashed(6.0, LineCap::Butt, &[12.0, 7.0]), INK);
    canvas.stroke_path(&ring(33.0), &dashed(6.0, LineCap::Round, &[0.0, 10.0]), CORAL);
    canvas.stroke_path(&ring(20.0), &dashed(3.0, LineCap::Butt, &[9.0, 3.0, 2.0, 3.0]), SKY);
    for i in 0..16 {
        let angle = i as f32 * PI / 32.0 + 0.02;
        let to = (20.0 + 190.0 * angle.cos(), 200.0 - 190.0 * angle.sin());
        canvas.stroke_path(&polyline(&[(20.0, 200.0), to]), &Stroke::new(3.0 - i as f32 * 0.18), INK);
    }
}

/// Lineal, radial con foco, cónico y uno que se refleja.
fn gradients(canvas: &mut Canvas<'_>, _: &Assets) {
    let stops = [Stop::new(0.0, SUN), Stop::new(0.5, CORAL), Stop::new(1.0, SKY)];
    let cell = |x: f32, y: f32| Rect::new(16.0 + x * 98.0, 14.0 + y * 94.0, 90.0, 86.0);
    let radii = [(10.0, 10.0); 4];
    let linear = Gradient::linear(Point::new(16.0, 14.0), Point::new(106.0, 100.0), &stops);
    canvas.fill_rounded_rect(cell(0.0, 0.0), radii, &linear);
    let radial = Gradient::radial(Point::new(140.0, 40.0), 0.0, Point::new(159.0, 57.0), 52.0, &stops);
    canvas.fill_rounded_rect(cell(1.0, 0.0), radii, &radial);
    let wheel = [Stop::new(0.0, SUN), Stop::new(0.33, CORAL), Stop::new(0.66, SKY), Stop::new(1.0, SUN)];
    let conic = Gradient::conic(Point::new(61.0, 151.0), -PI / 2.0, TAU, &wheel);
    canvas.fill_path(&Path::ellipse(Point::new(61.0, 151.0), 43.0, 43.0), FillRule::NonZero, &conic);
    let bars = Gradient::linear(Point::new(114.0, 0.0), Point::new(126.0, 5.0), &[stops[0], stops[1]]);
    canvas.fill_rounded_rect(cell(1.0, 1.0), radii, &bars.with_spread(Spread::Reflect));
}

/// La misma imagen repetida y girada, y ampliada con y sin suavizado.
fn images(canvas: &mut Canvas<'_>, assets: &Assets) {
    let mut pattern = Pattern::new(&assets.checks);
    pattern.transform = Affine::rotate(0.5).then_inner(&Affine::scale(2.6, 2.6));
    canvas.fill_rounded_rect(Rect::new(16.0, 14.0, 188.0, 86.0), [(10.0, 10.0); 4], pattern);
    let source = assets.checks.rect().to_f32();
    for (i, sampling) in [Sampling::Nearest, Sampling::Bilinear].into_iter().enumerate() {
        let place = Rect::new(16.0 + i as f32 * 98.0, 108.0, 90.0, 90.0);
        canvas.draw_image(&assets.checks, source, place, &ImageOptions { sampling, strict: true });
    }
}

/// Los dieciséis modos de mezcla de CSS sobre el mismo fondo.
fn blends(canvas: &mut Canvas<'_>, _: &Assets) {
    use BlendMode::*;
    let modes = [
        SourceOver, Multiply, Screen, Overlay, Darken, Lighten, ColorDodge, ColorBurn, HardLight, SoftLight,
        Difference, Exclusion, Hue, Saturation, Color, Luminosity,
    ];
    let below =
        Gradient::linear(Point::new(0.0, 0.0), Point::new(42.0, 0.0), &[Stop::new(0.0, SKY), Stop::new(1.0, SUN)]);
    let above =
        Gradient::linear(Point::new(0.0, 8.0), Point::new(0.0, 40.0), &[Stop::new(0.0, CORAL), Stop::new(1.0, LEAF)]);
    for (i, mode) in modes.into_iter().enumerate() {
        canvas.save();
        canvas.concat(&Affine::translate(16.0 + (i % 4) as f32 * 49.0, 12.0 + (i / 4) as f32 * 48.0));
        canvas.fill_rounded_rect(Rect::new(0.0, 0.0, 42.0, 42.0), [(6.0, 6.0); 4], &below);
        canvas.set_blend(mode);
        canvas.fill_path(&Path::ellipse(Point::new(21.0, 21.0), 16.0, 16.0), FillRule::NonZero, &above);
        canvas.restore();
    }
}

/// Recortes que se van estrechando.
fn clips(canvas: &mut Canvas<'_>, _: &Assets) {
    canvas.clip_path(&star(Point::new(110.0, 112.0), 100.0, 5, 2), FillRule::NonZero);
    canvas.fill(SKY);
    canvas.clip_out(&Path::ellipse(Point::new(110.0, 108.0), 30.0, 30.0), FillRule::NonZero);
    for i in 0..14 {
        let line = polyline(&[(0.0, i as f32 * 26.0 - 60.0), (220.0, i as f32 * 26.0 - 140.0)]);
        canvas.stroke_path(&line, &Stroke::new(9.0), SUN);
    }
    canvas.clip_path(&Path::ellipse(Point::new(110.0, 108.0), 46.0, 46.0), FillRule::NonZero);
    canvas.fill(INK);
}

/// Transformaciones encadenadas y figuras translúcidas que se acumulan.
fn turns(canvas: &mut Canvas<'_>, _: &Assets) {
    canvas.concat(&Affine::translate(110.0, 106.0));
    for i in 0..24 {
        canvas.concat(&Affine::rotate(0.13));
        canvas.concat(&Affine::scale(0.93, 0.93));
        let color = if i % 2 == 0 { CORAL } else { SKY };
        canvas.fill_rect(Rect::new(-86.0, -86.0, 172.0, 172.0), color.fade(0.35));
    }
}

/// Un mismo dibujo pasado por nueve filtros.
fn filters(canvas: &mut Canvas<'_>, _: &Assets) {
    let chains: [Vec<Filter>; 9] = [
        vec![],
        vec![Filter::Blur { x: 2.5, y: 2.5 }],
        vec![Filter::Blur { x: 9.0, y: 0.0 }],
        vec![Filter::grayscale(1.0)],
        vec![Filter::sepia(1.0)],
        vec![Filter::invert(1.0)],
        vec![Filter::hue_rotate(PI / 2.0)],
        vec![Filter::contrast(1.8), Filter::brightness(0.8)],
        vec![Filter::Spread { x: 2.0, y: 2.0 }, Filter::saturate(3.0)],
    ];
    for (i, filters) in chains.into_iter().enumerate() {
        let center = Point::new(42.0 + (i % 3) as f32 * 68.0, 40.0 + (i / 3) as f32 * 64.0);
        canvas.push_layer(&Layer { filters, ..Layer::default() });
        canvas.fill_path(&Path::ellipse(center, 24.0, 24.0), FillRule::NonZero, SKY);
        canvas.fill_path(&star(center, 22.0, 5, 2), FillRule::NonZero, SUN);
        canvas.fill_path(&Path::ellipse(center, 7.0, 7.0), FillRule::NonZero, CORAL);
        canvas.pop_layer();
    }
}

/// Sombras de una figura con agujeros: normal, sola y con extensión.
fn shadows(canvas: &mut Canvas<'_>, _: &Assets) {
    let base = Shadow { offset: Point::new(7.0, 9.0), sigma: 4.0, spread: 0.0, color: INK.fade(0.6), only: false };
    let kinds = [
        (base, Point::new(60.0, 58.0)),
        (Shadow { only: true, ..base }, Point::new(158.0, 58.0)),
        (Shadow { offset: Point::default(), sigma: 3.0, spread: 5.0, color: SUN, ..base }, Point::new(60.0, 152.0)),
        (Shadow { sigma: 0.0, color: SKY, ..base }, Point::new(158.0, 152.0)),
    ];
    for (shadow, center) in kinds {
        canvas.push_layer(&Layer { filters: vec![Filter::Shadow(shadow)], ..Layer::default() });
        canvas.fill_path(&star(center, 38.0, 7, 3), FillRule::EvenOdd, CORAL);
        canvas.pop_layer();
    }
}

/// `box-shadow`: por fuera, por dentro, extendida y nítida.
fn boxes(canvas: &mut Canvas<'_>, _: &Assets) {
    let base = BoxShadow {
        offset: Point::new(0.0, 6.0),
        sigma: 8.0,
        spread: 0.0,
        color: INK.fade(0.5),
        inset: false,
        covered: true,
    };
    let kinds = [
        (base, 12.0),
        (BoxShadow { inset: true, sigma: 6.0, ..base }, 12.0),
        (BoxShadow { offset: Point::default(), sigma: 0.0, spread: 6.0, color: SUN, ..base }, 35.0),
        (BoxShadow { offset: Point::default(), sigma: 9.0, spread: 5.0, color: CORAL, ..base }, 3.0),
    ];
    for (i, (shadow, radius)) in kinds.into_iter().enumerate() {
        let rect = Rect::new(24.0 + (i % 2) as f32 * 102.0, 22.0 + (i / 2) as f32 * 98.0, 70.0, 70.0);
        let radii = [(radius, radius); 4];
        if !shadow.inset {
            canvas.draw_box_shadow(rect, radii, &shadow);
        }
        canvas.fill_rounded_rect(rect, radii, PAPER);
        if shadow.inset {
            canvas.draw_box_shadow(rect, radii, &shadow);
        }
    }
}

/// Unas franjas vistas a través de una máscara de luminancia, y dos capas translúcidas que no se acumulan.
fn masks(canvas: &mut Canvas<'_>, _: &Assets) {
    canvas.push_layer(&Layer::default());
    for (i, color) in [CORAL, SUN, LEAF, SKY, INK].into_iter().enumerate() {
        canvas.fill_rect(Rect::new(16.0, 14.0 + i as f32 * 20.0, 188.0, 20.0), color);
    }
    canvas.push_layer(&Layer::mask(true));
    let light = Gradient::radial(
        Point::new(110.0, 64.0),
        12.0,
        Point::new(110.0, 64.0),
        94.0,
        &[Stop::new(0.0, Color::WHITE), Stop::new(1.0, Color::BLACK)],
    );
    canvas.fill_rect(Rect::new(16.0, 14.0, 188.0, 100.0), &light);
    canvas.pop_layer();
    canvas.pop_layer();
    for (group, x) in [(true, 62.0), (false, 158.0)] {
        if group {
            canvas.push_layer(&Layer::with_opacity(0.5));
        } else {
            canvas.set_opacity(0.5);
        }
        for (i, color) in [CORAL, SUN, SKY].into_iter().enumerate() {
            let angle = i as f32 * TAU / 3.0 - PI / 2.0;
            let center = Point::new(x + 15.0 * angle.cos(), 164.0 + 15.0 * angle.sin());
            canvas.fill_path(&Path::ellipse(center, 22.0, 22.0), FillRule::NonZero, color);
        }
        if group {
            canvas.pop_layer();
        }
    }
}
