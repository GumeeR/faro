//! Características que se consultan con `(nombre: valor)` o con un intervalo, como `(400px <= width < 900px)`.

use std::fmt::{self, Display, Formatter};

use crate::conditions::Truth;
use crate::context::{ComputeContext, ParseContext};
use crate::syntax::{Parser, Token};
use crate::values::numeric::{Integer, Length, Number, Range, Resolution};
use crate::values::{Parse, ToComputed, ToCss};

/// Qué valores admite una característica.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Kind {
    Length,
    /// `16 / 9`
    Ratio,
    Resolution,
    Number,
    Integer,
    /// `0` o `1`.
    Flag,
    /// Una palabra de estas. No tiene mayores ni menores.
    Words(&'static [&'static str]),
}

/// Nombre y tipo de cada característica de una clase de consultas.
pub(super) type FeatureTable = [(&'static str, Kind)];

/// Valor con el que se compara.
#[derive(Debug, Clone, PartialEq)]
enum Wanted {
    Length(Length),
    Ratio(Number, Number),
    Resolution(Resolution),
    Number(Number),
    Integer(Integer),
    Word(&'static str),
}

/// Lo que hay en realidad.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(super) enum Actual {
    Px(f64),
    /// Ancho y alto.
    Ratio(f64, f64),
    Dppx(f64),
    Number(f64),
    Word(&'static str),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Comparison {
    Less,
    LessOrEqual,
    Equal,
    GreaterOrEqual,
    Greater,
}

#[derive(Debug, Clone, PartialEq)]
enum Test {
    /// `(color)`: que la haya y no sea cero ni `none`.
    Present,
    /// `(min-width: 400px)`, con la comparación que indica el prefijo.
    Plain(Comparison, Wanted),
    /// `(400px <= width < 900px)`. Al menos uno de los dos lados está.
    Range(Option<(Wanted, Comparison)>, Option<(Comparison, Wanted)>),
}

/// Una pregunta sobre una característica.
#[derive(Debug, Clone, PartialEq)]
pub(crate) struct Feature {
    /// Tal como se escribió, en minúsculas: con su `min-` si lo lleva.
    written: Box<str>,
    /// Sin prefijo, como está en la tabla.
    name: &'static str,
    test: Test,
}

impl Feature {
    /// Lee lo que hay entre los paréntesis.
    pub(super) fn parse(p: Parser<'_>, table: &'static FeatureTable) -> Option<Feature> {
        let mut plain = p;
        if let Some(written) = plain.ident().map(str::to_ascii_lowercase) {
            if plain.is_done() {
                let (name, _) = find(table, &written)?;
                return Some(Feature { name, test: Test::Present, written: written.into() });
            }
            if plain.colon() {
                let (comparison, (name, kind)) = find_bounded(table, &written)?;
                let test = Test::Plain(comparison, wanted(plain, kind)?);
                return Some(Feature { name, test, written: written.into() });
            }
        }
        Feature::range(p, table)
    }

    fn range(p: Parser<'_>, table: &'static FeatureTable) -> Option<Feature> {
        let feature = |mut part: Parser<'_>| {
            let name = part.ident().filter(|_| part.is_done())?.to_ascii_lowercase();
            find(table, &name).filter(|(_, kind)| !matches!(kind, Kind::Words(_) | Kind::Flag))
        };
        let (parts, comparisons) = split_comparisons(p)?;
        let (name, left, right) = match (&parts[..], &comparisons[..]) {
            ([a, b], [comparison]) => match feature(*a) {
                Some((name, kind)) => (name, None, Some((*comparison, wanted(*b, kind)?))),
                None => {
                    let (name, kind) = feature(*b)?;
                    (name, Some((wanted(*a, kind)?, *comparison)), None)
                }
            },
            ([a, b, c], [first, second]) => {
                use Comparison::{Greater, GreaterOrEqual, Less, LessOrEqual};
                let up = |c: &Comparison| matches!(c, Less | LessOrEqual);
                let down = |c: &Comparison| matches!(c, Greater | GreaterOrEqual);
                // Los dos tienen que ir en el mismo sentido.
                if !(up(first) && up(second) || down(first) && down(second)) {
                    return None;
                }
                let (name, kind) = feature(*b)?;
                (name, Some((wanted(*a, kind)?, *first)), Some((*second, wanted(*c, kind)?)))
            }
            _ => return None,
        };
        Some(Feature { written: name.into(), name, test: Test::Range(left, right) })
    }

    /// Nombre sin prefijos.
    pub fn name(&self) -> &'static str {
        self.name
    }

    /// Compara con lo que hay. `None` es que aquí esa característica no existe.
    pub(super) fn evaluate(&self, actual: Option<Actual>, cx: &ComputeContext<'_>) -> Truth {
        let Some(actual) = actual else { return Truth::Unknown };
        let holds = match &self.test {
            Test::Present => match actual {
                Actual::Px(value) | Actual::Dppx(value) | Actual::Number(value) => value != 0.0,
                Actual::Ratio(width, height) => width != 0.0 && height != 0.0,
                Actual::Word(word) => !matches!(word, "none" | "no-preference"),
            },
            Test::Plain(comparison, wanted) => compare(actual, *comparison, wanted, cx),
            Test::Range(left, right) => {
                left.as_ref().is_none_or(|(wanted, comparison)| compare(actual, comparison.reversed(), wanted, cx))
                    && right.as_ref().is_none_or(|(comparison, wanted)| compare(actual, *comparison, wanted, cx))
            }
        };
        holds.into()
    }
}

fn find(table: &'static FeatureTable, name: &str) -> Option<(&'static str, Kind)> {
    table.iter().find(|(known, _)| *known == name).copied()
}

/// Busca una característica que puede llevar `min-` o `max-` delante, o detrás de `-webkit-`.
fn find_bounded(table: &'static FeatureTable, written: &str) -> Option<(Comparison, (&'static str, Kind))> {
    if let Some(found) = find(table, written) {
        return Some((Comparison::Equal, found));
    }
    let (vendor, rest) = written.strip_prefix("-webkit-").map_or(("", written), |rest| ("-webkit-", rest));
    let (comparison, name) = match (rest.strip_prefix("min-"), rest.strip_prefix("max-")) {
        (Some(name), _) => (Comparison::GreaterOrEqual, name),
        (_, Some(name)) => (Comparison::LessOrEqual, name),
        _ => return None,
    };
    let found = find(table, &format!("{vendor}{name}"))?;
    (!matches!(found.1, Kind::Words(_) | Kind::Flag)).then_some((comparison, found))
}

