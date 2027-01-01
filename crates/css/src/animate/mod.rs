//! Animaciones y transiciones: qué vale cada propiedad entre un estilo y otro.
//!
//! Aquí no hay relojes: el instante llega siempre como parámetro. Quien lleva la cuenta del tiempo tiene, por elemento,
//! - una [`Timeline`] por cada `animation-name`, que dice qué valores pasan por cada progreso, y su [`AnimationTiming`], que dice qué
//!   progreso corresponde a cada instante;
//! - unas [`Transitions`], que se actualizan cada vez que cambia el estilo.
//!
//! Lo que dan unas y otras es un [`AnimatedValues`], que entra en la cascada al volver a calcular el estilo del elemento: no se puede
//! aplicar encima sin más, porque una regla con `!important` manda más que una animación.

mod timeline;
mod timing;
mod transition;

pub use timeline::Timeline;
pub use timing::{AnimationMoment, AnimationPhase, AnimationTiming};
pub use transition::{Transition, Transitions};

use std::borrow::Cow;
use std::sync::Arc;

use faro_base::Size;

use crate::properties::{ComputedStyle, LonghandId, PropertyValue};
use crate::values::{
    AnimationComposition, Blend, ContentVisibility, Display, Matrix4, ToCss, Visibility, combined_matrix,
};
use crate::variables::RegisteredProperty;

/// Valores calculados que las animaciones, o las transiciones, imponen a un elemento en un momento dado.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct AnimatedValues {
    longhands: Vec<(LonghandId, PropertyValue)>,
    variables: Vec<(Arc<str>, Arc<str>)>,
    /// Lo que valdrían, con la letra el doble de grande, los que se miden en `em`; y cuánto mide la letra con la que valen lo que dice
    /// `longhands`.
    larger: Vec<(LonghandId, PropertyValue, f32)>,
    stirring: Stirring,
}

/// Lo que una animación le hace a un elemento por estar en marcha o a punto de empezar, valga lo que valga en ese instante: es como si lo que
/// cambia estuviera en `will-change` (Web Animations 1, «Side effects of animation»). Si dependiera del valor, lo que tiene alrededor cambiaría de
/// orden cada vez que pasa por el reposo.
///
/// Como en Chromium, solo cuentan `opacity`, los filtros, `clip-path` y lo que transforma: animar `mask-image` o `perspective` sin moverlas del
/// reposo no hace nada.
/// También se apilan aparte las cajas en línea que dicen transformarse, aunque no se transformen, y animar un filtro no basta para contener lo fijo.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Stirring(u8);

impl Stirring {
    /// Nada.
    pub const NONE: Stirring = Stirring(0);
    /// Es un contexto de apilamiento.
    pub const CONTEXT: Stirring = Stirring(1);
    /// Contiene lo fijo que lleve dentro, si es una caja que se pueda transformar.
    pub const CONTAINER: Stirring = Stirring(2);

    /// Lo que hace animar una propiedad física.
    fn of(id: LonghandId) -> Stirring {
        use LonghandId as Id;
        match id {
            Id::Opacity | Id::Filter | Id::BackdropFilter | Id::ClipPath => Stirring::CONTEXT,
            Id::Transform | Id::Translate | Id::Rotate | Id::Scale => Stirring::CONTEXT.and(Stirring::CONTAINER),
            _ => Stirring::NONE,
        }
    }

    /// Lo de los dos.
    #[must_use]
    pub const fn and(self, other: Stirring) -> Stirring {
        Stirring(self.0 | other.0)
    }

    /// Verdadero si hace alguna de esas cosas.
    pub const fn has(self, any: Stirring) -> bool {
        self.0 & any.0 != 0
    }
}

impl AnimatedValues {
    /// Ninguno.
    pub const fn new() -> AnimatedValues {
        AnimatedValues { longhands: Vec::new(), variables: Vec::new(), larger: Vec::new(), stirring: Stirring::NONE }
    }

    /// Verdadero si no hay ninguno, ni le hacen nada al elemento por estar en marcha.
    pub fn is_empty(&self) -> bool {
        self.longhands.is_empty() && self.variables.is_empty() && self.stirring == Stirring::NONE
    }

