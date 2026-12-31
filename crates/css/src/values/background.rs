//! Capas de fondo y de máscara (CSS Backgrounds 4, CSS Masking 1).

use super::generic::{AutoOr, Legacy, NonNegative, Pair};
use super::macros::{keywords, plain, staged};
use super::measures::Bounded;
use super::numeric::{LengthPercentage, Range};
use super::{Animate, Blend, BlendMode, CssWriter, LengthOrPercentage, Parse, Specified, Stage, ToComputed, ToCss};
use crate::context::{ComputeContext, ParseContext};
use crate::syntax::Parser;

staged! {
    animated by hand;
    /// Valor de `background-size`.
    pub enum BackgroundSize<S> {
        /// Tapa la caja entera sin deformarse.
        Cover,
        /// Cabe entera sin deformarse.
        Contain,
        /// Ancho y alto; `auto` guarda la proporción.
        Size(width: AutoOr<S::LengthPercentage>, height: AutoOr<S::LengthPercentage>),
    }
}

impl Animate for BackgroundSize {
    fn animate(&self, to: &Self, blend: Blend) -> Option<Self> {
        let (BackgroundSize::Size(width, height), BackgroundSize::Size(other_width, other_height)) = (self, to) else {
            return (self == to).then(|| self.clone());
        };
        let mix = |from: &AutoOr<LengthOrPercentage>, to| {
            Some(match from.animate(to, blend)? {
                AutoOr::Auto => AutoOr::Auto,
                AutoOr::Value(length) => AutoOr::Value(length.bounded(Range::NON_NEGATIVE)),
            })
        };
        Some(BackgroundSize::Size(mix(width, other_width)?, mix(height, other_height)?))
    }
}

impl<S: Stage> BackgroundSize<S> {
    /// `auto`.
    pub const AUTO: BackgroundSize<S> = BackgroundSize::Size(AutoOr::Auto, AutoOr::Auto);
}

impl Parse for BackgroundSize<Specified> {
    fn parse(p: &mut Parser<'_>, cx: &ParseContext) -> Option<Self> {
        if p.keyword("cover") {
            return Some(BackgroundSize::Cover);
        }
        if p.keyword("contain") {
            return Some(BackgroundSize::Contain);
        }
        let mut side = || {
            Some(match AutoOr::<NonNegative<LengthPercentage>>::parse(p, cx)? {
                AutoOr::Auto => AutoOr::Auto,
                AutoOr::Value(NonNegative(length)) => AutoOr::Value(length),
            })
        };
        let width = side()?;
        Some(BackgroundSize::Size(width, side().unwrap_or(AutoOr::Auto)))
    }
}

impl<S: Stage> ToCss for BackgroundSize<S> {
    fn to_css(&self, w: &mut CssWriter) {
        match self {
            BackgroundSize::Cover => w.raw("cover"),
            BackgroundSize::Contain => w.raw("contain"),
            BackgroundSize::Size(AutoOr::Auto, AutoOr::Auto) => w.raw("auto"),
            BackgroundSize::Size(width, height) => {
                width.to_css(w);
                w.part(height);
            }
        }
    }
}

keywords! {
    /// Cómo se repite una imagen en un eje.
    pub enum Repeat { Repeat = "repeat", NoRepeat = "no-repeat", Space = "space", Round = "round" }
}

/// Valor de `background-repeat` en una capa.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct RepeatStyle {
    /// Horizontal.
    pub x: Repeat,
    /// Vertical.
    pub y: Repeat,
}

impl RepeatStyle {
    /// `repeat`.
    pub const REPEAT: RepeatStyle = RepeatStyle { x: Repeat::Repeat, y: Repeat::Repeat };
}

impl Parse for RepeatStyle {
    fn parse(p: &mut Parser<'_>, cx: &ParseContext) -> Option<Self> {
        if p.keyword("repeat-x") {
            return Some(RepeatStyle { x: Repeat::Repeat, y: Repeat::NoRepeat });
        }
        if p.keyword("repeat-y") {
            return Some(RepeatStyle { x: Repeat::NoRepeat, y: Repeat::Repeat });
        }
        let Pair { first, second } = Pair::<Repeat>::parse(p, cx)?;
        Some(RepeatStyle { x: first, y: second })
    }
}

impl ToCss for RepeatStyle {
    fn to_css(&self, w: &mut CssWriter) {
        match (self.x, self.y) {
            (Repeat::Repeat, Repeat::NoRepeat) => w.raw("repeat-x"),
            (Repeat::NoRepeat, Repeat::Repeat) => w.raw("repeat-y"),
            (x, y) => Pair { first: x, second: y }.to_css(w),
        }
    }
}

plain! { RepeatStyle }

keywords! {
    /// `background-attachment`.
    pub enum Attachment { Scroll = "scroll", Fixed = "fixed", Local = "local" }
}

