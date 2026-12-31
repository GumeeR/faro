//! `color-mix()`, interpolación y evaluación de la sintaxis relativa.

use super::space::{ColorSpace, Role, convert};
use super::{AbsoluteColor, ColorFunction, Component, MISSING_ALPHA, SpecifiedColor};
use crate::context::ComputeContext;
use crate::values::calc::{Keyword, Node};
use crate::values::numeric::Percentage;
use crate::values::units::Unit;
use crate::values::{CssWriter, ToComputed, ToCss};

/// Camino que sigue el tono alrededor del círculo cromático (CSS Color 4 §12.4).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum HueMethod {
    Shorter,
    Longer,
    Increasing,
    Decreasing,
}

impl HueMethod {
    pub const fn name(self) -> &'static str {
        match self {
            HueMethod::Shorter => "shorter",
            HueMethod::Longer => "longer",
            HueMethod::Increasing => "increasing",
            HueMethod::Decreasing => "decreasing",
        }
    }

    /// Ajusta los dos tonos para que ir en línea recta siga el camino pedido.
    fn fix(self, from: f64, to: f64) -> (f64, f64) {
        let d = to - from;
        match self {
            HueMethod::Shorter if d > 180.0 => (from + 360.0, to),
            HueMethod::Shorter if d < -180.0 => (from, to + 360.0),
            HueMethod::Longer if d > 0.0 && d < 180.0 => (from + 360.0, to),
            HueMethod::Longer if d > -180.0 && d <= 0.0 => (from, to + 360.0),
            HueMethod::Increasing if d < 0.0 => (from, to + 360.0),
            HueMethod::Decreasing if d > 0.0 => (from + 360.0, to),
            _ => (from, to),
        }
    }
}

/// `color-mix()` sin evaluar.
#[derive(Debug, Clone, PartialEq)]
pub(crate) struct Mix {
    pub space: ColorSpace,
    pub hue: HueMethod,
    pub left: SpecifiedColor,
    pub right: SpecifiedColor,
    pub left_percent: Option<Percentage>,
    pub right_percent: Option<Percentage>,
}

impl Mix {
    pub fn compute(&self, cx: &ComputeContext<'_>) -> Mix {
        let percent = |p: &Option<Percentage>| p.as_ref().map(|p| Percentage::literal(f64::from(p.to_computed(cx).0)));
        Mix {
            left: self.left.compute(cx),
            right: self.right.compute(cx),
            left_percent: percent(&self.left_percent),
            right_percent: percent(&self.right_percent),
            ..self.clone()
        }
    }

    pub fn evaluate(&self, current: AbsoluteColor) -> AbsoluteColor {
        let percent = |p: &Option<Percentage>| p.as_ref().and_then(Percentage::to_absolute);
        let (left, right) = match (percent(&self.left_percent), percent(&self.right_percent)) {
            (None, None) => (50.0, 50.0),
            (Some(l), None) => (l, 100.0 - l),
            (None, Some(r)) => (100.0 - r, r),
            (Some(l), Some(r)) => (l, r),
        };
        let sum = left + right;
        // Si no llegan al 100 %, lo que falta es transparencia. Si los dos son cero, se mezclan a partes iguales y a cero.
        let t = if sum > 0.0 { right / sum } else { 0.5 };
        let (left, right) = (self.left.evaluate(current), self.right.evaluate(current));
        let mut out = interpolate(&left, &right, (1.0 - t, t), self.space, self.hue);
        out.alpha *= (sum / 100.0).min(1.0) as f32;
        if matches!(self.space, ColorSpace::Hsl | ColorSpace::Hwb) { out.to_space(ColorSpace::Srgb) } else { out }
    }
}

