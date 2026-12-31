//! Envoltorios que se repiten en decenas de propiedades: `auto | …`, `none | …`, listas, parejas e intervalos.

use std::fmt::Debug;
use std::ops::Deref;
use std::sync::Arc;

use super::measures::Bounded;
use super::numeric::{Integer, Range, Ranged};
use super::{Animate, Blend, CssWriter, Magnify, Parse, ToComputed, ToCss};
use crate::context::{ComputeContext, ParseContext};
use crate::syntax::Parser;

macro_rules! keyword_or {
    ($($(#[$doc:meta])* $Name:ident, $Keyword:ident, $text:literal;)+) => {
        $(
            $(#[$doc])*
            #[derive(Debug, Clone, Copy, PartialEq)]
            pub enum $Name<T> {
                #[doc = concat!("`", $text, "`")]
                $Keyword,
                /// Cualquier otro valor.
                Value(T),
            }

            impl<T> $Name<T> {
                #[doc = concat!("El valor, si no es `", $text, "`.")]
                pub fn value(&self) -> Option<&T> {
                    if let $Name::Value(value) = self { Some(value) } else { None }
                }

                #[doc = concat!("Verdadero si es `", $text, "`.")]
                pub fn is_keyword(&self) -> bool {
                    matches!(self, $Name::$Keyword)
                }
            }

            impl<T: Parse> Parse for $Name<T> {
                fn parse(p: &mut Parser<'_>, cx: &ParseContext) -> Option<Self> {
                    if p.keyword($text) { Some($Name::$Keyword) } else { T::parse(p, cx).map($Name::Value) }
                }
            }

            impl<T: ToCss> ToCss for $Name<T> {
                fn to_css(&self, w: &mut CssWriter) {
                    match self {
                        $Name::$Keyword => w.raw($text),
                        $Name::Value(value) => value.to_css(w),
                    }
                }
            }

            impl<T: ToComputed> ToComputed for $Name<T> {
                type Computed = $Name<T::Computed>;
                fn to_computed(&self, cx: &ComputeContext<'_>) -> Self::Computed {
                    match self {
                        $Name::$Keyword => $Name::$Keyword,
                        $Name::Value(value) => $Name::Value(value.to_computed(cx)),
                    }
                }

                fn limit(value: Self::Computed, cx: &ComputeContext<'_>) -> Self::Computed {
                    match value {
                        $Name::$Keyword => $Name::$Keyword,
                        $Name::Value(value) => $Name::Value(T::limit(value, cx)),
                    }
                }
            }

            impl<T: Magnify> Magnify for $Name<T> {
                fn magnify(&mut self, factor: f32) {
                    if let $Name::Value(value) = self {
                        value.magnify(factor);
                    }
                }
            }

            impl<T: Animate> Animate for $Name<T> {
                fn animate(&self, to: &Self, blend: Blend) -> Option<Self> {
                    match (self, to) {
                        ($Name::$Keyword, $Name::$Keyword) => Some($Name::$Keyword),
                        ($Name::Value(a), $Name::Value(b)) => a.animate(b, blend).map($Name::Value),
                        ($Name::Value(a), $Name::$Keyword) => a.animate(&T::neutral()?, blend).map($Name::Value),
                        ($Name::$Keyword, $Name::Value(b)) => T::neutral()?.animate(b, blend).map($Name::Value),
                    }
                }
            }
        )+
    };
}

keyword_or! {
    /// `auto` u otro valor.
    AutoOr, Auto, "auto";
    /// `none` u otro valor.
    NoneOr, None, "none";
    /// `normal` u otro valor.
    NormalOr, Normal, "normal";
}

macro_rules! ranged_wrapper {
    ($($(#[$doc:meta])* $Name:ident $range:ident;)+) => {
        $(
            $(#[$doc])*
            #[derive(Debug, Clone, PartialEq)]
            pub(crate) struct $Name<T>(pub T);

            impl<T: Ranged> Parse for $Name<T> {
                fn parse(p: &mut Parser<'_>, cx: &ParseContext) -> Option<Self> {
                    T::parse_ranged(p, cx, Range::$range).map($Name)
                }
            }

            impl<T: ToCss> ToCss for $Name<T> {
                fn to_css(&self, w: &mut CssWriter) {
                    self.0.to_css(w);
                }
            }

            impl<T: ToComputed<Computed: Bounded>> ToComputed for $Name<T> {
                type Computed = T::Computed;
                fn to_computed(&self, cx: &ComputeContext<'_>) -> T::Computed {
                    self.0.to_computed(cx)
                }

                fn limit(value: T::Computed, _: &ComputeContext<'_>) -> T::Computed {
                    value.bounded(Range::$range)
                }
            }
        )+
    };
}

ranged_wrapper! {
    /// Número que no puede ser negativo.
    NonNegative NON_NEGATIVE;
    /// Número que vale uno o más.
    AtLeastOne AT_LEAST_ONE;
}

/// Cuántas columnas o líneas: al menos una y, una vez calculado, no más de `MAX`. Chromium las guarda en enteros pequeños, y a quien
/// maqueta le ahorra pensar en dos mil millones de columnas.
#[derive(Debug, Clone, PartialEq)]
pub(crate) struct Amount<const MAX: i32>(AtLeastOne<Integer>);

impl<const MAX: i32> Parse for Amount<MAX> {
    fn parse(p: &mut Parser<'_>, cx: &ParseContext) -> Option<Self> {
        AtLeastOne::parse(p, cx).map(Amount)
    }
}

impl<const MAX: i32> ToCss for Amount<MAX> {
    fn to_css(&self, w: &mut CssWriter) {
        self.0.to_css(w);
    }
}

impl<const MAX: i32> ToComputed for Amount<MAX> {
    type Computed = i32;
    fn to_computed(&self, cx: &ComputeContext<'_>) -> i32 {
        self.0.to_computed(cx).min(MAX)
    }

    fn limit(value: i32, _: &ComputeContext<'_>) -> i32 {
        value.clamp(1, MAX)
    }
}

/// Uno o dos valores; si se escribe uno, vale para los dos.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Pair<T> {
    /// El primero: casi siempre, el horizontal.
    pub first: T,
    /// El segundo: casi siempre, el vertical.
    pub second: T,
}

impl<T: Clone> Pair<T> {
    /// El mismo valor dos veces.
    pub fn both(value: T) -> Pair<T> {
        Pair { first: value.clone(), second: value }
    }
}

impl<T: Parse + Clone> Parse for Pair<T> {
    fn parse(p: &mut Parser<'_>, cx: &ParseContext) -> Option<Self> {
        let first = T::parse(p, cx)?;
        let second = p.attempt(|p| T::parse(p, cx)).unwrap_or_else(|| first.clone());
        Some(Pair { first, second })
    }
}

impl<T: ToCss + PartialEq> ToCss for Pair<T> {
    fn to_css(&self, w: &mut CssWriter) {
        self.first.to_css(w);
        if self.first != self.second {
            w.char(' ');
            self.second.to_css(w);
        }
    }
}

impl<T: ToComputed> ToComputed for Pair<T> {
    type Computed = Pair<T::Computed>;
    fn to_computed(&self, cx: &ComputeContext<'_>) -> Self::Computed {
        Pair { first: self.first.to_computed(cx), second: self.second.to_computed(cx) }
    }

    fn limit(value: Self::Computed, cx: &ComputeContext<'_>) -> Self::Computed {
        Pair { first: T::limit(value.first, cx), second: T::limit(value.second, cx) }
    }
}

impl<T: Magnify> Magnify for Pair<T> {
    fn magnify(&mut self, factor: f32) {
        self.first.magnify(factor);
        self.second.magnify(factor);
    }
}

impl<T: Animate> Animate for Pair<T> {
    fn animate(&self, to: &Self, blend: Blend) -> Option<Self> {
        Some(Pair { first: self.first.animate(&to.first, blend)?, second: self.second.animate(&to.second, blend)? })
    }
}

/// Lista separada por comas con un elemento por capa de fondo, por animación, por transición…
#[derive(Debug, Clone, PartialEq)]
pub struct Layers<T>(Arc<[T]>);

impl<T> Layers<T> {
    /// Lista de un solo elemento.
    pub fn one(value: T) -> Layers<T> {
        Layers(Arc::new([value]))
    }

    /// Verdadero si la lista tiene justo un elemento igual a este.
    pub fn is_only(&self, value: &T) -> bool
    where
        T: PartialEq,
    {
        matches!(&self.0[..], [only] if only == value)
    }

    /// El valor de la capa `i`. Las listas cortas se repiten: con tres imágenes y dos posiciones, la tercera usa la primera.
    pub fn cycled(&self, i: usize) -> &T {
        &self.0[i % self.0.len()]
    }
}

/// Las listas de capas nunca están vacías; una lista vacía de verdad no se puede construir desde fuera.
impl<T> From<Vec<T>> for Layers<T> {
    fn from(items: Vec<T>) -> Layers<T> {
        debug_assert!(!items.is_empty(), "una lista de capas tiene al menos una");
        Layers(items.into())
    }
}

impl<T> Deref for Layers<T> {
    type Target = [T];
    fn deref(&self) -> &[T] {
        &self.0
    }
}

impl<T: Parse> Parse for Layers<T> {
    fn parse(p: &mut Parser<'_>, cx: &ParseContext) -> Option<Self> {
        p.comma_list(|p| T::parse(p, cx)).map(Layers::from)
    }
}

impl<T: ToCss> ToCss for Layers<T> {
    fn to_css(&self, w: &mut CssWriter) {
        w.list(self.iter(), ", ");
    }
}

impl<T: ToComputed<Computed: Clone>> ToComputed for Layers<T> {
    type Computed = Layers<T::Computed>;
    fn to_computed(&self, cx: &ComputeContext<'_>) -> Self::Computed {
        Layers(self.iter().map(|v| v.to_computed(cx)).collect())
    }

    fn limit(value: Self::Computed, cx: &ComputeContext<'_>) -> Self::Computed {
        Layers(value.0.iter().map(|v| T::limit(v.clone(), cx)).collect())
    }
}

impl<T: Magnify + Clone> Magnify for Layers<T> {
    fn magnify(&mut self, factor: f32) {
        Arc::make_mut(&mut self.0).iter_mut().for_each(|value| value.magnify(factor));
    }
}

/// Capas que se atreve a repetir al interpolar listas de distinta longitud.
const MAX_ANIMATED_LAYERS: usize = 1000;

impl<T: Animate> Animate for Layers<T> {
    /// Las dos listas se repiten hasta el mínimo común múltiplo de sus longitudes.
    fn animate(&self, to: &Self, blend: Blend) -> Option<Self> {
        let gcd = {
            let (mut a, mut b) = (self.len(), to.len());
            while b != 0 {
                (a, b) = (b, a % b);
            }
            a
        };
        let length = self.len() / gcd * to.len();
        if length > MAX_ANIMATED_LAYERS {
            return None;
        }
        (0..length).map(|i| self.cycled(i).animate(to.cycled(i), blend)).collect::<Option<Vec<T>>>().map(Layers::from)
    }
}

/// Lista que puede estar vacía, y entonces se escribe `none`. `COMMAS` dice si los elementos van separados por comas (sombras)
/// o por espacios (transformaciones, filtros).
#[derive(Debug, Clone, PartialEq)]
pub struct NoneOrList<T, const COMMAS: bool>(Arc<[T]>);

impl<T, const COMMAS: bool> NoneOrList<T, COMMAS> {
    /// `none`.
    pub fn none() -> Self {
        NoneOrList(Arc::new([]))
    }
}

impl<T: Magnify + Clone, const COMMAS: bool> Magnify for NoneOrList<T, COMMAS> {
    fn magnify(&mut self, factor: f32) {
        Arc::make_mut(&mut self.0).iter_mut().for_each(|value| value.magnify(factor));
    }
}

impl<T, const COMMAS: bool> From<Vec<T>> for NoneOrList<T, COMMAS> {
    fn from(items: Vec<T>) -> Self {
        NoneOrList(items.into())
    }
}

impl<T, const COMMAS: bool> Deref for NoneOrList<T, COMMAS> {
    type Target = [T];
    fn deref(&self) -> &[T] {
        &self.0
    }
}

impl<T: Parse, const COMMAS: bool> Parse for NoneOrList<T, COMMAS> {
    fn parse(p: &mut Parser<'_>, cx: &ParseContext) -> Option<Self> {
        if p.keyword("none") {
            return Some(Self::none());
        }
        let items = if COMMAS { p.comma_list(|p| T::parse(p, cx)) } else { p.sequence(|p| T::parse(p, cx)) };
        items.map(Self::from)
    }
}

impl<T: ToCss, const COMMAS: bool> ToCss for NoneOrList<T, COMMAS> {
    fn to_css(&self, w: &mut CssWriter) {
        if self.is_empty() {
            return w.raw("none");
        }
        w.list(self.iter(), if COMMAS { ", " } else { " " });
    }
}

impl<T: ToComputed, const COMMAS: bool> ToComputed for NoneOrList<T, COMMAS> {
    type Computed = NoneOrList<T::Computed, COMMAS>;
    fn to_computed(&self, cx: &ComputeContext<'_>) -> Self::Computed {
        NoneOrList(self.iter().map(|v| v.to_computed(cx)).collect())
    }
}

/// Palabras clave que se admiten por compatibilidad: se serializan como se escribieron, pero significan otra.
pub(crate) trait LegacyKeywords: Sized + Copy + 'static {
    /// Lo que se escribe y lo que significa.
    const LEGACY: &'static [(&'static str, Self)];
}

/// Valor que puede haberse escrito con una de sus palabras antiguas.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) enum Legacy<T> {
    Current(T),
    Old(&'static str, T),
}

impl<T: LegacyKeywords + Parse> Parse for Legacy<T> {
    fn parse(p: &mut Parser<'_>, cx: &ParseContext) -> Option<Self> {
        for (word, value) in T::LEGACY {
            if p.keyword(word) {
                return Some(Legacy::Old(word, *value));
            }
        }
        T::parse(p, cx).map(Legacy::Current)
    }
}

impl<T: ToCss> ToCss for Legacy<T> {
    fn to_css(&self, w: &mut CssWriter) {
        match self {
            Legacy::Current(value) => value.to_css(w),
            Legacy::Old(word, _) => w.raw(word),
        }
    }
}

impl<T: Copy> Legacy<T> {
    /// Lo que significa.
    pub fn get(&self) -> T {
        match self {
            Legacy::Current(value) | Legacy::Old(_, value) => *value,
        }
    }

    /// La misma palabra para una propiedad en la que significa otra cosa.
    pub fn map<U>(self, f: impl FnOnce(T) -> U) -> Legacy<U> {
        match self {
            Legacy::Current(value) => Legacy::Current(f(value)),
            Legacy::Old(word, value) => Legacy::Old(word, f(value)),
        }
    }
}

impl<T: Copy> ToComputed for Legacy<T> {
    type Computed = T;
    fn to_computed(&self, _: &ComputeContext<'_>) -> T {
        self.get()
    }
}
