//! Funciones de temporización (CSS Easing 2): cómo se escriben y qué curva describen.

use std::sync::Arc;

use super::macros::{keywords, plain_animation};
use super::measures::to_f32;
use super::numeric::{Integer, Number, Percentage, Range, Ranged};
use super::{CssWriter, Parse, ToComputed, ToCss};
use crate::context::{ComputeContext, ParseContext, with_absolute_context};
use crate::syntax::{Parser, with_parser};

keywords! {
    /// Dónde caen los saltos de `steps()`.
    pub enum StepPosition {
        JumpStart = "jump-start",
        JumpEnd = "jump-end" | "end",
        JumpNone = "jump-none",
        JumpBoth = "jump-both",
        Start = "start",
    }
}

keywords! {
    /// Curvas con nombre.
    pub enum NamedEasing {
        Linear = "linear",
        Ease = "ease",
        EaseIn = "ease-in",
        EaseOut = "ease-out",
        EaseInOut = "ease-in-out",
    }
}

impl NamedEasing {
    /// Los dos puntos de control de la curva.
    const fn controls(self) -> [f32; 4] {
        match self {
            NamedEasing::Linear => [0.0, 0.0, 1.0, 1.0],
            NamedEasing::Ease => [0.25, 0.1, 0.25, 1.0],
            NamedEasing::EaseIn => [0.42, 0.0, 1.0, 1.0],
            NamedEasing::EaseOut => [0.0, 0.0, 0.58, 1.0],
            NamedEasing::EaseInOut => [0.42, 0.0, 0.58, 1.0],
        }
    }
}

/// Punto de `linear()`.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct LinearPoint {
    /// Progreso de salida.
    pub output: f32,
    /// Progreso de entrada, de 0 a 1.
    pub input: f32,
}

/// Función de temporización: convierte el progreso del tiempo en progreso de la animación.
#[derive(Debug, Clone, PartialEq)]
pub enum Easing {
    /// `ease`, `linear`…
    Named(NamedEasing),
    /// `cubic-bezier(x1, y1, x2, y2)`.
    CubicBezier([f32; 4]),
    /// `steps(n, posición)`.
    Steps(i32, StepPosition),
    /// `linear(…)`: una línea quebrada.
    Points(Arc<[LinearPoint]>),
}

impl Easing {
    /// `ease`.
    pub const EASE: Easing = Easing::Named(NamedEasing::Ease);
    /// `linear`: siempre a la misma velocidad.
    pub const LINEAR: Easing = Easing::Named(NamedEasing::Linear);

    /// Lee una función suelta, como las que se le dan a `element.animate()`. `None` si no se entiende.
    pub fn from_text(text: &str) -> Option<Easing> {
        with_parser(text, |p| {
            let easing = SpecifiedEasing::parse(p, &ParseContext::default())?;
            p.is_done().then(|| with_absolute_context(|cx| easing.to_computed(cx)))
        })
    }
}

/// Función de temporización como se escribió.
#[derive(Debug, Clone, PartialEq)]
pub(crate) enum SpecifiedEasing {
    Named(NamedEasing),
    /// `step-start` (verdadero) o `step-end`.
    SingleStep(bool),
    CubicBezier(Box<[Number; 4]>),
    Steps(Integer, StepPosition),
    Points(Arc<[LinearPoint]>),
}

impl SpecifiedEasing {
    pub const EASE: SpecifiedEasing = SpecifiedEasing::Named(NamedEasing::Ease);
}

