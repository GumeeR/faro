//! `transform`, `translate`, `rotate`, `scale` y sus orígenes (CSS Transforms 1 y 2).

use faro_base::Size;

use super::generic::{NonNegative, NoneOr, NoneOrList};
use super::macros::{keywords, staged};
use super::matrix::{Matrix4, Quaternion};
use super::numeric::{Angle, AngleOrZero, Length, LengthPercentage, Number, NumberOrPercentage, Range};
use super::position::{PositionComponent, PositionX, PositionY, SpecifiedPosition};
use super::{
    Animate, Blend, CssWriter, Degrees, LengthOrPercentage, Magnify, Parse, Px, Specified, Stage, ToComputed, ToCss,
};
use crate::context::{ComputeContext, ParseContext};
use crate::syntax::Parser;

staged! {
    magnified by hand;
    /// Una función de `transform`, tal como se escribió: `scale(2)` y `scaleX(2) scaleY(2)` se interpolan distinto.
    pub enum TransformFunction<S> {
        /// `matrix()`.
        Matrix(values: Box<[S::Number; 6]>),
        /// `matrix3d()`.
        Matrix3d(values: Box<[S::Number; 16]>),
        /// `translate()`.
        Translate(x: S::LengthPercentage, y: Option<S::LengthPercentage>),
        /// `translateX()`.
        TranslateX(x: S::LengthPercentage),
        /// `translateY()`.
        TranslateY(y: S::LengthPercentage),
        /// `translateZ()`.
        TranslateZ(z: S::Length),
        /// `translate3d()`.
        Translate3d(x: S::LengthPercentage, y: S::LengthPercentage, z: S::Length),
        /// `scale()`.
        Scale(x: S::Ratio, y: Option<S::Ratio>),
        /// `scaleX()`.
        ScaleX(x: S::Ratio),
        /// `scaleY()`.
        ScaleY(y: S::Ratio),
        /// `scaleZ()`.
        ScaleZ(z: S::Ratio),
        /// `scale3d()`.
        Scale3d(x: S::Ratio, y: S::Ratio, z: S::Ratio),
        /// `rotate()`.
        Rotate(angle: S::Angle),
        /// `rotateX()`.
        RotateX(angle: S::Angle),
        /// `rotateY()`.
        RotateY(angle: S::Angle),
        /// `rotateZ()`.
        RotateZ(angle: S::Angle),
        /// `rotate3d()`.
        Rotate3d(axis: [S::Number; 3], angle: S::Angle),
        /// `skew()`.
        Skew(x: S::Angle, y: Option<S::Angle>),
        /// `skewX()`.
        SkewX(x: S::Angle),
        /// `skewY()`.
        SkewY(y: S::Angle),
        /// `perspective()`.
        Perspective(distance: NoneOr<S::Length>),
        /// Punto intermedio entre dos listas que no se parecen. No se puede escribir en una hoja: sale de las animaciones, y se
        /// resuelve al saber el tamaño de la caja.
        Interpolated(from: Box<Transform<S>>, to: Box<Transform<S>>, progress: S::Number),
    }
}

/// Valor de `transform` en una etapa.
pub type Transform<S = super::Computed> = NoneOrList<TransformFunction<S>, false>;