impl ToCss for Mix {
    fn to_css(&self, w: &mut CssWriter) {
        w.raw("color-mix(");
        if self.space != ColorSpace::Oklab {
            w.raw("in ");
            w.raw(self.space.name());
            if self.hue != HueMethod::Shorter {
                w.char(' ');
                w.raw(self.hue.name());
                w.raw(" hue");
            }
            w.raw(", ");
        }
        let literal = |p: &Option<Percentage>| match p {
            Some(Percentage(crate::values::numeric::Numeric::Literal(v, _))) => Some(*v),
            _ => None,
        };
        let (l, r) = (literal(&self.left_percent), literal(&self.right_percent));
        let write = |w: &mut CssWriter, color: &SpecifiedColor, percent: &Option<Percentage>, implied: Option<f64>| {
            color.to_css(w);
            match (percent, implied) {
                (Some(p), _) => w.part(p),
                (None, Some(v)) => w.part(&Percentage::literal(v)),
                (None, None) => {}
            }
        };
        // El porcentaje que falta se deduce del otro, y si ambos son la mitad no se escribe ninguno.
        let half = |v: Option<f64>, p: &Option<Percentage>| v == Some(50.0) || p.is_none();
        if half(l, &self.left_percent) && half(r, &self.right_percent) {
            write(w, &self.left, &None, None);
            w.raw(", ");
            write(w, &self.right, &None, None);
        } else {
            write(w, &self.left, &self.left_percent, r.map(|r| 100.0 - r));
            w.raw(", ");
            write(w, &self.right, &self.right_percent, l.map(|l| 100.0 - l));
        }
        w.char(')');
    }
}

/// Pasa un color al espacio en el que se va a interpolar, o al de la función que lo toma como origen, con los componentes ausentes que toquen (CSS Color 4 §12.2).
fn prepare(color: &AbsoluteColor, space: ColorSpace) -> AbsoluteColor {
    if color.space == space {
        return *color;
    }
    let mut out = color.to_space(space);
    for (to, role) in space.roles().into_iter().enumerate() {
        let from = color.space.roles().into_iter().position(|r| r == role && role != Role::Other);
        if from.is_some_and(|from| color.is_missing(from)) {
            out.missing |= 1 << to;
            out.components[to] = 0.0;
        }
    }
    if let Some(hue) = space.hue_index()
        && is_achromatic(&out)
    {
        out.missing |= 1 << hue;
        out.components[hue] = 0.0;
    }
    out
}

/// Verdadero si el color es tan gris que su tono es ruido de la conversión.
pub(super) fn is_achromatic(color: &AbsoluteColor) -> bool {
    let [a, b, c] = color.components;
    match color.space {
        ColorSpace::Hsl => b.abs() < 1e-3,
        ColorSpace::Hwb => b + c >= 100.0 - 1e-3,
        // El mismo tope en las dos, aunque el croma de una vaya de 0 a 0,4 y el de la otra de 0 a 150: el de Chromium.
        ColorSpace::Lch | ColorSpace::Oklch => b <= 0.02,
        _ => a.is_nan(),
    }
}

/// Dos colores mezclados con esos pesos, que suman 1 si es un punto entre los dos. Los componentes se premultiplican por el alfa.
pub(crate) fn interpolate(
    from: &AbsoluteColor,
    to: &AbsoluteColor,
    (own, other): (f64, f64),
    space: ColorSpace,
    hue: HueMethod,
) -> AbsoluteColor {
    let (mut a, mut b) = (prepare(from, space), prepare(to, space));
    // Un componente que solo falta en un lado se toma del otro; si falta en los dos, sigue faltando.
    for i in 0..3 {
        match (a.is_missing(i), b.is_missing(i)) {
            (true, false) => a.components[i] = b.components[i],
            (false, true) => b.components[i] = a.components[i],
            _ => {}
        }
    }
    match (a.is_missing(3), b.is_missing(3)) {
        (true, false) => a.alpha = b.alpha,
        (false, true) => b.alpha = a.alpha,
        _ => {}
    }
    let missing = a.missing & b.missing;
    let mix = |x: f64, y: f64| x * own + y * other;
    // Con el alfa ausente en ambos no hay nada por lo que premultiplicar.
    let (alpha_a, alpha_b) =
        if missing & MISSING_ALPHA != 0 { (1.0, 1.0) } else { (f64::from(a.alpha), f64::from(b.alpha)) };
    // Al sumar o al pasarse de largo puede salir más que opaco.
    let alpha = mix(alpha_a, alpha_b).min(1.0);
    let (ca, cb) = (a.wide(), b.wide());
    let components = std::array::from_fn(|i| {
        if Some(i) == space.hue_index() {
            let (x, y) = hue.fix(ca[i], cb[i]);
            mix(x, y).rem_euclid(360.0)
        } else if alpha <= 0.0 {
            mix(ca[i], cb[i])
        } else {
            mix(ca[i] * alpha_a, cb[i] * alpha_b) / alpha
        }
    });
    AbsoluteColor::new(space, components, if missing & MISSING_ALPHA != 0 { 0.0 } else { alpha }, missing)
}