/// Separa por `<`, `<=`, `=`, `>=` y `>`.
fn split_comparisons(p: Parser<'_>) -> Option<(Vec<Parser<'_>>, Vec<Comparison>)> {
    let (mut parts, mut comparisons) = (Vec::new(), Vec::new());
    let (mut start, mut at) = (p, p);
    loop {
        let before = at;
        let Some(token) = at.next_raw() else { break };
        let mut or_equal = at;
        let equal = or_equal.next_raw() == Some(&Token::Delim('='));
        let comparison = match token {
            Token::Delim('<') if equal => Comparison::LessOrEqual,
            Token::Delim('<') => Comparison::Less,
            Token::Delim('>') if equal => Comparison::GreaterOrEqual,
            Token::Delim('>') => Comparison::Greater,
            Token::Delim('=') => Comparison::Equal,
            _ => continue,
        };
        if matches!(comparison, Comparison::LessOrEqual | Comparison::GreaterOrEqual) {
            at = or_equal;
        }
        parts.push(before.since(&start));
        comparisons.push(comparison);
        start = at;
    }
    parts.push(start);
    (1..=2).contains(&comparisons.len()).then_some((parts, comparisons))
}

/// Lee un valor que ocupa todo lo que queda.
fn wanted(mut p: Parser<'_>, kind: Kind) -> Option<Wanted> {
    let p = &mut p;
    let cx = &ParseContext::default();
    let value = match kind {
        Kind::Length => match p.attempt(|p| p.number().filter(|n| n.value == 0.0)) {
            // Un cero suelto se vuelve a escribir sin unidad.
            Some(_) => Wanted::Number(Number::literal(0.0)),
            None => Wanted::Length(Length::parse(p, cx)?),
        },
        Kind::Ratio => {
            let width = Number::parse_in(p, Range::NON_NEGATIVE)?;
            let height = if p.delim('/') { Number::parse_in(p, Range::NON_NEGATIVE)? } else { Number::literal(1.0) };
            Wanted::Ratio(width, height)
        }
        Kind::Resolution => Wanted::Resolution(Resolution::parse(p, cx)?),
        Kind::Number => Wanted::Number(Number::parse(p, cx)?),
        Kind::Integer => Wanted::Integer(Integer::parse(p, cx)?),
        Kind::Flag => Wanted::Integer(Integer::parse_in(p, Range { min: 0.0, max: 1.0 })?),
        Kind::Words(words) => {
            let word = p.ident()?;
            Wanted::Word(words.iter().find(|known| known.eq_ignore_ascii_case(word))?)
        }
    };
    p.finish()?;
    Some(value)
}

