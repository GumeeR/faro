//! Longitudes, porcentajes, ángulos y tiempos calculados: ya sin `em` ni `vw`, y siempre con un número con el que se puede echar cuentas.

use std::sync::Arc;

use super::anchor::AnchorFunction;
use super::calc::Node;
use super::numeric::{Calc, Range};
use super::units::Unit;
use super::{Animate, Blend, CssWriter, Magnify, ToCss};
use crate::cascade::{Turn, answer_node};

/// Longitud calculada, en píxeles CSS.
#[derive(Debug, Clone, Copy, PartialEq, PartialOrd, Default)]
pub struct Px(pub f32);

impl Px {
    /// En unidades de 1/64 de píxel, las de la maquetación, que es como Chromium guarda algunas medidas.
    pub(super) fn to_layout_unit(self) -> Px {
        Px((self.0 * 64.0).floor() / 64.0)
    }

    /// En píxeles enteros del dispositivo, hacia el cero, salvo que lo que no es cero mide al menos uno: una línea fina no desaparece.
    pub(crate) fn snapped(self, device_pixel_ratio: f32) -> Px {
        // Lo que ya se redondeó una vez puede volver un pelo por debajo del entero.
        const ERROR: f32 = 1e-6;
        let ratio = device_pixel_ratio.max(f32::MIN_POSITIVE);
        let device = self.0.abs() * ratio * (1.0 + ERROR);
        let whole = if device > 0.0 && device < 1.0 { 1.0 } else { device.floor() };
        Px((whole / ratio).copysign(self.0))
    }
}

/// Porcentaje calculado: `50%` guarda 50.
#[derive(Debug, Clone, Copy, PartialEq, PartialOrd, Default)]
pub struct Percent100(pub f32);

/// Ángulo calculado, en grados.
#[derive(Debug, Clone, Copy, PartialEq, PartialOrd, Default)]
pub struct Degrees(pub f32);

impl Degrees {
    /// En radianes.
    pub fn to_radians(self) -> f32 {
        self.0.to_radians()
    }
}

/// Ángulo calculado o porcentaje de una vuelta, como en los degradados cónicos.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum AngleOrPercentage {
    /// En grados.
    Angle(f32),
    /// Porcentaje de una vuelta.
    Percentage(f32),
}

impl AngleOrPercentage {
    /// Fracción de vuelta: 0,5 para `180deg` y para `50%`.
    pub fn turns(self) -> f32 {
        match self {
            AngleOrPercentage::Angle(degrees) => degrees / 360.0,
            AngleOrPercentage::Percentage(p) => p / 100.0,
        }
    }
}

/// Densidad calculada, en puntos por píxel CSS.
#[derive(Debug, Clone, Copy, PartialEq, PartialOrd)]
pub struct Dppx(pub f32);

/// Tiempo calculado, en segundos.
#[derive(Debug, Clone, Copy, PartialEq, PartialOrd, Default)]
pub struct Seconds(pub f32);

/// Longitud calculada que puede incluir porcentajes. Se resuelve al maquetar, cuando se conoce la base.
#[derive(Debug, Clone, PartialEq)]
pub enum LengthOrPercentage {
    /// Longitud fija, en píxeles.
    Length(f32),
    /// Porcentaje de la base: 50 para `50%`.
    Percentage(f32),
    /// `calc()` que suma un porcentaje y una longitud.
    Sum {
        /// Píxeles.
        length: f32,
        /// Porcentaje.
        percentage: f32,
        /// La propiedad no admite negativos: el resultado se recorta a cero.
        non_negative: bool,
    },
    /// Cualquier otra expresión, como `min(50%, 20em)`.
    Math(Arc<LengthMath>),
}

/// Expresión matemática calculada, con porcentajes por resolver.
#[derive(Debug, Clone, PartialEq)]
pub struct LengthMath(pub(crate) Calc);

impl LengthOrPercentage {
    /// Cero píxeles.
    pub const ZERO: LengthOrPercentage = LengthOrPercentage::Length(0.0);

    /// Píxeles que mide cuando los porcentajes se refieren a `base`. Siempre es un número con el que se puede seguir echando cuentas:
    /// ni infinito ni tan grande que lo sea al sumarle otro.
    pub fn resolve(&self, base: f32) -> f32 {
        clamp_length(match self {
            LengthOrPercentage::Length(px) => return *px,
            LengthOrPercentage::Percentage(p) => f64::from(*p) * f64::from(base) / 100.0,
            LengthOrPercentage::Sum { length, percentage, non_negative } => {
                let value = f64::from(*percentage) * f64::from(base) / 100.0 + f64::from(*length);
                if *non_negative { value.max(0.0) } else { value }
            }
            LengthOrPercentage::Math(math) => math.0.range.clamp(math.0.node.evaluate(f64::from(base))),
        })
    }

