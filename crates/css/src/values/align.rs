//! Alineación de cajas (CSS Box Alignment 3).

use super::macros::{keywords, plain_animation};
use super::{CssWriter, Parse, ToComputed, ToCss};
use crate::context::{ComputeContext, ParseContext};
use crate::syntax::Parser;

keywords! {
    /// Todas las posiciones y repartos que existen. Cada propiedad admite solo algunos.
    pub enum AlignKeyword {
        Auto = "auto",
        Normal = "normal",
        Stretch = "stretch",
        Baseline = "baseline",
        LastBaseline = "last baseline",
        SpaceBetween = "space-between",
        SpaceAround = "space-around",
        SpaceEvenly = "space-evenly",
        Start = "start",
        End = "end",
        Center = "center",
        FlowStart = "flow-start",
        FlowEnd = "flow-end",
        FlexStart = "flex-start",
        FlexEnd = "flex-end",
        SelfStart = "self-start",
        SelfEnd = "self-end",
        Left = "left",
        Right = "right",
        AnchorCenter = "anchor-center",
    }
}

keywords! {
    /// Qué hacer si lo alineado no cabe.
    pub enum AlignSafety {
        Safe = "safe",
        Unsafe = "unsafe",
    }
}

/// Valor de una propiedad de alineación.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Alignment {
    /// Posición o reparto.
    pub keyword: AlignKeyword,
    /// Qué hacer si no cabe, si se dijo.
    pub safety: Option<AlignSafety>,
    /// `legacy` de `justify-items`: los hijos lo heredan, como el viejo `<center>`.
    pub legacy: bool,
}

impl Alignment {
    /// Solo la palabra.
    pub const fn new(keyword: AlignKeyword) -> Alignment {
        Alignment { keyword, safety: None, legacy: false }
    }

    /// `auto`.
    pub const AUTO: Alignment = Alignment::new(AlignKeyword::Auto);
    /// `normal`.
    pub const NORMAL: Alignment = Alignment::new(AlignKeyword::Normal);
}

impl ToCss for Alignment {
    fn to_css(&self, w: &mut CssWriter) {
        if self.legacy {
            w.word("legacy");
            // `legacy` a secas se guarda como `normal`.
            if self.keyword == AlignKeyword::Normal {
                return;
            }
        }
        if let Some(safety) = &self.safety {
            w.part(safety);
        }
        w.part(&self.keyword);
    }
}

plain_animation! { Alignment }

/// Qué propiedad se está leyendo, que decide qué palabras valen.
#[derive(Clone, Copy, PartialEq)]
enum Kind {
    AlignContent,
    JustifyContent,
    AlignItems,
    JustifyItems,
    AlignSelf,
    JustifySelf,
}

macro_rules! alignments {
    ($($(#[$doc:meta])* $Name:ident $kind:ident;)+) => {
        $(
            $(#[$doc])*
            #[derive(Debug, Clone, Copy, PartialEq, Eq)]
            pub(crate) struct $Name(pub Alignment);

            impl Parse for $Name {
                fn parse(p: &mut Parser<'_>, _: &ParseContext) -> Option<Self> {
                    parse(p, Kind::$kind).map($Name)
                }
            }

            impl ToCss for $Name {
                fn to_css(&self, w: &mut CssWriter) {
                    self.0.to_css(w);
                }
            }

            impl ToComputed for $Name {
                type Computed = Alignment;
                fn to_computed(&self, _: &ComputeContext<'_>) -> Alignment {
                    compute(self.0)
                }
            }
        )+
    };
}

alignments! {
    /// `align-content` como se escribió.
    AlignContent AlignContent;
    /// `justify-content` como se escribió.
    JustifyContent JustifyContent;
    /// `align-items` como se escribió.
    AlignItems AlignItems;
    /// `justify-items` como se escribió.
    JustifyItems JustifyItems;
    /// `align-self` como se escribió.
    AlignSelf AlignSelf;
    /// `justify-self` como se escribió.
    JustifySelf JustifySelf;
}

/// `flex-start` y `flex-end` son los nombres viejos de `flow-start` y `flow-end`, y `legacy` a secas no significa nada si ningún
/// antepasado lo lleva.
fn compute(value: Alignment) -> Alignment {
    let keyword = match value.keyword {
        AlignKeyword::FlexStart => AlignKeyword::FlowStart,
        AlignKeyword::FlexEnd => AlignKeyword::FlowEnd,
        other => other,
    };
    Alignment { keyword, legacy: value.legacy && keyword != AlignKeyword::Normal, ..value }
}

fn parse(p: &mut Parser<'_>, kind: Kind) -> Option<Alignment> {
    use AlignKeyword as K;
    let content = matches!(kind, Kind::AlignContent | Kind::JustifyContent);
    let inline_axis = matches!(kind, Kind::JustifyContent | Kind::JustifyItems | Kind::JustifySelf);
    let is_self = matches!(kind, Kind::AlignSelf | Kind::JustifySelf);
    let simple = Alignment::new;
    if is_self && p.keyword("auto") {
        return Some(simple(K::Auto));
    }
    if p.keyword("normal") {
        return Some(simple(K::Normal));
    }
    if p.keyword("stretch") {
        return Some(simple(K::Stretch));
    }
    let baseline = |p: &mut Parser<'_>| {
        // `align-content` no admite la última línea base.
        let last = kind != Kind::AlignContent && p.keyword("last");
        if !last {
            p.keyword("first");
        }
        p.keyword("baseline").then_some(if last { K::LastBaseline } else { K::Baseline })
    };
    if kind != Kind::JustifyContent
        && let Some(found) = p.attempt(baseline)
    {
        return Some(simple(found));
    }
    if content {
        for keyword in [K::SpaceBetween, K::SpaceAround, K::SpaceEvenly] {
            if p.keyword(keyword.as_str()) {
                return Some(simple(keyword));
            }
        }
    }
    if kind == Kind::JustifyItems
        && let Some(legacy) = p.attempt(legacy)
    {
        return Some(legacy);
    }
    let safety =
        if p.keyword("safe") { Some(AlignSafety::Safe) } else { p.keyword("unsafe").then_some(AlignSafety::Unsafe) };
    let positions = [K::Start, K::End, K::Center, K::FlowStart, K::FlowEnd, K::FlexStart, K::FlexEnd];
    let in_self = [K::SelfStart, K::SelfEnd].into_iter().filter(|_| !content);
    let anchor = [K::AnchorCenter].into_iter().filter(|_| is_self);
    let sides = [K::Left, K::Right].into_iter().filter(|_| inline_axis);
    let keyword = positions.into_iter().chain(in_self).chain(anchor).chain(sides).find(|k| p.keyword(k.as_str()))?;
    Some(Alignment { keyword, safety, legacy: false })
}

/// `legacy [left | right | center]?`, en cualquier orden.
fn legacy(p: &mut Parser<'_>) -> Option<Alignment> {
    let side = |p: &mut Parser<'_>| {
        [AlignKeyword::Left, AlignKeyword::Right, AlignKeyword::Center].into_iter().find(|k| p.keyword(k.as_str()))
    };
    let mut position = side(p);
    p.keyword("legacy").then_some(())?;
    if position.is_none() {
        position = side(p);
    }
    Some(Alignment { keyword: position.unwrap_or(AlignKeyword::Normal), safety: None, legacy: true })
}
