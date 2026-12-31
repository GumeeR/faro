//! Un `CanvasRenderingContext2D` en miniatura sobre `faro_gfx`: lo justo para repetir las escenas de Chromium.

use std::collections::HashMap;
use std::f32::consts::TAU;

use faro_base::{Affine, Color, FillRule, Image, Json, Path, PathCmd, Point, Rect};
use faro_gfx::{
    BlendMode, BoxShadow, Canvas, Clip, Extend, Filter, Gradient, ImageOptions, Interpolation, Layer, LineCap,
    LineJoin, Paint, Pattern, Sampling, Shadow, Stop, Stroke, Surface,
};

#[derive(Clone)]
enum Style {
    Color(Color),
    Object(usize),
}

enum Object {
    Gradient { method: String, numbers: Vec<f32>, stops: Vec<Stop> },
    Pattern { image: String, extend: [Extend; 2], transform: Affine },
}

#[derive(Clone)]
struct State {
    transform: Affine,
    clip: Option<Clip>,
    fill: Style,
    stroke: Style,
    line: Stroke,
    alpha: f32,
    blend: BlendMode,
    shadow_offset: Point,
    shadow_blur: f32,
    shadow_color: Color,
    filters: Vec<Filter>,
    smooth: bool,
    quality: String,
}

pub struct Context<'a> {
    pub surface: Surface,
    images: &'a [(String, Image)],
    state: State,
    saved: Vec<State>,
    /// En píxeles: cada punto se transforma al añadirlo.
    path: Path,
    objects: HashMap<usize, Object>,
}

fn text(json: &Json) -> &str {
    json.as_str().unwrap_or_else(|| panic!("no es texto: {json}"))
}

fn number(json: &Json) -> f32 {
    json.as_f64().unwrap_or_else(|| panic!("no es un número: {json}")) as f32
}

/// `#rgb`, `#rrggbb` y `rgba(r,g,b,a)`.
fn color(css: &str) -> Color {
    if let Some(hex) = css.strip_prefix('#') {
        let v = u32::from_str_radix(hex, 16).unwrap();
        let v = if hex.len() == 3 { (v & 0xf00) << 8 | (v & 0xf0) << 4 | v & 0xf } else { v };
        return Color::from_hex(if hex.len() == 3 { v * 17 } else { v });
    }
    let inside = css.strip_prefix("rgba(").and_then(|c| c.strip_suffix(')')).unwrap_or_else(|| panic!("color {css}"));
    let v: Vec<f32> = inside.split(',').map(|v| v.trim().parse().unwrap()).collect();
    Color::rgba(v[0] / 255.0, v[1] / 255.0, v[2] / 255.0, v[3])
}

/// Las funciones de `filter` de CSS.
fn filters(css: &str) -> Vec<Filter> {
    let (mut out, mut rest) = (Vec::new(), css.trim());
    while let Some((name, tail)) = rest.split_once('(') {
        let mut depth = 1;
        let end = tail.find(|c| {
            depth += i32::from(c == '(') - i32::from(c == ')');
            depth == 0
        });
        let (args, after) = tail.split_at(end.expect("falta un paréntesis"));
        let value = |s: &str| {
            let digits = s.trim_end_matches(|c: char| c.is_ascii_alphabetic());
            digits.parse::<f32>().unwrap_or_else(|_| panic!("valor {s}"))
        };
        out.push(match name {
            "blur" => Filter::Blur { x: value(args), y: value(args) },
            "brightness" => Filter::brightness(value(args)),
            "contrast" => Filter::contrast(value(args)),
            "grayscale" => Filter::grayscale(value(args)),
            "sepia" => Filter::sepia(value(args)),
            "saturate" => Filter::saturate(value(args)),
            "hue-rotate" => Filter::hue_rotate(value(args).to_radians()),
            "invert" => Filter::invert(value(args)),
            "opacity" => Filter::opacity(value(args)),
            "drop-shadow" => {
                let mut parts = args.splitn(4, ' ');
                let mut next = || parts.next().unwrap();
                Filter::drop_shadow(Point::new(value(next()), value(next())), value(next()), color(next()))
            }
            _ => panic!("filtro {name}"),
        });
        rest = after[1..].trim_start();
    }
    out
}

