//! Sombras y filtros (CSS Backgrounds 3 §4 y Filter Effects 1).

use super::generic::{NonNegative, NoneOrList};
use super::macros::keywords;
use super::numeric::{AngleOrZero, Length, NumberOrPercentage, Range};
use super::url::{SpecifiedUrl, Url};
use super::{Animate, Blend, Color, CssWriter, Degrees, Magnify, Parse, Px, SpecifiedColor, ToComputed, ToCss};
use crate::context::{ComputeContext, ParseContext};
use crate::syntax::Parser;

/// Una sombra de caja o de texto.
#[derive(Debug, Clone, PartialEq)]
pub struct Shadow {
    /// Color; el de la letra si no se dijo.
    pub color: Color,
    /// Desplazamiento a la derecha.
    pub x: Px,
    /// Desplazamiento hacia abajo.
    pub y: Px,
    /// Radio del difuminado.
    pub blur: Px,
    /// Cuánto crece antes de difuminarse. Siempre cero en las de texto.
    pub spread: Px,
    /// Cae hacia dentro de la caja.
    pub inset: bool,
}

impl Magnify for Shadow {
    fn magnify(&mut self, factor: f32) {
        for length in [&mut self.x, &mut self.y, &mut self.blur, &mut self.spread] {
            length.magnify(factor);
        }
    }
}

impl Animate for Shadow {
    fn animate(&self, to: &Shadow, blend: Blend) -> Option<Shadow> {
        if self.inset != to.inset {
            return None;
        }
        Some(Shadow {
            color: self.color.animate(&to.color, blend)?,
            x: self.x.animate(&to.x, blend)?,
            y: self.y.animate(&to.y, blend)?,
            blur: Px(self.blur.animate(&to.blur, blend)?.0.max(0.0)),
            spread: self.spread.animate(&to.spread, blend)?,
            inset: self.inset,
        })
    }
}

/// Lista de sombras, de la de arriba a la de abajo.
pub type Shadows = NoneOrList<Shadow, true>;

/// Partes de una sombra tal como se escribieron: hay que saber cuáles faltan para no inventarlas al serializar.
#[derive(Debug, Clone, PartialEq)]
pub(crate) struct SpecifiedShadow {
    color: Option<SpecifiedColor>,
    offset: [Length; 2],
    blur: Option<Length>,
    spread: Option<Length>,
    inset: bool,
}

impl SpecifiedShadow {
    /// `box` permite `inset` y el crecimiento; las de texto y las de `drop-shadow()` no los tienen.
    fn parse_shadow(p: &mut Parser<'_>, cx: &ParseContext, is_box: bool) -> Option<SpecifiedShadow> {
        let mut inset = is_box && p.keyword("inset");
        let mut color = SpecifiedColor::parse(p, cx);
        if !inset {
            inset = is_box && p.keyword("inset");
        }
        let offset = [Length::parse(p, cx)?, Length::parse(p, cx)?];
        let blur = NonNegative::<Length>::parse(p, cx).map(|v| v.0);
        let spread = if is_box && blur.is_some() { Length::parse(p, cx) } else { None };
        if !inset {
            inset = is_box && p.keyword("inset");
        }
        if color.is_none() {
            color = SpecifiedColor::parse(p, cx);
        }
        if !inset {
            inset = is_box && p.keyword("inset");
        }
        Some(SpecifiedShadow { color, offset, blur, spread, inset })
    }
}

/// Sombra de caja como se escribió.
#[derive(Debug, Clone, PartialEq)]
pub(crate) struct BoxShadow(SpecifiedShadow);

/// Sombra de texto como se escribió.
#[derive(Debug, Clone, PartialEq)]
pub(crate) struct TextShadow(SpecifiedShadow);

macro_rules! shadow_kind {
    ($Name:ident, $is_box:literal) => {
        impl Parse for $Name {
            fn parse(p: &mut Parser<'_>, cx: &ParseContext) -> Option<Self> {
                SpecifiedShadow::parse_shadow(p, cx, $is_box).map($Name)
            }
        }

        impl ToCss for $Name {
            fn to_css(&self, w: &mut CssWriter) {
                self.0.to_css(w);
            }
        }

        impl ToComputed for $Name {
            type Computed = Shadow;
            fn to_computed(&self, cx: &ComputeContext<'_>) -> Shadow {
                self.0.to_computed(cx)
            }
        }
    };
}

shadow_kind!(BoxShadow, true);
shadow_kind!(TextShadow, false);

