//! Las funciones matemáticas: qué calculan y cómo se escriben.

use super::Node;
use crate::values::units::Unit;
use crate::values::writer::CssWriter;

/// Cómo redondea `round()`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum RoundingStrategy {
    Nearest,
    Up,
    Down,
    ToZero,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum MathFunction {
    Min,
    Max,
    Clamp,
    Round(RoundingStrategy),
    Mod,
    Rem,
    Sin,
    Cos,
    Tan,
    Asin,
    Acos,
    Atan,
    Atan2,
    Pow,
    Sqrt,
    Hypot,
    Log,
    Exp,
    Abs,
    Sign,
    Progress,
    SiblingIndex,
    SiblingCount,
}

impl MathFunction {
    /// La función que se llama así. `round` se completa al leer su estrategia.
    pub fn from_name(name: &str) -> Option<MathFunction> {
        use MathFunction::*;
        [
            ("min", Min),
            ("max", Max),
            ("clamp", Clamp),
            ("round", Round(RoundingStrategy::Nearest)),
            ("mod", Mod),
            ("rem", Rem),
            ("sin", Sin),
            ("cos", Cos),
            ("tan", Tan),
            ("asin", Asin),
            ("acos", Acos),
            ("atan", Atan),
            ("atan2", Atan2),
            ("pow", Pow),
            ("sqrt", Sqrt),
            ("hypot", Hypot),
            ("log", Log),
            ("exp", Exp),
            ("abs", Abs),
            ("sign", Sign),
            ("progress", Progress),
            ("sibling-index", SiblingIndex),
            ("sibling-count", SiblingCount),
        ]
        .into_iter()
        .find_map(|(text, f)| name.eq_ignore_ascii_case(text).then_some(f))
    }

