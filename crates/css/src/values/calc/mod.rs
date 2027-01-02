//! `calc()` y las demás funciones matemáticas (CSS Values 4 §10).
//!
//! El árbol se simplifica mientras se construye, con las mismas reglas que Chromium, porque el resultado se ve desde
//! JavaScript: `calc(1px + 2em)` se lee de vuelta como `calc(2em + 1px)`. Hay dos momentos en que se construye: al analizar,
//! cuando `em` y `vw` son incógnitas, y al calcular el estilo, cuando solo los porcentajes pueden seguir sin resolver.

mod compute;
mod functions;
mod parse;

pub(crate) use functions::MathFunction;
pub(crate) use parse::{CalcSyntax, PercentBasis, parse_math, parse_sum_inside};

use std::sync::Arc;

use super::Magnify;
use super::anchor::AnchorFunction;
use super::units::{Quantity, Unit};
use super::writer::{CssWriter, ToCss};

/// Tipo de una expresión: el exponente de cada magnitud. Un número tiene todos a cero; `1px * 1px` tiene un 2 en la longitud.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub(crate) struct CalcType([i8; 7]);

impl CalcType {
    pub const NUMBER: CalcType = CalcType([0; 7]);

    pub const fn of(quantity: Quantity) -> CalcType {
        let mut powers = [0; 7];
        powers[quantity as usize] = 1;
        CalcType(powers)
    }

    fn combine(self, other: CalcType, f: impl Fn(i8, i8) -> i8) -> CalcType {
        CalcType(std::array::from_fn(|i| f(self.0[i], other.0[i])))
    }

    fn times(self, other: CalcType) -> CalcType {
        self.combine(other, i8::saturating_add)
    }

    fn over(self, other: CalcType) -> CalcType {
        self.combine(other, i8::saturating_sub)
    }
}

/// Palabra que dentro de `calc()` hace de número: `size` en `calc-size()`, y los canales en los colores relativos.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Keyword {
    Size,
    /// Canal del color de origen, por posición; el 3 es el alfa.
    Channel(u8, &'static str),
}

/// Operación entre magnitudes que no se simplifica, como `1em / 1px`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Operator {
    Add,
    Subtract,
    Multiply,
    Divide,
}

/// Expresión matemática simplificada.
#[derive(Debug, Clone, PartialEq)]
pub(crate) enum Node {
    Literal(f64, Unit),
    Keyword(Keyword),
    /// Suma de términos; el booleano dice si ese término se resta. Primero van los literales, ordenados por unidad.
    Sum(Vec<(bool, Node)>),
    /// Producto con el literal, si lo hay, delante. Como mucho un factor no es un número.
    Product(Vec<Node>),
    /// Operación con división o producto de magnitudes, que se deja como se escribió.
    Typed(Operator, Box<[Node; 2]>),
    Call(MathFunction, Vec<Node>),
    /// Una medida de un ancla.
    Anchor(Arc<AnchorFunction>),
}

/// Suma a medio hacer. Se le van añadiendo términos y se ordena una sola vez, al acabar.
#[derive(Default)]
struct Sum {
    /// Un literal por unidad.
    literals: Vec<(f64, Unit)>,
    others: Vec<(bool, Node)>,
}

impl Sum {
    /// Suma o resta un término a los que ya hay.
    fn add(&mut self, term: Node, subtract: bool) {
        // Una operación que no se simplifica no se mezcla con nada: es ella sola un lado de la siguiente.
        if term.is_typed() || matches!(&self.others[..], [(false, only)] if only.is_typed()) {
            let left = std::mem::take(self).finish();
            let op = if subtract { Operator::Subtract } else { Operator::Add };
            self.others.push((false, Node::Typed(op, Box::new([left, term]))));
        } else {
            self.flatten(term, subtract);
        }
    }

    /// Añade un nodo; si es otra suma, sus términos.
    fn flatten(&mut self, node: Node, negative: bool) {
        match node {
            Node::Sum(terms) => terms.into_iter().for_each(|(flip, term)| self.flatten(term, flip != negative)),
            Node::Literal(value, unit) => {
                let value = if negative { -value } else { value };
                match self.literals.iter_mut().find(|(_, u)| *u == unit) {
                    Some((sum, _)) => *sum += value,
                    None => self.literals.push((value, unit)),
                }
            }
            other => self.others.push((negative, other)),
        }
    }