impl Component {
    pub fn from_node(node: Node) -> Component {
        match node {
            Node::Literal(v, Unit::Number) => Component::Number(v),
            Node::Literal(v, Unit::Percent) => Component::Percentage(v),
            Node::Literal(v, Unit::Deg) => Component::Angle(v),
            node => Component::Calc(node),
        }
    }
}

impl ColorFunction {
    /// Valor que toma `100%` en cada componente.
    pub fn percent_scale(space: ColorSpace) -> [f64; 3] {
        match space {
            ColorSpace::Rgb => [255.0; 3],
            ColorSpace::Hsl | ColorSpace::Hwb => [360.0, 100.0, 100.0],
            ColorSpace::Lab => [100.0, 125.0, 125.0],
            ColorSpace::Lch => [100.0, 150.0, 360.0],
            ColorSpace::Oklab => [1.0, 0.4, 0.4],
            ColorSpace::Oklch => [1.0, 0.4, 360.0],
            _ => [1.0; 3],
        }
    }

    /// Recorta los componentes a lo que admite cada función y normaliza el tono.
    pub fn normalize(space: ColorSpace, mut v: [f64; 3]) -> [f64; 3] {
        let hue = |h: f64| if h.is_finite() { h.rem_euclid(360.0) } else { 0.0 };
        match space {
            ColorSpace::Rgb => v = v.map(|c| c.clamp(0.0, 255.0) / 255.0),
            ColorSpace::Hsl => v = [hue(v[0]), v[1].max(0.0), v[2].max(0.0)],
            // Si entre las dos pasan del 100 %, cuenta la proporción que hay entre ellas, también si una sola ya pasa.
            ColorSpace::Hwb => v = [hue(v[0]), v[1].max(0.0), v[2].max(0.0)],
            ColorSpace::Lab => v[0] = v[0].clamp(0.0, 100.0),
            ColorSpace::Oklab => v[0] = v[0].clamp(0.0, 1.0),
            ColorSpace::Lch => v = [v[0].clamp(0.0, 100.0), v[1].max(0.0), hue(v[2])],
            ColorSpace::Oklch => v = [v[0].clamp(0.0, 1.0), v[1].max(0.0), hue(v[2])],
            _ => {}
        }
        v
    }

