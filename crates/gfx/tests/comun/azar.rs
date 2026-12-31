//! Dibujos al azar: listas de operaciones que se pueden repetir, imprimir y recortar.

use std::f32::consts::TAU;
use std::ops::{Deref, DerefMut};
use std::sync::Arc;

use faro_base::rng::Rng;
use faro_base::{Affine, Color, FillRule, Path, Point, Rect};
use faro_gfx::{
    BlendMode, BoxShadow, Canvas, ColorMatrix, Convolution, EdgeMode, Effect, Extend, Filter, FilterGraph, FilterInput,
    FilterNode, Gradient, ImageOptions, Interpolation, Layer, Light, Lighting, LineCap, LineJoin, Mask, Paint, Pattern,
    Reflection, Sampling, Shadow, Spread, Stop, Stroke, Surface, Turbulence,
};

pub const MODES: [&str; 27] = [
    "source-over",
    "destination-over",
    "source-in",
    "destination-in",
    "source-out",
    "destination-out",
    "source-atop",
    "destination-atop",
    "xor",
    "lighter",
    "copy",
    "clear",
    "multiply",
    "screen",
    "overlay",
    "darken",
    "lighten",
    "color-dodge",
    "color-burn",
    "hard-light",
    "soft-light",
    "difference",
    "exclusion",
    "hue",
    "saturation",
    "color",
    "luminosity",
];

/// Azar que puede colar valores disparatados entre los razonables.
pub struct Dice<'a> {
    rng: &'a mut Rng,
    /// Probabilidad de que un número salga disparatado.
    wild: f64,
}

impl<'a> Dice<'a> {
    pub fn new(rng: &'a mut Rng, wild: f64) -> Dice<'a> {
        Dice { rng, wild }
    }
}

impl Deref for Dice<'_> {
    type Target = Rng;
    fn deref(&self) -> &Rng {
        self.rng
    }
}

impl DerefMut for Dice<'_> {
    fn deref_mut(&mut self) -> &mut Rng {
        self.rng
    }
}

/// Una operación del lienzo con todo lo que necesita.
#[derive(Debug, Clone)]
pub enum Op {
    Transform(Affine),
    Opacity(f32),
    Blend(BlendMode),
    Save,
    Restore,
    ClipRect(Rect),
    ClipPath(Path, FillRule),
    ClipOut(Path, FillRule),
    Fill(Ink),
    Rect(Rect, Ink),
    Path(Path, FillRule, Ink),
    Stroke(Path, Stroke, Ink),
    Image(Rect, Rect, ImageOptions),
    Masks(Path, Vec<Point<i32>>, Ink),
    ClearRect(Rect),
    BoxShadow(Rect, [(f32, f32); 4], BoxShadow),
    PushLayer(Layer),
    PopLayer,
}

/// Una pintura que no presta nada.
#[derive(Debug, Clone)]
pub enum Ink {
    Color(Color),
    Gradient(Gradient),
    Pattern(Affine, [Extend; 2], Sampling),
}

/// Un dibujo: sus operaciones y la imagen que usan.
#[derive(Clone)]
pub struct Drawing {
    pub ops: Vec<Op>,
    pub image: Surface,
}

/// Un número entre dos, o cualquier cosa si toca disparatar.
pub fn range(rng: &mut Dice, lo: f32, hi: f32) -> f32 {
    let wild = rng.wild;
    if wild > 0.0 && rng.chance(wild) {
        const ODD: [f32; 14] = [
            0.0,
            -0.0,
            1.0,
            -1.0,
            f32::NAN,
            f32::INFINITY,
            f32::NEG_INFINITY,
            f32::MAX,
            f32::MIN,
            f32::MIN_POSITIVE,
            1e-40,
            1e9,
            -2_147_483_648.0,
            16_777_217.0,
        ];
        return if rng.chance(0.2) { f32::from_bits(rng.u64() as u32) } else { *rng.pick(&ODD) };
    }
    lo + rng.f32() * (hi - lo)
}