impl Parse for TransformFunction<Specified> {
    fn parse(p: &mut Parser<'_>, cx: &ParseContext) -> Option<Self> {
        use TransformFunction as F;
        p.attempt(|p| {
            let (name, mut args) = p.function()?;
            let args = &mut args;
            let comma = |p: &mut Parser<'_>| p.comma().then_some(());
            // Un segundo argumento que puede faltar.
            fn second<T: Parse>(p: &mut Parser<'_>, cx: &ParseContext) -> Option<Option<T>> {
                if p.comma() { T::parse(p, cx).map(Some) } else { Some(None) }
            }
            let length = |p: &mut Parser<'_>| LengthPercentage::parse(p, cx);
            let ratio =
                |p: &mut Parser<'_>| NumberOrPercentage::parse(p, cx).map(NumberOrPercentage::percentage_to_number);
            let angle = |p: &mut Parser<'_>| AngleOrZero::parse(p, cx);
            let number = |p: &mut Parser<'_>| Number::parse(p, cx);
            let function = match name.to_ascii_lowercase().as_str() {
                "matrix" => F::Matrix(Box::new(args.comma_list(number)?.try_into().ok()?)),
                "matrix3d" => F::Matrix3d(Box::new(args.comma_list(number)?.try_into().ok()?)),
                "translate" => F::Translate(length(args)?, second(args, cx)?),
                "translatex" => F::TranslateX(length(args)?),
                "translatey" => F::TranslateY(length(args)?),
                "translatez" => F::TranslateZ(Length::parse(args, cx)?),
                "translate3d" => {
                    let x = length(args)?;
                    comma(args)?;
                    let y = length(args)?;
                    comma(args)?;
                    F::Translate3d(x, y, Length::parse(args, cx)?)
                }
                "scale" => {
                    let x = ratio(args)?;
                    F::Scale(x, if args.comma() { Some(ratio(args)?) } else { None })
                }
                "scalex" => F::ScaleX(ratio(args)?),
                "scaley" => F::ScaleY(ratio(args)?),
                "scalez" => F::ScaleZ(ratio(args)?),
                "scale3d" => {
                    let [x, y, z] = args.comma_list(ratio)?.try_into().ok()?;
                    F::Scale3d(x, y, z)
                }
                "rotate" => F::Rotate(angle(args)?),
                "rotatex" => F::RotateX(angle(args)?),
                "rotatey" => F::RotateY(angle(args)?),
                "rotatez" => F::RotateZ(angle(args)?),
                "rotate3d" => {
                    let mut axis = || {
                        let v = number(args)?;
                        comma(args).map(|()| v)
                    };
                    let axis = [axis()?, axis()?, axis()?];
                    F::Rotate3d(axis, angle(args)?)
                }
                "skew" => F::Skew(angle(args)?, second(args, cx)?),
                "skewx" => F::SkewX(angle(args)?),
                "skewy" => F::SkewY(angle(args)?),
                "perspective" if args.keyword("none") => F::Perspective(NoneOr::None),
                "perspective" => F::Perspective(NoneOr::Value(NonNegative::<Length>::parse(args, cx)?.0)),
                _ => return None,
            };
            args.finish()?;
            Some(function)
        })
    }
}

impl<S: Stage> ToCss for TransformFunction<S> {
    fn to_css(&self, w: &mut CssWriter) {
        use TransformFunction as F;
        fn args(w: &mut CssWriter, name: &str, args: &[&dyn ToCss]) {
            w.raw(name);
            for (i, arg) in args.iter().enumerate() {
                w.raw(if i > 0 { ", " } else { "(" });
                arg.to_css(w);
            }
            w.char(')');
        }
        fn one_or_two<T: ToCss>(w: &mut CssWriter, name: &str, a: &T, b: Option<&T>) {
            match b {
                Some(b) => args(w, name, &[a, b]),
                None => args(w, name, &[a]),
            }
        }
        match self {
            F::Matrix(values) => args(w, "matrix", &values.each_ref().map(|v| v as &dyn ToCss)),
            F::Matrix3d(values) => args(w, "matrix3d", &values.each_ref().map(|v| v as &dyn ToCss)),
            F::Translate(x, y) => one_or_two(w, "translate", x, y.as_ref()),
            F::TranslateX(x) => args(w, "translateX", &[x]),
            F::TranslateY(y) => args(w, "translateY", &[y]),
            F::TranslateZ(z) => args(w, "translateZ", &[z]),
            F::Translate3d(x, y, z) => args(w, "translate3d", &[x, y, z]),
            F::Scale(x, y) => one_or_two(w, "scale", x, y.as_ref()),
            F::ScaleX(x) => args(w, "scaleX", &[x]),
            F::ScaleY(y) => args(w, "scaleY", &[y]),
            F::ScaleZ(z) => args(w, "scaleZ", &[z]),
            F::Scale3d(x, y, z) => args(w, "scale3d", &[x, y, z]),
            F::Rotate(angle) => args(w, "rotate", &[angle]),
            F::RotateX(angle) => args(w, "rotateX", &[angle]),
            F::RotateY(angle) => args(w, "rotateY", &[angle]),
            F::RotateZ(angle) => args(w, "rotateZ", &[angle]),
            F::Rotate3d([x, y, z], angle) => args(w, "rotate3d", &[x, y, z, angle]),
            F::Skew(x, y) => one_or_two(w, "skew", x, y.as_ref()),
            F::SkewX(x) => args(w, "skewX", &[x]),
            F::SkewY(y) => args(w, "skewY", &[y]),
            F::Perspective(distance) => args(w, "perspective", &[distance]),
            F::Interpolated(from, to, progress) => args(w, "interpolate", &[from, to, progress]),
        }
    }
}

