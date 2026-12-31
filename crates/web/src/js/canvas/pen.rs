//! El trazo que se va haciendo, el de `Path2D` y los métodos que comparten.

use super::*;

/// Un trazado que se va construyendo. Los puntos están en las coordenadas de `space`, y solo se convierten si la transformación cambia a medias.
#[derive(Clone)]
pub(super) struct Pen {
    pub(super) path: Path,
    pub(super) space: Affine,
    /// Donde empieza la figura abierta, para volver a él al cerrarla.
    pub(super) start: Option<Point>,
}

impl Default for Pen {
    fn default() -> Pen {
        Pen { path: Path::new(), space: Affine::IDENTITY, start: None }
    }
}

impl Pen {
    /// Pasa el trazado a otras coordenadas. Con una transformación que lo aplasta todo, no hay nada que hacer.
    pub(super) fn enter(&mut self, space: Affine) {
        if self.space == space {
            return;
        }
        if !self.path.is_empty() {
            let Some(back) = space.invert() else { return };
            let m = back.then_inner(&self.space);
            self.path = self.path.transform(&m);
            self.start = self.start.map(|p| m.apply(p));
        }
        self.space = space;
    }

    pub(super) fn move_to(&mut self, p: Point) {
        self.path.move_to(p);
        self.start = Some(p);
    }

    /// Se asegura de que hay una figura empezada.
    pub(super) fn ensure(&mut self, p: Point) -> bool {
        let is_new = self.start.is_none();
        if is_new {
            self.move_to(p);
        } else if matches!(self.path.cmds().last(), Some(PathCmd::Close)) {
            self.path.move_to(self.start.unwrap_or(p));
        }
        !is_new
    }

    pub(super) fn line_to(&mut self, p: Point) {
        if self.ensure(p) {
            self.path.line_to(p);
        }
    }

    pub(super) fn arc(&mut self, center: Point, radii: (f32, f32), rotation: f32, start: f64, end: f64, ccw: bool) {
        use std::f64::consts::TAU;
        let mut sweep = if ccw { start - end } else { end - start };
        if sweep >= TAU {
            sweep = TAU;
        } else if sweep < 0.0 {
            sweep = sweep.rem_euclid(TAU);
        }
        let sweep = if ccw { -sweep } else { sweep };
        let at = |angle: f64| {
            let (sin, cos) = angle.sin_cos();
            let p = Point::new(cos as f32 * radii.0, sin as f32 * radii.1);
            let p = Affine::rotate(rotation).apply(p);
            Point::new(p.x + center.x, p.y + center.y)
        };
        self.line_to(at(start));
        if sweep != 0.0 && (radii.0 > 0.0 || radii.1 > 0.0) {
            self.path.arc(center, radii.0, radii.1, rotation, start as f32, sweep as f32);
        }
    }

    pub(super) fn arc_to(&mut self, p1: Point, p2: Point, radius: f32) {
        self.ensure(p1);
        let Some(p0) = self.path.current() else { return };
        let (a, b) = (Point::new(p0.x - p1.x, p0.y - p1.y), Point::new(p2.x - p1.x, p2.y - p1.y));
        let (la, lb) = (a.x.hypot(a.y), b.x.hypot(b.y));
        let cross = a.x * b.y - a.y * b.x;
        if la == 0.0 || lb == 0.0 || radius == 0.0 || cross.abs() < 1e-6 * la * lb {
            self.path.line_to(p1);
            return;
        }
        let angle = ((a.x * b.x + a.y * b.y) / (la * lb)).clamp(-1.0, 1.0).acos();
        let reach = radius / (angle / 2.0).tan();
        let from = Point::new(p1.x + a.x / la * reach, p1.y + a.y / la * reach);
        let to = Point::new(p1.x + b.x / lb * reach, p1.y + b.y / lb * reach);
        self.path.line_to(from);
        self.path.svg_arc_to(radius, radius, 0.0, false, cross < 0.0, to);
    }

    pub(super) fn rect(&mut self, [x, y, w, h]: [f32; 4]) {
        let corner = Point::new(x, y);
        self.path.move_to(corner);
        self.path.line_to(Point::new(x + w, y));
        self.path.line_to(Point::new(x + w, y + h));
        self.path.line_to(Point::new(x, y + h));
        self.path.close();
        self.move_to(corner);
    }
}

/// `Path2D`
pub(super) struct Path2D(pub(super) RefCell<Pen>);
faro_js::no_trace!(Path2D);

impl NativeData for Path2D {
    fn class_name(&self) -> &'static str {
        "Path2D"
    }
}

/// Los argumentos como números, o `None` si alguno no es finito: canvas no hace nada entonces.
pub(super) fn finite<const N: usize>(ctx: &mut Context, args: &[Value]) -> JsResult<Option<[f32; N]>> {
    let mut out = [0.0; N];
    for (i, slot) in out.iter_mut().enumerate() {
        *slot = args.arg(i).to_number(ctx)? as f32;
    }
    Ok(out.iter().all(|v| v.is_finite()).then_some(out))
}