    /// Fija el valor de una propiedad física, que debe ser uno calculado: de [`ComputedStyle::value`] o de [`interpolate`].
    pub fn set(&mut self, id: LonghandId, value: PropertyValue) {
        self.larger.retain(|(own, ..)| *own != id);
        match self.longhands.iter_mut().find(|(own, _)| *own == id) {
            Some((_, old)) => *old = value,
            None => self.longhands.push((id, value)),
        }
    }

    /// Apunta lo que le hace al elemento una animación en marcha o a punto de empezar.
    pub fn stir(&mut self, stirring: Stirring) {
        self.stirring = self.stirring.and(stirring);
    }

    pub(crate) fn stirring(&self) -> Stirring {
        self.stirring
    }

    fn set_variable(&mut self, name: &Arc<str>, value: Arc<str>) {
        match self.variables.iter_mut().find(|(own, _)| own == name) {
            Some((_, old)) => *old = value,
            None => self.variables.push((name.clone(), value)),
        }
    }

    /// Verdadero si dice algo de una propiedad física o de una variable.
    pub fn sets(&self, name: &str) -> bool {
        self.longhands.iter().any(|(id, _)| id.name() == name) || self.variables.iter().any(|(own, _)| **own == *name)
    }

    /// Quita lo que también dicen otros.
    pub fn yield_to(&mut self, others: &AnimatedValues) {
        self.larger.retain(|(id, ..)| !others.longhands.iter().any(|(other, _)| other == id));
        self.longhands.retain(|(id, _)| !others.longhands.iter().any(|(other, _)| other == id));
        self.variables.retain(|(name, _)| !others.variables.iter().any(|(other, _)| other == name));
    }

    /// Añade lo que dicen otros. Lo que digan los dos, como ellos.
    pub fn join(&mut self, others: AnimatedValues) {
        others.longhands.into_iter().for_each(|(id, value)| self.set(id, value));
        others.variables.into_iter().for_each(|(name, value)| self.set_variable(&name, value));
        self.larger.extend(others.larger);
        self.stir(others.stirring);
    }

    /// La transformación de un elemento con esto impuesto, sin el origen. `base` es su estilo sin nada animado y a su tamaño natural, y `reference`, la
    /// caja de la que se sacan los porcentajes.
    pub fn matrix_over(&self, base: &ComputedStyle, reference: Size) -> Matrix4 {
        fn pick<'a, T: 'static>(values: &'a AnimatedValues, id: LonghandId, own: &'a T) -> &'a T {
            let found = values.longhands.iter().find(|(known, _)| *known == id);
            found.and_then(|(_, value)| value.get()).unwrap_or(own)
        }
        combined_matrix(
            pick(self, LonghandId::Translate, base.translate()),
            pick(self, LonghandId::Rotate, base.rotate()),
            pick(self, LonghandId::Scale, base.scale()),
            pick(self, LonghandId::Transform, base.transform()),
            reference,
        )
    }

    /// Lo opaco que es un elemento con esto impuesto.
    pub fn opacity_over(&self, base: &ComputedStyle) -> f32 {
        let found = self.longhands.iter().find(|(id, _)| *id == LonghandId::Opacity);
        found.and_then(|(_, value)| value.get()).copied().unwrap_or(*base.opacity())
    }

    /// Las propiedades que toca.
    pub fn longhands(&self) -> impl Iterator<Item = (LonghandId, &PropertyValue)> {
        self.longhands.iter().map(|(id, value)| (*id, value))
    }

    /// Lo que vale una propiedad en un elemento con ese tamaño de letra. Los `em` de un fotograma son los del elemento en ese instante, y otra
    /// animación puede estar cambiándole la letra a la vez (CSS Values 4 §6.1.1).
    pub(crate) fn at_font_size<'a>(
        &self,
        id: LonghandId,
        value: &'a PropertyValue,
        size: f32,
    ) -> Cow<'a, PropertyValue> {
        let larger = self.larger.iter().find(|(own, ..)| *own == id);
        let scaled = larger.filter(|(.., known)| *known != size).and_then(|(_, larger, known)| {
            // Todo lo que se mide en `em` crece en línea recta con la letra: con dos puntos se saben los demás.
            interpolate(id, value, larger, f64::from(size / known) - 1.0)
        });
        scaled.map_or(Cow::Borrowed(value), Cow::Owned)
    }

    pub(crate) fn variables(&self) -> impl Iterator<Item = (&Arc<str>, &Arc<str>)> {
        self.variables.iter().map(|(name, value)| (name, value))
    }

    pub(crate) fn has_variables(&self) -> bool {
        !self.variables.is_empty()
    }
}