/// Un punto que casi siempre cae en una superficie de 64×52 y a veces muy lejos.
pub fn point(rng: &mut Dice) -> Point {
    let far = if rng.chance(0.03) { 1e5 } else { 1.0 };
    Point::new(range(rng, -10.0, 75.0) * far, range(rng, -10.0, 62.0) * far)
}

pub fn rect(rng: &mut Dice) -> Rect {
    let (at, whole) = (point(rng), rng.chance(0.3));
    let r = Rect::new(at.x, at.y, range(rng, 0.0, 50.0), range(rng, 0.0, 40.0));
    if whole { Rect::new(r.x.round(), r.y.round(), r.width.round(), r.height.round()) } else { r }
}

pub fn color(rng: &mut Dice) -> Color {
    let alpha = if rng.chance(0.4) { 1.0 } else { range(rng, 0.0, 1.0) };
    Color::rgba(range(rng, 0.0, 1.0), range(rng, 0.0, 1.0), range(rng, 0.0, 1.0), alpha)
}

pub fn path(rng: &mut Dice) -> Path {
    match rng.below(5) {
        0 => Path::ellipse(point(rng), range(rng, 0.0, 30.0), range(rng, 0.0, 30.0)),
        1 => Path::rounded_rect(rect(rng), [range(rng, 0.0, 20.0); 4]),
        _ => {
            let mut path = Path::new();
            path.move_to(point(rng));
            for _ in 0..1 + rng.below(12) {
                match rng.below(8) {
                    0 => path.quad_to(point(rng), point(rng)),
                    1 => path.cubic_to(point(rng), point(rng), point(rng)),
                    2 => path.close(),
                    3 => path.move_to(point(rng)),
                    _ => path.line_to(point(rng)),
                }
            }
            path
        }
    }
}

pub fn transform(rng: &mut Dice) -> Affine {
    match rng.below(5) {
        0 => Affine::translate(range(rng, -20.0, 20.0), range(rng, -20.0, 20.0)),
        1 => Affine::scale(range(rng, -2.0, 3.0), range(rng, -2.0, 3.0)),
        2 => Affine::rotate(range(rng, -3.0, 3.0)).then_inner(&Affine::translate(5.0, 3.0)),
        3 => {
            let mut v = || range(rng, -2.0, 2.0);
            Affine::new(v(), v(), v(), v(), 20.0 + v(), 9.0 + v())
        }
        _ => Affine::IDENTITY,
    }
}

pub fn rule(rng: &mut Dice) -> FillRule {
    *rng.pick(&[FillRule::NonZero, FillRule::EvenOdd])
}

pub fn blend(rng: &mut Dice) -> BlendMode {
    BlendMode::from_name(rng.pick(&MODES)).unwrap()
}

pub fn stroke(rng: &mut Dice) -> Stroke {
    Stroke {
        width: if rng.chance(0.2) { range(rng, 0.0, 1.0) } else { range(rng, 0.0, 14.0) },
        cap: *rng.pick(&[LineCap::Butt, LineCap::Round, LineCap::Square]),
        join: *rng.pick(&[LineJoin::Miter, LineJoin::Round, LineJoin::Bevel]),
        miter_limit: range(rng, 0.5, 12.0),
        dash: (0..if rng.chance(0.5) { 0 } else { rng.below(5) }).map(|_| range(rng, 0.0, 12.0)).collect(),
        dash_offset: range(rng, -20.0, 20.0),
    }
}

pub fn gradient(rng: &mut Dice) -> Gradient {
    let mut offsets: Vec<f32> = (0..1 + rng.below(5)).map(|_| range(rng, 0.0, 1.0)).collect();
    offsets.sort_by(f32::total_cmp);
    let stops: Vec<Stop> = offsets.into_iter().map(|offset| Stop::new(offset, color(rng))).collect();
    let gradient = match rng.below(3) {
        0 => Gradient::linear(point(rng), point(rng), &stops),
        1 => Gradient::radial(point(rng), range(rng, 0.0, 9.0), point(rng), range(rng, 0.0, 50.0), &stops),
        _ => Gradient::conic(point(rng), range(rng, 0.0, TAU), range(rng, 0.1, TAU), &stops),
    };
    gradient
        .with_spread(*rng.pick(&[Spread::Pad, Spread::Repeat, Spread::Reflect]))
        .with_interpolation(*rng.pick(&[Interpolation::Premultiplied, Interpolation::Straight]))
        .with_transform(if rng.chance(0.3) { transform(rng) } else { Affine::IDENTITY })
}