keywords! {
    /// `background-origin`.
    pub enum BackgroundOrigin {
        BorderBox = "border-box",
        PaddingBox = "padding-box",
        ContentBox = "content-box",
    }
}

keywords! {
    /// `background-clip`.
    pub enum BackgroundClip {
        BorderBox = "border-box",
        PaddingBox = "padding-box",
        ContentBox = "content-box",
        Text = "text",
        BorderArea = "border-area",
    }
}

/// Una caja con el nombre que tenía antes de la norma, sin `-box`. Solo lo entienden las propiedades con prefijo.
fn old_box<T>(p: &mut Parser<'_>, cx: &ParseContext, boxes: [T; 3]) -> Option<Legacy<T>> {
    let mut old = ["border", "padding", "content"].into_iter().zip(boxes).filter(|_| cx.prefixed);
    old.find(|(word, _)| p.keyword(word)).map(|(word, value)| Legacy::Old(word, value))
}

/// `background-origin` como se escribió.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) struct SpecifiedBackgroundOrigin(pub Legacy<BackgroundOrigin>);

impl Parse for SpecifiedBackgroundOrigin {
    fn parse(p: &mut Parser<'_>, cx: &ParseContext) -> Option<Self> {
        let boxes = [BackgroundOrigin::BorderBox, BackgroundOrigin::PaddingBox, BackgroundOrigin::ContentBox];
        let origin = old_box(p, cx, boxes).or_else(|| BackgroundOrigin::parse(p, cx).map(Legacy::Current))?;
        Some(SpecifiedBackgroundOrigin(origin))
    }
}

/// `background-clip` como se escribió: `border-area` es posterior a `-webkit-background-clip`, que no la admite.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) struct SpecifiedBackgroundClip(pub BackgroundClip);

impl Parse for SpecifiedBackgroundClip {
    fn parse(p: &mut Parser<'_>, cx: &ParseContext) -> Option<Self> {
        let clip = BackgroundClip::parse(p, cx)?;
        (!cx.prefixed || clip != BackgroundClip::BorderArea).then_some(SpecifiedBackgroundClip(clip))
    }
}

/// Un modo de `background-blend-mode`: los de mezclar capas, sin `plus-lighter`, que suma elementos enteros.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) struct BackgroundBlendMode(BlendMode);

impl Parse for BackgroundBlendMode {
    fn parse(p: &mut Parser<'_>, cx: &ParseContext) -> Option<Self> {
        BlendMode::parse(p, cx).filter(|mode| *mode != BlendMode::PlusLighter).map(BackgroundBlendMode)
    }
}

impl From<BackgroundOrigin> for BackgroundClip {
    fn from(origin: BackgroundOrigin) -> BackgroundClip {
        match origin {
            BackgroundOrigin::BorderBox => BackgroundClip::BorderBox,
            BackgroundOrigin::PaddingBox => BackgroundClip::PaddingBox,
            BackgroundOrigin::ContentBox => BackgroundClip::ContentBox,
        }
    }
}

keywords! {
    /// `mask-origin`.
    pub enum MaskOrigin {
        BorderBox = "border-box",
        PaddingBox = "padding-box",
        ContentBox = "content-box",
        FillBox = "fill-box",
        StrokeBox = "stroke-box",
        ViewBox = "view-box",
    }
}

keywords! {
    /// `mask-clip`.
    pub enum MaskClip {
        BorderBox = "border-box",
        PaddingBox = "padding-box",
        ContentBox = "content-box",
        FillBox = "fill-box",
        StrokeBox = "stroke-box",
        ViewBox = "view-box",
        NoClip = "no-clip",
        Text = "text",
    }
}

impl From<MaskOrigin> for MaskClip {
    fn from(origin: MaskOrigin) -> MaskClip {
        match origin {
            MaskOrigin::BorderBox => MaskClip::BorderBox,
            MaskOrigin::PaddingBox => MaskClip::PaddingBox,
            MaskOrigin::ContentBox => MaskClip::ContentBox,
            MaskOrigin::FillBox => MaskClip::FillBox,
            MaskOrigin::StrokeBox => MaskClip::StrokeBox,
            MaskOrigin::ViewBox => MaskClip::ViewBox,
        }
    }
}

/// `mask-origin` como se escribió: las cajas de SVG no valen en `-webkit-mask-origin`.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) struct SpecifiedMaskOrigin(pub Legacy<MaskOrigin>);

impl Parse for SpecifiedMaskOrigin {
    fn parse(p: &mut Parser<'_>, cx: &ParseContext) -> Option<Self> {
        let boxes = [MaskOrigin::BorderBox, MaskOrigin::PaddingBox, MaskOrigin::ContentBox];
        let current = |p: &mut Parser<'_>| {
            MaskOrigin::parse(p, cx).filter(|origin| !cx.prefixed || boxes.contains(origin)).map(Legacy::Current)
        };
        old_box(p, cx, boxes).or_else(|| current(p)).map(SpecifiedMaskOrigin)
    }
}