/// Valor intermedio entre dos valores calculados de una propiedad física. `None` si no lo hay y solo se puede cambiar de golpe.
///
/// `t` puede salirse del intervalo de 0 a 1: hay curvas que se pasan de largo.
pub fn interpolate(id: LonghandId, from: &PropertyValue, to: &PropertyValue, t: f64) -> Option<PropertyValue> {
    blend(id, from, to, Blend::Between(t))
}

/// Mezcla dos valores calculados de una propiedad física. `None` si no se puede.
fn blend(id: LonghandId, from: &PropertyValue, to: &PropertyValue, blend: Blend) -> Option<PropertyValue> {
    use LonghandId as Id;
    match (id, blend) {
        (Id::Visibility, Blend::Between(t)) => between_visibilities(from, to, t),
        // Llevan números, pero ningún navegador los interpola: entre la primera línea de una rejilla y la última no hay nada.
        (Id::GridRowStart | Id::GridRowEnd | Id::GridColumnStart | Id::GridColumnEnd, _)
        | (Id::WebkitBoxFlex | Id::WebkitBoxOrdinalGroup | Id::HyphenateLimitChars | Id::OverflowClipMargin, _) => None,
        // Estas tienen término medio y no suma (SVG 2 §13.5.6).
        (Id::StrokeDasharray | Id::D, Blend::Add | Blend::Accumulate) => None,
        _ => id.animate(from, to, blend),
    }
}

/// Lo que aparece o desaparece se ve durante todo el camino.
fn between_visibilities(from: &PropertyValue, to: &PropertyValue, t: f64) -> Option<PropertyValue> {
    let (a, b) = (from.get::<Visibility>()?, to.get::<Visibility>()?);
    let is_seen = *a == Visibility::Visible || *b == Visibility::Visible;
    let is_over = t >= 1.0 || (t > 0.0 && *b == Visibility::Visible);
    is_seen.then(|| if is_over { to } else { from }.clone())
}

/// Valor cuando no hay intermedio: se cambia a la mitad, salvo lo que esconde el elemento, que espera al final.
fn step(id: LonghandId, from: &PropertyValue, to: &PropertyValue, t: f64) -> PropertyValue {
    let hidden = |value: &PropertyValue| match id {
        LonghandId::Display => value.get::<Display>().is_some_and(|display| display.is_none()),
        LonghandId::ContentVisibility => value.get::<ContentVisibility>() == Some(&ContentVisibility::Hidden),
        _ => false,
    };
    let at = match (hidden(from), hidden(to)) {
        (true, false) => f64::MIN_POSITIVE,
        (false, true) => 1.0,
        _ => 0.5,
    };
    if t < at { from.clone() } else { to.clone() }
}

/// Lo que se puede animar: una larga física o una variable.
#[derive(Debug, Clone, PartialEq)]
enum Animated {
    Longhand(LonghandId),
    /// Con su registro, si lo tiene. Sin él es un texto cualquiera y solo puede cambiar de golpe.
    Variable(Arc<str>, Option<RegisteredProperty>),
}

impl AnimatedValue {
    fn text(&self) -> String {
        match self {
            AnimatedValue::Longhand(value) => value.to_css_string(),
            AnimatedValue::Variable(text) => text.to_string(),
        }
    }
}

/// Valor calculado de algo que se anima.
#[derive(Debug, Clone, PartialEq)]
enum AnimatedValue {
    Longhand(PropertyValue),
    Variable(Arc<str>),
}

impl Animated {
    /// La larga, si se anima. No lo hacen las que gobiernan las propias animaciones, ni aquellas de las que depende cómo se leen las demás.
    fn longhand(id: LonghandId) -> Option<Animated> {
        use LonghandId as Id;
        let governs = (Id::AnimationName..=Id::TransitionBehavior).contains(&id);
        let is_fixed = matches!(
            id,
            Id::Direction
                | Id::UnicodeBidi
                | Id::WritingMode
                | Id::TextOrientation
                | Id::TextCombineUpright
                | Id::Contain
                | Id::ContainerType
                | Id::ContainerName
                | Id::InterpolateSize
                | Id::WillChange
        );
        (!governs && !is_fixed).then_some(Animated::Longhand(id))
    }

    fn stirring(&self) -> Stirring {
        match self {
            Animated::Longhand(id) => Stirring::of(*id),
            Animated::Variable(..) => Stirring::NONE,
        }
    }