impl TransformFunction {
    /// La matriz de la función en una caja de ese tamaño.
    pub fn matrix(&self, reference: Size) -> Matrix4 {
        use TransformFunction as F;
        let x_of = |v: &LengthOrPercentage| f64::from(v.resolve(reference.width));
        let y_of = |v: &LengthOrPercentage| f64::from(v.resolve(reference.height));
        let px = |v: &Px| f64::from(v.0);
        let deg = |v: &Degrees| f64::from(v.0);
        match self {
            F::Matrix(values) => Matrix4::from_2d(values.map(f64::from)),
            F::Matrix3d(values) => Matrix4(values.map(f64::from)),
            F::Translate(x, y) => Matrix4::translate(x_of(x), y.as_ref().map_or(0.0, y_of), 0.0),
            F::TranslateX(x) => Matrix4::translate(x_of(x), 0.0, 0.0),
            F::TranslateY(y) => Matrix4::translate(0.0, y_of(y), 0.0),
            F::TranslateZ(z) => Matrix4::translate(0.0, 0.0, px(z)),
            F::Translate3d(x, y, z) => Matrix4::translate(x_of(x), y_of(y), px(z)),
            F::Scale(x, y) => Matrix4::scale((*x).into(), y.unwrap_or(*x).into(), 1.0),
            F::ScaleX(x) => Matrix4::scale((*x).into(), 1.0, 1.0),
            F::ScaleY(y) => Matrix4::scale(1.0, (*y).into(), 1.0),
            F::ScaleZ(z) => Matrix4::scale(1.0, 1.0, (*z).into()),
            F::Scale3d(x, y, z) => Matrix4::scale((*x).into(), (*y).into(), (*z).into()),
            F::Rotate(angle) | F::RotateZ(angle) => Matrix4::rotate(0.0, 0.0, 1.0, deg(angle)),
            F::RotateX(angle) => Matrix4::rotate(1.0, 0.0, 0.0, deg(angle)),
            F::RotateY(angle) => Matrix4::rotate(0.0, 1.0, 0.0, deg(angle)),
            F::Rotate3d(axis, angle) => {
                let [x, y, z] = axis.map(f64::from);
                Matrix4::rotate(x, y, z, deg(angle))
            }
            F::Skew(x, y) => Matrix4::skew(deg(x), y.as_ref().map_or(0.0, deg)),
            F::SkewX(x) => Matrix4::skew(deg(x), 0.0),
            F::SkewY(y) => Matrix4::skew(0.0, deg(y)),
            F::Perspective(NoneOr::None) => Matrix4::IDENTITY,
            F::Perspective(NoneOr::Value(distance)) => Matrix4::perspective(px(distance)),
            F::Interpolated(from, to, progress) => {
                let (from, to) = (from.matrix(reference), to.matrix(reference));
                // Si alguna no se puede descomponer, el cambio es de golpe a mitad de camino.
                let fallback = if *progress < 0.5 { from } else { to };
                from.interpolate(&to, f64::from(*progress)).unwrap_or(fallback)
            }
        }
    }

    /// Verdadero si se sale del plano, aunque luego otra función la devuelva a él.
    pub fn is_3d(&self) -> bool {
        use TransformFunction as F;
        match self {
            F::Matrix3d(_) | F::TranslateZ(_) | F::Translate3d(..) | F::ScaleZ(_) | F::Scale3d(..) => true,
            F::RotateX(_) | F::RotateY(_) | F::Rotate3d(..) | F::Perspective(_) => true,
            F::Interpolated(from, to, _) => from.iter().chain(to.iter()).any(TransformFunction::is_3d),
            _ => false,
        }
    }