impl Parse for SpecifiedEasing {
    fn parse(p: &mut Parser<'_>, cx: &ParseContext) -> Option<Self> {
        if let Some(named) = NamedEasing::parse(p, cx) {
            return Some(SpecifiedEasing::Named(named));
        }
        for (word, start) in [("step-start", true), ("step-end", false)] {
            if p.keyword(word) {
                return Some(SpecifiedEasing::SingleStep(start));
            }
        }
        if let Some(mut args) = p.function_named("cubic-bezier") {
            let controls: [Number; 4] = args.comma_list(|p| Number::parse(p, cx))?.try_into().ok()?;
            // Las abscisas no se salen de 0 a 1: si no, la curva volvería atrás en el tiempo.
            let valid =
                [&controls[0], &controls[2]].iter().all(|x| x.to_absolute().is_none_or(|x| (0.0..=1.0).contains(&x)));
            return valid.then(|| SpecifiedEasing::CubicBezier(Box::new(controls)));
        }
        if let Some(mut args) = p.function_named("steps") {
            let count = Integer::parse_ranged(&mut args, cx, Range::AT_LEAST_ONE)?;
            let position = if args.comma() { StepPosition::parse(&mut args, cx)? } else { StepPosition::JumpEnd };
            args.finish()?;
            // Sin saltos en los extremos hacen falta al menos dos escalones.
            if position == StepPosition::JumpNone && count.to_absolute().is_some_and(|n| n < 2) {
                return None;
            }
            return Some(SpecifiedEasing::Steps(count, position));
        }
        let mut args = p.function_named("linear")?;
        linear_points(&mut args, cx).map(SpecifiedEasing::Points)
    }
}

/// Los puntos de `linear()`, con las posiciones que faltan ya repartidas.
fn linear_points(p: &mut Parser<'_>, cx: &ParseContext) -> Option<Arc<[LinearPoint]>> {
    let mut points: Vec<(f32, Option<f32>)> = Vec::new();
    p.comma_list(|p| {
        let percent =
            |p: &mut Parser<'_>| Percentage::parse(p, cx).and_then(|v| v.to_absolute()).map(|v| to_f32(v) / 100.0);
        // El número va delante o detrás de sus porcentajes.
        let (mut first, mut second) = (percent(p), None);
        if first.is_some() {
            second = percent(p);
        }
        let output = to_f32(Number::parse(p, cx)?.to_absolute()?);
        if first.is_none() {
            first = percent(p);
            second = if first.is_some() { percent(p) } else { None };
        }
        points.push((output, first));
        if second.is_some() {
            points.push((output, second));
        }
        Some(())
    })?;
    if points.len() < 2 {
        return None;
    }
    let last = points.len() - 1;
    points[0].1.get_or_insert(0.0);
    points[last].1.get_or_insert(1.0);
    let mut max = f32::NEG_INFINITY;
    for input in points.iter_mut().filter_map(|(_, input)| input.as_mut()) {
        max = max.max(*input);
        *input = max;
    }
    let mut out: Vec<LinearPoint> = Vec::with_capacity(points.len());
    let mut known = points.iter().enumerate().filter_map(|(i, (_, input))| input.map(|input| (i, input))).peekable();
    for (i, (output, input)) in points.iter().enumerate() {
        while known.next_if(|(at, _)| *at < i).is_some() {}
        // Entre dos que dicen su posición, los demás se reparten el hueco. El último siempre la dice.
        let (next, value) = known.peek().copied().unwrap_or((last, 1.0));
        let previous = out.last().map_or(0.0, |p| p.input);
        let input = input.unwrap_or(previous + (value - previous) / (next - i + 1) as f32);
        out.push(LinearPoint { output: *output, input });
    }
    Some(out.into())
}

fn write_steps(w: &mut CssWriter, count: &impl ToCss, position: StepPosition) {
    w.raw("steps(");
    count.to_css(w);
    if position != StepPosition::JumpEnd {
        w.raw(", ");
        position.to_css(w);
    }
    w.char(')');
}

fn write_points(w: &mut CssWriter, points: &[LinearPoint]) {
    w.raw("linear(");
    for (i, point) in points.iter().enumerate() {
        if i > 0 {
            w.raw(", ");
        }
        w.number(f64::from(point.output));
        w.char(' ');
        w.number(f64::from(point.input * 100.0));
        w.char('%');
    }
    w.char(')');
}

impl ToCss for SpecifiedEasing {
    fn to_css(&self, w: &mut CssWriter) {
        match self {
            SpecifiedEasing::Named(named) => named.to_css(w),
            SpecifiedEasing::SingleStep(start) => w.raw(if *start { "step-start" } else { "step-end" }),
            SpecifiedEasing::CubicBezier(controls) => {
                w.raw("cubic-bezier(");
                // Los números ya conocidos se escriben resueltos aunque vinieran de un `calc()`.
                for (i, control) in controls.iter().enumerate() {
                    if i > 0 {
                        w.raw(", ");
                    }
                    match control.to_absolute() {
                        Some(value) => w.number(value),
                        None => control.to_css(w),
                    }
                }
                w.char(')');
            }
            SpecifiedEasing::Steps(count, position) => write_steps(w, count, *position),
            SpecifiedEasing::Points(points) => write_points(w, points),
        }
    }
}

