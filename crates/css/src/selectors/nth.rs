//! `An+B`: las fórmulas de `:nth-child()` (CSS Syntax 3 §6).

use faro_base::hash::HashMap;
use std::cell::RefCell;
use std::fmt;

use super::Element;
use crate::syntax::{NumberToken, Parser, Token};

/// Fórmula `An+B`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub(crate) struct AnPlusB {
    pub a: i32,
    pub b: i32,
}

impl AnPlusB {
    /// Verdadero si hay algún `n ≥ 0` con el que la fórmula da ese puesto.
    pub fn matches(self, index: i32) -> bool {
        let (a, distance) = (i64::from(self.a), i64::from(index) - i64::from(self.b));
        if a == 0 { distance == 0 } else { distance % a == 0 && distance / a >= 0 }
    }

    /// Lee una fórmula. El tokenizador parte `2n-1` de formas insospechadas: es una dimensión con unidad `n-1`, y `n- 1` es un
    /// identificador y un número. Por eso hay tantos casos.
    pub fn parse(p: &mut Parser<'_>) -> Option<AnPlusB> {
        if p.keyword("odd") {
            return Some(AnPlusB { a: 2, b: 1 });
        }
        if p.keyword("even") {
            return Some(AnPlusB { a: 2, b: 0 });
        }
        p.skip_space();
        let plus = p.peek_raw() == Some(&Token::Delim('+'));
        if plus {
            p.next_raw();
            // Detrás del signo suelto tiene que venir la `n`, y pegada.
            if !matches!(p.peek_raw(), Some(Token::Ident(name)) if name.starts_with(['n', 'N'])) {
                return None;
            }
        }
        match p.next()? {
            Token::Number(n) if n.integer => Some(AnPlusB { a: 0, b: clamp(n.value) }),
            Token::Dimension(n, unit) if n.integer => offset(p, clamp(n.value), unit),
            Token::Ident(name) => match name.strip_prefix('-') {
                Some(name) if !plus => offset(p, -1, name),
                Some(_) => None,
                None => offset(p, 1, name),
            },
            _ => None,
        }
    }
}

fn clamp(value: f64) -> i32 {
    value as i32
}

/// Lee lo que va detrás del coeficiente: `n`, `n-3`, `n + 3`, `n- 3`…
fn offset(p: &mut Parser<'_>, a: i32, rest: &str) -> Option<AnPlusB> {
    let rest = rest.strip_prefix(['n', 'N'])?;
    let unsigned = |p: &mut Parser<'_>| p.number().filter(|n| n.integer && !n.signed).map(|n| clamp(n.value));
    if let Some(digits) = rest.strip_prefix('-') {
        // `n-3` pegado, o `n- 3` con el número suelto.
        let b = if digits.is_empty() {
            unsigned(p)?
        } else if digits.bytes().all(|b| b.is_ascii_digit()) {
            digits.parse().unwrap_or(i32::MAX)
        } else {
            return None;
        };
        return Some(AnPlusB { a, b: -b });
    }
    if !rest.is_empty() {
        return None;
    }
    let signed = |n: &NumberToken| n.integer && n.signed;
    if let Some(Token::Number(n)) = p.peek()
        && signed(n)
    {
        p.next();
        return Some(AnPlusB { a, b: clamp(n.value) });
    }
    for (sign, factor) in [('+', 1), ('-', -1)] {
        if p.delim(sign) {
            return unsigned(p).map(|b| AnPlusB { a, b: factor * b });
        }
    }
    Some(AnPlusB { a, b: 0 })
}

/// La fórmula en su forma más corta.
impl fmt::Display for AnPlusB {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self.a {
            0 => return write!(f, "{}", self.b),
            1 => f.write_str("n")?,
            -1 => f.write_str("-n")?,
            a => write!(f, "{a}n")?,
        }
        if self.b == 0 { Ok(()) } else { write!(f, "{:+}", self.b) }
    }
}

/// Entre qué hermanos se cuenta.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub(crate) enum NthKind {
    /// Desde el primero.
    Child,
    /// Desde el último.
    LastChild,
    /// Desde el primero, solo los que se llaman igual.
    OfType,
    /// Desde el último, solo los que se llaman igual.
    LastOfType,
}

impl NthKind {
    pub fn counts_from_end(self) -> bool {
        matches!(self, NthKind::LastChild | NthKind::LastOfType)
    }

    pub fn same_type(self) -> bool {
        matches!(self, NthKind::OfType | NthKind::LastOfType)
    }
}