impl Comparison {
    /// Con los lados cambiados: `a < b` es `b > a`.
    fn reversed(self) -> Comparison {
        match self {
            Comparison::Less => Comparison::Greater,
            Comparison::LessOrEqual => Comparison::GreaterOrEqual,
            Comparison::Equal => Comparison::Equal,
            Comparison::GreaterOrEqual => Comparison::LessOrEqual,
            Comparison::Greater => Comparison::Less,
        }
    }

    fn holds(self, a: f64, b: f64) -> bool {
        match self {
            Comparison::Less => a < b,
            Comparison::LessOrEqual => a <= b,
            Comparison::Equal => a == b,
            Comparison::GreaterOrEqual => a >= b,
            Comparison::Greater => a > b,
        }
    }

    /// Lo mismo entre longitudes. Las cajas miden sesentaicuatroavos de píxel, y dos que se lleven menos son iguales.
    fn holds_for_lengths(self, a: f64, b: f64) -> bool {
        const STEP: f64 = 1.0 / 64.0;
        match self {
            Comparison::LessOrEqual => a < b + STEP,
            Comparison::Equal => (a - b).abs() < STEP,
            Comparison::GreaterOrEqual => a > b - STEP,
            Comparison::Less | Comparison::Greater => self.holds(a, b),
        }
    }

    fn sign(self) -> &'static str {
        match self {
            Comparison::Less => "<",
            Comparison::LessOrEqual => "<=",
            Comparison::Equal => "=",
            Comparison::GreaterOrEqual => ">=",
            Comparison::Greater => ">",
        }
    }
}

fn compare(actual: Actual, comparison: Comparison, wanted: &Wanted, cx: &ComputeContext<'_>) -> bool {
    match (actual, wanted) {
        (Actual::Px(actual), Wanted::Length(wanted)) => {
            comparison.holds_for_lengths(actual, f64::from(wanted.to_computed(cx).0))
        }
        (Actual::Px(actual), Wanted::Number(_)) => comparison.holds(actual, 0.0),
        (Actual::Ratio(width, height), Wanted::Ratio(a, b)) => {
            // En cruz, para que 800/600 y 4/3 sean lo mismo sin redondeos.
            let (a, b) = (f64::from(a.to_computed(cx)), f64::from(b.to_computed(cx)));
            comparison.holds(width * b, height * a)
        }
        (Actual::Dppx(actual), Wanted::Resolution(wanted)) => {
            // Con dos decimales: 37,8 puntos por centímetro quieren decir 96 por pulgada, aunque no salga exacto.
            let round = |value: f64| (value * 100.0).round();
            comparison.holds(round(actual), round(f64::from(wanted.to_computed(cx).0)))
        }
        (Actual::Number(actual), Wanted::Number(wanted)) => comparison.holds(actual, f64::from(wanted.to_computed(cx))),
        (Actual::Number(actual), Wanted::Integer(wanted)) => {
            comparison.holds(actual, f64::from(wanted.to_computed(cx)))
        }
        (Actual::Word(actual), Wanted::Word(wanted)) => actual == *wanted,
        _ => false,
    }
}

impl Display for Wanted {
    fn fmt(&self, f: &mut Formatter<'_>) -> fmt::Result {
        match self {
            Wanted::Length(value) => f.write_str(&value.to_css_string()),
            Wanted::Ratio(a, b) => write!(f, "{} / {}", a.to_css_string(), b.to_css_string()),
            Wanted::Resolution(value) => f.write_str(&value.to_css_string()),
            Wanted::Number(value) => f.write_str(&value.to_css_string()),
            Wanted::Integer(value) => f.write_str(&value.to_css_string()),
            Wanted::Word(word) => f.write_str(word),
        }
    }
}

impl Display for Feature {
    fn fmt(&self, f: &mut Formatter<'_>) -> fmt::Result {
        let name = &self.written;
        match &self.test {
            Test::Present => write!(f, "({name})"),
            Test::Plain(_, wanted) => write!(f, "({name}: {wanted})"),
            Test::Range(left, right) => {
                f.write_str("(")?;
                if let Some((wanted, comparison)) = left {
                    write!(f, "{wanted} {} ", comparison.sign())?;
                }
                f.write_str(name)?;
                if let Some((comparison, wanted)) = right {
                    write!(f, " {} {wanted}", comparison.sign())?;
                }
                f.write_str(")")
            }
        }
    }
}