    /// Lleva dos funciones a una forma común para poder interpolarlas número a número: `translateX` y `translateY` son casos
    /// particulares de `translate` (CSS Transforms 2 §15).
    fn pair(&self, other: &TransformFunction) -> Option<(TransformFunction, TransformFunction)> {
        use TransformFunction as F;
        const ZERO: LengthOrPercentage = LengthOrPercentage::ZERO;
        let flat_translate = |f: &F| match f.clone() {
            F::Translate(x, y) => Some(F::Translate(x, Some(y.unwrap_or(ZERO)))),
            F::TranslateX(x) => Some(F::Translate(x, Some(ZERO))),
            F::TranslateY(y) => Some(F::Translate(ZERO, Some(y))),
            _ => None,
        };
        let translate = |f: &F| match f.clone() {
            F::TranslateZ(z) => Some(F::Translate3d(ZERO, ZERO, z)),
            F::Translate3d(..) => Some(f.clone()),
            _ => match flat_translate(f)? {
                F::Translate(x, y) => Some(F::Translate3d(x, y.unwrap_or(ZERO), Px(0.0))),
                _ => None,
            },
        };
        let flat_scale = |f: &F| match *f {
            F::Scale(x, y) => Some(F::Scale(x, Some(y.unwrap_or(x)))),
            F::ScaleX(x) => Some(F::Scale(x, Some(1.0))),
            F::ScaleY(y) => Some(F::Scale(1.0, Some(y))),
            _ => None,
        };
        let scale = |f: &F| match *f {
            F::ScaleZ(z) => Some(F::Scale3d(1.0, 1.0, z)),
            F::Scale3d(..) => Some(f.clone()),
            _ => match flat_scale(f)? {
                F::Scale(x, y) => Some(F::Scale3d(x, y.unwrap_or(x), 1.0)),
                _ => None,
            },
        };
        let rotate = |f: &F| match *f {
            F::Rotate(a) | F::RotateZ(a) => Some(([0.0, 0.0, 1.0], a)),
            F::RotateX(a) => Some(([1.0, 0.0, 0.0], a)),
            F::RotateY(a) => Some(([0.0, 1.0, 0.0], a)),
            F::Rotate3d(axis, a) => axis.iter().any(|v| *v != 0.0).then_some((axis, a)),
            _ => None,
        };
        let both = |f: &dyn Fn(&F) -> Option<F>| Some((f(self)?, f(other)?));
        if std::mem::discriminant(self) == std::mem::discriminant(other) && !matches!(self, F::Rotate3d(..)) {
            return match (self, other) {
                // `scale(2)` y `scale(1, 3)` son la misma función con distinto número de argumentos.
                (F::Scale(..), _) => both(&flat_scale),
                (F::Translate(..), _) => both(&flat_translate),
                (F::Skew(a, b), F::Skew(c, d)) => {
                    let full = |x: &Degrees, y: &Option<Degrees>| F::Skew(*x, Some(y.unwrap_or_default()));
                    Some((full(a, b), full(c, d)))
                }
                _ => Some((self.clone(), other.clone())),
            };
        }
        if let (Some((a, from)), Some((b, to))) = (rotate(self), rotate(other)) {
            // Con el mismo eje basta interpolar el ángulo.
            let axis = Rotate { axis: a, angle: from }.shared_axis(&Rotate { axis: b, angle: to })?;
            return Some((F::Rotate3d(axis, from), F::Rotate3d(axis, to)));
        }
        both(&flat_translate).or_else(|| both(&translate)).or_else(|| both(&flat_scale)).or_else(|| both(&scale))
    }

    /// La misma función sin efecto, para rellenar la lista más corta.
    fn neutral(&self) -> Option<TransformFunction> {
        use TransformFunction as F;
        const ZERO: LengthOrPercentage = LengthOrPercentage::ZERO;
        let still = Degrees(0.0);
        Some(match self {
            F::Matrix(_) => F::Matrix(Box::new([1.0, 0.0, 0.0, 1.0, 0.0, 0.0])),
            F::Matrix3d(_) => F::Matrix3d(Box::new(Matrix4::IDENTITY.0.map(|v| v as f32))),
            F::Translate(..) => F::Translate(ZERO, Some(ZERO)),
            F::TranslateX(_) => F::TranslateX(ZERO),
            F::TranslateY(_) => F::TranslateY(ZERO),
            F::TranslateZ(_) => F::TranslateZ(Px(0.0)),
            F::Translate3d(..) => F::Translate3d(ZERO, ZERO, Px(0.0)),
            F::Scale(..) => F::Scale(1.0, Some(1.0)),
            F::ScaleX(_) => F::ScaleX(1.0),
            F::ScaleY(_) => F::ScaleY(1.0),
            F::ScaleZ(_) => F::ScaleZ(1.0),
            F::Scale3d(..) => F::Scale3d(1.0, 1.0, 1.0),
            F::Rotate(_) => F::Rotate(still),
            F::RotateX(_) => F::RotateX(still),
            F::RotateY(_) => F::RotateY(still),
            F::RotateZ(_) => F::RotateZ(still),
            F::Rotate3d(axis, _) => F::Rotate3d(*axis, still),
            F::Skew(..) => F::Skew(still, Some(still)),
            F::SkewX(_) => F::SkewX(still),
            F::SkewY(_) => F::SkewY(still),
            F::Perspective(_) => F::Perspective(NoneOr::None),
            F::Interpolated(..) => return None,
        })
    }
}

