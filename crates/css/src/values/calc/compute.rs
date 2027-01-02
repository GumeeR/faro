//! Del árbol analizado al calculado: se resuelve todo menos los porcentajes.

use std::sync::Arc;

use super::functions::MathFunction;
use super::{CalcType, Node, Operator};
use crate::context::{ComputeContext, Dependencies};
use crate::values::anchor::AnchorFunction;
use crate::values::units::{Quantity, Unit};

/// Valor de la forma `constante + porcentaje · base`, que cubre toda la aritmética con unidades sin funciones por medio.
#[derive(Clone, Copy)]
struct Linear {
    constant: f64,
    /// `None` si no hay porcentajes; `calc(0% + 5px)` los tiene aunque valgan cero.
    percent: Option<f64>,
    ty: CalcType,
}

impl Node {
    /// Sustituye las unidades relativas y vuelve a simplificar. En el resultado solo quedan unidades canónicas y `%`.
    pub fn compute(&self, cx: &ComputeContext<'_>) -> Node {
        match self {
            Node::Literal(value, unit) => match unit.quantity() {
                Some(Quantity::Length) => Node::Literal(value * cx.px_per(*unit), Unit::Px),
                _ => self.clone(),
            },
            Node::Keyword(_) => self.clone(),
            Node::Sum(terms) => Node::sum_all(terms.iter().map(|(negative, term)| (*negative, term.compute(cx)))),
            Node::Product(factors) => factors
                .iter()
                .map(|f| f.compute(cx))
                .reduce(|a, b| Node::product(a, b, false))
                .unwrap_or(Node::number(1.0)),
            Node::Typed(op, sides) => {
                let node = Node::Typed(*op, Box::new([sides[0].compute(cx), sides[1].compute(cx)]));
                node.linear().and_then(Linear::into_node).unwrap_or(node)
            }
            Node::Call(MathFunction::SiblingIndex, _) => Node::number(f64::from(cx.sibling_index())),
            Node::Call(MathFunction::SiblingCount, _) => Node::number(f64::from(cx.sibling_count())),
            Node::Call(function, args) => {
                let args = args.iter().map(|a| a.compute(cx)).map(|a| match a.linear().and_then(Linear::into_node) {
                    Some(simple) if a.is_typed() => simple,
                    _ => a,
                });
                Node::call(*function, args.collect())
            }
            Node::Anchor(function) => {
                cx.depend(Dependencies::ANCHORS);
                Node::Anchor(Arc::new(function.compute(cx)))
            }
        }
    }

    fn linear(&self) -> Option<Linear> {
        match self {
            Node::Literal(value, Unit::Percent) => {
                Some(Linear { constant: 0.0, percent: Some(*value), ty: CalcType::of(Quantity::Length) })
            }
            Node::Literal(value, unit) => {
                let ty = unit.quantity().map_or(CalcType::NUMBER, CalcType::of);
                Some(Linear { constant: *value, percent: None, ty })
            }
            Node::Keyword(_) | Node::Call(..) | Node::Anchor(_) => None,
            Node::Sum(terms) => {
                let mut terms =
                    terms.iter().map(|(negative, t)| t.linear().map(|l| if *negative { l.scale(-1.0) } else { l }));
                let first = terms.next()??;
                terms.try_fold(first, |sum, term| sum.plus(term?))
            }
            Node::Product(factors) => {
                let mut factors = factors.iter().map(Node::linear);
                let first = factors.next()??;
                factors.try_fold(first, |product, factor| product.times(factor?))
            }
            Node::Typed(op, sides) => {
                let (left, right) = (sides[0].linear()?, sides[1].linear()?);
                match op {
                    Operator::Add => left.plus(right),
                    Operator::Subtract => left.plus(right.scale(-1.0)),
                    Operator::Multiply => left.times(right),
                    Operator::Divide => left.over(right),
                }
            }
        }
    }

    /// Valor numérico de un árbol calculado, en su unidad canónica, con los porcentajes referidos a `base`.
    pub fn evaluate(&self, base: f64) -> f64 {
        match self {
            Node::Literal(value, Unit::Percent) => value * base / 100.0,
            Node::Literal(value, _) => *value,
            // Las palabras se sustituyen antes; una suelta no significa nada.
            Node::Keyword(_) => 0.0,
            Node::Sum(terms) => {
                terms.iter().map(|(negative, t)| if *negative { -t.evaluate(base) } else { t.evaluate(base) }).sum()
            }
            Node::Product(factors) => factors.iter().map(|f| f.evaluate(base)).product(),
            Node::Typed(op, sides) => {
                let (left, right) = (sides[0].evaluate(base), sides[1].evaluate(base));
                match op {
                    Operator::Add => left + right,
                    Operator::Subtract => left - right,
                    Operator::Multiply => left * right,
                    Operator::Divide => left / right,
                }
            }
            Node::Call(function, args) => {
                let degrees = matches!(args.first(), Some(a) if a.is_angle());
                let values: Vec<f64> = args.iter().map(|a| a.evaluate(base)).collect();
                function.apply(&values, degrees)
            }
            // También se sustituyen antes. Donde no se ha hecho es que no hay ancla.
            Node::Anchor(function) => function.fallback_node().map_or(0.0, |fallback| fallback.evaluate(base)),
        }
    }