impl<'a> Context<'a> {
    pub fn new(width: u32, height: u32, images: &'a [(String, Image)]) -> Context<'a> {
        let state = State {
            transform: Affine::IDENTITY,
            clip: None,
            fill: Style::Color(Color::BLACK),
            stroke: Style::Color(Color::BLACK),
            line: Stroke::default(),
            alpha: 1.0,
            blend: BlendMode::SourceOver,
            shadow_offset: Point::default(),
            shadow_blur: 0.0,
            shadow_color: Color::TRANSPARENT,
            filters: Vec::new(),
            smooth: true,
            quality: "low".to_owned(),
        };
        let surface = Surface::new(width, height);
        Context { surface, images, state, saved: Vec::new(), path: Path::new(), objects: HashMap::new() }
    }

    fn image(&self, name: &str) -> &'a Image {
        &self.images.iter().find(|(n, _)| n == name).unwrap_or_else(|| panic!("no hay imagen {name}")).1
    }

    pub fn run(&mut self, ops: &[Json]) {
        ops.iter().for_each(|op| self.call(op.as_array().expect("una operación es una lista")));
    }

    fn call(&mut self, op: &[Json]) {
        let args = &op[1..];
        // Los números, si no hay otra cosa por medio.
        let n: Vec<f32> = args.iter().map_while(Json::as_f64).map(|v| v as f32).collect();
        let p = |i: usize| Point::new(n[i], n[i + 1]);
        let rule = || match args.first().and_then(Json::as_str) {
            Some("evenodd") => FillRule::EvenOdd,
            _ => FillRule::NonZero,
        };
        let back = |i: usize| args.get(i).and_then(Json::as_bool).unwrap_or(false);
        match text(&op[0]) {
            "poner" => self.set(text(&args[0]), &args[1]),
            "crear" => self.create(n[0] as usize, text(&args[1]), &args[2..]),
            "llamar" => self.configure(n[0] as usize, text(&args[1]), &args[2..]),
            "save" => self.saved.push(self.state.clone()),
            "restore" => {
                if let Some(state) = self.saved.pop() {
                    self.state = state;
                }
            }
            "translate" => self.concat(Affine::translate(n[0], n[1])),
            "scale" => self.concat(Affine::scale(n[0], n[1])),
            "rotate" => self.concat(Affine::rotate(n[0])),
            "transform" => self.concat(Affine::new(n[0], n[1], n[2], n[3], n[4], n[5])),
            "setTransform" => self.state.transform = Affine::new(n[0], n[1], n[2], n[3], n[4], n[5]),
            "beginPath" => self.path = Path::new(),
            "moveTo" => self.path.move_to(self.state.transform.apply(p(0))),
            "lineTo" => self.path.line_to(self.state.transform.apply(p(0))),
            "quadraticCurveTo" => {
                let m = self.state.transform;
                self.path.quad_to(m.apply(p(0)), m.apply(p(2)));
            }
            "bezierCurveTo" => {
                let m = self.state.transform;
                self.path.cubic_to(m.apply(p(0)), m.apply(p(2)), m.apply(p(4)));
            }
            "closePath" => self.path.close(),
            "rect" => self.add_shape(&Path::rect(Rect::new(n[0], n[1], n[2], n[3])), p(0)),
            "roundRect" => {
                let radii: Vec<f32> = match &args[4] {
                    Json::Array(items) => items.iter().map(number).collect(),
                    one => vec![number(one); 4],
                };
                let radii = radii.try_into().expect("cuatro radios");
                self.add_shape(&Path::rounded_rect(Rect::new(n[0], n[1], n[2], n[3]), radii), p(0));
            }
            "arc" => self.arc(p(0), n[2], n[2], 0.0, n[3], n[4], back(5)),
            "ellipse" => self.arc(p(0), n[2], n[3], n[4], n[5], n[6], back(7)),
            "fill" => {
                let Some(path) = self.user_path() else { return };
                self.paint(false, |canvas, paint| canvas.fill_path(&path, rule(), paint));
            }
            "stroke" => {
                let Some(path) = self.user_path() else { return };
                let line = self.state.line.clone();
                self.paint(true, |canvas, paint| canvas.stroke_path(&path, &line, paint));
            }
            "fillRect" => {
                let rect = Rect::new(n[0], n[1], n[2], n[3]);
                self.paint(false, |canvas, paint| canvas.fill_rect(rect, paint));
            }
            "strokeRect" => {
                let (path, line) = (Path::rect(Rect::new(n[0], n[1], n[2], n[3])), self.state.line.clone());
                self.paint(true, |canvas, paint| canvas.stroke_path(&path, &line, paint));
            }
            "setLineDash" => self.state.line.dash = args[0].as_array().unwrap().iter().map(number).collect(),
            "clearRect" => {
                let mut canvas = Canvas::new(&mut self.surface);
                self.state.clip.iter().for_each(|clip| canvas.set_clip(clip.clone()));
                canvas.set_transform(self.state.transform);
                canvas.clear_rect(Rect::new(n[0], n[1], n[2], n[3]));
            }
            "clip" => {
                let mut canvas = Canvas::new(&mut self.surface);
                self.state.clip.iter().for_each(|clip| canvas.set_clip(clip.clone()));
                canvas.clip_path(&self.path, rule());
                self.state.clip = Some(canvas.clip());
            }
            "caja" => self.shadow_box(&args[0], &args[1], text(&args[2])),
            "drawImage" => self.draw_image(text(args[0].get("img").unwrap()), &args[1..]),
            "putImageData" => {
                let image = self.image(text(args[0].get("datos").unwrap()));
                let n: Vec<i32> = args[1..].iter().map(|v| number(v) as i32).collect();
                let dirty = (n.len() > 2).then(|| {
                    let (x, y, w, h) = (n[2], n[3], n[4], n[5]);
                    Rect::new(x.min(x + w), y.min(y + h), w.abs(), h.abs())
                });
                self.surface.write(image, Point::new(n[0], n[1]), dirty);
            }
            other => panic!("operación desconocida: {other}"),
        }
    }