    pub fn evaluate(&self, current: AbsoluteColor) -> AbsoluteColor {
        let origin = self.origin.as_ref().map(|o| o.evaluate(current));
        let Some(components) = &self.components else {
            return self.evaluate_alpha(origin.unwrap_or(current));
        };
        // Los canales de `rgb()` van de 0 a 255; los demás ya están en la unidad de su espacio.
        let channels = origin.map(|o| {
            let mut c = prepare(&o, self.space);
            if self.space == ColorSpace::Rgb {
                c.components = c.components.map(|v| v * 255.0);
            }
            c
        });
        let scale = ColorFunction::percent_scale(self.space);
        let mut missing = 0;
        let mut values = [0.0; 3];
        for (i, component) in components.iter().enumerate() {
            match component.evaluate(channels.as_ref(), scale[i]) {
                Some(v) => values[i] = v,
                None => missing |= 1 << i,
            }
        }
        let alpha = match &self.alpha {
            None => channels.map_or(Some(1.0), |c| (!c.is_missing(3)).then_some(f64::from(c.alpha))),
            Some(alpha) => alpha.evaluate(channels.as_ref(), 1.0),
        };
        if alpha.is_none() {
            missing |= MISSING_ALPHA;
        }
        let alpha = alpha.unwrap_or(0.0);
        if origin.is_none() {
            return AbsoluteColor::new(self.space, ColorFunction::normalize(self.space, values), alpha, missing);
        }
        // Un color relativo no se recorta a la gama y sale en la forma moderna de su espacio.
        match self.space {
            ColorSpace::Rgb => AbsoluteColor::new(ColorSpace::Srgb, values.map(|v| v / 255.0), alpha, missing),
            ColorSpace::Hsl | ColorSpace::Hwb if missing & 7 == 0 => {
                AbsoluteColor::new(ColorSpace::Srgb, convert(self.space, ColorSpace::Srgb, values), alpha, missing)
            }
            ColorSpace::Hsl | ColorSpace::Hwb => AbsoluteColor::new(self.space, values, alpha, missing),
            space if space.uses_color_function() => AbsoluteColor::new(space, values, alpha, missing),
            space => AbsoluteColor::new(space, ColorFunction::normalize(space, values), alpha, missing),
        }
    }

    fn evaluate_alpha(&self, mut origin: AbsoluteColor) -> AbsoluteColor {
        match self.alpha.as_ref().map(|a| a.evaluate(Some(&origin), 1.0)) {
            None => {}
            Some(Some(alpha)) => {
                origin.alpha = alpha.clamp(0.0, 1.0) as f32;
                origin.missing &= !MISSING_ALPHA;
            }
            Some(None) => origin.missing |= MISSING_ALPHA,
        }
        if matches!(origin.space, ColorSpace::Rgb | ColorSpace::Hsl | ColorSpace::Hwb) {
            origin.to_space(ColorSpace::Srgb)
        } else {
            origin
        }
    }
}

impl Component {
    /// Valor numérico; `None` si falta. `scale` es lo que vale `100%`.
    fn evaluate(&self, channels: Option<&AbsoluteColor>, scale: f64) -> Option<f64> {
        let channel = |i: u8| {
            channels.map_or(0.0, |c| if i == 3 { f64::from(c.alpha) } else { f64::from(c.components[usize::from(i)]) })
        };
        match self {
            Component::Missing => None,
            Component::Number(v) | Component::Angle(v) => Some(*v),
            Component::Percentage(v) => Some(v / 100.0 * scale),
            Component::Channel(i, _) => (!channels.is_some_and(|c| c.is_missing(usize::from(*i)))).then(|| channel(*i)),
            Component::Calc(node) => {
                let node = node.substitute(&|keyword| match keyword {
                    Keyword::Channel(i, _) => Node::number(channel(i)),
                    Keyword::Size => Node::number(0.0),
                });
                Some(node.evaluate(scale))
            }
        }
    }
}

impl ToCss for Component {
    fn to_css(&self, w: &mut CssWriter) {
        match self {
            Component::Missing => w.raw("none"),
            Component::Number(v) => w.number_js(*v),
            Component::Percentage(v) => {
                w.number_js(*v);
                w.char('%');
            }
            Component::Angle(v) => {
                w.number_js(*v);
                w.raw("deg");
            }
            Component::Channel(_, name) => w.raw(name),
            Component::Calc(node) => node.to_css(w),
        }
    }
}

impl ToCss for ColorFunction {
    fn to_css(&self, w: &mut CssWriter) {
        w.raw(match self.space {
            _ if self.components.is_none() => "alpha",
            space if space.uses_color_function() => "color",
            space => space.name(),
        });
        w.char('(');
        if let Some(origin) = &self.origin {
            w.raw("from ");
            origin.to_css(w);
        }
        if self.space.uses_color_function() && self.components.is_some() {
            w.word(self.space.name());
        }
        for component in self.components.iter().flatten() {
            w.part(component);
        }
        if let Some(alpha) = &self.alpha {
            w.raw(" / ");
            alpha.to_css(w);
        }
        w.char(')');
    }
}
