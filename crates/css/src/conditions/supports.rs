//! Condiciones de `@supports` y de `CSS.supports()` (CSS Conditional 3 a 5). Se contestan al analizar la hoja y no cambian nunca.

use super::{Condition, Enclosed, Truth};
use crate::declarations::is_supported_declaration;
use crate::selectors::{Namespaces, supports_selector};
use crate::syntax::{Parser, Token, is_any_value, split_important, with_parser};

/// Formatos y técnicas de fuente que sabe leer la crate `font`.
pub(crate) const FONT_FORMATS: [&str; 5] = ["collection", "opentype", "truetype", "woff", "woff2"];
pub(crate) const FONT_TECHNOLOGIES: [&str; 2] = ["features-opentype", "variations"];

/// Reglas que tienen efecto o que al menos se conservan.
const AT_RULES: [&str; 14] = [
    "charset",
    "container",
    "counter-style",
    "font-face",
    "import",
    "keyframes",
    "layer",
    "media",
    "namespace",
    "page",
    "position-try",
    "property",
    "scope",
    "starting-style",
];

/// Lo que contesta `CSS.supports(condición)`. Si el texto no es una condición, se prueba como si fuera una entre paréntesis.
///
/// ```
/// assert!(faro_css::supports_condition("(display: grid) and (not (display: nada))"));
/// assert!(faro_css::supports_condition("color: red"));
/// assert!(!faro_css::supports_condition("selector(:nada)"));
/// ```
pub fn supports_condition(text: &str) -> bool {
    with_parser(text, |p| evaluate_supports_test(*p, Namespaces::NONE))
}

/// Una condición o, sin sus paréntesis, una declaración: lo que cabe en `CSS.supports()`, en `@import … supports()` y en `if(supports())`.
pub(crate) fn evaluate_supports_test(p: Parser<'_>, namespaces: &Namespaces) -> bool {
    evaluate_supports(p, namespaces).unwrap_or_else(|| declaration(p))
}

/// Evalúa una condición, o `None` si no lo es.
pub(crate) fn evaluate_supports(p: Parser<'_>, namespaces: &Namespaces) -> Option<bool> {
    let condition = Condition::parse(p, &mut |enclosed| leaf(enclosed, namespaces))?;
    Some(condition.evaluate(&mut |supported| Truth::from(*supported)).is_true())
}

/// Aquí, lo que no se entiende es que no se admite: `not (nada)` es cierto. `None` es que ni siquiera está bien formado.
fn leaf(enclosed: Enclosed<'_>, namespaces: &Namespaces) -> Option<bool> {
    let (Enclosed::Parentheses(inside) | Enclosed::Function(_, inside)) = enclosed;
    is_any_value(inside).then(|| is_supported(enclosed, namespaces))
}

fn is_supported(enclosed: Enclosed<'_>, namespaces: &Namespaces) -> bool {
    let (name, mut args) = match enclosed {
        Enclosed::Parentheses(inside) => return declaration(inside),
        Enclosed::Function(name, args) => (name.to_ascii_lowercase(), args),
    };
    let mut word = |known: &[&str]| {
        args.ident().is_some_and(|word| known.iter().any(|known| known.eq_ignore_ascii_case(word))) && args.is_done()
    };
    match &*name {
        "selector" => supports_selector(args, namespaces),
        "font-format" => word(&FONT_FORMATS),
        "font-tech" => word(&FONT_TECHNOLOGIES),
        "at-rule" => match args.next() {
            Some(Token::AtKeyword(name)) => {
                args.is_done() && AT_RULES.iter().any(|known| known.eq_ignore_ascii_case(name))
            }
            _ => false,
        },
        _ => false,
    }
}

/// `propiedad: valor`, con o sin `!important`.
fn declaration(mut p: Parser<'_>) -> bool {
    let Some(name) = p.ident().filter(|_| p.colon()) else { return false };
    is_supported_declaration(name, split_important(p).0)
}