    fn name(self) -> &'static str {
        match self {
            MathFunction::Min => "min",
            MathFunction::Max => "max",
            MathFunction::Clamp => "clamp",
            MathFunction::Round(_) => "round",
            MathFunction::Mod => "mod",
            MathFunction::Rem => "rem",
            MathFunction::Sin => "sin",
            MathFunction::Cos => "cos",
            MathFunction::Tan => "tan",
            MathFunction::Asin => "asin",
            MathFunction::Acos => "acos",
            MathFunction::Atan => "atan",
            MathFunction::Atan2 => "atan2",
            MathFunction::Pow => "pow",
            MathFunction::Sqrt => "sqrt",
            MathFunction::Hypot => "hypot",
            MathFunction::Log => "log",
            MathFunction::Exp => "exp",
            MathFunction::Abs => "abs",
            MathFunction::Sign => "sign",
            MathFunction::Progress => "progress",
            MathFunction::SiblingIndex => "sibling-index",
            MathFunction::SiblingCount => "sibling-count",
        }
    }

    /// Verdadero si se serializa sin `calc()` alrededor. Las trigonométricas y exponenciales sí lo llevan en Chromium.
    pub fn stands_alone(self) -> bool {
        use MathFunction::*;
        !matches!(self, Sin | Cos | Tan | Asin | Acos | Atan | Atan2 | Pow | Sqrt | Log | Exp)
    }

    /// Verdadero si el resultado es un ángulo.
    pub fn returns_angle(self) -> bool {
        matches!(self, MathFunction::Asin | MathFunction::Acos | MathFunction::Atan | MathFunction::Atan2)
    }

    /// Verdadero si el resultado es siempre un número, midan lo que midan los argumentos.
    pub fn returns_number(self) -> bool {
        !self.returns_angle()
            && !matches!(
                self,
                MathFunction::Min
                    | MathFunction::Max
                    | MathFunction::Clamp
                    | MathFunction::Round(_)
                    | MathFunction::Mod
                    | MathFunction::Rem
                    | MathFunction::Hypot
                    | MathFunction::Abs
            )
    }

    pub fn write(self, w: &mut CssWriter, args: &[Node]) {
        w.raw(self.name());
        w.char('(');
        if let MathFunction::Round(strategy) = self {
            w.raw(match strategy {
                RoundingStrategy::Nearest => "",
                RoundingStrategy::Up => "up, ",
                RoundingStrategy::Down => "down, ",
                RoundingStrategy::ToZero => "to-zero, ",
            });
        }
        // El paso de `round()` se omite cuando es el que tiene por defecto.
        let omit = matches!(self, MathFunction::Round(_)) && args.last() == Some(&Node::number(1.0));
        for (i, arg) in args[..args.len() - usize::from(omit)].iter().enumerate() {
            if i > 0 {
                w.raw(", ");
            }
            arg.write_inner(w);
        }
        w.char(')');
    }

    /// Aplica la función a valores ya resueltos, todos en la misma unidad. `degrees` dice si los argumentos son ángulos.
    pub fn apply(self, args: &[f64], degrees: bool) -> f64 {
        let first = args.first().copied().unwrap_or(0.0);
        let second = args.get(1).copied();
        match self {
            // `f64::min` se traga los NaN, y aquí tienen que contagiarse.
            MathFunction::Min => args.iter().copied().reduce(nan_min).unwrap_or(0.0),
            MathFunction::Max => args.iter().copied().reduce(nan_max).unwrap_or(0.0),
            MathFunction::Clamp => match args {
                [low, value, high] => nan_max(*low, nan_min(*value, *high)),
                _ => f64::NAN,
            },
            MathFunction::Round(strategy) => round(strategy, first, second.unwrap_or(1.0)),
            MathFunction::Mod => modulus(first, second.unwrap_or(1.0)),
            MathFunction::Rem => first % second.unwrap_or(1.0),
            MathFunction::Sin | MathFunction::Cos | MathFunction::Tan => {
                self.trigonometry(if degrees { first } else { first.to_degrees() })
            }
            MathFunction::Asin => first.asin().to_degrees(),
            MathFunction::Acos => first.acos().to_degrees(),
            MathFunction::Atan => first.atan().to_degrees(),
            MathFunction::Atan2 => first.atan2(second.unwrap_or(1.0)).to_degrees(),
            MathFunction::Pow => first.powf(second.unwrap_or(1.0)),
            MathFunction::Sqrt => first.sqrt(),
            MathFunction::Hypot => args.iter().map(|v| v * v).sum::<f64>().sqrt(),
            MathFunction::Log => match second {
                Some(base) => first.log2() / base.log2(),
                None => first.ln(),
            },
            MathFunction::Exp => first.exp(),
            MathFunction::Abs => first.abs(),
            MathFunction::Sign => {
                if first == 0.0 || first.is_nan() {
                    first
                } else {
                    first.signum()
                }
            }
            MathFunction::Progress => match args {
                [value, start, end] if start == end => f64::from(u8::from(value > start)),
                [value, start, end] => ((value - start) / (end - start)).clamp(0.0, 1.0),
                _ => f64::NAN,
            },
            // Dependen del árbol: las resuelve el contexto antes de llegar aquí.
            MathFunction::SiblingIndex | MathFunction::SiblingCount => 1.0,
        }
    }

    /// Los múltiplos de 90° dan el valor exacto, y no los 6e-17 de la coma flotante.
    fn trigonometry(self, degrees: f64) -> f64 {
        if !degrees.is_finite() {
            return f64::NAN;
        }
        let turn = degrees.rem_euclid(360.0);
        // `sin(pi)` llega convertido de radianes: 180 menos una milbillonésima.
        let quarter = (turn / 90.0).round();
        if (turn - quarter * 90.0).abs() < 1e-12 {
            let (sin, cos) = [(0.0, 1.0), (1.0, 0.0), (0.0, -1.0), (-1.0, 0.0)][quarter as usize % 4];
            return match self {
                MathFunction::Sin => sin,
                MathFunction::Cos => cos,
                _ if cos == 0.0 => f64::INFINITY * sin,
                _ => sin / cos,
            };
        }
        let radians = turn.to_radians();
        match self {
            MathFunction::Sin => radians.sin(),
            MathFunction::Cos => radians.cos(),
            _ => radians.tan(),
        }
    }
}

fn nan_min(a: f64, b: f64) -> f64 {
    if a.is_nan() || b.is_nan() { f64::NAN } else { a.min(b) }
}

fn nan_max(a: f64, b: f64) -> f64 {
    if a.is_nan() || b.is_nan() { f64::NAN } else { a.max(b) }
}