/// Mezcla dos funciones ya emparejadas. `None` si hay que recurrir a las matrices.
fn mix(from: &TransformFunction, to: &TransformFunction, blend: Blend) -> Option<TransformFunction> {
    use TransformFunction as F;
    let scale = |a: &f32, b: &f32| blend.amounts(*a, *b, 1.0);
    match (from, to) {
        // Las matrices se descomponen; interpolar sus números las aplastaría al girar.
        (F::Matrix(_) | F::Matrix3d(_) | F::Interpolated(..), _) => None,
        (F::Perspective(a), F::Perspective(b)) => {
            // Lo que cambia de forma uniforme es la inversa de la distancia, con `none` como infinito.
            let inverse = |d: &NoneOr<Px>| d.value().map_or(0.0, |d| 1.0 / d.0.max(1.0));
            let value = inverse(a).animate(&inverse(b), blend)?;
            Some(F::Perspective(if value <= 0.0 { NoneOr::None } else { NoneOr::Value(Px(1.0 / value)) }))
        }
        (F::Scale(a, Some(b)), F::Scale(c, Some(d))) => Some(F::Scale(scale(a, c), Some(scale(b, d)))),
        (F::ScaleX(a), F::ScaleX(b)) => Some(F::ScaleX(scale(a, b))),
        (F::ScaleY(a), F::ScaleY(b)) => Some(F::ScaleY(scale(a, b))),
        (F::ScaleZ(a), F::ScaleZ(b)) => Some(F::ScaleZ(scale(a, b))),
        (F::Scale3d(a, b, c), F::Scale3d(x, y, z)) => Some(F::Scale3d(scale(a, x), scale(b, y), scale(c, z))),
        (a, b) => a.animate(b, blend),
    }
}

impl Transform {
    /// La matriz de la lista entera en una caja de ese tamaño, sin contar el origen.
    pub fn matrix(&self, reference: Size) -> Matrix4 {
        self.iter().fold(Matrix4::IDENTITY, |m, f| m.then_inner(&f.matrix(reference)))
    }
}

impl Magnify for TransformFunction {
    fn magnify(&mut self, factor: f32) {
        use TransformFunction as F;
        match self {
            F::Matrix(values) => values[4..].iter_mut().for_each(|offset| *offset *= factor),
            F::Matrix3d(values) => {
                values[12..15].iter_mut().for_each(|offset| *offset *= factor);
                // La fila de la perspectiva son inversos de distancias.
                for i in [3, 7, 11] {
                    values[i] /= factor;
                }
            }
            F::Translate(x, y) => {
                x.magnify(factor);
                y.magnify(factor);
            }
            F::TranslateX(length) | F::TranslateY(length) => length.magnify(factor),
            F::TranslateZ(length) => length.magnify(factor),
            F::Translate3d(x, y, z) => {
                x.magnify(factor);
                y.magnify(factor);
                z.magnify(factor);
            }
            F::Perspective(distance) => distance.magnify(factor),
            F::Interpolated(from, to, _) => {
                from.magnify(factor);
                to.magnify(factor);
            }
            F::Scale(..) | F::ScaleX(_) | F::ScaleY(_) | F::ScaleZ(_) | F::Scale3d(..) => {}
            F::Rotate(_) | F::RotateX(_) | F::RotateY(_) | F::RotateZ(_) | F::Rotate3d(..) => {}
            F::Skew(..) | F::SkewX(_) | F::SkewY(_) => {}
        }
    }
}

impl Animate for Transform {
    fn animate(&self, to: &Self, blend: Blend) -> Option<Self> {
        if blend == Blend::Add {
            return Some(Transform::from([&**self, &**to].concat()));
        }
        let mut out = Vec::new();
        for i in 0..self.len().max(to.len()) {
            let pair = match (self.get(i), to.get(i)) {
                (Some(a), Some(b)) => a.pair(b),
                (Some(a), None) => a.neutral().and_then(|n| a.pair(&n)),
                (None, Some(b)) => b.neutral().and_then(|n| n.pair(b)),
                (None, None) => None,
            };
            if let Some(function) = pair.and_then(|(a, b)| mix(&a, &b, blend)) {
                out.push(function);
                continue;
            }
            // Desde la primera pareja que no encaja, el resto se interpola como matriz. Las matrices no se acumulan.
            let Blend::Between(t) = blend else { return None };
            let rest = |list: &Transform| Box::new(Transform::from(list.get(i..).unwrap_or_default().to_vec()));
            out.push(TransformFunction::Interpolated(rest(self), rest(to), t as f32));
            break;
        }
        Some(Transform::from(out))
    }
}

keywords! {
    /// `transform-style`.
    pub enum TransformStyle { Flat = "flat", Preserve3d = "preserve-3d" }
}

keywords! {
    /// Caja a la que se refieren `transform` y `transform-origin`.
    pub enum TransformBox {
        ContentBox = "content-box",
        BorderBox = "border-box",
        FillBox = "fill-box",
        StrokeBox = "stroke-box",
        ViewBox = "view-box",
    }
}

