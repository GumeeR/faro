//! Condiciones con `not`, `and` y `or` (Media Queries 4 §3), la gramática que comparten `@media`, `@supports` y `@container`.

mod container;
mod features;
mod media;
mod supports;

use std::fmt::{self, Display, Formatter};

pub use container::{Container, ContainerAxes};
pub(crate) use container::{ContainerCondition, StyleFeature, StyleQuery};
pub use media::{Device, MediaList, MediaType};
pub use supports::supports_condition;
pub(crate) use supports::{FONT_FORMATS, FONT_TECHNOLOGIES, evaluate_supports, evaluate_supports_test};

use crate::syntax::{Parser, Token, is_any_value};

/// Verdadero, falso o no se sabe. Lo que no se entiende no se puede dar por falso: su negación tampoco sería cierta.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Truth {
    True,
    False,
    Unknown,
}

impl Truth {
    fn not(self) -> Truth {
        match self {
            Truth::True => Truth::False,
            Truth::False => Truth::True,
            Truth::Unknown => Truth::Unknown,
        }
    }

    pub fn is_true(self) -> bool {
        self == Truth::True
    }
}

impl From<bool> for Truth {
    fn from(value: bool) -> Truth {
        if value { Truth::True } else { Truth::False }
    }
}

/// Condición cuyas hojas son de tipo `T`.
#[derive(Debug, Clone, PartialEq)]
pub(crate) enum Condition<T> {
    Not(Box<Condition<T>>),
    And(Vec<Condition<T>>),
    Or(Vec<Condition<T>>),
    /// Otra condición entre paréntesis.
    Group(Box<Condition<T>>),
    Leaf(T),
    /// Algo entre paréntesis que no se entiende, por si lo entiende alguien en el futuro. Guarda su texto.
    Unknown(Box<str>),
}

/// Lo que puede ser una hoja: `(…)` o `nombre(…)`.
#[derive(Clone, Copy)]
pub(crate) enum Enclosed<'a> {
    Parentheses(Parser<'a>),
    Function(&'a str, Parser<'a>),
}

impl<T> Condition<T> {
    /// Lee una condición que ocupa todo lo que queda. `leaf` intenta entender lo que hay entre unos paréntesis.
    pub fn parse(mut p: Parser<'_>, leaf: &mut dyn FnMut(Enclosed<'_>) -> Option<T>) -> Option<Condition<T>> {
        let condition = Condition::parse_until(&mut p, leaf, true)?;
        p.finish()?;
        Some(condition)
    }

    /// Lee una condición. Sin `allow_or` no se admite ningún `or` en el primer nivel, que es lo que pide `screen and …`.
    pub fn parse_until(
        p: &mut Parser<'_>,
        leaf: &mut dyn FnMut(Enclosed<'_>) -> Option<T>,
        allow_or: bool,
    ) -> Option<Condition<T>> {
        if p.keyword("not") {
            return Some(Condition::Not(Box::new(Condition::enclosed(p, leaf)?)));
        }
        let first = Condition::enclosed(p, leaf)?;
        // No se pueden mezclar `and` y `or` sin paréntesis: el primero que aparece decide.
        for (word, build) in [("and", Condition::And as fn(Vec<Condition<T>>) -> Condition<T>), ("or", Condition::Or)] {
            if (word == "or" && !allow_or) || !p.keyword(word) {
                continue;
            }
            let mut all = vec![first, Condition::enclosed(p, leaf)?];
            while p.keyword(word) {
                all.push(Condition::enclosed(p, leaf)?);
            }
            return Some(build(all));
        }
        Some(first)
    }

    fn enclosed(p: &mut Parser<'_>, leaf: &mut dyn FnMut(Enclosed<'_>) -> Option<T>) -> Option<Condition<T>> {
        p.skip_space();
        let start = *p;
        let (inside, found) = if let Some((name, args)) = p.function() {
            (args, leaf(Enclosed::Function(name, args)).map(Condition::Leaf))
        } else {
            let inside = p.block(&Token::OpenParen)?;
            let group = Condition::parse(inside, leaf).map(|condition| Condition::Group(Box::new(condition)));
            (inside, group.or_else(|| leaf(Enclosed::Parentheses(inside)).map(Condition::Leaf)))
        };
        found.or_else(|| is_any_value(inside).then(|| Condition::Unknown(p.raw_since(&start).into())))
    }

    /// Evalúa la condición sabiendo lo que vale cada hoja.
    pub fn evaluate(&self, leaf: &mut dyn FnMut(&T) -> Truth) -> Truth {
        match self {
            Condition::Not(inside) => inside.evaluate(leaf).not(),
            Condition::Group(inside) => inside.evaluate(leaf),
            Condition::And(all) => fold(all, leaf, Truth::False),
            Condition::Or(all) => fold(all, leaf, Truth::True),
            Condition::Leaf(value) => leaf(value),
            Condition::Unknown(_) => Truth::Unknown,
        }
    }

    /// Verdadero si hay algo que no se entiende.
    pub fn has_unknown(&self) -> bool {
        match self {
            Condition::Not(inside) | Condition::Group(inside) => inside.has_unknown(),
            Condition::And(all) | Condition::Or(all) => all.iter().any(Condition::has_unknown),
            Condition::Leaf(_) => false,
            Condition::Unknown(_) => true,
        }
    }

    /// Verdadero si alguna hoja cumple algo.
    pub fn any(&self, test: &mut dyn FnMut(&T) -> bool) -> bool {
        match self {
            Condition::Not(inside) | Condition::Group(inside) => inside.any(test),
            Condition::And(all) | Condition::Or(all) => all.iter().any(|condition| condition.any(test)),
            Condition::Leaf(value) => test(value),
            Condition::Unknown(_) => false,
        }
    }
}

/// `and` y `or`: uno que valga `decisive` decide el resultado, y si no, uno desconocido lo deja sin saber.
fn fold<T>(all: &[Condition<T>], leaf: &mut dyn FnMut(&T) -> Truth, decisive: Truth) -> Truth {
    let mut out = decisive.not();
    for condition in all {
        match condition.evaluate(leaf) {
            truth if truth == decisive => return decisive,
            Truth::Unknown => out = Truth::Unknown,
            _ => {}
        }
    }
    out
}

impl<T: Display> Display for Condition<T> {
    fn fmt(&self, f: &mut Formatter<'_>) -> fmt::Result {
        let joined = |f: &mut Formatter<'_>, all: &[Condition<T>], word: &str| {
            all.iter().enumerate().try_for_each(|(i, condition)| {
                if i > 0 {
                    f.write_str(word)?;
                }
                condition.fmt(f)
            })
        };
        match self {
            Condition::Not(inside) => write!(f, "not {inside}"),
            Condition::And(all) => joined(f, all, " and "),
            Condition::Or(all) => joined(f, all, " or "),
            Condition::Group(inside) => write!(f, "({inside})"),
            Condition::Leaf(value) => value.fmt(f),
            Condition::Unknown(text) => f.write_str(text),
        }
    }
}