    fn name(&self) -> &str {
        match self {
            Animated::Longhand(id) => id.name(),
            Animated::Variable(name, _) => name,
        }
    }

    /// Lo que vale en un estilo. `None` si es una variable sin valor.
    fn value_in(&self, style: &ComputedStyle) -> Option<AnimatedValue> {
        match self {
            Animated::Longhand(id) => Some(AnimatedValue::Longhand(style.value(*id))),
            Animated::Variable(name, _) => style.variables().get(name).map(|text| AnimatedValue::Variable(text.into())),
        }
    }

    /// Lo que ya le han puesto otras animaciones.
    fn value_among(&self, values: &AnimatedValues) -> Option<AnimatedValue> {
        match self {
            Animated::Longhand(id) => {
                let found = values.longhands.iter().find(|(own, _)| own == id);
                found.map(|(_, value)| AnimatedValue::Longhand(value.clone()))
            }
            Animated::Variable(name, _) => {
                let found = values.variables.iter().find(|(own, _)| own == name);
                found.map(|(_, text)| AnimatedValue::Variable(text.clone()))
            }
        }
    }

    /// Lo mismo, con la letra el doble de grande.
    fn larger_among(&self, values: &AnimatedValues) -> Option<AnimatedValue> {
        let Animated::Longhand(id) = self else { return None };
        let found = values.larger.iter().find(|(own, ..)| own == id);
        found.map(|(_, value, _)| AnimatedValue::Longhand(value.clone()))
    }

    fn store_larger(&self, value: AnimatedValue, size: f32, out: &mut AnimatedValues) {
        if let (Animated::Longhand(id), AnimatedValue::Longhand(value)) = (self, value) {
            out.larger.push((*id, value, size));
        }
    }

    /// Verdadero si vale lo mismo en los dos estilos.
    fn is_same(&self, a: &ComputedStyle, b: &ComputedStyle) -> bool {
        match self {
            Animated::Longhand(id) => a.same(b, *id),
            Animated::Variable(name, _) => a.variables().get(name) == b.variables().get(name),
        }
    }

    /// La mezcla de dos valores, si la hay.
    fn blend(&self, from: &AnimatedValue, to: &AnimatedValue, blend: Blend) -> Option<AnimatedValue> {
        match (self, from, to) {
            (Animated::Longhand(id), AnimatedValue::Longhand(from), AnimatedValue::Longhand(to)) => {
                self::blend(*id, from, to, blend).map(AnimatedValue::Longhand)
            }
            (Animated::Variable(_, Some(registered)), AnimatedValue::Variable(from), AnimatedValue::Variable(to)) => {
                registered.syntax.blend(from, to, blend).map(|text| AnimatedValue::Variable(text.into()))
            }
            _ => None,
        }
    }

    /// Valor intermedio, o uno de los dos si no lo hay.
    fn between(&self, from: &AnimatedValue, to: &AnimatedValue, t: f64) -> AnimatedValue {
        self.blend(from, to, Blend::Between(t)).unwrap_or_else(|| match (self, from, to) {
            (Animated::Longhand(id), AnimatedValue::Longhand(from), AnimatedValue::Longhand(to)) => {
                AnimatedValue::Longhand(step(*id, from, to, t))
            }
            _ => if t < 0.5 { from } else { to }.clone(),
        })
    }

    /// Lo que resulta de animar con `value` algo que ya valía `under`. Si no se pueden sumar, `value` a secas.
    fn compose(
        &self,
        under: &AnimatedValue,
        value: &AnimatedValue,
        composition: AnimationComposition,
    ) -> AnimatedValue {
        let blend = match composition {
            AnimationComposition::Replace => return value.clone(),
            AnimationComposition::Add => Blend::Add,
            AnimationComposition::Accumulate => Blend::Accumulate,
        };
        self.blend(under, value, blend).unwrap_or_else(|| value.clone())
    }

    fn store(&self, value: AnimatedValue, out: &mut AnimatedValues) {
        match (self, value) {
            (Animated::Longhand(id), AnimatedValue::Longhand(value)) => out.set(*id, value),
            (Animated::Variable(name, _), AnimatedValue::Variable(text)) => out.set_variable(name, text),
            _ => unreachable!("cada clase de propiedad guarda su clase de valor"),
        }
    }
}