impl ToCss for SpecifiedShadow {
    fn to_css(&self, w: &mut CssWriter) {
        if let Some(color) = &self.color {
            w.part(color);
        }
        for length in self.offset.iter().chain(&self.blur).chain(&self.spread) {
            w.part(length);
        }
        if self.inset {
            w.word("inset");
        }
    }
}

impl ToComputed for SpecifiedShadow {
    type Computed = Shadow;
    fn to_computed(&self, cx: &ComputeContext<'_>) -> Shadow {
        let optional = |length: &Option<Length>| length.as_ref().map_or(Px(0.0), |l| l.to_computed(cx));
        Shadow {
            color: self.color.as_ref().map_or(Color::CurrentColor, |c| c.to_computed(cx)),
            x: self.offset[0].to_computed(cx),
            y: self.offset[1].to_computed(cx),
            blur: optional(&self.blur),
            spread: optional(&self.spread),
            inset: self.inset,
        }
    }
}

impl Shadow {
    fn write(&self, w: &mut CssWriter, is_box: bool) {
        self.color.to_css(w);
        for length in [&self.x, &self.y, &self.blur] {
            w.part(length);
        }
        if is_box {
            w.part(&self.spread);
        }
        if self.inset {
            w.word("inset");
        }
    }

    /// La sombra que hace pareja con esta cuando la otra lista es más corta: transparente y sin tamaño.
    fn neutral(&self) -> Shadow {
        Shadow { color: Color::TRANSPARENT, x: Px(0.0), y: Px(0.0), blur: Px(0.0), spread: Px(0.0), inset: self.inset }
    }
}

impl ToCss for Shadow {
    fn to_css(&self, w: &mut CssWriter) {
        self.write(w, true);
    }
}

/// Sombras de texto calculadas: iguales que las de caja, pero se escriben sin el crecimiento.
#[derive(Debug, Clone, PartialEq)]
pub struct TextShadows(pub Shadows);

impl TextShadows {
    /// Ninguna.
    pub fn none() -> TextShadows {
        TextShadows(NoneOrList::none())
    }
}

impl ToCss for TextShadows {
    fn to_css(&self, w: &mut CssWriter) {
        if self.0.is_empty() {
            w.raw("none");
        }
        for (i, shadow) in self.0.iter().enumerate() {
            if i > 0 {
                w.raw(", ");
            }
            shadow.write(w, false);
        }
    }
}

/// Lista de sombras de texto como se escribió.
#[derive(Debug, Clone, PartialEq)]
pub(crate) struct SpecifiedTextShadows(NoneOrList<TextShadow, true>);

impl Parse for SpecifiedTextShadows {
    fn parse(p: &mut Parser<'_>, cx: &ParseContext) -> Option<Self> {
        NoneOrList::parse(p, cx).map(SpecifiedTextShadows)
    }
}

impl ToCss for SpecifiedTextShadows {
    fn to_css(&self, w: &mut CssWriter) {
        self.0.to_css(w);
    }
}

impl ToComputed for SpecifiedTextShadows {
    type Computed = TextShadows;
    fn to_computed(&self, cx: &ComputeContext<'_>) -> TextShadows {
        TextShadows(self.0.to_computed(cx))
    }
}

impl Animate for Shadows {
    fn animate(&self, to: &Self, blend: Blend) -> Option<Self> {
        if blend == Blend::Add {
            return Some(Shadows::from([&**self, &**to].concat()));
        }
        let length = self.len().max(to.len());
        let pairs = (0..length).map(|i| match (self.get(i), to.get(i)) {
            (Some(a), Some(b)) => a.animate(b, blend),
            (Some(a), None) => a.animate(&a.neutral(), blend),
            (None, Some(b)) => b.neutral().animate(b, blend),
            (None, None) => None,
        });
        pairs.collect::<Option<Vec<Shadow>>>().map(Shadows::from)
    }
}

impl Magnify for TextShadows {
    fn magnify(&mut self, factor: f32) {
        self.0.magnify(factor);
    }
}

impl Animate for TextShadows {
    fn animate(&self, to: &Self, blend: Blend) -> Option<Self> {
        self.0.animate(&to.0, blend).map(TextShadows)
    }
}

/// Una función de `filter` o `backdrop-filter`.
#[derive(Debug, Clone, PartialEq)]
pub enum Filter {
    /// `url()`: un `<filter>` de SVG.
    Url(Url),
    /// `blur()`: desviación típica del difuminado.
    Blur(Px),
    /// `drop-shadow()`.
    DropShadow(Shadow),
    /// `hue-rotate()`.
    HueRotate(Degrees),
    /// Las que se gradúan con un número.
    Amount(FilterAmount, f32),
}