    /// La longitud, si no hay porcentajes que resolver.
    pub fn as_length(&self) -> Option<f32> {
        if let LengthOrPercentage::Length(px) = self { Some(*px) } else { None }
    }

    /// Verdadero si depende de la base.
    pub fn has_percentage(&self) -> bool {
        !matches!(self, LengthOrPercentage::Length(_))
    }

    /// Verdadero si vale cero sea cual sea la base.
    pub fn is_zero(&self) -> bool {
        matches!(self, LengthOrPercentage::Length(0.0) | LengthOrPercentage::Percentage(0.0))
    }

    /// Verdadero si pregunta por la medida de un ancla.
    pub(crate) fn asks_anchors(&self) -> bool {
        matches!(self, LengthOrPercentage::Math(math) if math.0.node.any(&|n| matches!(n, Node::Anchor(_))))
    }

    /// Con las respuestas puestas. `None` si alguna falta y no tiene reserva.
    pub(crate) fn answered(
        &self,
        answer: &mut dyn FnMut(&AnchorFunction) -> Option<f32>,
    ) -> Option<LengthOrPercentage> {
        let LengthOrPercentage::Math(math) = self else { return Some(self.clone()) };
        Some(LengthOrPercentage::from_computed_node(answer_node(&math.0.node, answer)?, math.0.range))
    }

    /// Lo que queda después de una vuelta. `horizontal` es el eje de la propiedad en la que está.
    pub(crate) fn turned(&self, turn: &Turn, horizontal: bool) -> LengthOrPercentage {
        match self {
            LengthOrPercentage::Math(math) if self.asks_anchors() => {
                let node = turn.node(&math.0.node, horizontal);
                LengthOrPercentage::Math(Arc::new(LengthMath(Calc { node, range: math.0.range })))
            }
            _ => self.clone(),
        }
    }

    /// Longitud y porcentaje si es una suma de ambos y nada más.
    fn parts(&self) -> Option<(f32, f32)> {
        match *self {
            LengthOrPercentage::Length(length) => Some((length, 0.0)),
            LengthOrPercentage::Percentage(percentage) => Some((0.0, percentage)),
            LengthOrPercentage::Sum { length, percentage, .. } => Some((length, percentage)),
            LengthOrPercentage::Math(_) => None,
        }
    }

    pub(super) fn to_node(&self) -> Node {
        match self {
            LengthOrPercentage::Math(math) => math.0.node.clone(),
            simple => {
                let (length, percentage) = simple.parts().unwrap_or_default();
                let percentage = Node::Literal(f64::from(percentage), Unit::Percent);
                let length = Node::Literal(f64::from(length), Unit::Px);
                if simple.has_percentage() { Node::sum(percentage, length, false) } else { length }
            }
        }
    }

    /// La suma de los dos.
    pub(crate) fn plus(&self, other: &LengthOrPercentage) -> LengthOrPercentage {
        if let (Some((l0, p0)), Some((l1, p1))) = (self.parts(), other.parts()) {
            return LengthOrPercentage::from_parts(l0 + l1, p0 + p1, self.has_percentage() || other.has_percentage());
        }
        LengthOrPercentage::from_computed_node(Node::sum(self.to_node(), other.to_node(), false), Range::ALL)
    }

    fn from_parts(length: f32, percentage: f32, has_percentage: bool) -> LengthOrPercentage {
        match (has_percentage, length == 0.0) {
            (false, _) => LengthOrPercentage::Length(length),
            (true, true) => LengthOrPercentage::Percentage(percentage),
            (true, false) => LengthOrPercentage::Sum { length, percentage, non_negative: false },
        }
    }

    /// `100% - self`: así se expresan los desplazamientos medidos desde el lado opuesto.
    pub(crate) fn to_opposite_edge(&self) -> LengthOrPercentage {
        match self.parts() {
            Some((0.0, percentage)) => LengthOrPercentage::Percentage(100.0 - percentage),
            Some((length, percentage)) => {
                LengthOrPercentage::Sum { length: -length, percentage: 100.0 - percentage, non_negative: false }
            }
            None => {
                let node = Node::sum(Node::Literal(100.0, Unit::Percent), self.to_node(), true);
                LengthOrPercentage::Math(Arc::new(LengthMath(Calc { node, range: Range::ALL })))
            }
        }
    }

