//! Longitudes, porcentajes, números, ángulos y tiempos como se escriben, y cómo se pasa de ahí a [lo calculado](super::measures).

use std::sync::Arc;

use super::anchor::AnchorUse;
use super::calc::{CalcSyntax, CalcType, Node, PercentBasis, parse_math};
use super::measures::{
    AngleOrPercentage, Degrees, Dppx, LengthOrPercentage, Percent100, Px, Seconds, clamp_length, round_to_integer,
    to_f32,
};
use super::units::{Quantity, Unit};
use super::{CssWriter, Parse, ToComputed, ToCss};
use crate::context::{ComputeContext, ParseContext};
use crate::syntax::{Parser, Token};

/// Valores que admite una propiedad. Un literal fuera del intervalo invalida la declaración; una expresión se recorta, porque
/// su valor puede no saberse hasta más tarde (CSS Values 4 §10.12).
#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) struct Range {
    pub min: f64,
    pub max: f64,
}

impl Range {
    pub const ALL: Range = Range { min: f64::NEG_INFINITY, max: f64::INFINITY };
    pub const NON_NEGATIVE: Range = Range { min: 0.0, max: f64::INFINITY };
    pub const AT_LEAST_ONE: Range = Range { min: 1.0, max: f64::INFINITY };

    fn contains(self, value: f64) -> bool {
        value >= self.min && value <= self.max
    }

    /// Recorta; `NaN` cuenta como cero.
    pub fn clamp(self, value: f64) -> f64 {
        if value.is_nan() { 0.0 } else { value }.max(self.min).min(self.max)
    }
}

/// Expresión matemática con el intervalo al que se recorta su resultado.
#[derive(Debug, Clone, PartialEq)]
pub(crate) struct Calc {
    pub node: Node,
    pub range: Range,
}

/// Número con o sin unidad, tal como se escribió.
#[derive(Debug, Clone, PartialEq)]
pub(crate) enum Numeric {
    Literal(f64, Unit),
    Calc(Arc<Calc>),
}

impl ToCss for Numeric {
    fn to_css(&self, w: &mut CssWriter) {
        match self {
            Numeric::Literal(value, unit) => {
                w.number(value.clamp(-f64::from(f32::MAX), f64::from(f32::MAX)));
                w.raw(unit.name());
            }
            Numeric::Calc(calc) => calc.node.to_css(w),
        }
    }
}

/// Qué clase de número se espera.
#[derive(Clone, Copy)]
struct Expected {
    /// Magnitud, o `None` para números pelados.
    quantity: Option<Quantity>,
    percent: Percent,
    /// `0` vale como cero de la magnitud.
    zero: bool,
    anchors: AnchorUse,
}

#[derive(Clone, Copy, PartialEq)]
enum Percent {
    No,
    /// Se resuelve contra una longitud y se puede sumar con ella.
    AsLength,
    /// Es una fracción de vuelta y se puede sumar con grados.
    AsAngle,
    /// Es una alternativa, pero no se mezcla.
    Alternative,
}

impl Numeric {
    fn parse(p: &mut Parser<'_>, expected: Expected, range: Range) -> Option<Numeric> {
        let quantity = expected.quantity;
        p.attempt(|p| {
            if let Some(Token::Function(_)) = p.peek() {
                let basis = match expected.percent {
                    Percent::AsLength => PercentBasis::Resolved(Quantity::Length),
                    Percent::AsAngle => PercentBasis::Resolved(Quantity::Angle),
                    Percent::No | Percent::Alternative => PercentBasis::Itself,
                };
                let (node, ty) = parse_math(p, &CalcSyntax { anchors: expected.anchors, ..CalcSyntax::new(basis) })?;
                // Donde no se admiten porcentajes no se sabe de qué lo serían, aunque el resultado sea una longitud:
                // `calc(1px * sign(10%))`.
                let has_percentage = node.any(&|n| matches!(n, Node::Literal(_, Unit::Percent)));
                if has_percentage && quantity.is_some() && expected.percent == Percent::No {
                    return None;
                }
                let wanted = quantity.map_or(CalcType::NUMBER, CalcType::of);
                let percent = expected.percent == Percent::Alternative && ty == CalcType::of(Quantity::Percent);
                return (ty == wanted || percent).then(|| Numeric::Calc(Arc::new(Calc { node, range })));
            }
            let (value, unit) = match p.next()? {
                Token::Number(n) if quantity.is_none() => (n.value, Unit::Number),
                Token::Number(n) if expected.zero && n.value == 0.0 => {
                    (0.0, if quantity == Some(Quantity::Angle) { Unit::Deg } else { Unit::Px })
                }
                Token::Percentage(n) if expected.percent != Percent::No => (n.value, Unit::Percent),
                Token::Dimension(n, name) => {
                    let unit = Unit::from_name(name).filter(|u| u.quantity() == quantity && quantity.is_some())?;
                    (n.value, unit)
                }
                _ => return None,
            };
            range.contains(value).then_some(Numeric::Literal(value, unit))
        })
    }

