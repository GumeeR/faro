//! Con qué se pinta: colores, degradados y dibujos que se repiten.

use super::*;

/// Un degradado al que se le pueden seguir añadiendo colores.
pub(super) struct CanvasGradient {
    pub(super) kind: GradientKind,
    pub(super) stops: RefCell<Vec<Stop>>,
    pub(super) ready: RefCell<Option<Gradient>>,
}
faro_js::no_trace!(CanvasGradient);

pub(super) enum GradientKind {
    Linear(Point, Point),
    Radial(Point, f32, Point, f32),
    Conic(Point, f32),
}

impl CanvasGradient {
    /// El degradado ya preparado, o `None` si no pinta nada.
    pub(super) fn with<T>(&self, work: impl FnOnce(&Gradient) -> T) -> Option<T> {
        let stops = self.stops.borrow();
        let is_nothing = match self.kind {
            GradientKind::Linear(from, to) => from == to,
            GradientKind::Radial(from, r0, to, r1) => from == to && r0 == r1,
            GradientKind::Conic(..) => false,
        };
        if stops.is_empty() || is_nothing {
            return None;
        }
        let mut ready = self.ready.borrow_mut();
        let gradient = ready.get_or_insert_with(|| match self.kind {
            GradientKind::Linear(from, to) => Gradient::linear(from, to, &stops),
            GradientKind::Radial(from, r0, to, r1) => Gradient::radial(from, r0, to, r1, &stops),
            GradientKind::Conic(center, start) => Gradient::conic(center, start, std::f32::consts::TAU, &stops),
        });
        Some(work(gradient))
    }
}

impl NativeData for CanvasGradient {
    fn class_name(&self) -> &'static str {
        "CanvasGradient"
    }
}

pub(super) struct CanvasPattern {
    pub(super) image: Arc<Surface>,
    pub(super) repeat: (bool, bool),
    pub(super) transform: Cell<Affine>,
}
faro_js::no_trace!(CanvasPattern);

impl NativeData for CanvasPattern {
    fn class_name(&self) -> &'static str {
        "CanvasPattern"
    }
}

/// Lo que hay en `fillStyle` o en `strokeStyle`.
#[derive(Clone)]
pub(super) enum Ink {
    Color(Color),
    Gradient(Object),
    Pattern(Object),
}

impl Ink {
    pub(super) fn object(&self) -> Option<&Object> {
        match self {
            Ink::Color(_) => None,
            Ink::Gradient(o) | Ink::Pattern(o) => Some(o),
        }
    }

    /// Lo que devuelve el getter.
    pub(super) fn value(&self) -> Value {
        match self {
            Ink::Color(color) => serialize(*color).into(),
            Ink::Gradient(o) | Ink::Pattern(o) => o.clone().into(),
        }
    }