    pub(super) fn from_computed_node(node: Node, range: Range) -> LengthOrPercentage {
        let non_negative = range.min >= 0.0;
        match &node {
            Node::Literal(v, Unit::Percent) => LengthOrPercentage::Percentage(to_f32(range.clamp(*v))),
            Node::Literal(v, _) => LengthOrPercentage::Length(clamp_length(range.clamp(*v))),
            Node::Sum(terms) => match terms[..] {
                [(false, Node::Literal(p, Unit::Percent)), (false, Node::Literal(px, Unit::Px))] => {
                    if px == 0.0 {
                        LengthOrPercentage::Percentage(to_f32(p))
                    } else {
                        LengthOrPercentage::Sum { length: to_f32(px), percentage: to_f32(p), non_negative }
                    }
                }
                _ => LengthOrPercentage::Math(Arc::new(LengthMath(Calc { node, range }))),
            },
            // Una expresión hecha solo de porcentajes es un porcentaje.
            _ if !node.any(&|n| matches!(n, Node::Literal(_, Unit::Px) | Node::Anchor(_))) && is_percentage(&node) => {
                LengthOrPercentage::Percentage(to_f32(range.clamp(node.evaluate(100.0))))
            }
            _ => LengthOrPercentage::Math(Arc::new(LengthMath(Calc { node, range }))),
        }
    }
}

/// Números calculados que se pueden recortar a un intervalo.
pub(crate) trait Bounded {
    #[must_use]
    fn bounded(self, range: Range) -> Self;
}

impl Bounded for LengthOrPercentage {
    fn bounded(self, range: Range) -> LengthOrPercentage {
        match self {
            LengthOrPercentage::Length(px) => LengthOrPercentage::Length(px.bounded(range)),
            LengthOrPercentage::Percentage(p) => LengthOrPercentage::Percentage(p.bounded(range)),
            // Cuánto suman no se sabe hasta conocer el tamaño de referencia: se recorta entonces.
            LengthOrPercentage::Sum { length, percentage, .. } => {
                LengthOrPercentage::Sum { length, percentage, non_negative: range.min >= 0.0 }
            }
            LengthOrPercentage::Math(math) => {
                LengthOrPercentage::Math(Arc::new(LengthMath(Calc { node: math.0.node.clone(), range })))
            }
        }
    }
}

/// Verdadero si el resultado de un árbol sin longitudes es un porcentaje y no un número disfrazado de longitud.
fn is_percentage(node: &Node) -> bool {
    match node {
        Node::Literal(_, unit) => *unit == Unit::Percent,
        Node::Sum(terms) => terms.iter().any(|(_, t)| is_percentage(t)),
        Node::Product(items) => items.iter().any(is_percentage),
        Node::Typed(..) | Node::Keyword(_) | Node::Anchor(_) => false,
        Node::Call(function, args) => !function.returns_number() && args.iter().any(is_percentage),
    }
}

/// Mayor longitud que se guarda: a partir de ahí no cabe en las unidades de maquetación. Es el tope de Chromium.
const MAX_LENGTH: f64 = 33_554_429.0;

/// Recorta una longitud a lo que cabe en las unidades de maquetación. Lo que no es un número vale cero.
pub(crate) fn clamp_length(value: f64) -> f32 {
    if value.is_nan() { 0.0 } else { value.clamp(-MAX_LENGTH, MAX_LENGTH) as f32 }
}

/// Un `f64` recortado a lo que cabe en un `f32`. Lo que no es un número vale cero.
pub(crate) fn to_f32(value: f64) -> f32 {
    if value.is_nan() { 0.0 } else { value.clamp(-f64::from(f32::MAX), f64::from(f32::MAX)) as f32 }
}

/// Quita lo que no llega a un cuarto, y lo que no cabe en dieciséis bits. Así guarda Chromium lo que decide qué fuente se usa.
pub(super) fn to_quarter(value: f32) -> f32 {
    (value.clamp(-8192.0, 8191.75) * 4.0).trunc() / 4.0
}

/// Redondea al entero más cercano; los medios suben.
pub(super) fn round_to_integer(value: f64) -> i32 {
    if value.is_nan() { 0 } else { (value + 0.5).floor() as i32 }
}

impl Default for LengthOrPercentage {
    fn default() -> Self {
        LengthOrPercentage::ZERO
    }
}

impl From<Px> for LengthOrPercentage {
    fn from(px: Px) -> Self {
        LengthOrPercentage::Length(px.0)
    }
}

impl ToCss for Px {
    fn to_css(&self, w: &mut CssWriter) {
        w.number(f64::from(self.0));
        w.raw("px");
    }
}

impl ToCss for Percent100 {
    fn to_css(&self, w: &mut CssWriter) {
        w.number(f64::from(self.0));
        w.char('%');
    }
}

impl ToCss for Degrees {
    fn to_css(&self, w: &mut CssWriter) {
        w.number(f64::from(self.0));
        w.raw("deg");
    }
}

impl ToCss for AngleOrPercentage {
    fn to_css(&self, w: &mut CssWriter) {
        match self {
            AngleOrPercentage::Angle(v) => Degrees(*v).to_css(w),
            AngleOrPercentage::Percentage(v) => Percent100(*v).to_css(w),
        }
    }
}