    fn set(&mut self, name: &str, value: &Json) {
        let style = |value: &Json| match value {
            Json::String(css) => Style::Color(color(css)),
            object => Style::Object(number(object.get("ref").unwrap()) as usize),
        };
        let s = &mut self.state;
        match name {
            "fillStyle" => s.fill = style(value),
            "strokeStyle" => s.stroke = style(value),
            "globalAlpha" => s.alpha = number(value),
            "globalCompositeOperation" => s.blend = BlendMode::from_name(text(value)).unwrap(),
            "lineWidth" => s.line.width = number(value),
            "lineCap" => {
                s.line.cap = match text(value) {
                    "round" => LineCap::Round,
                    "square" => LineCap::Square,
                    _ => LineCap::Butt,
                }
            }
            "lineJoin" => {
                s.line.join = match text(value) {
                    "round" => LineJoin::Round,
                    "bevel" => LineJoin::Bevel,
                    _ => LineJoin::Miter,
                }
            }
            "miterLimit" => s.line.miter_limit = number(value),
            "lineDashOffset" => s.line.dash_offset = number(value),
            "shadowOffsetX" => s.shadow_offset.x = number(value),
            "shadowOffsetY" => s.shadow_offset.y = number(value),
            "shadowBlur" => s.shadow_blur = number(value),
            "shadowColor" => s.shadow_color = color(text(value)),
            "filter" => s.filters = filters(text(value)),
            "imageSmoothingEnabled" => s.smooth = value.as_bool().unwrap(),
            "imageSmoothingQuality" => s.quality = text(value).to_owned(),
            other => panic!("propiedad desconocida: {other}"),
        }
    }