/// Palabras cuya lista depende de la propiedad en la que se escriben, pero que se guardan y se calculan tal cual.
macro_rules! restricted_keywords {
    ($($Name:ident => $Keyword:ident),+) => {
        $(
            impl ToCss for $Name {
                fn to_css(&self, w: &mut CssWriter) {
                    self.0.to_css(w);
                }
            }

            impl ToComputed for $Name {
                type Computed = $Keyword;
                fn to_computed(&self, cx: &ComputeContext<'_>) -> $Keyword {
                    self.0.to_computed(cx)
                }
            }
        )+
    };
}

restricted_keywords! {
    SpecifiedBackgroundOrigin => BackgroundOrigin,
    SpecifiedBackgroundClip => BackgroundClip,
    BackgroundBlendMode => BlendMode,
    SpecifiedMaskOrigin => MaskOrigin,
    SpecifiedMaskClip => MaskClip
}

/// `mask-clip` como se escribió: `text` solo vale en `-webkit-mask-clip`.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) struct SpecifiedMaskClip(pub Legacy<MaskClip>);

impl Parse for SpecifiedMaskClip {
    fn parse(p: &mut Parser<'_>, cx: &ParseContext) -> Option<Self> {
        let boxes = [MaskClip::BorderBox, MaskClip::PaddingBox, MaskClip::ContentBox];
        let is_valid = |clip: &MaskClip| match clip {
            MaskClip::Text => cx.prefixed,
            clip => !cx.prefixed || boxes.contains(clip),
        };
        let current = |p: &mut Parser<'_>| MaskClip::parse(p, cx).filter(is_valid).map(Legacy::Current);
        old_box(p, cx, boxes).or_else(|| current(p)).map(SpecifiedMaskClip)
    }
}

keywords! {
    /// `mask-composite`: cómo se combina una capa con las de debajo.
    pub enum MaskComposite {
        Add = "add",
        Subtract = "subtract",
        Intersect = "intersect",
        Exclude = "exclude",
    }
}

/// `mask-composite` como se escribió. La propiedad con prefijo usa los nombres de Porter-Duff.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) struct SpecifiedMaskComposite(MaskCompositeValue);

keywords! {
    /// Todos los nombres de una combinación de máscaras, nuevos y viejos.
    pub enum MaskCompositeValue {
        Add = "add",
        Subtract = "subtract",
        Intersect = "intersect",
        Exclude = "exclude",
        Clear = "clear",
        Copy = "copy",
        SourceOver = "source-over",
        SourceIn = "source-in",
        SourceOut = "source-out",
        SourceAtop = "source-atop",
        DestinationOver = "destination-over",
        DestinationIn = "destination-in",
        DestinationOut = "destination-out",
        DestinationAtop = "destination-atop",
        Xor = "xor",
        PlusLighter = "plus-lighter",
    }
}

impl MaskCompositeValue {
    /// La operación de `mask-composite` equivalente. Las antiguas que no tienen pareja exacta se acercan a la más parecida.
    pub fn operation(self) -> MaskComposite {
        match self {
            MaskCompositeValue::Subtract | MaskCompositeValue::SourceOut => MaskComposite::Subtract,
            MaskCompositeValue::Intersect | MaskCompositeValue::SourceIn | MaskCompositeValue::DestinationIn => {
                MaskComposite::Intersect
            }
            MaskCompositeValue::Exclude | MaskCompositeValue::Xor => MaskComposite::Exclude,
            _ => MaskComposite::Add,
        }
    }
}

impl SpecifiedMaskComposite {
    pub const ADD: SpecifiedMaskComposite = SpecifiedMaskComposite(MaskCompositeValue::Add);
}

impl Parse for SpecifiedMaskComposite {
    fn parse(p: &mut Parser<'_>, cx: &ParseContext) -> Option<Self> {
        use MaskCompositeValue::{Add, Exclude, Intersect, Subtract};
        MaskCompositeValue::parse(p, cx)
            .filter(|value| cx.prefixed != matches!(value, Add | Subtract | Intersect | Exclude))
            .map(SpecifiedMaskComposite)
    }
}

impl ToCss for SpecifiedMaskComposite {
    fn to_css(&self, w: &mut CssWriter) {
        self.0.to_css(w);
    }
}

impl super::ToComputed for SpecifiedMaskComposite {
    type Computed = MaskCompositeValue;
    fn to_computed(&self, _: &crate::context::ComputeContext<'_>) -> MaskCompositeValue {
        self.0
    }
}

keywords! {
    /// `mask-mode`: si cuenta la luz o la opacidad de la imagen.
    pub enum MaskMode { MatchSource = "match-source", Alpha = "alpha", Luminance = "luminance" }
}