/// Un entero de 0 a `hi`, o de los confines si toca disparatar.
fn whole(rng: &mut Dice, hi: usize) -> i32 {
    let wild = rng.wild;
    if wild > 0.0 && rng.chance(wild) { *rng.pick(&[i32::MIN, i32::MAX, -1, 1 << 30]) } else { rng.below(hi) as i32 }
}

fn sampling(rng: &mut Dice) -> Sampling {
    *rng.pick(&[Sampling::Nearest, Sampling::Bilinear, Sampling::Smooth])
}

pub fn ink(rng: &mut Dice) -> Ink {
    match rng.below(5) {
        0 | 1 => Ink::Gradient(gradient(rng)),
        2 => {
            let extends = [Extend::Repeat, Extend::None, Extend::Pad];
            Ink::Pattern(transform(rng), [*rng.pick(&extends), *rng.pick(&extends)], sampling(rng))
        }
        _ => Ink::Color(color(rng)),
    }
}

pub fn filter(rng: &mut Dice) -> Filter {
    match rng.below(9) {
        7 | 8 => Filter::Graph(Arc::new(graph(rng))),
        0 | 1 => Filter::Blur { x: range(rng, 0.0, 6.0), y: range(rng, 0.0, 6.0) },
        2 => Filter::Shadow(Shadow {
            offset: Point::new(range(rng, -9.0, 9.0), range(rng, -9.0, 9.0)),
            sigma: range(rng, 0.0, 5.0),
            spread: range(rng, -3.0, 4.0),
            color: color(rng),
            only: rng.chance(0.3),
        }),
        3 => Filter::Color(ColorMatrix(std::array::from_fn(|_| range(rng, -1.0, 1.0)))),
        4 => Filter::Transfer(Box::new(std::array::from_fn(|_| std::array::from_fn(|_| rng.u64() as u8)))),
        5 => Filter::Spread { x: range(rng, -3.0, 4.0), y: range(rng, -3.0, 4.0) },
        _ => Filter::Luminance,
    }
}

/// Un `<filter>` con efectos de todas las clases, que usan resultados anteriores y a veces uno que no existe.
fn graph(rng: &mut Dice) -> FilterGraph {
    let area = |rng: &mut Dice| {
        Rect::new(range(rng, -10.0, 40.0), range(rng, -10.0, 30.0), range(rng, 1.0, 60.0), range(rng, 1.0, 60.0))
    };
    let node = |rng: &mut Dice, i: usize| {
        let inputs = (0..rng.below(4)).map(|_| match rng.below(4) {
            0 => FilterInput::Graphic,
            1 => FilterInput::Alpha,
            _ => FilterInput::Node(rng.below(i + 1)),
        });
        let inputs = inputs.collect();
        FilterNode { effect: effect(rng), inputs, area: area(rng), is_linear: rng.chance(0.4) }
    };
    let nodes = (0..rng.below(6)).map(|i| node(rng, i)).collect();
    FilterGraph { region: area(rng), nodes }
}