impl ToCss for Easing {
    fn to_css(&self, w: &mut CssWriter) {
        match self {
            Easing::Named(named) => named.to_css(w),
            Easing::CubicBezier(controls) => {
                w.raw("cubic-bezier(");
                w.list(controls, ", ");
                w.char(')');
            }
            Easing::Steps(count, position) => write_steps(w, count, *position),
            Easing::Points(points) => write_points(w, points),
        }
    }
}

impl ToComputed for SpecifiedEasing {
    type Computed = Easing;
    fn to_computed(&self, cx: &ComputeContext<'_>) -> Easing {
        match self {
            SpecifiedEasing::Named(named) => Easing::Named(*named),
            SpecifiedEasing::SingleStep(start) => {
                Easing::Steps(1, if *start { StepPosition::Start } else { StepPosition::JumpEnd })
            }
            SpecifiedEasing::CubicBezier(controls) => {
                let [x1, y1, x2, y2] = *controls.to_computed(cx);
                Easing::CubicBezier([x1.clamp(0.0, 1.0), y1, x2.clamp(0.0, 1.0), y2])
            }
            SpecifiedEasing::Steps(count, position) => {
                let minimum = if *position == StepPosition::JumpNone { 2 } else { 1 };
                Easing::Steps(count.to_computed(cx).max(minimum), *position)
            }
            SpecifiedEasing::Points(points) => Easing::Points(points.clone()),
        }
    }
}

plain_animation! { Easing }

impl Easing {
    /// Progreso de salida para un progreso de entrada. `before` dice si el efecto aún está en su fase de espera, y solo importa
    /// en los saltos: justo en un borde, antes de empezar todavía no se ha dado el primer paso.
    pub fn evaluate(&self, progress: f64, before: bool) -> f64 {
        match self {
            Easing::Named(NamedEasing::Linear) => progress,
            Easing::Named(named) => cubic_bezier(named.controls(), progress),
            Easing::CubicBezier(controls) => cubic_bezier(*controls, progress),
            Easing::Steps(count, position) => steps(*count, *position, progress, before),
            Easing::Points(points) => broken_line(points, progress),
        }
    }
}

fn steps(count: i32, position: StepPosition, progress: f64, before: bool) -> f64 {
    let count = f64::from(count);
    let scaled = progress * count;
    let mut step = scaled.floor();
    if matches!(position, StepPosition::Start | StepPosition::JumpStart | StepPosition::JumpBoth) {
        step += 1.0;
    }
    if before && scaled.fract() == 0.0 {
        step -= 1.0;
    }
    if progress >= 0.0 {
        step = step.max(0.0);
    }
    let jumps = match position {
        StepPosition::JumpNone => count - 1.0,
        StepPosition::JumpBoth => count + 1.0,
        _ => count,
    };
    if progress <= 1.0 {
        step = step.min(jumps);
    }
    step / jumps
}

fn broken_line(points: &[LinearPoint], progress: f64) -> f64 {
    let pair = |a: &LinearPoint, b: &LinearPoint| {
        let (x0, x1) = (f64::from(a.input), f64::from(b.input));
        let (y0, y1) = (f64::from(a.output), f64::from(b.output));
        if x1 == x0 { y1 } else { y0 + (y1 - y0) * (progress - x0) / (x1 - x0) }
    };
    match points {
        [] => progress,
        [only] => f64::from(only.output),
        points => {
            // El tramo cuyo principio es el último punto que queda a la izquierda; los de los extremos se prolongan.
            let after = points.iter().rposition(|p| f64::from(p.input) <= progress).unwrap_or(0);
            let start = after.min(points.len() - 2);
            pair(&points[start], &points[start + 1])
        }
    }
}