    fn finish(mut self) -> Node {
        self.literals.sort_by_key(|(_, unit)| match unit {
            Unit::Number => (0, ""),
            Unit::Percent => (1, ""),
            unit => (2, unit.name()),
        });
        let literals = self.literals.into_iter().map(|(value, unit)| (false, Node::Literal(value, unit)));
        let terms: Vec<(bool, Node)> = literals.chain(self.others).collect();
        match <[(bool, Node); 1]>::try_from(terms) {
            Ok([(false, only)]) => only,
            Ok(term) => Node::Sum(term.into()),
            Err(terms) => Node::Sum(terms),
        }
    }
}

impl Magnify for Node {
    /// Longitud a longitud, y no multiplicando el resultado: los porcentajes de la cuenta se refieren a algo que ya ha crecido.
    fn magnify(&mut self, factor: f32) {
        match self {
            Node::Literal(value, Unit::Px) => *value *= f64::from(factor),
            Node::Literal(..) | Node::Keyword(_) => {}
            Node::Sum(terms) => terms.iter_mut().for_each(|(_, term)| term.magnify(factor)),
            Node::Product(nodes) | Node::Call(_, nodes) => nodes.magnify(factor),
            Node::Typed(_, sides) => sides.magnify(factor),
            Node::Anchor(function) => Arc::make_mut(function).magnify(factor),
        }
    }
}

impl Node {
    pub fn number(value: f64) -> Node {
        Node::Literal(value, Unit::Number)
    }

    /// Verdadero si es un número pelado.
    fn as_number(&self) -> Option<f64> {
        if let Node::Literal(v, Unit::Number) = self { Some(*v) } else { None }
    }

    fn is_typed(&self) -> bool {
        matches!(self, Node::Typed(..))
    }

    /// `left + right`, o `left - right`.
    pub fn sum(left: Node, right: Node, subtract: bool) -> Node {
        Node::sum_all([(false, left), (subtract, right)])
    }

    /// La suma de unos términos; el booleano dice si ese se resta.
    fn sum_all(terms: impl IntoIterator<Item = (bool, Node)>) -> Node {
        let mut terms = terms.into_iter();
        let mut sum = Sum::default();
        if let Some((subtract, first)) = terms.next() {
            sum.flatten(first, subtract);
        }
        terms.for_each(|(subtract, term)| sum.add(term, subtract));
        sum.finish()
    }

    /// `left * right`. Quien llama ya sabe si alguno de los dos no es un número.
    fn product(left: Node, right: Node, both_dimensions: bool) -> Node {
        // `a * (1 / b)` se lee como `a / b`.
        if let Node::Typed(Operator::Divide, sides) = &right
            && sides[0].as_number() == Some(1.0)
        {
            let [_, divisor] = *sides.clone();
            return Node::Typed(Operator::Divide, Box::new([left, divisor]));
        }
        if both_dimensions || left.is_typed() || right.is_typed() {
            return Node::Typed(Operator::Multiply, Box::new([left, right]));
        }
        let mut scale = 1.0;
        let mut dimension: Option<(f64, Unit)> = None;
        let mut others = Vec::new();
        for side in [left, right] {
            for factor in if let Node::Product(factors) = side { factors } else { vec![side] } {
                match factor {
                    Node::Literal(v, Unit::Number) => scale *= v,
                    Node::Literal(v, unit) => dimension = Some((v, unit)),
                    other => others.push(other),
                }
            }
        }
        if let Some((value, unit)) = dimension {
            others.insert(0, Node::Literal(value * scale, unit));
        } else if others.is_empty() {
            return Node::number(scale);
        } else if let [Node::Sum(terms)] = &mut others[..]
            && terms.iter().all(|(_, t)| matches!(t, Node::Literal(..)))
        {
            for (_, term) in terms {
                if let Node::Literal(value, _) = term {
                    *value *= scale;
                }
            }
        } else if scale != 1.0 {
            others.insert(0, Node::number(scale));
        }
        match <[Node; 1]>::try_from(others) {
            Ok([only]) => only,
            Err(others) => Node::Product(others),
        }
    }