/// `round()` con los casos raros de CSS Values 4 §10.3.1.
fn round(strategy: RoundingStrategy, value: f64, step: f64) -> f64 {
    if step == 0.0 || value.is_nan() || step.is_nan() || (value.is_infinite() && step.is_infinite()) {
        return f64::NAN;
    }
    if value.is_infinite() {
        return value;
    }
    let step = step.abs();
    if step.is_infinite() {
        return match strategy {
            RoundingStrategy::Up if value > 0.0 => f64::INFINITY,
            RoundingStrategy::Down if value < 0.0 => f64::NEG_INFINITY,
            _ => 0.0_f64.copysign(value),
        };
    }
    let (low, high) = ((value / step).floor() * step, (value / step).ceil() * step);
    match strategy {
        RoundingStrategy::Up => high,
        RoundingStrategy::Down => low,
        RoundingStrategy::ToZero => {
            if value < 0.0 {
                high
            } else {
                low
            }
        }
        // Los medios suben, también con negativos: `round(-2.5)` es -2.
        RoundingStrategy::Nearest => {
            if value - low < high - value {
                low
            } else {
                high
            }
        }
    }
}

/// `mod()`: el resultado lleva el signo del divisor.
fn modulus(value: f64, step: f64) -> f64 {
    if step.is_infinite() && value.is_finite() {
        return if value == 0.0 || (value > 0.0) == (step > 0.0) { value } else { f64::NAN };
    }
    let rest = value % step;
    if rest != 0.0 && (rest > 0.0) != (step > 0.0) { rest + step } else { rest }
}

impl Node {
    /// Llama a una función, calculándola ya si todos los argumentos son literales comparables entre sí.
    pub fn call(function: MathFunction, args: Vec<Node>) -> Node {
        // Los porcentajes no se comparan: si la base fuera negativa, `min(10%, 20%)` sería el segundo.
        let unit = match args.first() {
            Some(Node::Literal(_, unit)) if *unit != Unit::Percent && unit.absolute_factor().is_some() => *unit,
            _ => return Node::unwrap_single(function, args),
        };
        let values: Vec<f64> = args
            .iter()
            .filter_map(|n| match n {
                Node::Literal(v, u) if *u == unit => Some(*v),
                _ => None,
            })
            .collect();
        if values.len() != args.len() {
            return Node::unwrap_single(function, args);
        }
        let value = function.apply(&values, unit == Unit::Deg);
        let unit = match () {
            () if function.returns_angle() => Unit::Deg,
            () if function.returns_number() => Unit::Number,
            () => unit,
        };
        Node::Literal(value, unit)
    }

    /// `min(x)` es `x`.
    fn unwrap_single(function: MathFunction, mut args: Vec<Node>) -> Node {
        if matches!(function, MathFunction::Min | MathFunction::Max) && args.len() == 1 {
            return args.remove(0);
        }
        Node::Call(function, args)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn redondeos() {
        use RoundingStrategy::*;
        assert_eq!(round(Nearest, -2.5, 1.0), -2.0);
        assert_eq!(round(Nearest, 2.5, 1.0), 3.0);
        assert_eq!(round(Down, -10.0, 3.0), -12.0);
        assert_eq!(round(ToZero, -10.0, 3.0), -9.0);
        assert_eq!(round(Up, 1.0, f64::INFINITY), f64::INFINITY);
        assert!(round(Up, 1.0, 0.0).is_nan());
        assert_eq!(modulus(-10.0, 3.0), 2.0);
        assert_eq!(modulus(10.0, -3.0), -2.0);
        assert!(modulus(5.0, f64::NEG_INFINITY).is_nan());
    }

    #[test]
    fn angulos_exactos() {
        assert_eq!(MathFunction::Cos.apply(&[90.0], true), 0.0);
        assert_eq!(MathFunction::Tan.apply(&[-90.0], true), f64::NEG_INFINITY);
        assert_eq!(MathFunction::Tan.apply(&[std::f64::consts::FRAC_PI_2], false), f64::INFINITY);
        assert!((MathFunction::Sin.apply(&[30.0], true) - 0.5).abs() < 1e-12);
        assert!(MathFunction::Sin.apply(&[f64::INFINITY], true).is_nan());
    }
}