    fn create(&mut self, id: usize, method: &str, args: &[Json]) {
        let object = if method == "createPattern" {
            let extend = match text(&args[1]) {
                "repeat" => [Extend::Repeat; 2],
                "repeat-x" => [Extend::Repeat, Extend::None],
                "repeat-y" => [Extend::None, Extend::Repeat],
                _ => [Extend::None; 2],
            };
            let image = text(args[0].get("img").unwrap()).to_owned();
            Object::Pattern { image, extend, transform: Affine::IDENTITY }
        } else {
            let numbers = args.iter().map(number).collect();
            Object::Gradient { method: method.to_owned(), numbers, stops: Vec::new() }
        };
        self.objects.insert(id, object);
    }

    fn configure(&mut self, id: usize, method: &str, args: &[Json]) {
        match (self.objects.get_mut(&id).unwrap(), method) {
            (Object::Gradient { stops, .. }, "addColorStop") => {
                let stop = Stop::new(number(&args[0]), color(text(&args[1])));
                // Se ordenan por posición y, a igualdad, por orden de llegada.
                let at = stops.partition_point(|s| s.offset <= stop.offset);
                stops.insert(at, stop);
            }
            (Object::Pattern { transform, .. }, "setTransform") => {
                let n: Vec<f32> = args.iter().map(number).collect();
                *transform = Affine::new(n[0], n[1], n[2], n[3], n[4], n[5]);
            }
            _ => panic!("método desconocido: {method}"),
        }
    }

    fn concat(&mut self, m: Affine) {
        self.state.transform = self.state.transform.then_inner(&m);
    }

    /// El trazado en el espacio del usuario, o `None` si la transformación no se puede deshacer.
    fn user_path(&self) -> Option<Path> {
        Some(self.path.transform(&self.state.transform.invert()?))
    }

    /// Añade una figura cerrada del espacio del usuario. El lápiz se queda en la esquina `corner`.
    fn add_shape(&mut self, path: &Path, corner: Point) {
        self.path.extend(&path.transform(&self.state.transform));
        self.path.move_to(self.state.transform.apply(corner));
    }

    fn arc(&mut self, center: Point, rx: f32, ry: f32, rotation: f32, start: f32, end: f32, back: bool) {
        let sweep = if back { start - end } else { end - start };
        let sweep = if sweep >= TAU { TAU } else { sweep.rem_euclid(TAU) };
        let mut arc = Path::new();
        arc.arc(center, rx, ry, rotation, start, if back { -sweep } else { sweep });
        // Un arco sigue donde estaba el lápiz: hasta su principio va una recta.
        let arc = arc.transform(&self.state.transform);
        for cmd in arc.cmds() {
            match *cmd {
                PathCmd::MoveTo(p) | PathCmd::LineTo(p) => self.path.line_to(p),
                PathCmd::QuadTo(c, p) => self.path.quad_to(c, p),
                PathCmd::CubicTo(a, b, p) => self.path.cubic_to(a, b, p),
                PathCmd::Close => self.path.close(),
            }
        }
    }

    /// Dibuja con el estilo de relleno o el de línea, con todo lo que canvas pone alrededor: sombra, filtro y mezcla.
    fn paint(&mut self, stroke: bool, draw: impl Fn(&mut Canvas<'_>, Paint<'_>)) {
        let style = if stroke { self.state.stroke.clone() } else { self.state.fill.clone() };
        let (gradient, image);
        let paint = match style {
            Style::Color(color) => Paint::Color(color),
            Style::Object(id) => match &self.objects[&id] {
                Object::Gradient { method, numbers: n, stops } => {
                    let p = |i: usize| Point::new(n[i], n[i + 1]);
                    gradient = match method.as_str() {
                        "createLinearGradient" => Gradient::linear(p(0), p(2), stops),
                        "createRadialGradient" => Gradient::radial(p(0), n[2], p(3), n[5], stops),
                        _ => Gradient::conic(p(1), n[0], TAU, stops),
                    }
                    .with_interpolation(Interpolation::Straight);
                    // Canvas no dibuja nada con un degradado cuyos extremos coinciden.
                    if gradient.is_degenerate() {
                        return;
                    }
                    Paint::Gradient(&gradient)
                }
                Object::Pattern { image: name, extend, transform } => {
                    image = Surface::from_image(self.image(name));
                    Paint::Pattern(Pattern {
                        transform: *transform,
                        extend_x: extend[0],
                        extend_y: extend[1],
                        sampling: self.sampling(),
                        ..Pattern::new(&image)
                    })
                }
            },
        };
        self.compose(|canvas| draw(canvas, paint));
    }