keywords! {
    /// Funciones de filtro que se gradúan con un número, donde 1 es siempre el efecto completo o la imagen tal cual.
    pub enum FilterAmount {
        Brightness = "brightness",
        Contrast = "contrast",
        Grayscale = "grayscale",
        Invert = "invert",
        Opacity = "opacity",
        Saturate = "saturate",
        Sepia = "sepia",
    }
}

impl FilterAmount {
    /// Las que no tienen sentido por encima de 1 y se recortan.
    fn is_fraction(self) -> bool {
        use FilterAmount::{Grayscale, Invert, Opacity, Sepia};
        matches!(self, Grayscale | Invert | Opacity | Sepia)
    }

    /// Cantidad con la que la función no hace nada.
    fn neutral(self) -> f32 {
        if matches!(self, FilterAmount::Grayscale | FilterAmount::Invert | FilterAmount::Sepia) { 0.0 } else { 1.0 }
    }
}

/// Lista de filtros, en el orden en que se aplican.
pub type Filters = NoneOrList<Filter, false>;

/// Filtro como se escribió. El argumento puede faltar, y entonces tampoco se escribe.
#[derive(Debug, Clone, PartialEq)]
pub(crate) enum SpecifiedFilter {
    Url(SpecifiedUrl),
    Blur(Option<Length>),
    DropShadow(SpecifiedShadow),
    HueRotate(Option<AngleOrZero>),
    Amount(FilterAmount, Option<NumberOrPercentage>),
}

impl Parse for SpecifiedFilter {
    fn parse(p: &mut Parser<'_>, cx: &ParseContext) -> Option<Self> {
        if let Some(url) = SpecifiedUrl::parse(p, cx) {
            return Some(SpecifiedFilter::Url(url));
        }
        p.attempt(|p| {
            let (name, mut args) = p.function()?;
            let empty = args.is_done();
            let filter = if name.eq_ignore_ascii_case("blur") {
                // Aquí no valen números sin unidad ni en los atributos de SVG; en `drop-shadow()`, sí.
                SpecifiedFilter::Blur(if empty {
                    None
                } else {
                    Some(Length::parse_in(&mut args, Range::NON_NEGATIVE)?)
                })
            } else if name.eq_ignore_ascii_case("hue-rotate") {
                SpecifiedFilter::HueRotate(if empty { None } else { Some(AngleOrZero::parse(&mut args, cx)?) })
            } else if name.eq_ignore_ascii_case("drop-shadow") {
                SpecifiedFilter::DropShadow(SpecifiedShadow::parse_shadow(&mut args, cx, false)?)
            } else {
                let function = FilterAmount::from_keyword(name)?;
                let amount = if empty {
                    None
                } else {
                    let NonNegative(amount) = NonNegative::<NumberOrPercentage>::parse(&mut args, cx)?;
                    Some(if function.is_fraction() { amount.at_most_one() } else { amount })
                };
                SpecifiedFilter::Amount(function, amount)
            };
            args.finish()?;
            Some(filter)
        })
    }
}

impl ToCss for SpecifiedFilter {
    fn to_css(&self, w: &mut CssWriter) {
        match self {
            SpecifiedFilter::Url(url) => url.to_css(w),
            SpecifiedFilter::Blur(radius) => write_function(w, "blur", radius.as_ref()),
            SpecifiedFilter::DropShadow(shadow) => write_function(w, "drop-shadow", Some(shadow)),
            SpecifiedFilter::HueRotate(angle) => write_function(w, "hue-rotate", angle.as_ref()),
            SpecifiedFilter::Amount(function, amount) => write_function(w, function.as_str(), amount.as_ref()),
        }
    }
}

fn write_function(w: &mut CssWriter, name: &str, argument: Option<&impl ToCss>) {
    w.raw(name);
    w.char('(');
    if let Some(argument) = argument {
        argument.to_css(w);
    }
    w.char(')');
}

impl ToComputed for SpecifiedFilter {
    type Computed = Filter;
    fn to_computed(&self, cx: &ComputeContext<'_>) -> Filter {
        match self {
            SpecifiedFilter::Url(url) => Filter::Url(url.computed()),
            SpecifiedFilter::Blur(radius) => Filter::Blur(radius.as_ref().map_or(Px(0.0), |r| r.to_computed(cx))),
            SpecifiedFilter::DropShadow(shadow) => Filter::DropShadow(shadow.to_computed(cx)),
            SpecifiedFilter::HueRotate(angle) => {
                Filter::HueRotate(angle.as_ref().map_or(Degrees(0.0), |a| a.to_computed(cx)))
            }
            SpecifiedFilter::Amount(function, amount) => {
                let amount = amount.as_ref().map_or(1.0, |a| a.to_computed(cx));
                Filter::Amount(*function, if function.is_fraction() { amount.min(1.0) } else { amount })
            }
        }
    }
}

