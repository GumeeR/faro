//! Tipos de valor: cómo se escriben, cómo se calculan y cómo se animan.
//!
//! Cada tipo compuesto existe en dos etapas con la misma forma: lo que pone la hoja de estilos (`2em`, `red`,
//! `calc(1px + 1vw)`) y lo que ve el resto del navegador (`32px`, un color, una suma de píxeles y porcentaje). La etapa por
//! defecto es la calculada, [`Computed`]: fuera de esta crate, `Shadow` a secas es una sombra con sus medidas en píxeles.

mod align;
pub(crate) mod anchor;
mod animation;
mod background;
mod border;
pub(crate) mod calc;
mod color;
mod content;
mod display;
mod easing;
mod effects;
mod font;
mod font_features;
mod generic;
mod gradient;
mod grid;
mod ident;
mod image;
pub(crate) mod macros;
mod matrix;
pub(crate) mod measures;
pub(crate) mod numeric;
mod path_data;
mod position;
mod shape;
mod shape_commands;
mod shape_properties;
mod size;
mod svg;
mod text;
mod text_decoration;
mod transform;
mod ui;
pub(crate) mod units;
mod url;
mod writer;

pub use align::*;
pub use anchor::{
    AnchorMeasure, AnchorNames, AnchorPart, AnchorQuery, AnchorScope, AnchorSide, AreaAxis, AreaSpan, AreaWord,
    DashedIdent, PositionAnchor, PositionArea, PositionTryOrder, PositionVisibility, TryFallback, TryFallbacks,
    TryTactic,
};
pub(crate) use anchor::{InsetLength, MarginLength};
pub use animation::*;
pub use background::*;
pub use border::*;
pub use color::{AbsoluteColor, Color, ColorSpace, DeferredColor, parse_absolute_color, parse_legacy_color};
pub use content::*;
pub use display::*;
pub use easing::*;
pub use effects::*;
pub use font::*;
pub use font_features::*;
pub use generic::*;
pub use gradient::*;
pub use grid::*;
pub use ident::CustomIdent;
pub use image::*;
pub use matrix::*;
pub use measures::{AngleOrPercentage, Degrees, Dppx, LengthMath, LengthOrPercentage, Percent100, Px, Seconds};
pub use path_data::*;
pub use position::*;
pub use shape::*;
pub use shape_commands::*;
pub use shape_properties::*;
pub use size::*;
pub use svg::*;
pub use text::*;
pub use text_decoration::*;
pub use transform::*;
pub use ui::*;
pub use url::*;
pub use writer::{CssWriter, ToCss, serialize_identifier, serialize_string};
pub(crate) use writer::{Identifier, Quoted};

pub(crate) use color::{SpecifiedColor, SystemColor, TextColor};

use std::fmt::Debug;
use std::sync::Arc;

use crate::context::{ComputeContext, ParseContext};
use crate::syntax::Parser;

/// Lo que se puede leer de una hoja de estilos.
pub(crate) trait Parse: Sized {
    /// Lee el valor y avanza. `None` si no encaja; entonces no importa dónde se quede el cursor.
    fn parse(p: &mut Parser<'_>, cx: &ParseContext) -> Option<Self>;
}

/// Paso de lo escrito a lo calculado.
pub(crate) trait ToComputed {
    type Computed;
    fn to_computed(&self, cx: &ComputeContext<'_>) -> Self::Computed;

    /// El valor calculado más cercano de los que podrían salir de una hoja. Una animación que se pasa de largo llega a opacidades de
    /// 1,5 o a rellenos negativos, y se recortan al entrar en el estilo.
    fn limit(value: Self::Computed, _: &ComputeContext<'_>) -> Self::Computed {
        value
    }
}

/// Qué se hace con dos valores al animar.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) enum Blend {
    /// Ir de uno a otro: 0 es el primero y 1, el segundo. Hay curvas que se pasan de largo.
    Between(f64),
    /// Poner el segundo encima del primero, como `animation-composition: add`: las listas van una detrás de otra.
    Add,
    /// Sumarlos, como `accumulate`: las listas, pieza a pieza.
    Accumulate,
}

impl Blend {
    /// Cuánto cuenta cada uno cuando son números.
    pub fn weights(self) -> (f64, f64) {
        match self {
            Blend::Between(t) => (1.0 - t, t),
            Blend::Add | Blend::Accumulate => (1.0, 1.0),
        }
    }

    /// Mezcla dos cantidades de las que `neutral` es la que no hace nada. Lo que se acumula es lo que se aparta de ella cada una: el doble y
    /// el doble hacen el triple.
    pub fn amounts(self, from: f32, to: f32, neutral: f32) -> f32 {
        let (own, other) = self.weights();
        let repeated = if self == Blend::Accumulate { neutral } else { 0.0 };
        measures::to_f32(f64::from(from) * own + f64::from(to) * other - f64::from(repeated))
    }
}

/// Valores calculados que se pueden mezclar.
pub(crate) trait Animate: Sized {
    /// Este valor con otro. `None` si no hay término medio y el cambio es de golpe, o si no tiene sentido sumarlos y el segundo sustituye
    /// al primero.
    fn animate(&self, to: &Self, blend: Blend) -> Option<Self>;