/// Puestos ya contados. Sin apuntarlos, dar estilo a una lista de diez mil elementos con `:nth-child(odd)` costaría cincuenta
/// millones de pasos.
#[derive(Debug, Default)]
pub(crate) struct NthCache {
    /// Por identidad del elemento, forma de contar y filtro (`of`, por su dirección; 0 si no hay).
    indices: HashMap<(usize, NthKind, usize), i32>,
}

impl NthCache {
    pub fn get<E: Element>(&self, element: &E, kind: NthKind, filter: usize) -> Option<i32> {
        self.indices.get(&(element.key(), kind, filter)).copied()
    }

    pub fn clear(&mut self) {
        self.indices.clear();
    }

    /// Puesto del elemento, empezando en 1. `counts` dice qué hermanos cumplen el filtro, y puede usar esta misma memoria.
    ///
    /// De una vez se apuntan los de todos los hermanos: contando cada uno por su lado, los que se cuentan desde el final y los que se llaman
    /// cada uno de una manera no encontrarían nunca nada apuntado.
    pub fn count<E: Element>(
        cache: &RefCell<NthCache>,
        element: &E,
        kind: NthKind,
        filter: usize,
        counts: impl Fn(&E) -> bool,
    ) -> i32 {
        let first = std::iter::successors(Some(element.clone()), E::previous_sibling).last();
        let mut siblings: Vec<E> = std::iter::successors(first, E::next_sibling).collect();
        siblings.retain(|sibling| sibling.key() == element.key() || counts(sibling));
        if kind.counts_from_end() {
            siblings.reverse();
        }
        let mut totals: HashMap<(&str, &str), i32> = HashMap::default();
        let mut index = 1;
        let mut cache = cache.borrow_mut();
        cache.indices.reserve(siblings.len());
        for sibling in &siblings {
            let name = if kind.same_type() { (sibling.local_name(), sibling.namespace()) } else { ("", "") };
            let total = totals.entry(name).or_default();
            *total += 1;
            cache.indices.insert((sibling.key(), kind, filter), *total);
            if sibling.key() == element.key() {
                index = *total;
            }
        }
        index
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::syntax::with_parser;

    fn parse(text: &str) -> Option<(i32, i32)> {
        with_parser(text, |p| {
            let formula = AnPlusB::parse(p)?;
            p.finish()?;
            Some((formula.a, formula.b))
        })
    }

    #[test]
    fn formulas() {
        for (text, expected) in [
            ("odd", (2, 1)),
            ("EVEN", (2, 0)),
            ("5", (0, 5)),
            ("-5", (0, -5)),
            ("+5", (0, 5)),
            ("n", (1, 0)),
            ("+n", (1, 0)),
            ("-n", (-1, 0)),
            ("2n", (2, 0)),
            ("2N+1", (2, 1)),
            ("2n + 1", (2, 1)),
            ("2n - 1", (2, -1)),
            ("2n-1", (2, -1)),
            ("2n- 1", (2, -1)),
            ("2n +1", (2, 1)),
            ("-n+3", (-1, 3)),
            ("-n- 3", (-1, -3)),
            ("n-3", (1, -3)),
            ("+n-3", (1, -3)),
            ("-n-3", (-1, -3)),
            ("0n+4", (0, 4)),
            ("+3n-2", (3, -2)),
        ] {
            assert_eq!(parse(text), Some(expected), "{text}");
        }
        for text in
            ["", "2n 1", "2n + +1", "2n+ -1", "+ n", "- n", "1.5", "2.0n", "n+", "n-a", "3 n", "+-n", "m", "2n1", "+ 5"]
        {
            assert_eq!(parse(text), None, "{text}");
        }
    }

    #[test]
    fn puestos_que_cumplen() {
        let which = |a, b| (1..=10).filter(|i| AnPlusB { a, b }.matches(*i)).collect::<Vec<_>>();
        assert_eq!(which(2, 1), [1, 3, 5, 7, 9]);
        assert_eq!(which(-1, 3), [1, 2, 3]);
        assert_eq!(which(3, -1), [2, 5, 8]);
        assert_eq!(which(0, 4), [4]);
        assert_eq!(which(0, 0), [0; 0]);
        assert_eq!(which(5, -7), [3, 8]);
        assert!(!AnPlusB { a: i32::MIN, b: i32::MAX }.matches(i32::MIN + 1));
    }

    #[test]
    fn serializacion() {
        let css = |a, b| AnPlusB { a, b }.to_string();
        assert_eq!([css(2, 1), css(1, 0), css(-1, 3), css(0, -4), css(3, -2)], ["2n+1", "n", "-n+3", "-4", "3n-2"]);
    }
}