    /// Un `box-shadow`, con las medidas y el color al final, como los escribe la lista de escenas.
    fn shadow_box(&mut self, rect: &Json, radii: &Json, css: &str) {
        let numbers = |json: &Json| json.as_array().unwrap().iter().map(number).collect::<Vec<f32>>();
        let r = numbers(rect);
        let radii: Vec<Vec<f32>> = radii.as_array().unwrap().iter().map(numbers).collect();
        let (inset, css) = css.strip_prefix("inset ").map_or((false, css), |rest| (true, rest));
        let mut parts = css.splitn(5, ' ');
        let mut length = || parts.next().unwrap().trim_end_matches("px").parse::<f32>().unwrap();
        let (x, y, blur, spread) = (length(), length(), length(), length());
        let shadow = BoxShadow {
            offset: Point::new(x, y),
            sigma: blur / 2.0,
            spread,
            color: color(parts.next().unwrap()),
            inset,
            covered: false,
        };
        let radii = std::array::from_fn(|i| (radii[i][0], radii[i][1]));
        Canvas::new(&mut self.surface).draw_box_shadow(Rect::new(r[0], r[1], r[2], r[3]), radii, &shadow);
    }

    fn sampling(&self) -> Sampling {
        match (self.state.smooth, self.state.quality.as_str()) {
            (false, _) => Sampling::Nearest,
            (true, "low") => Sampling::Bilinear,
            _ => Sampling::Smooth,
        }
    }

    fn draw_image(&mut self, name: &str, args: &[Json]) {
        let image = Surface::from_image(self.image(name));
        let n: Vec<f32> = args.iter().map(number).collect();
        let (w, h) = (image.width() as f32, image.height() as f32);
        let (src, dst) = match n[..] {
            [x, y] => (Rect::new(0.0, 0.0, w, h), Rect::new(x, y, w, h)),
            [x, y, dw, dh] => (Rect::new(0.0, 0.0, w, h), Rect::new(x, y, dw, dh)),
            [sx, sy, sw, sh, x, y, dw, dh] => (Rect::new(sx, sy, sw, sh), Rect::new(x, y, dw, dh)),
            _ => panic!("drawImage con {} números", n.len()),
        };
        let options = ImageOptions { sampling: self.sampling(), strict: false };
        self.compose(|canvas| canvas.draw_image(&image, src, dst, &options));
    }

    fn compose(&mut self, draw: impl Fn(&mut Canvas<'_>)) {
        let s = &self.state;
        let mut canvas = Canvas::new(&mut self.surface);
        s.clip.iter().for_each(|clip| canvas.set_clip(clip.clone()));
        let layered = |canvas: &mut Canvas<'_>, filters: Vec<Filter>| {
            canvas.push_layer(&Layer { blend: s.blend, filters, ..Layer::default() });
            canvas.set_transform(s.transform);
            canvas.set_opacity(s.alpha);
            draw(canvas);
            canvas.pop_layer();
        };
        let casts = s.shadow_color.a > 0.0 && (s.shadow_blur > 0.0 || s.shadow_offset != Point::default());
        if casts {
            let shadow = Shadow {
                offset: s.shadow_offset,
                sigma: s.shadow_blur / 2.0,
                spread: 0.0,
                color: s.shadow_color,
                only: true,
            };
            layered(&mut canvas, s.filters.iter().cloned().chain([Filter::Shadow(shadow)]).collect());
        }
        if s.filters.is_empty() {
            canvas.set_transform(s.transform);
            canvas.set_opacity(s.alpha);
            canvas.set_blend(s.blend);
            draw(&mut canvas);
        } else {
            layered(&mut canvas, s.filters.clone());
        }
    }
}