    /// `left / right`.
    fn quotient(left: Node, right: Node) -> Node {
        match (&left, right.as_number()) {
            (Node::Literal(a, unit), Some(b)) => Node::Literal(a / b, *unit),
            (_, Some(b)) => Node::product(left, Node::number(1.0 / b), false),
            _ => Node::Typed(Operator::Divide, Box::new([left, right])),
        }
    }

    /// Verdadero si algún literal o palabra del árbol cumple la condición.
    pub fn any(&self, test: &impl Fn(&Node) -> bool) -> bool {
        match self {
            Node::Literal(..) | Node::Keyword(_) => test(self),
            Node::Anchor(function) => test(self) || function.fallback_node().is_some_and(|fallback| fallback.any(test)),
            Node::Sum(terms) => terms.iter().any(|(_, t)| t.any(test)),
            Node::Product(items) | Node::Call(_, items) => items.iter().any(|n| n.any(test)),
            Node::Typed(_, sides) => sides.iter().any(|n| n.any(test)),
        }
    }

    /// Escribe el árbol sin el `calc()` de fuera: así aparece dentro de otra función.
    pub fn write_inner(&self, w: &mut CssWriter) {
        self.write(w, false);
    }

    fn write(&self, w: &mut CssWriter, nested: bool) {
        let parens = nested && matches!(self, Node::Sum(_) | Node::Product(_) | Node::Typed(..));
        if parens {
            w.char('(');
        }
        match self {
            Node::Literal(value, unit) => write_literal(w, *value, *unit),
            Node::Keyword(Keyword::Size) => w.raw("size"),
            Node::Keyword(Keyword::Channel(_, name)) => w.raw(name),
            Node::Sum(terms) => {
                for (i, (negative, term)) in terms.iter().enumerate() {
                    // Un literal negativo se escribe restando: `50% - 10px` y no `50% + -10px`. El cero también guarda su signo.
                    if let Node::Literal(value, unit) = term {
                        let minus = i > 0 && value.is_sign_negative();
                        if i > 0 {
                            w.raw(if minus { " - " } else { " + " });
                        }
                        write_literal(w, if minus { -value } else { *value }, *unit);
                        continue;
                    }
                    match (i, negative) {
                        (0, false) => {}
                        (0, true) => w.raw("-1 * "),
                        (_, true) => w.raw(" - "),
                        (_, false) => w.raw(" + "),
                    }
                    term.write(w, true);
                }
            }
            Node::Product(factors) => {
                for (i, factor) in factors.iter().enumerate() {
                    if i > 0 {
                        w.raw(" * ");
                    }
                    factor.write(w, true);
                }
            }
            Node::Typed(op, sides) => {
                sides[0].write(w, true);
                w.raw(match op {
                    Operator::Add => " + ",
                    Operator::Subtract => " - ",
                    Operator::Multiply => " * ",
                    Operator::Divide => " / ",
                });
                sides[1].write(w, true);
            }
            Node::Call(function, args) => function.write(w, args),
            Node::Anchor(function) => function.write(w),
        }
        if parens {
            w.char(')');
        }
    }
}

fn write_literal(w: &mut CssWriter, value: f64, unit: Unit) {
    w.number(value);
    if value.is_finite() || unit == Unit::Number {
        w.raw(unit.name());
    } else {
        // `infinitypx` no se podría volver a leer.
        w.raw(" * 1");
        w.raw(unit.name());
    }
}

impl ToCss for Node {
    /// Como valor suelto: con `calc()` alrededor, salvo que ya sea una función de comparación.
    fn to_css(&self, w: &mut CssWriter) {
        let bare =
            matches!(self, Node::Call(function, _) if function.stands_alone()) || matches!(self, Node::Anchor(_));
        if bare {
            return self.write(w, false);
        }
        w.raw("calc(");
        self.write(w, false);
        w.char(')');
    }
}

impl Node {
    /// El nodo multiplicado por un número.
    pub fn scaled(self, factor: f64) -> Node {
        Node::product(Node::number(factor), self, false)
    }
}