/// Comprueba que hay bastantes argumentos.
pub(super) fn need(ctx: &mut Context, args: &[Value], count: usize, class: &str, method: &str) -> JsResult<()> {
    if args.len() >= count {
        return Ok(());
    }
    let message = format!(
        "Failed to execute '{method}' on '{class}': {count} argument{} required, but only {} present.",
        if count == 1 { "" } else { "s" },
        args.len()
    );
    Err(ctx.type_error(message))
}

/// Las órdenes que tienen igual un contexto y un `Path2D`. `T` dice de dónde sale el trazado.
pub(super) trait HasPen: NativeData + Sized {
    const NAME: &'static str;
    fn pen(&self, work: impl FnOnce(&mut Pen));
}

impl HasPen for Path2D {
    const NAME: &'static str = "Path2D";
    fn pen(&self, work: impl FnOnce(&mut Pen)) {
        work(&mut self.0.borrow_mut());
    }
}

macro_rules! path_methods {
    ($builder:expr, $t:ty) => {
        $builder
            .method("closePath", 0, |ctx, this, _| {
                ctx.receiver::<$t>(this)?.pen(|pen| {
                    if pen.start.is_some()
                        && !matches!(pen.path.cmds().last(), Some(PathCmd::Close | PathCmd::MoveTo(_)))
                    {
                        pen.path.close();
                    }
                });
                Ok(Value::Undefined)
            })
            .method("moveTo", 2, |ctx, this, args| {
                need(ctx, args, 2, <$t>::NAME, "moveTo")?;
                let numbers = finite(ctx, args)?;
                if let Some([x, y]) = numbers {
                    ctx.receiver::<$t>(this)?.pen(|pen| pen.move_to(Point::new(x, y)));
                }
                Ok(Value::Undefined)
            })
            .method("lineTo", 2, |ctx, this, args| {
                need(ctx, args, 2, <$t>::NAME, "lineTo")?;
                let numbers = finite(ctx, args)?;
                if let Some([x, y]) = numbers {
                    ctx.receiver::<$t>(this)?.pen(|pen| pen.line_to(Point::new(x, y)));
                }
                Ok(Value::Undefined)
            })
            .method("quadraticCurveTo", 4, |ctx, this, args| {
                need(ctx, args, 4, <$t>::NAME, "quadraticCurveTo")?;
                let numbers = finite(ctx, args)?;
                if let Some([cx, cy, x, y]) = numbers {
                    ctx.receiver::<$t>(this)?.pen(|pen| {
                        pen.ensure(Point::new(cx, cy));
                        pen.path.quad_to(Point::new(cx, cy), Point::new(x, y));
                    });
                }
                Ok(Value::Undefined)
            })
            .method("bezierCurveTo", 6, |ctx, this, args| {
                need(ctx, args, 6, <$t>::NAME, "bezierCurveTo")?;
                let numbers = finite(ctx, args)?;
                if let Some([ax, ay, bx, by, x, y]) = numbers {
                    ctx.receiver::<$t>(this)?.pen(|pen| {
                        pen.ensure(Point::new(ax, ay));
                        pen.path.cubic_to(Point::new(ax, ay), Point::new(bx, by), Point::new(x, y));
                    });
                }
                Ok(Value::Undefined)
            })
            .method("arcTo", 5, |ctx, this, args| {
                need(ctx, args, 5, <$t>::NAME, "arcTo")?;
                let numbers = finite(ctx, args)?;
                if let Some([ax, ay, bx, by, radius]) = numbers {
                    negative(ctx, radius, "radius", "arcTo", <$t>::NAME)?;
                    ctx.receiver::<$t>(this)?.pen(|pen| pen.arc_to(Point::new(ax, ay), Point::new(bx, by), radius));
                }
                Ok(Value::Undefined)
            })
            .method("rect", 4, |ctx, this, args| {
                need(ctx, args, 4, <$t>::NAME, "rect")?;
                let numbers = finite(ctx, args)?;
                if let Some(numbers) = numbers {
                    ctx.receiver::<$t>(this)?.pen(|pen| pen.rect(numbers));
                }
                Ok(Value::Undefined)
            })
            .method("roundRect", 4, |ctx, this, args| {
                need(ctx, args, 4, <$t>::NAME, "roundRect")?;
                let Some([x, y, w, h]) = finite(ctx, args)? else { return Ok(Value::Undefined) };
                let radii = corner_radii(ctx, args.arg(4))?;
                let area = Rect::new(x.min(x + w), y.min(y + h), w.abs(), h.abs());
                ctx.receiver::<$t>(this)?.pen(|pen| {
                    pen.path.extend(&Path::elliptical_rect(area, flipped(radii, w < 0.0, h < 0.0)));
                    pen.move_to(Point::new(x, y));
                });
                Ok(Value::Undefined)
            })
            .method("arc", 5, |ctx, this, args| {
                need(ctx, args, 5, <$t>::NAME, "arc")?;
                let numbers = finite::<5>(ctx, args)?;
                if let Some([x, y, radius, _, _]) = numbers {
                    negative(ctx, radius, "radius", "arc", <$t>::NAME)?;
                    // Los ángulos, con toda su precisión.
                    let (start, end) = (args.arg(3).to_number(ctx)?, args.arg(4).to_number(ctx)?);
                    let ccw = args.arg(5).to_boolean();
                    ctx.receiver::<$t>(this)?
                        .pen(|pen| pen.arc(Point::new(x, y), (radius, radius), 0.0, start, end, ccw));
                }
                Ok(Value::Undefined)
            })
            .method("ellipse", 7, |ctx, this, args| {
                need(ctx, args, 7, <$t>::NAME, "ellipse")?;
                let numbers = finite::<7>(ctx, args)?;
                if let Some([x, y, rx, ry, rotation, _, _]) = numbers {
                    negative(ctx, rx, "major-axis radius", "ellipse", <$t>::NAME)?;
                    negative(ctx, ry, "minor-axis radius", "ellipse", <$t>::NAME)?;
                    let (start, end) = (args.arg(5).to_number(ctx)?, args.arg(6).to_number(ctx)?);
                    let ccw = args.arg(7).to_boolean();
                    ctx.receiver::<$t>(this)?.pen(|pen| pen.arc(Point::new(x, y), (rx, ry), rotation, start, end, ccw));
                }
                Ok(Value::Undefined)
            })
    };
}