    /// Pinta con ello, si es que pinta algo.
    pub(super) fn with(&self, smooth: Sampling, work: impl FnOnce(Paint<'_>)) {
        match self {
            Ink::Color(color) => work(Paint::from(*color)),
            Ink::Gradient(object) => {
                object.data::<CanvasGradient>().map(|g| g.with(|gradient| work(Paint::from(gradient))));
            }
            Ink::Pattern(object) => {
                let Some(pattern) = object.data::<CanvasPattern>() else { return };
                let extend = |repeats| if repeats { Extend::Repeat } else { Extend::None };
                work(Paint::from(Pattern {
                    transform: pattern.transform.get(),
                    extend_x: extend(pattern.repeat.0),
                    extend_y: extend(pattern.repeat.1),
                    sampling: smooth,
                    ..Pattern::new(&pattern.image)
                }));
            }
        }
    }
}

/// Un color como lo escribe canvas: `#rrggbb` si es opaco y, si no, `rgba(…)`.
pub(super) fn serialize(color: Color) -> String {
    let [r, g, b, a] = color.to_rgba8();
    if a == 255 {
        return format!("#{r:02x}{g:02x}{b:02x}");
    }
    // El alfa, con los decimales que hacen falta para volver al mismo octeto.
    let exact = f64::from(a) / 255.0;
    let short = [2, 3].into_iter().map(|digits| {
        let k = 10f64.powi(digits);
        (exact * k).round() / k
    });
    let alpha = short.into_iter().find(|v| (v * 255.0).round() as u8 == a).unwrap_or(exact);
    format!("rgba({r}, {g}, {b}, {alpha})")
}

pub(super) fn create_pattern(ctx: &mut Context, _: &Value, args: &[Value]) -> JsResult {
    let found = picture(ctx, args.arg(0), "createPattern")?;
    let repeat = if matches!(args.arg(1), Value::Null) { String::new() } else { args.arg(1).to_std_string(ctx)? };
    let repeat = match &*repeat {
        "" | "repeat" => (true, true),
        "repeat-x" => (true, false),
        "repeat-y" => (false, true),
        "no-repeat" => (false, false),
        other => {
            let message = format!(
                "Failed to execute 'createPattern' on 'CanvasRenderingContext2D': The provided type ('{other}') is not one of 'repeat', 'no-repeat', 'repeat-x', or 'repeat-y'."
            );
            return Err(exception(ctx, "SyntaxError", &message));
        }
    };
    let Some((picture, width, height)) = found else { return Ok(Value::Null) };
    let image = match picture {
        Picture::Bitmap(image) => image,
        Picture::Drawing(drawing) => {
            let Some(mut sheet) = Surface::try_new(width.ceil() as u32, height.ceil() as u32) else {
                return Ok(Value::Null);
            };
            drawing.draw(&mut Canvas::new(&mut sheet), faro_base::Size::new(width, height));
            Arc::new(sheet)
        }
        Picture::Gradient(_) | Picture::Film(_) | Picture::Page { .. } => return Ok(Value::Null),
    };
    Ok(ctx.new_instance(CanvasPattern { image, repeat, transform: Cell::new(Affine::IDENTITY) }).into())
}

// ---------------------------------------------------------------------- propiedades

pub(super) fn set_ink(ctx: &mut Context, this: &Value, value: &Value, put: fn(&mut State, Ink)) -> JsResult {
    let context = ctx.receiver::<Context2D>(this)?;
    let ink = match value {
        Value::Object(o) if o.is::<CanvasGradient>() => Some(Ink::Gradient(o.clone())),
        Value::Object(o) if o.is::<CanvasPattern>() => Some(Ink::Pattern(o.clone())),
        other => parse_color(ctx, &context, other)?.map(Ink::Color),
    };
    if let Some(ink) = ink {
        context.change(|s| put(s, ink));
    }
    Ok(Value::Undefined)
}

pub(super) fn parse_color(ctx: &mut Context, context: &Context2D, value: &Value) -> JsResult<Option<Color>> {
    let text = value.to_std_string(ctx)?;
    if let Some(color) = hex(&text) {
        return Ok(Some(color));
    }
    let world = world(ctx);
    let mut core = world.core.borrow_mut();
    // Solo hace falta el estilo del lienzo para `currentcolor`, y calcularlo no es gratis.
    let parent = if text.to_ascii_lowercase().contains("currentcolor") {
        context.style(&world, &mut core)
    } else {
        Arc::new(ComputedStyle::initial().clone())
    };
    let fonts = core.fonts.clone();
    Ok(core.probe().color(&fonts, &parent, &text))
}

/// `#rrggbb`, que es lo más corriente.
pub(super) fn hex(text: &str) -> Option<Color> {
    let digits = text.strip_prefix('#').filter(|d| d.len() == 6 && d.is_ascii())?;
    let n = u32::from_str_radix(digits, 16).ok().filter(|_| !digits.starts_with('+'))?;
    Some(Color::from_hex(n))
}

pub(super) fn gradient(ctx: &mut Context, kind: GradientKind) -> Value {
    ctx.new_instance(CanvasGradient { kind, stops: RefCell::default(), ready: RefCell::default() }).into()
}