    fn is_angle(&self) -> bool {
        match self {
            Node::Literal(_, unit) => *unit == Unit::Deg,
            Node::Keyword(_) | Node::Anchor(_) => false,
            Node::Sum(terms) => terms.first().is_some_and(|(_, t)| t.is_angle()),
            Node::Product(items) => items.iter().any(Node::is_angle),
            Node::Typed(..) => self.linear().is_some_and(|l| l.ty == CalcType::of(Quantity::Angle)),
            Node::Call(function, args) => {
                function.returns_angle() || (!function.returns_number() && args.first().is_some_and(Node::is_angle))
            }
        }
    }

    /// Sustituye una palabra por un valor: `size` por el tamaño de verdad, `r` por el canal rojo.
    pub fn substitute(&self, value: &impl Fn(super::Keyword) -> Node) -> Node {
        let leaf = &mut |leaf: &Node| match leaf {
            Node::Keyword(keyword) => Some(value(*keyword)),
            other => Some(other.clone()),
        };
        self.rewrite(leaf).unwrap_or_else(|| self.clone())
    }

    /// Cambia las preguntas sobre anclas por lo que se conteste. `None` si alguna se queda sin respuesta: entonces no vale nada.
    pub fn answer(&self, answer: &mut impl FnMut(&AnchorFunction) -> Option<Node>) -> Option<Node> {
        self.rewrite(&mut |leaf| match leaf {
            Node::Anchor(function) => answer(function),
            other => Some(other.clone()),
        })
    }

    /// El mismo árbol con otras hojas, vuelto a simplificar. `None` si alguna falta.
    fn rewrite(&self, leaf: &mut impl FnMut(&Node) -> Option<Node>) -> Option<Node> {
        Some(match self {
            Node::Literal(..) | Node::Keyword(_) | Node::Anchor(_) => leaf(self)?,
            Node::Sum(terms) => {
                let terms: Option<Vec<_>> =
                    terms.iter().map(|(negative, t)| Some((*negative, t.rewrite(leaf)?))).collect();
                Node::sum_all(terms?)
            }
            Node::Product(factors) => {
                let factors: Option<Vec<Node>> = factors.iter().map(|f| f.rewrite(leaf)).collect();
                factors?.into_iter().reduce(|a, b| Node::product(a, b, false)).unwrap_or(Node::number(1.0))
            }
            Node::Typed(op, sides) => Node::Typed(*op, Box::new([sides[0].rewrite(leaf)?, sides[1].rewrite(leaf)?])),
            Node::Call(function, args) => {
                Node::call(*function, args.iter().map(|a| a.rewrite(leaf)).collect::<Option<_>>()?)
            }
        })
    }
}

impl Linear {
    fn scale(self, k: f64) -> Linear {
        Linear { constant: self.constant * k, percent: self.percent.map(|p| p * k), ..self }
    }

    fn plus(self, o: Linear) -> Option<Linear> {
        let percent = match (self.percent, o.percent) {
            (None, None) => None,
            (a, b) => Some(a.unwrap_or(0.0) + b.unwrap_or(0.0)),
        };
        Some(Linear { constant: self.constant + o.constant, percent, ty: self.ty })
    }

    fn times(self, o: Linear) -> Option<Linear> {
        let ty = self.ty.times(o.ty);
        match (self.percent, o.percent) {
            (_, None) => Some(Linear { ty, ..self.scale(o.constant) }),
            (None, _) => Some(Linear { ty, ..o.scale(self.constant) }),
            _ => None,
        }
    }

    fn over(self, o: Linear) -> Option<Linear> {
        let ty = self.ty.over(o.ty);
        match (self.percent, o.percent) {
            (_, None) => {
                Some(Linear { constant: self.constant / o.constant, percent: self.percent.map(|p| p / o.constant), ty })
            }
            // La base se cancela si no hay parte fija.
            (Some(a), Some(b)) if self.constant == 0.0 && o.constant == 0.0 => {
                Some(Linear { constant: a / b, percent: None, ty })
            }
            _ => None,
        }
    }

    fn into_node(self) -> Option<Node> {
        let units = [Unit::Px, Unit::Deg, Unit::S, Unit::Hz, Unit::Dppx, Unit::Fr, Unit::Percent];
        let unit = if self.ty == CalcType::NUMBER {
            Unit::Number
        } else {
            units.into_iter().find(|u| u.quantity().map(CalcType::of) == Some(self.ty))?
        };
        // Un porcentaje siempre es una longitud: `100% / 1px` es un número que no se puede escribir de otra forma.
        if self.percent.is_some() && unit != Unit::Px {
            return None;
        }
        let constant = Node::Literal(self.constant, unit);
        Some(match self.percent {
            None => constant,
            Some(percent) if self.constant == 0.0 => Node::Literal(percent, Unit::Percent),
            Some(percent) => Node::sum(Node::Literal(percent, Unit::Percent), constant, false),
        })
    }
}