impl ToCss for Filter {
    fn to_css(&self, w: &mut CssWriter) {
        match self {
            Filter::Url(url) => url.to_css(w),
            Filter::Blur(radius) => write_function(w, "blur", Some(radius)),
            Filter::DropShadow(shadow) => {
                w.raw("drop-shadow(");
                shadow.write(w, false);
                w.char(')');
            }
            Filter::HueRotate(angle) => write_function(w, "hue-rotate", Some(angle)),
            Filter::Amount(function, amount) => write_function(w, function.as_str(), Some(amount)),
        }
    }
}

impl Filter {
    /// La misma función sin efecto: con ella se empareja lo que falta en la lista más corta.
    fn neutral(&self) -> Option<Filter> {
        Some(match self {
            Filter::Url(_) => return None,
            Filter::Blur(_) => Filter::Blur(Px(0.0)),
            Filter::DropShadow(shadow) => Filter::DropShadow(shadow.neutral()),
            Filter::HueRotate(_) => Filter::HueRotate(Degrees(0.0)),
            Filter::Amount(function, _) => Filter::Amount(*function, function.neutral()),
        })
    }
}

impl Magnify for Filter {
    fn magnify(&mut self, factor: f32) {
        match self {
            Filter::Blur(radius) => radius.magnify(factor),
            Filter::DropShadow(shadow) => shadow.magnify(factor),
            Filter::Url(_) | Filter::HueRotate(_) | Filter::Amount(..) => {}
        }
    }
}

impl Animate for Filter {
    fn animate(&self, to: &Filter, blend: Blend) -> Option<Filter> {
        match (self, to) {
            (Filter::Blur(a), Filter::Blur(b)) => a.animate(b, blend).map(|r| Filter::Blur(Px(r.0.max(0.0)))),
            (Filter::DropShadow(a), Filter::DropShadow(b)) => a.animate(b, blend).map(Filter::DropShadow),
            (Filter::HueRotate(a), Filter::HueRotate(b)) => a.animate(b, blend).map(Filter::HueRotate),
            (Filter::Amount(f, a), Filter::Amount(g, b)) if f == g => {
                let max = if f.is_fraction() { 1.0 } else { f32::MAX };
                Some(Filter::Amount(*f, blend.amounts(*a, *b, f.neutral()).clamp(0.0, max)))
            }
            (Filter::Url(a), Filter::Url(b)) if a == b => Some(self.clone()),
            _ => None,
        }
    }
}
impl Animate for Filters {
    /// Función a función si las dos listas coinciden en lo que tienen en común; si no, de golpe.
    fn animate(&self, to: &Self, blend: Blend) -> Option<Self> {
        if blend == Blend::Add {
            return Some(Filters::from([&**self, &**to].concat()));
        }
        let length = self.len().max(to.len());
        let pairs = (0..length).map(|i| match (self.get(i), to.get(i)) {
            (Some(a), Some(b)) => a.animate(b, blend),
            (Some(a), None) => a.animate(&a.neutral()?, blend),
            (None, Some(b)) => b.neutral()?.animate(b, blend),
            (None, None) => None,
        });
        pairs.collect::<Option<Vec<Filter>>>().map(Filters::from)
    }
}

/// Opacidad: un número o un porcentaje, recortado de 0 a 1 al calcularlo pero no al escribirlo.
#[derive(Debug, Clone, PartialEq)]
pub(crate) struct Alpha(pub NumberOrPercentage);

impl Parse for Alpha {
    fn parse(p: &mut Parser<'_>, cx: &ParseContext) -> Option<Self> {
        NumberOrPercentage::parse(p, cx).map(|v| Alpha(v.percentage_to_number()))
    }
}

impl ToCss for Alpha {
    fn to_css(&self, w: &mut CssWriter) {
        self.0.to_css(w);
    }
}

impl ToComputed for Alpha {
    type Computed = f32;
    fn to_computed(&self, cx: &ComputeContext<'_>) -> f32 {
        Alpha::limit(self.0.to_computed(cx), cx)
    }

    fn limit(value: f32, _: &ComputeContext<'_>) -> f32 {
        value.clamp(0.0, 1.0)
    }
}
