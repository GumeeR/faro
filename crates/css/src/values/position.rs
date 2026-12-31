//! `<position>` (CSS Values 5 §9): el punto al que apuntan los fondos, `object-position`, los degradados y las formas.

use super::macros::keywords;
use super::measures::LengthOrPercentage;
use super::numeric::LengthPercentage;
use super::{Animate, Blend, CssWriter, Magnify, Parse, ToComputed, ToCss};
use crate::context::{ComputeContext, ParseContext};
use crate::syntax::Parser;

keywords! {
    /// Lado horizontal.
    pub enum HorizontalSide { Left = "left", Right = "right" }
}

keywords! {
    /// Lado vertical.
    pub enum VerticalSide { Top = "top", Bottom = "bottom" }
}

/// Lado de un eje: dice si está al principio o al final.
pub(crate) trait AxisSide: Parse + ToCss + Copy + PartialEq + std::fmt::Debug {
    fn is_far(self) -> bool;
}

impl AxisSide for HorizontalSide {
    fn is_far(self) -> bool {
        self == HorizontalSide::Right
    }
}

impl AxisSide for VerticalSide {
    fn is_far(self) -> bool {
        self == VerticalSide::Bottom
    }
}

/// Una de las dos coordenadas, como se escribió.
#[derive(Debug, Clone, PartialEq)]
pub(crate) enum PositionComponent<K> {
    Center,
    Offset(LengthPercentage),
    /// Medida desde un lado: `right`, o `right 10px`.
    Side(K, Option<LengthPercentage>),
}

impl<K: AxisSide> Parse for PositionComponent<K> {
    fn parse(p: &mut Parser<'_>, cx: &ParseContext) -> Option<Self> {
        if p.keyword("center") {
            return Some(PositionComponent::Center);
        }
        if let Some(side) = K::parse(p, cx) {
            return Some(PositionComponent::Side(side, LengthPercentage::parse(p, cx)));
        }
        LengthPercentage::parse(p, cx).map(PositionComponent::Offset)
    }
}

impl<K: AxisSide> ToCss for PositionComponent<K> {
    fn to_css(&self, w: &mut CssWriter) {
        match self {
            PositionComponent::Center => w.raw("center"),
            PositionComponent::Offset(offset) => offset.to_css(w),
            PositionComponent::Side(side, offset) => {
                side.to_css(w);
                if let Some(offset) = offset {
                    w.part(offset);
                }
            }
        }
    }
}

impl<K: AxisSide> ToComputed for PositionComponent<K> {
    type Computed = LengthOrPercentage;
    fn to_computed(&self, cx: &ComputeContext<'_>) -> LengthOrPercentage {
        match self {
            PositionComponent::Center => LengthOrPercentage::Percentage(50.0),
            PositionComponent::Offset(offset) => offset.to_computed(cx),
            PositionComponent::Side(side, None) => {
                LengthOrPercentage::Percentage(if side.is_far() { 100.0 } else { 0.0 })
            }
            PositionComponent::Side(side, Some(offset)) => {
                let offset = offset.to_computed(cx);
                if side.is_far() { offset.to_opposite_edge() } else { offset }
            }
        }
    }
}

/// Coordenada horizontal, como se escribió.
pub(crate) type PositionX = PositionComponent<HorizontalSide>;
/// Coordenada vertical, como se escribió.
pub(crate) type PositionY = PositionComponent<VerticalSide>;

/// Posición tal como se escribió.
#[derive(Debug, Clone, PartialEq)]
pub(crate) struct SpecifiedPosition {
    pub x: PositionX,
    pub y: PositionY,
}

/// Posición calculada. Los porcentajes se refieren al espacio que sobra, no al total.
#[derive(Debug, Clone, PartialEq)]
pub struct Position {
    /// Horizontal.
    pub x: LengthOrPercentage,
    /// Vertical.
    pub y: LengthOrPercentage,
}

impl Position {
    /// Con dos porcentajes: `Position::percent(50.0, 50.0)` es el centro.
    pub const fn percent(x: f32, y: f32) -> Position {
        Position { x: LengthOrPercentage::Percentage(x), y: LengthOrPercentage::Percentage(y) }
    }
}

/// Pieza suelta de una posición.
#[derive(Clone)]
enum Item {
    Offset(LengthPercentage),
    Center,
    X(HorizontalSide),
    Y(VerticalSide),
}

impl Item {
    fn parse(p: &mut Parser<'_>, cx: &ParseContext) -> Option<Item> {
        if p.keyword("center") {
            return Some(Item::Center);
        }
        HorizontalSide::parse(p, cx)
            .map(Item::X)
            .or_else(|| VerticalSide::parse(p, cx).map(Item::Y))
            .or_else(|| LengthPercentage::parse(p, cx).map(Item::Offset))
    }

    fn as_x(&self) -> Option<PositionX> {
        match self {
            Item::Offset(offset) => Some(PositionComponent::Offset(offset.clone())),
            Item::Center => Some(PositionComponent::Center),
            Item::X(side) => Some(PositionComponent::Side(*side, None)),
            Item::Y(_) => None,
        }
    }

    fn as_y(&self) -> Option<PositionY> {
        match self {
            Item::Offset(offset) => Some(PositionComponent::Offset(offset.clone())),
            Item::Center => Some(PositionComponent::Center),
            Item::Y(side) => Some(PositionComponent::Side(*side, None)),
            Item::X(_) => None,
        }
    }
}

