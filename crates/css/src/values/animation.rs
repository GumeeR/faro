//! Animaciones y transiciones: nombres, repeticiones y propiedades.

use super::generic::NonNegative;
use super::ident::{CustomIdent, is_global_word};
use super::macros::{keywords, plain, plain_animation};
use super::numeric::{Number, Time};
use super::{CssWriter, Parse, Seconds, ToComputed, ToCss};
use crate::context::{ComputeContext, ParseContext};
use crate::syntax::Parser;

keywords! {
    /// `animation-direction`.
    pub enum AnimationDirection {
        Normal = "normal",
        Reverse = "reverse",
        Alternate = "alternate",
        AlternateReverse = "alternate-reverse",
    }
}

keywords! {
    /// `animation-fill-mode`.
    pub enum AnimationFillMode { None = "none", Forwards = "forwards", Backwards = "backwards", Both = "both" }
}

keywords! {
    /// `animation-play-state`.
    pub enum AnimationPlayState { Running = "running", Paused = "paused" }
}

keywords! {
    /// `animation-composition`.
    pub enum AnimationComposition { Replace = "replace", Add = "add", Accumulate = "accumulate" }
}

keywords! {
    /// `transition-behavior`.
    pub enum TransitionBehavior { Normal = "normal", AllowDiscrete = "allow-discrete" }
}

/// Valor de `animation-name`: el de una regla `@keyframes`, o `None`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AnimationName(pub Option<CustomIdent>);

impl Parse for AnimationName {
    fn parse(p: &mut Parser<'_>, _: &ParseContext) -> Option<Self> {
        if p.keyword("none") {
            return Some(AnimationName(None));
        }
        if let Some(name) = p.string() {
            return (!name.is_empty()).then(|| AnimationName(Some(CustomIdent(name.into()))));
        }
        CustomIdent::parse_except(p, &["none"]).map(|name| AnimationName(Some(name)))
    }
}

impl ToCss for AnimationName {
    fn to_css(&self, w: &mut CssWriter) {
        match &self.0 {
            None => w.raw("none"),
            Some(name) => write_keyframes_name(w, name),
        }
    }
}

/// Nombre de una animación: como identificador si se puede y, si no, como cadena.
pub(crate) fn write_keyframes_name(w: &mut CssWriter, name: &CustomIdent) {
    if is_global_word(&name.0) || name.0.eq_ignore_ascii_case("none") {
        w.string(&name.0);
    } else {
        name.to_css(w);
    }
}

plain! { AnimationName }

/// `animation-iteration-count` como se escribió.
#[derive(Debug, Clone, PartialEq)]
pub(crate) struct SpecifiedIterationCount(Option<Number>);

/// Valor de `animation-iteration-count`: cuántas veces se repite.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct IterationCount(pub f32);

impl SpecifiedIterationCount {
    pub fn once() -> Self {
        SpecifiedIterationCount(Some(Number::literal(1.0)))
    }
}

impl Parse for SpecifiedIterationCount {
    fn parse(p: &mut Parser<'_>, cx: &ParseContext) -> Option<Self> {
        if p.keyword("infinite") {
            return Some(SpecifiedIterationCount(None));
        }
        NonNegative::<Number>::parse(p, cx).map(|v| SpecifiedIterationCount(Some(v.0)))
    }
}

impl ToCss for SpecifiedIterationCount {
    fn to_css(&self, w: &mut CssWriter) {
        match &self.0 {
            None => w.raw("infinite"),
            Some(count) => count.to_css(w),
        }
    }
}

impl ToCss for IterationCount {
    fn to_css(&self, w: &mut CssWriter) {
        if self.0 == f32::INFINITY { w.raw("infinite") } else { self.0.to_css(w) }
    }
}

impl ToComputed for SpecifiedIterationCount {
    type Computed = IterationCount;
    fn to_computed(&self, cx: &ComputeContext<'_>) -> IterationCount {
        IterationCount(self.0.as_ref().map_or(f32::INFINITY, |count| count.to_computed(cx)))
    }
}

plain_animation! { IterationCount }

/// `animation-duration` como se escribió. `auto` solo tiene efecto con las líneas de tiempo del desplazamiento; con el reloj es
/// cero.
#[derive(Debug, Clone, PartialEq)]
pub(crate) struct AnimationDuration(pub Option<Time>);

impl Parse for AnimationDuration {
    fn parse(p: &mut Parser<'_>, cx: &ParseContext) -> Option<Self> {
        if p.keyword("auto") {
            return Some(AnimationDuration(None));
        }
        NonNegative::<Time>::parse(p, cx).map(|v| AnimationDuration(Some(v.0)))
    }
}

impl ToCss for AnimationDuration {
    fn to_css(&self, w: &mut CssWriter) {
        match &self.0 {
            None => w.raw("auto"),
            Some(time) => time.to_css(w),
        }
    }
}

impl ToComputed for AnimationDuration {
    type Computed = Seconds;
    fn to_computed(&self, cx: &ComputeContext<'_>) -> Seconds {
        self.0.as_ref().map_or(Seconds(0.0), |time| time.to_computed(cx))
    }
}

/// Elemento de `transition-property`: el nombre de una propiedad, que puede no existir, o `all`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TransitionProperty(CustomIdent);

impl TransitionProperty {
    /// `all`.
    pub(crate) fn all() -> TransitionProperty {
        TransitionProperty(CustomIdent("all".into()))
    }

    /// Nombre de la propiedad, en minúsculas salvo que sea una variable.
    pub fn name(&self) -> &str {
        &self.0.0
    }

    /// Verdadero si es `all`.
    pub fn is_all(&self) -> bool {
        self.name() == "all"
    }

    /// Verdadero si es `none`.
    pub fn is_none(&self) -> bool {
        self.name() == "none"
    }
}

impl Parse for TransitionProperty {
    fn parse(p: &mut Parser<'_>, _: &ParseContext) -> Option<Self> {
        let name = CustomIdent::parse_except(p, &[])?;
        if name.0.starts_with("--") {
            return Some(TransitionProperty(name));
        }
        let lower = name.0.to_ascii_lowercase();
        // Los nombres conocidos se leen sin distinguir mayúsculas; de los demás se respeta lo escrito.
        let known = lower == "all" || lower == "none" || crate::properties::is_property_name(&lower);
        Some(TransitionProperty(if known { CustomIdent(lower.into()) } else { name }))
    }
}

impl ToCss for TransitionProperty {
    fn to_css(&self, w: &mut CssWriter) {
        self.0.to_css(w);
    }
}

plain! { TransitionProperty }

/// Lista de `transition-property`: `none` solo vale si está solo.
#[derive(Debug, Clone, PartialEq)]
pub(crate) struct TransitionProperties(pub super::Layers<TransitionProperty>);

impl Parse for TransitionProperties {
    fn parse(p: &mut Parser<'_>, cx: &ParseContext) -> Option<Self> {
        let list = super::Layers::<TransitionProperty>::parse(p, cx)?;
        (list.len() == 1 || !list.iter().any(TransitionProperty::is_none)).then_some(TransitionProperties(list))
    }
}

impl ToCss for TransitionProperties {
    fn to_css(&self, w: &mut CssWriter) {
        self.0.to_css(w);
    }
}

impl ToComputed for TransitionProperties {
    type Computed = super::Layers<TransitionProperty>;
    fn to_computed(&self, _: &ComputeContext<'_>) -> Self::Computed {
        self.0.clone()
    }
}