/// `transform-origin` como se escribió.
#[derive(Debug, Clone, PartialEq)]
pub(crate) struct SpecifiedOrigin {
    x: PositionX,
    y: PositionY,
    z: Option<Length>,
}

/// Punto que se queda quieto al transformar.
#[derive(Debug, Clone, PartialEq)]
pub struct TransformOrigin {
    /// Horizontal, en la caja de referencia.
    pub x: LengthOrPercentage,
    /// Vertical.
    pub y: LengthOrPercentage,
    /// Hacia el observador.
    pub z: Px,
}

impl TransformOrigin {
    /// El centro de la caja.
    pub const CENTER: TransformOrigin = TransformOrigin {
        x: LengthOrPercentage::Percentage(50.0),
        y: LengthOrPercentage::Percentage(50.0),
        z: Px(0.0),
    };
}

impl Parse for SpecifiedOrigin {
    fn parse(p: &mut Parser<'_>, cx: &ParseContext) -> Option<Self> {
        let mut ahead = *p;
        let SpecifiedPosition { x, y } = SpecifiedPosition::parse(p, cx)?;
        // Aquí no vale medir desde un lado: `left 10px` son `left` en horizontal y `10px` en vertical.
        if matches!(x, PositionComponent::Side(_, Some(_))) || matches!(y, PositionComponent::Side(_, Some(_))) {
            return None;
        }
        // La profundidad solo puede ser el tercer valor.
        ahead.next();
        let z = if p.offset() == ahead.offset() { None } else { Length::parse(p, cx) };
        Some(SpecifiedOrigin { x, y, z })
    }
}

/// Distancia de `perspective`, que en `-webkit-perspective` se puede escribir sin unidad.
#[derive(Debug, Clone, PartialEq)]
pub(crate) struct PerspectiveLength(Length);

impl Parse for PerspectiveLength {
    fn parse(p: &mut Parser<'_>, cx: &ParseContext) -> Option<Self> {
        if let Some(NonNegative(length)) = NonNegative::parse(p, cx) {
            return Some(PerspectiveLength(length));
        }
        let number = if cx.prefixed { Number::parse_in(p, Range::NON_NEGATIVE)? } else { return None };
        number.to_absolute().map(|px| PerspectiveLength(Length::px(px)))
    }
}

impl ToCss for PerspectiveLength {
    fn to_css(&self, w: &mut CssWriter) {
        self.0.to_css(w);
    }
}

impl ToComputed for PerspectiveLength {
    type Computed = Px;
    fn to_computed(&self, cx: &ComputeContext<'_>) -> Px {
        self.0.to_computed(cx)
    }

    fn limit(value: Px, _: &ComputeContext<'_>) -> Px {
        Px(value.0.max(0.0))
    }
}

impl ToCss for SpecifiedOrigin {
    fn to_css(&self, w: &mut CssWriter) {
        self.x.to_css(w);
        w.part(&self.y);
        if let Some(z) = &self.z {
            w.part(z);
        }
    }
}

impl ToCss for TransformOrigin {
    fn to_css(&self, w: &mut CssWriter) {
        self.x.to_css(w);
        w.part(&self.y);
        if self.z.0 != 0.0 {
            w.part(&self.z);
        }
    }
}

impl ToComputed for SpecifiedOrigin {
    type Computed = TransformOrigin;
    fn to_computed(&self, cx: &ComputeContext<'_>) -> TransformOrigin {
        TransformOrigin {
            x: self.x.to_computed(cx),
            y: self.y.to_computed(cx),
            z: self.z.as_ref().map_or(Px(0.0), |z| z.to_computed(cx)),
        }
    }
}

impl Magnify for TransformOrigin {
    fn magnify(&mut self, factor: f32) {
        self.x.magnify(factor);
        self.y.magnify(factor);
        self.z.magnify(factor);
    }
}

impl Animate for TransformOrigin {
    fn animate(&self, to: &Self, blend: Blend) -> Option<Self> {
        Some(TransformOrigin {
            x: self.x.animate(&to.x, blend)?,
            y: self.y.animate(&to.y, blend)?,
            z: self.z.animate(&to.z, blend)?,
        })
    }
}

staged! {
    animated by hand;
    /// Valor de `translate`.
    pub struct Translate<S> {
        /// Hacia la derecha.
        pub x: S::LengthPercentage,
        /// Hacia abajo.
        pub y: S::LengthPercentage,
        /// Hacia el observador.
        pub z: S::Length,
    }
}

impl Animate for Translate {
    fn animate(&self, to: &Self, blend: Blend) -> Option<Self> {
        Some(Translate {
            x: self.x.animate(&to.x, blend)?,
            y: self.y.animate(&to.y, blend)?,
            z: self.z.animate(&to.z, blend)?,
        })
    }