    /// El valor que no cambia nada, si equivale a la palabra clave `none` al animar.
    fn neutral() -> Option<Self> {
        None
    }
}

/// Valores calculados que crecen con `zoom`. Crece todo lo que mide algo; los números, los porcentajes y los colores se quedan igual.
pub(crate) trait Magnify {
    /// Multiplica las longitudes que tenga.
    fn magnify(&mut self, _factor: f32) {}
}

/// Etapa de un valor: qué tipo tienen sus piezas elementales.
pub trait Stage: Debug + Clone + Copy + PartialEq + 'static {
    /// Longitud.
    type Length: Value;
    /// Longitud o porcentaje.
    type LengthPercentage: Value;
    /// Número.
    type Number: Value;
    /// Número, o porcentaje que equivale a uno.
    type Ratio: Value;
    /// Entero.
    type Integer: Value;
    /// Ángulo.
    type Angle: Value;
    /// Tiempo.
    type Time: Value;
    /// Porcentaje.
    type Percentage: Value;
    /// Color.
    type Color: Value;
    /// Dirección de un recurso.
    type Url: Value;
    /// Densidad de una imagen.
    type Resolution: Value;
    /// Punto de una caja.
    type Position: Value;
    /// Ángulo, o porcentaje de una vuelta.
    type AnglePercentage: Value;
}

/// Lo que se pide a cualquier pieza de un valor.
pub trait Value: Debug + Clone + PartialEq + ToCss + Send + Sync + 'static {}
impl<T: Debug + Clone + PartialEq + ToCss + Send + Sync + 'static> Value for T {}

/// Etapa de lo escrito en la hoja. Fuera de la crate no se ve: solo sirve para analizar, serializar y calcular.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) enum Specified {}

/// Etapa de lo calculado.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Computed {}

impl Stage for Computed {
    type Length = Px;
    type LengthPercentage = LengthOrPercentage;
    type Number = f32;
    type Ratio = f32;
    type Integer = i32;
    type Angle = Degrees;
    type Time = Seconds;
    type Percentage = Percent100;
    type Color = Color;
    type Url = Url;
    type Resolution = Dppx;
    type Position = Position;
    type AnglePercentage = AngleOrPercentage;
}

impl Stage for Specified {
    type Length = numeric::Length;
    type LengthPercentage = numeric::LengthPercentage;
    type Number = numeric::Number;
    type Ratio = numeric::NumberOrPercentage;
    type Integer = numeric::Integer;
    type Angle = numeric::AngleOrZero;
    type Time = numeric::Time;
    type Percentage = numeric::Percentage;
    type Color = SpecifiedColor;
    type Url = url::SpecifiedUrl;
    type Resolution = numeric::Resolution;
    type Position = position::SpecifiedPosition;
    type AnglePercentage = numeric::AnglePercentage;
}

macros::plain! { bool, Arc<str> }

impl<T: ToComputed> ToComputed for Vec<T> {
    type Computed = Vec<T::Computed>;
    fn to_computed(&self, cx: &ComputeContext<'_>) -> Self::Computed {
        self.iter().map(|v| v.to_computed(cx)).collect()
    }

    fn limit(value: Self::Computed, cx: &ComputeContext<'_>) -> Self::Computed {
        value.into_iter().map(|v| T::limit(v, cx)).collect()
    }
}

impl<T: ToComputed> ToComputed for Option<T> {
    type Computed = Option<T::Computed>;
    fn to_computed(&self, cx: &ComputeContext<'_>) -> Self::Computed {
        self.as_ref().map(|v| v.to_computed(cx))
    }

    fn limit(value: Self::Computed, cx: &ComputeContext<'_>) -> Self::Computed {
        value.map(|v| T::limit(v, cx))
    }
}

impl<T: ToComputed> ToComputed for Box<T> {
    type Computed = Box<T::Computed>;
    fn to_computed(&self, cx: &ComputeContext<'_>) -> Self::Computed {
        Box::new((**self).to_computed(cx))
    }
}

impl<T: ToComputed, const N: usize> ToComputed for [T; N] {
    type Computed = [T::Computed; N];
    fn to_computed(&self, cx: &ComputeContext<'_>) -> Self::Computed {
        self.each_ref().map(|v| v.to_computed(cx))
    }

    fn limit(value: Self::Computed, cx: &ComputeContext<'_>) -> Self::Computed {
        value.map(|v| T::limit(v, cx))
    }
}

impl<T: Magnify> Magnify for Option<T> {
    fn magnify(&mut self, factor: f32) {
        self.iter_mut().for_each(|value| value.magnify(factor));
    }
}

impl<T: Magnify> Magnify for Box<T> {
    fn magnify(&mut self, factor: f32) {
        (**self).magnify(factor);
    }
}

impl<T: Magnify> Magnify for Vec<T> {
    fn magnify(&mut self, factor: f32) {
        self.iter_mut().for_each(|value| value.magnify(factor));
    }
}

impl<T: Magnify, const N: usize> Magnify for [T; N] {
    fn magnify(&mut self, factor: f32) {
        self.iter_mut().for_each(|value| value.magnify(factor));
    }
}

impl<T: Animate> Animate for Option<T> {
    fn animate(&self, to: &Self, blend: Blend) -> Option<Self> {
        match (self, to) {
            (Some(a), Some(b)) => a.animate(b, blend).map(Some),
            (None, None) => Some(None),
            _ => None,
        }
    }
}

impl<T: Animate> Animate for Box<T> {
    fn animate(&self, to: &Self, blend: Blend) -> Option<Self> {
        (**self).animate(to, blend).map(Box::new)
    }
}

impl<T: Animate> Animate for Vec<T> {
    /// Pareja a pareja, si hay los mismos en ambos lados.
    fn animate(&self, to: &Self, blend: Blend) -> Option<Self> {
        if self.len() != to.len() {
            return None;
        }
        self.iter().zip(to).map(|(a, b)| a.animate(b, blend)).collect()
    }
}

impl<T: Animate, const N: usize> Animate for [T; N] {
    fn animate(&self, to: &Self, blend: Blend) -> Option<Self> {
        let items: Option<Vec<T>> = self.iter().zip(to).map(|(a, b)| a.animate(b, blend)).collect();
        items?.try_into().ok()
    }
}