    /// Valor en la unidad canónica, sin porcentajes que resolver.
    fn resolve(&self, cx: &ComputeContext<'_>) -> f64 {
        match self {
            Numeric::Literal(value, unit) => unit.to_canonical(*value).unwrap_or_else(|| value * cx.px_per(*unit)),
            Numeric::Calc(calc) => calc.range.clamp(calc.node.compute(cx).evaluate(0.0)),
        }
    }

    /// Lo mismo cuando no depende de ningún contexto.
    fn resolve_absolute(&self) -> Option<f64> {
        match self {
            Numeric::Literal(value, unit) => unit.to_canonical(*value),
            Numeric::Calc(calc) => match calc.node {
                Node::Literal(value, unit) => unit.to_canonical(value).map(|v| calc.range.clamp(v)),
                _ => None,
            },
        }
    }

    /// El número, contando `50%` como 0,5.
    fn resolve_ratio(&self, cx: &ComputeContext<'_>) -> f64 {
        match self {
            Numeric::Literal(value, Unit::Percent) => value / 100.0,
            Numeric::Literal(value, _) => *value,
            // Con base 1, `evaluate` divide los porcentajes por cien y deja los números como están.
            Numeric::Calc(calc) => calc.range.clamp(calc.node.compute(cx).evaluate(1.0)),
        }
    }
}