    fn neutral() -> Option<Self> {
        Some(Translate { x: LengthOrPercentage::ZERO, y: LengthOrPercentage::ZERO, z: Px(0.0) })
    }
}

impl Parse for Translate<Specified> {
    fn parse(p: &mut Parser<'_>, cx: &ParseContext) -> Option<Self> {
        let x = LengthPercentage::parse(p, cx)?;
        let y = LengthPercentage::parse(p, cx);
        let z = if y.is_some() { Length::parse(p, cx) } else { None };
        Some(Translate { x, y: y.unwrap_or(LengthPercentage::px(0.0)), z: z.unwrap_or(Length::px(0.0)) })
    }
}

fn write_translate<S: Stage>(w: &mut CssWriter, translate: &Translate<S>, no_y: bool, no_z: bool) {
    translate.x.to_css(w);
    if !(no_y && no_z) {
        w.part(&translate.y);
    }
    if !no_z {
        w.part(&translate.z);
    }
}

impl ToCss for Translate<Specified> {
    fn to_css(&self, w: &mut CssWriter) {
        write_translate(w, self, self.y == LengthPercentage::px(0.0), self.z == Length::px(0.0));
    }
}

impl ToCss for Translate {
    fn to_css(&self, w: &mut CssWriter) {
        write_translate(w, self, self.y == LengthOrPercentage::ZERO, self.z.0 == 0.0);
    }
}

staged! {
    animated by hand;
    /// Valor de `scale`: un factor por eje.
    pub struct Scale<S> {
        /// Horizontal.
        pub x: S::Ratio,
        /// Vertical.
        pub y: S::Ratio,
        /// Profundidad.
        pub z: S::Ratio,
    }
}

impl Animate for Scale {
    fn animate(&self, to: &Self, blend: Blend) -> Option<Self> {
        let mix = |a: f32, b: f32| match blend {
            Blend::Between(_) => a.animate(&b, blend),
            // Escalar encima de otra escala es multiplicarlas. La norma acumula de otra manera; Chromium, de esta.
            Blend::Add | Blend::Accumulate => Some(a * b),
        };
        Some(Scale { x: mix(self.x, to.x)?, y: mix(self.y, to.y)?, z: mix(self.z, to.z)? })
    }

    fn neutral() -> Option<Self> {
        Some(Scale { x: 1.0, y: 1.0, z: 1.0 })
    }
}

impl Parse for Scale<Specified> {
    fn parse(p: &mut Parser<'_>, cx: &ParseContext) -> Option<Self> {
        let mut next = || NumberOrPercentage::parse(p, cx).map(NumberOrPercentage::percentage_to_number);
        let x = next()?;
        let y = next();
        let z = if y.is_some() { next() } else { None };
        Some(Scale { y: y.unwrap_or_else(|| x.clone()), z: z.unwrap_or(NumberOrPercentage::ONE), x })
    }
}

fn write_scale<S: Stage>(w: &mut CssWriter, scale: &Scale<S>, no_z: bool) {
    scale.x.to_css(w);
    if !no_z || scale.x != scale.y {
        w.part(&scale.y);
    }
    if !no_z {
        w.part(&scale.z);
    }
}

impl ToCss for Scale<Specified> {
    fn to_css(&self, w: &mut CssWriter) {
        write_scale(w, self, self.z == NumberOrPercentage::ONE);
    }
}

impl ToCss for Scale {
    fn to_css(&self, w: &mut CssWriter) {
        write_scale(w, self, self.z == 1.0);
    }
}

/// `rotate` como se escribió.
#[derive(Debug, Clone, PartialEq)]
pub(crate) struct SpecifiedRotate {
    axis: [Number; 3],
    angle: Angle,
}

/// Valor de `rotate`: un ángulo alrededor de un eje.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Rotate {
    /// Eje; `[0, 0, 1]` es el giro plano de toda la vida.
    pub axis: [f32; 3],
    /// Ángulo.
    pub angle: Degrees,
}

impl Parse for SpecifiedRotate {
    fn parse(p: &mut Parser<'_>, cx: &ParseContext) -> Option<Self> {
        let unit = |i: usize| std::array::from_fn(|k| Number::literal(if k == i { 1.0 } else { 0.0 }));
        let axis = |p: &mut Parser<'_>| {
            if let Some(i) = ["x", "y", "z"].iter().position(|name| p.keyword(name)) {
                return Some(unit(i));
            }
            p.attempt(|p| Some([Number::parse(p, cx)?, Number::parse(p, cx)?, Number::parse(p, cx)?]))
        };
        if let Some(axis) = axis(p) {
            return Some(SpecifiedRotate { axis, angle: Angle::parse(p, cx)? });
        }
        let angle = Angle::parse(p, cx)?;
        Some(SpecifiedRotate { axis: axis(p).unwrap_or_else(|| unit(2)), angle })
    }
}

