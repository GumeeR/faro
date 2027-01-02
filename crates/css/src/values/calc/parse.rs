//! Del texto al árbol, comprobando que las unidades cuadran.

use std::sync::Arc;

use super::functions::{MathFunction, RoundingStrategy};
use super::{CalcType, Keyword, Node};
use crate::syntax::{Parser, Token};
use crate::values::anchor::{AnchorFunction, AnchorUse};
use crate::values::units::{Quantity, Unit};

/// Contra qué se resuelven los porcentajes donde aparece la expresión.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum PercentBasis {
    /// Son una magnitud aparte: `calc(1px + 10%)` no cuadra.
    Itself,
    /// Son parte de otra magnitud: longitudes en `width`, ángulos en `conic-gradient()`.
    Resolved(Quantity),
}

/// Lo que admite una expresión además de números.
#[derive(Debug, Clone, Copy)]
pub(crate) struct CalcSyntax<'k> {
    pub percent: PercentBasis,
    /// Palabras que hacen de valor, con su tipo.
    pub keywords: &'k [(&'static str, Keyword, CalcType)],
    /// Qué se puede preguntar sobre un ancla.
    pub anchors: AnchorUse,
}

impl CalcSyntax<'_> {
    pub const fn new(percent: PercentBasis) -> Self {
        CalcSyntax { percent, keywords: &[], anchors: AnchorUse::Nothing }
    }
}

/// Pisos que puede tener el árbol. A los paréntesis ya les pone tope el analizador, pero `1px / 1px / 1px…` crece sin ellos, y casi
/// todo lo que se hace con un árbol gasta pila por cada piso.
const MAX_HEIGHT: u16 = 256;

/// Expresión con lo que hace falta saber para juntarla con otra.
struct Typed {
    node: Node,
    ty: CalcType,
    height: u16,
}

impl Typed {
    fn leaf(node: Node, ty: CalcType) -> Typed {
        Typed { node, ty, height: 1 }
    }

    /// Una que se apoya en otras. `None` si sale demasiado alta.
    fn over(node: Node, ty: CalcType, below: u16) -> Option<Typed> {
        (below < MAX_HEIGHT).then_some(Typed { node, ty, height: below + 1 })
    }
}

/// Lee una función matemática entera si es lo que viene.
pub(crate) fn parse_math(p: &mut Parser<'_>, syntax: &CalcSyntax<'_>) -> Option<(Node, CalcType)> {
    p.attempt(|p| {
        let (name, mut args) = p.function()?;
        let typed = function(name, &mut args, syntax)?;
        Some((typed.node, typed.ty))
    })
}

/// Lee una suma que ocupa todo lo que queda: los argumentos de `calc-size()` y parecidos.
pub(crate) fn parse_sum_inside(p: &mut Parser<'_>, syntax: &CalcSyntax<'_>) -> Option<(Node, CalcType)> {
    let typed = sum(p, syntax)?;
    Some((typed.node, typed.ty))
}

fn sum(p: &mut Parser<'_>, syntax: &CalcSyntax<'_>) -> Option<Typed> {
    let first = product(p, syntax)?;
    let ty = first.ty;
    // Los términos de una suma están todos en el mismo piso, pero a partir del primero que no se puede mezclar se van apilando.
    let (mut height, mut stacked) = (first.height, first.node.is_typed());
    let mut terms = vec![(false, first.node)];
    loop {
        // El `+` y el `-` llevan espacio a ambos lados: `1px -2px` son dos números, no una resta.
        let mut ahead = *p;
        let spaced = ahead.skip_space();
        let subtract = match ahead.next_raw() {
            Some(Token::Delim('+')) => false,
            Some(Token::Delim('-')) => true,
            _ => break,
        };
        if !spaced || !ahead.skip_space() {
            return None;
        }
        let term = product(&mut ahead, syntax).filter(|term| term.ty == ty)?;
        stacked |= term.node.is_typed();
        height = height.max(term.height) + u16::from(stacked);
        if height > MAX_HEIGHT {
            return None;
        }
        terms.push((subtract, term.node));
        *p = ahead;
    }
    if terms.len() == 1 {
        return terms.pop().map(|(_, node)| Typed { node, ty, height });
    }
    Typed::over(Node::sum_all(terms), ty, height)
}

fn product(p: &mut Parser<'_>, syntax: &CalcSyntax<'_>) -> Option<Typed> {
    let mut left = value(p, syntax)?;
    loop {
        let divides = p.delim('/');
        if !divides && !p.delim('*') {
            return Some(left);
        }
        let right = value(p, syntax)?;
        let (node, ty) = if divides {
            (Node::quotient(left.node, right.node), left.ty.over(right.ty))
        } else {
            let both = left.ty != CalcType::NUMBER && right.ty != CalcType::NUMBER;
            (Node::product(left.node, right.node, both), left.ty.times(right.ty))
        };
        let height = left.height.max(right.height);
        left = if node.is_typed() { Typed::over(node, ty, height)? } else { Typed { node, ty, height } };
    }
}