/// Números que se pueden pedir dentro de un intervalo.
pub(crate) trait Ranged: Sized {
    fn parse_ranged(p: &mut Parser<'_>, cx: &ParseContext, range: Range) -> Option<Self>;
}

macro_rules! specified_numeric {
    ($($(#[$doc:meta])* $Name:ident { $quantity:expr, $percent:expr, zero: $zero:literal })+) => {
        $(
            $(#[$doc])*
            #[derive(Debug, Clone, PartialEq)]
            pub(crate) struct $Name(pub Numeric);

            impl $Name {
                /// Lee un valor dentro de un intervalo.
                pub fn parse_in(p: &mut Parser<'_>, range: Range) -> Option<Self> {
                    let anchors = AnchorUse::Nothing;
                    let expected = Expected { quantity: $quantity, percent: $percent, zero: $zero, anchors };
                    Numeric::parse(p, expected, range).map($Name)
                }
            }

            impl Parse for $Name {
                fn parse(p: &mut Parser<'_>, cx: &ParseContext) -> Option<Self> {
                    $Name::parse_ranged(p, cx, Range::ALL)
                }
            }

            impl ToCss for $Name {
                fn to_css(&self, w: &mut CssWriter) {
                    self.0.to_css(w);
                }
            }
        )+
    };
}

specified_numeric! {
    Length { Some(Quantity::Length), Percent::No, zero: true }
    LengthPercentage { Some(Quantity::Length), Percent::AsLength, zero: true }
    Percentage { Some(Quantity::Percent), Percent::Alternative, zero: false }
    Number { None, Percent::No, zero: false }
    /// `<number> | <percentage>`, donde `50%` equivale a 0,5.
    NumberOrPercentage { None, Percent::Alternative, zero: false }
    Angle { Some(Quantity::Angle), Percent::No, zero: false }
    /// `<angle> | <zero>`, que se admite por costumbre en funciones antiguas.
    AngleOrZero { Some(Quantity::Angle), Percent::No, zero: true }
    AnglePercentage { Some(Quantity::Angle), Percent::AsAngle, zero: true }
    Time { Some(Quantity::Time), Percent::No, zero: false }
    Resolution { Some(Quantity::Resolution), Percent::No, zero: false }
    Flex { Some(Quantity::Flex), Percent::No, zero: false }
}

macro_rules! ranged {
    ($($Name:ident)+) => {
        $(impl Ranged for $Name {
            fn parse_ranged(p: &mut Parser<'_>, _: &ParseContext, range: Range) -> Option<Self> {
                $Name::parse_in(p, range)
            }
        })+
    };
}

ranged! { Percentage Number NumberOrPercentage Angle AngleOrZero AnglePercentage Time Resolution Flex Integer }

impl Ranged for Length {
    fn parse_ranged(p: &mut Parser<'_>, cx: &ParseContext, range: Range) -> Option<Self> {
        Length::parse_in(p, range).or_else(|| unitless(p, cx, range).map(Length))
    }
}

impl Ranged for LengthPercentage {
    fn parse_ranged(p: &mut Parser<'_>, cx: &ParseContext, range: Range) -> Option<Self> {
        LengthPercentage::parse_in(p, range).or_else(|| unitless(p, cx, range).map(LengthPercentage))
    }
}

/// Número sin unidad que se toma por píxeles, donde se admite. En los atributos de SVG puede ser también una cuenta: `calc(5)`.
fn unitless(p: &mut Parser<'_>, cx: &ParseContext, range: Range) -> Option<Numeric> {
    if cx.svg_attribute {
        return Number::parse_in(p, range).map(|number| number.0);
    }
    if !cx.lenient {
        return None;
    }
    p.attempt(|p| {
        let number = p.number().filter(|n| range.contains(n.value))?;
        Some(Numeric::Literal(number.value, Unit::Px))
    })
}

impl Length {
    pub fn px(value: f64) -> Length {
        Length(Numeric::Literal(value, Unit::Px))
    }
}

impl LengthPercentage {
    pub const ZERO_PERCENT: LengthPercentage = LengthPercentage(Numeric::Literal(0.0, Unit::Percent));

    pub fn px(value: f64) -> LengthPercentage {
        LengthPercentage(Numeric::Literal(value, Unit::Px))
    }

    pub fn has_percentage(&self) -> bool {
        match &self.0 {
            Numeric::Literal(_, unit) => *unit == Unit::Percent,
            Numeric::Calc(calc) => calc.node.any(&|n| matches!(n, Node::Literal(_, Unit::Percent))),
        }
    }

    /// Verdadero si es solo un porcentaje o una medida en unidades de una fuente. Una cuenta con ellas ya no lo es, ni tampoco `rem`.
    pub fn is_font_scaled(&self) -> bool {
        match &self.0 {
            Numeric::Literal(_, unit) => *unit == Unit::Percent || unit.is_measured_in_fonts(),
            Numeric::Calc(calc) => matches!(calc.node, Node::Literal(_, Unit::Percent)),
        }
    }

    /// Una en la que además se puede preguntar por un ancla.
    pub fn parse_anchored(p: &mut Parser<'_>, cx: &ParseContext, range: Range, anchors: AnchorUse) -> Option<Self> {
        let (quantity, percent) = (Some(Quantity::Length), Percent::AsLength);
        let number = Numeric::parse(p, Expected { quantity, percent, zero: true, anchors }, range);
        number.or_else(|| unitless(p, cx, range)).map(LengthPercentage)
    }

    /// Longitud de SVG, donde un número pelado son unidades de usuario en cualquier sitio.
    pub fn parse_svg(p: &mut Parser<'_>, range: Range) -> Option<LengthPercentage> {
        Number::parse_in(p, range).map(|n| LengthPercentage(n.0)).or_else(|| LengthPercentage::parse_in(p, range))
    }
}

impl Number {
    pub fn literal(value: f64) -> Number {
        Number(Numeric::Literal(value, Unit::Number))
    }

    /// El valor si no depende de nada.
    pub fn to_absolute(&self) -> Option<f64> {
        self.0.resolve_absolute()
    }
}

impl NumberOrPercentage {
    pub const ONE: NumberOrPercentage = NumberOrPercentage(Numeric::Literal(1.0, Unit::Number));

    pub fn is_percentage(&self) -> bool {
        match &self.0 {
            Numeric::Literal(_, unit) => *unit == Unit::Percent,
            Numeric::Calc(calc) => calc.node.any(&|n| matches!(n, Node::Literal(_, Unit::Percent))),
        }
    }

    /// Un literal mayor que uno se queda en uno, como en los filtros que van de nada a todo.
    #[must_use]
    pub fn at_most_one(self) -> NumberOrPercentage {
        match self.0 {
            Numeric::Literal(value, Unit::Percent) => {
                NumberOrPercentage(Numeric::Literal(value.min(100.0), Unit::Percent))
            }
            Numeric::Literal(value, unit) => NumberOrPercentage(Numeric::Literal(value.min(1.0), unit)),
            Numeric::Calc(calc) => {
                let range = Range { max: 1.0, ..calc.range };
                NumberOrPercentage(Numeric::Calc(Arc::new(Calc { node: calc.node.clone(), range })))
            }
        }
    }

    /// `50%` escrito como `0.5`, que es como se guarda en casi todas partes.
    #[must_use]
    pub fn percentage_to_number(self) -> NumberOrPercentage {
        match self.0 {
            Numeric::Literal(value, Unit::Percent) => NumberOrPercentage(Numeric::Literal(value / 100.0, Unit::Number)),
            other => NumberOrPercentage(other),
        }
    }
}

macro_rules! angle_helpers {
    ($($Name:ident)+) => {
        $(impl $Name {
            /// Los grados si no dependen de nada.
            pub fn to_absolute(&self) -> Option<f64> {
                self.0.resolve_absolute()
            }
        })+
    };
}

angle_helpers! { Angle AngleOrZero }

impl AngleOrZero {
    pub fn zero() -> AngleOrZero {
        AngleOrZero(Numeric::Literal(0.0, Unit::Deg))
    }
}

impl Resolution {
    pub const ONE: Resolution = Resolution(Numeric::Literal(1.0, Unit::X));
}

impl Percentage {
    pub fn literal(value: f64) -> Percentage {
        Percentage(Numeric::Literal(value, Unit::Percent))
    }

    /// El porcentaje si no depende de nada: 50 para `50%`.
    pub fn to_absolute(&self) -> Option<f64> {
        match &self.0 {
            Numeric::Literal(value, _) => Some(*value),
            Numeric::Calc(calc) => match calc.node {
                Node::Literal(value, Unit::Percent) => Some(calc.range.clamp(value)),
                _ => None,
            },
        }
    }
}

impl Time {
    pub fn seconds(value: f64) -> Time {
        Time(Numeric::Literal(value, Unit::S))
    }
}

/// Entero. Los literales tienen que escribirse como enteros; las expresiones se redondean.
#[derive(Debug, Clone, PartialEq)]
pub(crate) struct Integer(pub Numeric);

impl Integer {
    pub fn literal(value: i32) -> Integer {
        Integer(Numeric::Literal(f64::from(value), Unit::Number))
    }

    pub fn parse_in(p: &mut Parser<'_>, range: Range) -> Option<Integer> {
        if let Some(Token::Number(n)) = p.peek()
            && !n.integer
        {
            return None;
        }
        Number::parse_in(p, range).map(|n| match n.0 {
            // Los literales ya se recortan a 32 bits al leerlos: `z-index: 99999999999` se ve como 2147483647.
            Numeric::Literal(v, unit) => Integer(Numeric::Literal(v.clamp(i32::MIN.into(), i32::MAX.into()), unit)),
            calc => Integer(calc),
        })
    }

    /// El valor si no depende de nada.
    pub fn to_absolute(&self) -> Option<i32> {
        self.0.resolve_absolute().map(round_to_integer)
    }

    /// Este número, si vale uno o más. Lo que salga de una expresión se recorta.
    pub fn at_least_one(self) -> Option<Integer> {
        match self.0 {
            Numeric::Literal(value, _) if value < 1.0 => None,
            Numeric::Calc(calc) => {
                let calc = Calc { node: calc.node.clone(), range: Range::AT_LEAST_ONE };
                Some(Integer(Numeric::Calc(Arc::new(calc))))
            }
            literal => Some(Integer(literal)),
        }
    }
}

impl Parse for Integer {
    fn parse(p: &mut Parser<'_>, _: &ParseContext) -> Option<Integer> {
        Integer::parse_in(p, Range::ALL)
    }
}

impl ToCss for Integer {
    fn to_css(&self, w: &mut CssWriter) {
        match &self.0 {
            Numeric::Literal(value, _) => w.integer(*value as i32),
            calc => calc.to_css(w),
        }
    }
}

impl ToComputed for Length {
    type Computed = Px;
    fn to_computed(&self, cx: &ComputeContext<'_>) -> Px {
        Px(clamp_length(self.0.resolve(cx)))
    }
}

impl ToComputed for LengthPercentage {
    type Computed = LengthOrPercentage;
    fn to_computed(&self, cx: &ComputeContext<'_>) -> LengthOrPercentage {
        match &self.0 {
            Numeric::Literal(value, Unit::Percent) => LengthOrPercentage::Percentage(to_f32(*value)),
            Numeric::Literal(..) => LengthOrPercentage::Length(clamp_length(self.0.resolve(cx))),
            Numeric::Calc(calc) => LengthOrPercentage::from_computed_node(calc.node.compute(cx), calc.range),
        }
    }
}

impl ToComputed for Percentage {
    type Computed = Percent100;
    fn to_computed(&self, cx: &ComputeContext<'_>) -> Percent100 {
        Percent100(to_f32(match &self.0 {
            Numeric::Literal(value, _) => *value,
            Numeric::Calc(calc) => calc.range.clamp(calc.node.compute(cx).evaluate(100.0)),
        }))
    }
}

impl ToComputed for Number {
    type Computed = f32;
    fn to_computed(&self, cx: &ComputeContext<'_>) -> f32 {
        to_f32(self.0.resolve_ratio(cx))
    }
}

impl ToComputed for NumberOrPercentage {
    type Computed = f32;
    fn to_computed(&self, cx: &ComputeContext<'_>) -> f32 {
        to_f32(self.0.resolve_ratio(cx))
    }
}

impl ToComputed for Integer {
    type Computed = i32;
    fn to_computed(&self, cx: &ComputeContext<'_>) -> i32 {
        round_to_integer(self.0.resolve_ratio(cx))
    }
}

impl ToComputed for Angle {
    type Computed = Degrees;
    fn to_computed(&self, cx: &ComputeContext<'_>) -> Degrees {
        Degrees(to_f32(self.0.resolve(cx)))
    }
}

impl ToComputed for AngleOrZero {
    type Computed = Degrees;
    fn to_computed(&self, cx: &ComputeContext<'_>) -> Degrees {
        Degrees(to_f32(self.0.resolve(cx)))
    }
}

impl ToComputed for AnglePercentage {
    type Computed = AngleOrPercentage;
    /// Un porcentaje solo se queda como está; sumado con grados, es parte de una vuelta.
    fn to_computed(&self, cx: &ComputeContext<'_>) -> AngleOrPercentage {
        let has = |quantity: Quantity| match &self.0 {
            Numeric::Literal(_, unit) => unit.quantity() == Some(quantity),
            Numeric::Calc(calc) => {
                calc.node.any(&|n| matches!(n, Node::Literal(_, u) if u.quantity() == Some(quantity)))
            }
        };
        if has(Quantity::Percent) && !has(Quantity::Angle) {
            AngleOrPercentage::Percentage(to_f32(self.0.resolve_ratio(cx) * 100.0))
        } else {
            AngleOrPercentage::Angle(to_f32(match &self.0 {
                Numeric::Calc(calc) => calc.range.clamp(calc.node.compute(cx).evaluate(360.0)),
                literal => literal.resolve(cx),
            }))
        }
    }
}

impl ToComputed for Time {
    type Computed = Seconds;
    fn to_computed(&self, cx: &ComputeContext<'_>) -> Seconds {
        Seconds(to_f32(self.0.resolve(cx)))
    }
}

impl ToComputed for Resolution {
    type Computed = Dppx;
    fn to_computed(&self, cx: &ComputeContext<'_>) -> Dppx {
        Dppx(to_f32(self.0.resolve(cx)))
    }
}

impl ToComputed for Flex {
    type Computed = f32;
    fn to_computed(&self, _: &ComputeContext<'_>) -> f32 {
        match &self.0 {
            Numeric::Literal(value, _) => to_f32(*value),
            Numeric::Calc(calc) => to_f32(calc.range.clamp(calc.node.evaluate(0.0))),
        }
    }
}
