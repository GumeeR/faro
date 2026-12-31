//! Los patrones de números de CLDR: `¤ #,##0.00;(¤ #,##0.00)`.
//!
//! De la parte de las cifras solo importa cómo se agrupan: cuántas se escriben lo deciden las opciones. Lo de alrededor (los
//! **afijos**) lleva signos y huecos que se rellenan al escribir.

/// Un patrón leído.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) struct Pattern {
    pub prefix: &'static str,
    pub suffix: &'static str,
    /// Los afijos de los negativos, si el patrón los da aparte.
    pub negative: Option<(&'static str, &'static str)>,
    /// Tamaño del grupo de la derecha y de los demás; 0 si no se agrupa. En la India son 3 y 2.
    pub grouping: (u8, u8),
    /// Cuántos sitios tiene para cifras. Puede no tener ninguno: en francés, mil es «mille».
    pub digits: usize,
}

/// Dónde empiezan y acaban las cifras de un patrón.
fn split_digits(pattern: &'static str) -> (&'static str, &'static str, &'static str) {
    let is_digit = |c: char| matches!(c, '#' | '0' | ',' | '.' | '@' | 'E' | '+');
    let mut quoted = false;
    let start = pattern.char_indices().find(|(_, c)| {
        quoted ^= *c == '\'';
        !quoted && matches!(c, '#' | '0' | '@')
    });
    let Some((start, _)) = start else { return (pattern, "", "") };
    let length = pattern[start..].find(|c| !is_digit(c)).unwrap_or(pattern.len() - start);
    (&pattern[..start], &pattern[start..start + length], &pattern[start + length..])
}

impl Pattern {
    pub fn parse(text: &'static str) -> Pattern {
        let (positive, negative) = match text.split_once(';') {
            Some((positive, negative)) => (positive, Some(negative)),
            None => (text, None),
        };
        let (prefix, digits, suffix) = split_digits(positive);
        let whole = digits.split(['.', 'E']).next().unwrap_or("");
        let mut groups = whole.rsplit(',').map(str::len);
        let last = groups.next().unwrap_or(0);
        let grouping = match (groups.next(), groups.next()) {
            (None, _) => (0, 0),
            (Some(_), None) => (last as u8, last as u8),
            (Some(middle), Some(_)) => (last as u8, middle as u8),
        };
        let negative = negative.map(|n| {
            let (prefix, _, suffix) = split_digits(n);
            (prefix, suffix)
        });
        Pattern { prefix, suffix, negative, grouping, digits: digits.len() }
    }
}

/// Una pieza de un afijo.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Symbol<'a> {
    Text(&'a str),
    Minus,
    Plus,
    Percent,
    /// `¤`: el símbolo de la moneda.
    Currency,
}

/// Las piezas de un afijo. Lo que va entre comillas simples es literal, y dos seguidas son una comilla.
pub(super) fn symbols(affix: &str) -> impl Iterator<Item = Symbol<'_>> {
    let mut rest = affix;
    let mut quoted = false;
    std::iter::from_fn(move || {
        loop {
            let first = rest.chars().next()?;
            if first == '\'' {
                if let Some(after) = rest.strip_prefix("''") {
                    let quote = &rest[..1];
                    rest = after;
                    return Some(Symbol::Text(quote));
                }
                quoted = !quoted;
                rest = &rest[1..];
                continue;
            }
            let special = match first {
                '-' => Some(Symbol::Minus),
                '+' => Some(Symbol::Plus),
                '%' => Some(Symbol::Percent),
                '¤' => Some(Symbol::Currency),
                _ => None,
            };
            if let Some(symbol) = special.filter(|_| !quoted) {
                rest = &rest[first.len_utf8()..];
                return Some(symbol);
            }
            let end = rest[first.len_utf8()..]
                .find(|c| c == '\'' || (!quoted && matches!(c, '-' | '+' | '%' | '¤')))
                .map_or(rest.len(), |i| i + first.len_utf8());
            let (text, after) = rest.split_at(end);
            rest = after;
            return Some(Symbol::Text(text));
        }
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn se_separan_los_afijos_de_las_cifras() {
        let p = Pattern::parse("¤#,##0.00;(¤#,##0.00)");
        assert_eq!((p.prefix, p.suffix, p.negative, p.grouping), ("¤", "", Some(("(¤", ")")), (3, 3)));
        let p = Pattern::parse("#,##,##0.###");
        assert_eq!((p.prefix, p.suffix, p.grouping), ("", "", (3, 2)));
        let p = Pattern::parse("00 mil M ¤");
        assert_eq!((p.prefix, p.suffix, p.grouping), ("", " mil M ¤", (0, 0)));
        let p = Pattern::parse("0 Mio'.'");
        assert_eq!(p.suffix, " Mio'.'");
        assert_eq!(symbols(p.suffix).collect::<Vec<_>>(), [Symbol::Text(" Mio"), Symbol::Text(".")]);
        assert_eq!(
            symbols("-¤'%'''").collect::<Vec<_>>(),
            [Symbol::Minus, Symbol::Currency, Symbol::Text("%"), Symbol::Text("'")]
        );
    }
}