pub(super) fn negative(ctx: &mut Context, value: f32, what: &str, method: &str, class: &str) -> JsResult<()> {
    if value >= 0.0 {
        return Ok(());
    }
    let message = format!("Failed to execute '{method}' on '{class}': The {what} provided ({value}) is negative.");
    Err(exception(ctx, "IndexSizeError", &message))
}

/// El último argumento de `roundRect`: un radio, un punto o una lista de hasta cuatro.
pub(super) fn corner_radii(ctx: &mut Context, value: &Value) -> JsResult<[(f32, f32); 4]> {
    if value.is_undefined() {
        return Ok([(0.0, 0.0); 4]);
    }
    let is_list = matches!(value, Value::Object(o) if o.has_property(ctx, "length")?);
    let list = if is_list { ctx.list_from_iterable(value)? } else { vec![value.clone()] };
    if list.is_empty() || list.len() > 4 {
        let message = format!(
            "Failed to execute 'roundRect': {} radii provided. Between one and four radii are necessary.",
            list.len()
        );
        return Err(ctx.range_error(message));
    }
    let mut radii = Vec::new();
    for item in &list {
        let (x, y) = match item {
            Value::Object(point) => (point.get(ctx, "x")?.to_number(ctx)?, point.get(ctx, "y")?.to_number(ctx)?),
            other => {
                let r = other.to_number(ctx)?;
                (r, r)
            }
        };
        if x < 0.0 || y < 0.0 {
            return Err(
                ctx.range_error(format!("Failed to execute 'roundRect': Radius value {} is negative.", x.min(y)))
            );
        }
        radii.push((x as f32, y as f32));
    }
    Ok(match radii[..] {
        [a] => [a; 4],
        [a, b] => [a, b, a, b],
        [a, b, c] => [a, b, c, b],
        _ => [radii[0], radii[1], radii[2], radii[3]],
    })
}

/// Con un ancho o un alto negativos, las esquinas se dan la vuelta con el rectángulo.
pub(super) fn flipped([a, b, c, d]: [(f32, f32); 4], x: bool, y: bool) -> [(f32, f32); 4] {
    let [a, b, c, d] = if x { [b, a, d, c] } else { [a, b, c, d] };
    if y { [d, c, b, a] } else { [a, b, c, d] }
}

/// Qué trazado y qué regla se piden: los dos argumentos son opcionales, y el primero puede faltar.
pub(super) fn path_and_rule(ctx: &mut Context, args: &[Value], method: &str) -> JsResult<(Option<Object>, FillRule)> {
    let (path, rest) = match args.first() {
        Some(Value::Object(o)) if o.is::<Path2D>() => (Some(o.clone()), &args[1..]),
        _ => (None, args),
    };
    let rule = match rest.first() {
        None | Some(Value::Undefined) => FillRule::NonZero,
        Some(value) => match &*value.to_std_string(ctx)? {
            "nonzero" => FillRule::NonZero,
            "evenodd" => FillRule::EvenOdd,
            other => {
                let message = format!(
                    "Failed to execute '{method}' on 'CanvasRenderingContext2D': The provided value '{other}' is not a valid enum value of type CanvasFillRule."
                );
                return Err(ctx.type_error(message));
            }
        },
    };
    Ok((path, rule))
}

pub(super) use path_methods;