/// Los ejes de coordenadas se escriben con su letra, y el del plano no se escribe.
fn write_rotate(w: &mut CssWriter, axis: [Option<f64>; 3], write_axis: impl Fn(&mut CssWriter), angle: &impl ToCss) {
    match axis {
        [Some(0.0), Some(0.0), Some(z)] if z > 0.0 => {}
        [Some(x), Some(0.0), Some(0.0)] if x > 0.0 => w.raw("x"),
        [Some(0.0), Some(y), Some(0.0)] if y > 0.0 => w.raw("y"),
        _ => write_axis(w),
    }
    w.part(angle);
}

impl ToCss for SpecifiedRotate {
    fn to_css(&self, w: &mut CssWriter) {
        write_rotate(w, self.axis.each_ref().map(Number::to_absolute), |w| w.list(&self.axis, " "), &self.angle);
    }
}

impl ToCss for Rotate {
    fn to_css(&self, w: &mut CssWriter) {
        write_rotate(w, self.axis.map(|v| Some(f64::from(v))), |w| w.list(&self.axis, " "), &self.angle);
    }
}

impl ToComputed for SpecifiedRotate {
    type Computed = Rotate;
    fn to_computed(&self, cx: &ComputeContext<'_>) -> Rotate {
        Rotate { axis: self.axis.to_computed(cx), angle: self.angle.to_computed(cx) }
    }
}

impl Rotate {
    fn quaternion(&self) -> Quaternion {
        Quaternion::around(self.axis.map(f64::from), self.angle.0.into()).shortest()
    }

    /// El eje común a los dos giros, si lo tienen. Un giro nulo no tiene eje propio y toma el del otro.
    fn shared_axis(&self, other: &Rotate) -> Option<[f32; 3]> {
        let unit = |rotate: &Rotate| {
            let length = rotate.axis.iter().map(|v| v * v).sum::<f32>().sqrt();
            rotate.axis.map(|v| if length > 0.0 { v / length } else { 0.0 })
        };
        let (a, b) = (unit(self), unit(other));
        let same = a.iter().zip(&b).all(|(x, y)| (x - y).abs() < 1e-5);
        if same || other.angle.0 == 0.0 { Some(a) } else { (self.angle.0 == 0.0).then_some(b) }
    }
}

impl From<Quaternion> for Rotate {
    fn from(quaternion: Quaternion) -> Rotate {
        let (axis, angle) = quaternion.axis_angle();
        Rotate { axis: axis.map(|v| v as f32), angle: Degrees(angle as f32) }
    }
}

impl Magnify for Rotate {}

impl Animate for Rotate {
    fn animate(&self, to: &Self, blend: Blend) -> Option<Self> {
        Some(match self.shared_axis(to) {
            // Con el mismo eje se interpola el ángulo, que puede dar varias vueltas.
            Some(axis) => Rotate { axis, angle: self.angle.animate(&to.angle, blend)? },
            None => match blend {
                Blend::Between(t) => self.quaternion().interpolate(to.quaternion(), t).into(),
                Blend::Add | Blend::Accumulate => self.quaternion().then_inner(to.quaternion()).into(),
            },
        })
    }

    fn neutral() -> Option<Self> {
        Some(Rotate { axis: [0.0, 0.0, 1.0], angle: Degrees(0.0) })
    }
}

/// Las tres propiedades individuales y `transform` en una sola matriz, en el orden de CSS Transforms 2 §9, sin el origen.
pub fn combined_matrix(
    translate: &NoneOr<Translate>,
    rotate: &NoneOr<Rotate>,
    scale: &NoneOr<Scale>,
    transform: &Transform,
    reference: Size,
) -> Matrix4 {
    let mut m = Matrix4::IDENTITY;
    if let NoneOr::Value(Translate { x, y, z }) = translate {
        m = Matrix4::translate(x.resolve(reference.width).into(), y.resolve(reference.height).into(), z.0.into());
    }
    if let NoneOr::Value(Rotate { axis, angle }) = rotate {
        let [x, y, z] = axis.map(f64::from);
        m = m.then_inner(&Matrix4::rotate(x, y, z, angle.0.into()));
    }
    if let NoneOr::Value(Scale { x, y, z }) = scale {
        m = m.then_inner(&Matrix4::scale((*x).into(), (*y).into(), (*z).into()));
    }
    m.then_inner(&transform.matrix(reference))
}