impl ToCss for Dppx {
    fn to_css(&self, w: &mut CssWriter) {
        w.number(f64::from(self.0));
        w.raw("dppx");
    }
}

impl ToCss for Seconds {
    fn to_css(&self, w: &mut CssWriter) {
        w.number(f64::from(self.0));
        w.char('s');
    }
}

impl ToCss for LengthOrPercentage {
    fn to_css(&self, w: &mut CssWriter) {
        match self {
            LengthOrPercentage::Length(px) => Px(*px).to_css(w),
            LengthOrPercentage::Percentage(p) => Percent100(*p).to_css(w),
            LengthOrPercentage::Sum { length, percentage, .. } => {
                w.raw("calc(");
                Percent100(*percentage).to_css(w);
                w.raw(if *length < 0.0 { " - " } else { " + " });
                Px(length.abs()).to_css(w);
                w.char(')');
            }
            LengthOrPercentage::Math(math) => math.0.node.to_css(w),
        }
    }
}

impl Bounded for f32 {
    fn bounded(self, range: Range) -> f32 {
        to_f32(range.clamp(self.into()))
    }
}

impl Bounded for i32 {
    fn bounded(self, range: Range) -> i32 {
        round_to_integer(range.clamp(self.into()))
    }
}

/// Una longitud, tantas veces más grande.
fn magnified(px: f32, factor: f32) -> f32 {
    clamp_length(f64::from(px) * f64::from(factor))
}

impl Magnify for Px {
    fn magnify(&mut self, factor: f32) {
        self.0 = magnified(self.0, factor);
    }
}

impl Magnify for LengthOrPercentage {
    fn magnify(&mut self, factor: f32) {
        match self {
            LengthOrPercentage::Length(length) | LengthOrPercentage::Sum { length, .. } => {
                *length = magnified(*length, factor);
            }
            LengthOrPercentage::Percentage(_) => {}
            LengthOrPercentage::Math(math) => Arc::make_mut(math).0.node.magnify(factor),
        }
    }
}

impl Magnify for f32 {}
impl Magnify for i32 {}
impl Magnify for Percent100 {}
impl Magnify for Degrees {}
impl Magnify for AngleOrPercentage {}
impl Magnify for Seconds {}
impl Magnify for Dppx {}

impl Animate for f64 {
    fn animate(&self, to: &f64, blend: Blend) -> Option<f64> {
        let (own, other) = blend.weights();
        Some(self * own + to * other)
    }
}

impl Animate for f32 {
    fn animate(&self, to: &f32, blend: Blend) -> Option<f32> {
        f64::from(*self).animate(&f64::from(*to), blend).map(to_f32)
    }
}

impl Animate for i32 {
    fn animate(&self, to: &i32, blend: Blend) -> Option<i32> {
        f64::from(*self).animate(&f64::from(*to), blend).map(round_to_integer)
    }
}

macro_rules! animate_newtype {
    ($($Name:ident)+) => {
        $(impl Bounded for $Name {
            fn bounded(self, range: Range) -> $Name {
                $Name(self.0.bounded(range))
            }
        }

        impl Animate for $Name {
            fn animate(&self, to: &$Name, blend: Blend) -> Option<$Name> {
                self.0.animate(&to.0, blend).map($Name)
            }
        })+
    };
}

animate_newtype! { Px Percent100 Degrees Seconds Dppx }

impl Animate for AngleOrPercentage {
    fn animate(&self, to: &AngleOrPercentage, blend: Blend) -> Option<AngleOrPercentage> {
        match (self, to) {
            (AngleOrPercentage::Angle(a), AngleOrPercentage::Angle(b)) => {
                a.animate(b, blend).map(AngleOrPercentage::Angle)
            }
            _ => (self.turns() * 100.0).animate(&(to.turns() * 100.0), blend).map(AngleOrPercentage::Percentage),
        }
    }
}

impl Animate for LengthOrPercentage {
    fn animate(&self, to: &LengthOrPercentage, blend: Blend) -> Option<LengthOrPercentage> {
        if let (Some((l0, p0)), Some((l1, p1))) = (self.parts(), to.parts()) {
            let (length, percentage) = (l0.animate(&l1, blend)?, p0.animate(&p1, blend)?);
            let has_percentage = self.has_percentage() || to.has_percentage();
            return Some(LengthOrPercentage::from_parts(length, percentage, has_percentage));
        }
        let (own, other) = blend.weights();
        let node = Node::sum(self.to_node().scaled(own), to.to_node().scaled(other), false);
        Some(LengthOrPercentage::from_computed_node(node, Range::ALL))
    }
}