fn effect(rng: &mut Dice) -> Effect {
    let point = |rng: &mut Dice| [range(rng, -20.0, 80.0), range(rng, -20.0, 80.0), range(rng, 0.0, 50.0)];
    match rng.below(16) {
        0 => Effect::Blend(blend(rng)),
        1 => Effect::Arithmetic(std::array::from_fn(|_| range(rng, -1.0, 2.0))),
        2 => Effect::Color(ColorMatrix(std::array::from_fn(|_| range(rng, -1.0, 1.0)))),
        3 => Effect::Transfer(Box::new(std::array::from_fn(|_| std::array::from_fn(|_| rng.u64() as u8)))),
        4 => {
            let order = [1 + rng.below(4), 1 + rng.below(4)];
            Effect::Convolve(Convolution {
                order,
                kernel: (0..order[0] * order[1]).map(|_| range(rng, -1.0, 1.0)).collect(),
                divisor: range(rng, 0.5, 2.0),
                bias: range(rng, -0.5, 0.5),
                target: order.map(|n| rng.below(n)),
                edges: *rng.pick(&[EdgeMode::Duplicate, EdgeMode::Wrap, EdgeMode::None]),
                keeps_alpha: rng.chance(0.5),
            })
        }
        5 | 6 => Effect::Light(Lighting {
            light: match rng.below(3) {
                0 => Light::Distant { azimuth: range(rng, 0.0, TAU), elevation: range(rng, 0.0, 1.5) },
                1 => Light::Point(point(rng)),
                _ => Light::Spot {
                    at: point(rng),
                    toward: point(rng),
                    exponent: range(rng, 0.0, 9.0),
                    limit: rng.chance(0.5).then(|| range(rng, 0.0, 1.0)),
                },
            },
            color: color(rng),
            height: range(rng, -5.0, 5.0),
            reflection: if rng.chance(0.5) {
                Reflection::Diffuse(range(rng, 0.0, 2.0))
            } else {
                Reflection::Specular(range(rng, 0.0, 2.0), range(rng, 1.0, 20.0))
            },
        }),
        7 => Effect::Displace { scale: range(rng, -20.0, 20.0), channels: [rng.below(4), rng.below(4)] },
        8 => Effect::Shadow {
            offset: Point::new(range(rng, -9.0, 9.0), range(rng, -9.0, 9.0)),
            sigma: [range(rng, 0.0, 4.0), range(rng, 0.0, 4.0)],
            color: color(rng),
        },
        9 => Effect::Flood(color(rng)),
        10 => Effect::Blur([range(rng, 0.0, 5.0), range(rng, 0.0, 5.0)]),
        11 => Effect::Merge,
        12 => Effect::Spread([range(rng, -3.0, 4.0), range(rng, -3.0, 4.0)]),
        13 => Effect::Offset(Point::new(range(rng, -20.0, 20.0), range(rng, -20.0, 20.0))),
        14 => Effect::Tile,
        _ => Effect::Turbulence(Turbulence::new(
            [range(rng, 0.0, 0.2), range(rng, 0.0, 0.2)],
            rng.below(5) as u32,
            range(rng, -5.0, 99.0),
            rng.chance(0.5),
            rng.chance(0.5).then(|| std::array::from_fn(|_| range(rng, 1.0, 40.0))),
        )),
    }
}

/// Una imagen con colores que cambian a cada píxel.
pub fn noise(rng: &mut Dice, width: u32, height: u32) -> Surface {
    let mut surface = Surface::new(width, height);
    surface.pixels_mut().iter_mut().for_each(|p| *p = color(rng).to_premultiplied8());
    surface
}