fn value(p: &mut Parser<'_>, syntax: &CalcSyntax<'_>) -> Option<Typed> {
    let literal = |value: f64, unit: Unit| {
        let ty = match unit.quantity() {
            None => CalcType::NUMBER,
            Some(Quantity::Percent) => CalcType::of(match syntax.percent {
                PercentBasis::Itself => Quantity::Percent,
                PercentBasis::Resolved(quantity) => quantity,
            }),
            Some(quantity) => CalcType::of(quantity),
        };
        let node = match unit.to_canonical(value) {
            Some(canonical) => Node::Literal(canonical, unit.canonical()),
            None => Node::Literal(value, unit),
        };
        Typed::leaf(node, ty)
    };
    if let Some(mut inner) = p.block(&Token::OpenParen) {
        let typed = sum(&mut inner, syntax)?;
        inner.finish()?;
        return Some(typed);
    }
    if let Some((name, mut args)) = p.function() {
        return function(name, &mut args, syntax);
    }
    match p.next()? {
        Token::Number(n) => Some(literal(n.value, Unit::Number)),
        Token::Percentage(n) => Some(literal(n.value, Unit::Percent)),
        Token::Dimension(n, unit) => Some(literal(n.value, Unit::from_name(unit)?)),
        Token::Ident(name) => {
            if let Some((_, keyword, ty)) = syntax.keywords.iter().find(|(word, ..)| name.eq_ignore_ascii_case(word)) {
                return Some(Typed::leaf(Node::Keyword(*keyword), *ty));
            }
            let constant = [
                ("e", std::f64::consts::E),
                ("pi", std::f64::consts::PI),
                ("infinity", f64::INFINITY),
                ("-infinity", f64::NEG_INFINITY),
                ("nan", f64::NAN),
            ]
            .into_iter()
            .find_map(|(word, v)| name.eq_ignore_ascii_case(word).then_some(v))?;
            Some(literal(constant, Unit::Number))
        }
        _ => None,
    }
}

/// Lee los argumentos de una función ya abierta y comprueba sus tipos.
fn function(name: &str, args: &mut Parser<'_>, syntax: &CalcSyntax<'_>) -> Option<Typed> {
    if name.eq_ignore_ascii_case("calc") || name.eq_ignore_ascii_case("-webkit-calc") {
        let typed = sum(args, syntax)?;
        args.finish()?;
        return Some(typed);
    }
    if let Some(function) = AnchorFunction::parse(name, args, syntax.anchors) {
        return Some(Typed::leaf(Node::Anchor(Arc::new(function)), CalcType::of(Quantity::Length)));
    }
    let mut f = MathFunction::from_name(name)?;
    match f {
        MathFunction::SiblingIndex | MathFunction::SiblingCount => {
            args.finish()?;
            return Some(Typed::leaf(Node::Call(f, Vec::new()), CalcType::NUMBER));
        }
        MathFunction::Clamp => return clamp(args, syntax),
        MathFunction::Round(_) => {
            let strategy = [
                ("nearest", RoundingStrategy::Nearest),
                ("up", RoundingStrategy::Up),
                ("down", RoundingStrategy::Down),
                ("to-zero", RoundingStrategy::ToZero),
            ]
            .into_iter()
            .find_map(|(word, s)| args.keyword(word).then_some(s));
            if let Some(strategy) = strategy {
                f = MathFunction::Round(strategy);
                if !args.comma() {
                    return None;
                }
            }
        }
        _ => {}
    }
    let mut items = args.comma_list(|p| sum(p, syntax))?;
    let ty = items[0].ty;
    if items.iter().any(|t| t.ty != ty) {
        return None;
    }
    let number = CalcType::NUMBER;
    let (valid, result) = match f {
        MathFunction::Min | MathFunction::Max | MathFunction::Hypot => (true, ty),
        MathFunction::Round(_) => {
            if items.len() == 1 && ty == number {
                items.push(Typed::leaf(Node::number(1.0), ty));
            }
            (items.len() == 2, ty)
        }
        MathFunction::Mod | MathFunction::Rem => (items.len() == 2, ty),
        MathFunction::Sin | MathFunction::Cos | MathFunction::Tan => {
            (items.len() == 1 && (ty == number || ty == CalcType::of(Quantity::Angle)), number)
        }
        MathFunction::Asin | MathFunction::Acos | MathFunction::Atan => {
            (items.len() == 1 && ty == number, CalcType::of(Quantity::Angle))
        }
        MathFunction::Atan2 => {
            (items.len() == 2 && ty != CalcType::of(Quantity::Percent), CalcType::of(Quantity::Angle))
        }
        MathFunction::Pow => (items.len() == 2 && ty == number, number),
        MathFunction::Sqrt | MathFunction::Exp => (items.len() == 1 && ty == number, number),
        MathFunction::Log => (items.len() <= 2 && ty == number, number),
        MathFunction::Abs => (items.len() == 1, ty),
        MathFunction::Sign => (items.len() == 1, number),
        MathFunction::Progress => (items.len() == 3, number),
        MathFunction::Clamp | MathFunction::SiblingIndex | MathFunction::SiblingCount => (false, number),
    };
    let below = items.iter().map(|t| t.height).max().unwrap_or_default();
    let args = || items.into_iter().map(|t| t.node).collect();
    valid.then(|| Typed::over(Node::call(f, args()), result, below)).flatten()
}

/// `clamp()`, donde cualquiera de los dos topes puede ser `none`.
fn clamp(args: &mut Parser<'_>, syntax: &CalcSyntax<'_>) -> Option<Typed> {
    let bound = |p: &mut Parser<'_>| if p.keyword("none") { Some(None) } else { sum(p, syntax).map(Some) };
    let low = bound(args)?;
    args.comma().then_some(())?;
    let value = sum(args, syntax)?;
    args.comma().then_some(())?;
    let high = bound(args)?;
    args.finish()?;
    let ty = value.ty;
    if low.iter().chain(&high).any(|t| t.ty != ty) {
        return None;
    }
    let below = low.iter().chain(&high).fold(value.height, |below, bound| below.max(bound.height));
    let node = match (low, high) {
        (Some(low), Some(high)) => Node::call(MathFunction::Clamp, vec![low.node, value.node, high.node]),
        (Some(low), None) => Node::call(MathFunction::Max, vec![low.node, value.node]),
        (None, Some(high)) => Node::call(MathFunction::Min, vec![value.node, high.node]),
        (None, None) => value.node,
    };
    Typed::over(node, ty, below)
}