impl SpecifiedPosition {
    pub const CENTER: SpecifiedPosition =
        SpecifiedPosition { x: PositionComponent::Center, y: PositionComponent::Center };

    /// La esquina superior izquierda: `0% 0%`.
    pub const ORIGIN: SpecifiedPosition = SpecifiedPosition {
        x: PositionComponent::Offset(LengthPercentage::ZERO_PERCENT),
        y: PositionComponent::Offset(LengthPercentage::ZERO_PERCENT),
    };

    /// Como en los fondos, que además admiten tres valores: `left 10px top`.
    pub fn parse_background(p: &mut Parser<'_>, cx: &ParseContext) -> Option<SpecifiedPosition> {
        SpecifiedPosition::parse_items(p, cx, true)
    }

    fn parse_items(p: &mut Parser<'_>, cx: &ParseContext, three: bool) -> Option<SpecifiedPosition> {
        let mut ahead = *p;
        let mut items: Vec<(Item, Parser<'_>)> = Vec::new();
        while items.len() < 4
            && let Some(item) = Item::parse(&mut ahead, cx)
        {
            items.push((item, ahead));
        }
        // Se queda con la forma más larga que tenga sentido.
        (1..=items.len()).rev().filter(|n| three || *n != 3).find_map(|n| {
            let shape: Vec<&Item> = items[..n].iter().map(|(item, _)| item).collect();
            let position = combine(&shape)?;
            *p = items[n - 1].1;
            Some(position)
        })
    }
}

fn combine(items: &[&Item]) -> Option<SpecifiedPosition> {
    use Item::{Center, Offset, X, Y};
    let position = |x, y| Some(SpecifiedPosition { x, y });
    match items {
        [Y(side)] => position(PositionComponent::Center, PositionComponent::Side(*side, None)),
        [only] => position(only.as_x()?, PositionComponent::Center),
        [a, b] => match (a.as_x(), b.as_y()) {
            (Some(x), Some(y)) => position(x, y),
            // `top left` sí; `top 10px` y `10px left` no.
            _ if matches!(a, Offset(_)) || matches!(b, Offset(_)) => None,
            _ => position(b.as_x()?, a.as_y()?),
        },
        [X(x), Offset(dx), Y(y), Offset(dy)] | [Y(y), Offset(dy), X(x), Offset(dx)] => {
            position(PositionComponent::Side(*x, Some(dx.clone())), PositionComponent::Side(*y, Some(dy.clone())))
        }
        [X(x), Offset(dx), y @ (Y(_) | Center)] | [y @ (Y(_) | Center), X(x), Offset(dx)] => {
            position(PositionComponent::Side(*x, Some(dx.clone())), y.as_y()?)
        }
        [Y(y), Offset(dy), x @ (X(_) | Center)] | [x @ (X(_) | Center), Y(y), Offset(dy)] => {
            position(x.as_x()?, PositionComponent::Side(*y, Some(dy.clone())))
        }
        _ => None,
    }
}

impl Parse for SpecifiedPosition {
    fn parse(p: &mut Parser<'_>, cx: &ParseContext) -> Option<Self> {
        SpecifiedPosition::parse_items(p, cx, false)
    }
}

impl ToCss for SpecifiedPosition {
    fn to_css(&self, w: &mut CssWriter) {
        self.x.to_css(w);
        w.char(' ');
        self.y.to_css(w);
    }
}

impl ToCss for Position {
    fn to_css(&self, w: &mut CssWriter) {
        self.x.to_css(w);
        w.char(' ');
        self.y.to_css(w);
    }
}

impl ToComputed for SpecifiedPosition {
    type Computed = Position;
    fn to_computed(&self, cx: &ComputeContext<'_>) -> Position {
        Position { x: self.x.to_computed(cx), y: self.y.to_computed(cx) }
    }
}

impl Magnify for Position {
    fn magnify(&mut self, factor: f32) {
        self.x.magnify(factor);
        self.y.magnify(factor);
    }
}

impl Animate for Position {
    fn animate(&self, to: &Position, blend: Blend) -> Option<Position> {
        Some(Position { x: self.x.animate(&to.x, blend)?, y: self.y.animate(&to.y, blend)? })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::syntax::with_parser;

    fn css(text: &str, three: bool) -> Option<String> {
        with_parser(text, |p| {
            let position = SpecifiedPosition::parse_items(p, &ParseContext::default(), three)?;
            p.finish()?;
            Some(position.to_css_string())
        })
    }

    #[test]
    fn formas_de_una_posicion() {
        for (text, expected) in [
            ("left", "left center"),
            ("top", "center top"),
            ("10px", "10px center"),
            ("top left", "left top"),
            ("center left", "left center"),
            ("top center", "center top"),
            ("10px top", "10px top"),
            ("left 10px", "left 10px"),
            ("bottom 10% right 2em", "right 2em bottom 10%"),
        ] {
            assert_eq!(css(text, false).as_deref(), Some(expected), "{text}");
        }
        for text in ["top 10px", "10px left", "left right", "left 10px top", "top 1px bottom 2px", "1px 2px 3px"] {
            assert_eq!(css(text, false), None, "{text}");
        }
        assert_eq!(css("left 10px top", true).as_deref(), Some("left 10px top"));
        assert_eq!(css("center left 10px", true).as_deref(), Some("left 10px center"));
        assert_eq!(css("left center 10px", true), None);
    }
}