impl Op {
    pub fn random(rng: &mut Dice) -> Op {
        match rng.below(22) {
            0 | 1 => Op::Transform(transform(rng)),
            2 => Op::Opacity(range(rng, 0.0, 1.0)),
            3 => Op::Blend(blend(rng)),
            4 => Op::Save,
            5 => Op::Restore,
            6 => Op::ClipRect(rect(rng)),
            7 => Op::ClipPath(path(rng), rule(rng)),
            8 => Op::ClipOut(path(rng), rule(rng)),
            9 => Op::Fill(ink(rng)),
            10 => Op::Rect(rect(rng), ink(rng)),
            11 | 12 => Op::Path(path(rng), rule(rng), ink(rng)),
            13 | 14 => Op::Stroke(path(rng), stroke(rng), ink(rng)),
            15 => {
                let source = Rect::new(range(rng, -5.0, 10.0), range(rng, -5.0, 10.0), 20.5, 9.0);
                Op::Image(source, rect(rng), ImageOptions { sampling: sampling(rng), strict: rng.chance(0.5) })
            }
            16 => {
                let places = (0..4).map(|i| Point::new(i * 15 - 5, whole(rng, 50))).collect();
                Op::Masks(path(rng), places, ink(rng))
            }
            17 => Op::ClearRect(rect(rng)),
            18 => {
                let shadow = BoxShadow {
                    offset: Point::new(range(rng, -9.0, 9.0), range(rng, -9.0, 9.0)),
                    sigma: range(rng, 0.0, 6.0),
                    spread: range(rng, -4.0, 6.0),
                    color: color(rng),
                    inset: rng.chance(0.5),
                    covered: rng.chance(0.5),
                };
                let radii = std::array::from_fn(|_| (range(rng, -4.0, 15.0), range(rng, -4.0, 15.0)));
                Op::BoxShadow(rect(rng), radii, shadow)
            }
            19 | 20 => {
                let filters = (0..rng.below(3)).map(|_| filter(rng)).collect();
                Op::PushLayer(Layer { opacity: range(rng, 0.0, 1.0), blend: blend(rng), filters })
            }
            _ => Op::PopLayer,
        }
    }

    pub fn apply(&self, canvas: &mut Canvas<'_>, image: &Surface) {
        match self {
            Op::Transform(m) => canvas.set_transform(*m),
            Op::Opacity(opacity) => canvas.set_opacity(*opacity),
            Op::Blend(mode) => canvas.set_blend(*mode),
            Op::Save => canvas.save(),
            Op::Restore => canvas.restore(),
            Op::ClipRect(rect) => canvas.clip_rect(*rect),
            Op::ClipPath(path, rule) => canvas.clip_path(path, *rule),
            Op::ClipOut(path, rule) => canvas.clip_out(path, *rule),
            Op::Fill(ink) => canvas.fill(ink.paint(image)),
            Op::Rect(rect, ink) => canvas.fill_rect(*rect, ink.paint(image)),
            Op::Path(path, rule, ink) => canvas.fill_path(path, *rule, ink.paint(image)),
            Op::Stroke(path, stroke, ink) => canvas.stroke_path(path, stroke, ink.paint(image)),
            Op::Image(src, dst, options) => canvas.draw_image(image, *src, *dst, options),
            Op::Masks(path, places, ink) => {
                let mask = Mask::from_path(path, FillRule::NonZero, &Affine::scale(0.4, 0.4));
                canvas.draw_masks(places.iter().map(|&at| (&mask, at)), ink.paint(image));
            }
            Op::ClearRect(rect) => canvas.clear_rect(*rect),
            Op::BoxShadow(rect, radii, shadow) => canvas.draw_box_shadow(*rect, *radii, shadow),
            Op::PushLayer(layer) => canvas.push_layer(layer),
            Op::PopLayer => canvas.pop_layer(),
        }
    }
}

impl Ink {
    pub fn paint<'a>(&'a self, image: &'a Surface) -> Paint<'a> {
        match self {
            Ink::Color(color) => Paint::Color(*color),
            Ink::Gradient(gradient) => Paint::Gradient(gradient),
            Ink::Pattern(transform, [extend_x, extend_y], sampling) => Paint::Pattern(Pattern {
                transform: *transform,
                extend_x: *extend_x,
                extend_y: *extend_y,
                sampling: *sampling,
                ..Pattern::new(image)
            }),
        }
    }
}

impl Drawing {
    pub fn random(rng: &mut Dice) -> Drawing {
        let (width, height) = (1 + rng.below(40) as u32, 1 + rng.below(40) as u32);
        let image = noise(rng, width, height);
        Drawing { ops: (0..4 + rng.below(14)).map(|_| Op::random(rng)).collect(), image }
    }

    pub fn draw(&self, canvas: &mut Canvas<'_>) {
        self.ops.iter().for_each(|op| op.apply(canvas, &self.image));
        // Las capas que se hayan quedado abiertas; las que sobren no hacen nada.
        self.ops.iter().for_each(|_| canvas.pop_layer());
    }
}