/// Ordenada de la curva en la abscisa `x`.
fn cubic_bezier([x1, y1, x2, y2]: [f32; 4], x: f64) -> f64 {
    let [x1, y1, x2, y2] = [x1, y1, x2, y2].map(f64::from);
    // Fuera de 0 a 1 sigue la recta tangente (CSS Easing 2 §2.3).
    if x <= 0.0 {
        let slope = if x1 > 0.0 {
            y1 / x1
        } else if y1 == 0.0 && x2 > 0.0 {
            y2 / x2
        } else {
            0.0
        };
        return slope * x;
    }
    if x >= 1.0 {
        let slope = if x2 < 1.0 {
            (y2 - 1.0) / (x2 - 1.0)
        } else if y2 == 1.0 && x1 < 1.0 {
            (y1 - 1.0) / (x1 - 1.0)
        } else {
            0.0
        };
        return 1.0 + slope * (x - 1.0);
    }
    let at = |a: f64, b: f64, t: f64| {
        let u = 1.0 - t;
        3.0 * u * u * t * a + 3.0 * u * t * t * b + t * t * t
    };
    // `x(t)` es creciente, así que la bisección no falla; Newton solo la acelera.
    let (mut low, mut high, mut t) = (0.0, 1.0, x);
    for _ in 0..64 {
        let error = at(x1, x2, t) - x;
        if error.abs() < 1e-12 {
            break;
        }
        if error > 0.0 {
            high = t
        } else {
            low = t
        }
        let u = 1.0 - t;
        let slope = 3.0 * u * u * x1 + 6.0 * u * t * (x2 - x1) + 3.0 * t * t * (1.0 - x2);
        let newton = t - error / slope;
        t = if newton > low && newton < high { newton } else { f64::midpoint(low, high) };
    }
    at(y1, y2, t)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn curvas_cubicas() {
        let ease = Easing::Named(NamedEasing::Ease);
        assert!((ease.evaluate(0.5, false) - 0.802_403_4).abs() < 1e-6);
        assert!((Easing::Named(NamedEasing::EaseInOut).evaluate(0.5, false) - 0.5).abs() < 1e-6);
        assert_eq!((ease.evaluate(0.0, false), ease.evaluate(1.0, false)), (0.0, 1.0));
        // Una curva casi vertical, donde Newton solo se perdería.
        let steep = Easing::CubicBezier([1.0, 0.0, 0.0, 1.0]);
        assert!((steep.evaluate(0.5, false) - 0.5).abs() < 1e-9);
        assert!(steep.evaluate(0.4, false) < 0.12 && steep.evaluate(0.6, false) > 0.88);
        faro_base::rng::check("curvas cúbicas", 300, |rng| {
            let curve = Easing::CubicBezier([rng.f32(), rng.f32() * 4.0 - 2.0, rng.f32(), rng.f32() * 4.0 - 2.0]);
            for i in 0..=20 {
                assert!(curve.evaluate(f64::from(i) / 10.0 - 0.5, false).is_finite());
            }
        });
    }

    #[test]
    fn escalones() {
        let at = |position, x| Easing::Steps(4, position).evaluate(x, false);
        assert_eq!([0.0, 0.24, 0.25, 0.99, 1.0].map(|x| at(StepPosition::JumpEnd, x)), [0.0, 0.0, 0.25, 0.75, 1.0]);
        assert_eq!([0.0, 0.24, 0.25, 0.99, 1.0].map(|x| at(StepPosition::Start, x)), [0.25, 0.25, 0.5, 1.0, 1.0]);
        assert_eq!([0.0, 1.0].map(|x| at(StepPosition::JumpBoth, x)), [0.2, 1.0]);
        assert_eq!([0.0, 0.5, 1.0].map(|x| at(StepPosition::JumpNone, x)), [0.0, 2.0 / 3.0, 1.0]);
        assert_eq!(Easing::Steps(4, StepPosition::Start).evaluate(0.0, true), 0.0);
    }

    #[test]
    fn lineas_quebradas() {
        let point = |output, input| LinearPoint { output, input };
        let line = Easing::Points(Arc::new([point(0.0, 0.0), point(1.0, 0.5), point(1.0, 0.5), point(0.0, 1.0)]));
        assert_eq!([0.0, 0.25, 0.5, 0.75, 1.0, 1.5].map(|x| line.evaluate(x, false)), [0.0, 0.5, 1.0, 0.5, 0.0, -1.0]);
    }
}
