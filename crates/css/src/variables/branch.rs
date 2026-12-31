//! `if()`: elegir un valor según una condición (CSS Values 5 §6.3).
//!
//! `if(style(--modo: noche): black; media(print): white; else: gray)` vale lo que diga la primera rama que se cumpla. Como `var()`, se
//! resuelve antes de analizar el valor.

use super::{CustomDeclaration, References, substitute};
use crate::conditions::{Condition, Enclosed, MediaList, StyleQuery, Truth, evaluate_supports_test};
use crate::selectors::Namespaces;
use crate::syntax::{Parser, Token, with_parser};

/// Lo que se puede preguntar.
enum Test {
    Supports(bool),
    Media(MediaList),
    Style(StyleQuery),
}

/// Una rama: si se cumple la condición, el valor.
pub(super) struct Branch<'a> {
    /// `None` es `else`.
    condition: Option<Condition<Test>>,
    pub value: Parser<'a>,
}

/// Lee las ramas. `None` si está mal escrito.
pub(super) fn branches(mut p: Parser<'_>) -> Option<Vec<Branch<'_>>> {
    let mut out = Vec::new();
    while !p.is_done() {
        let condition = if p.keyword("else") { None } else { Some(Condition::parse_until(&mut p, &mut test, true)?) };
        p.colon().then_some(())?;
        let start = p;
        while !matches!(p.peek_raw(), None | Some(Token::Semicolon)) {
            p.next_raw();
        }
        out.push(Branch { condition, value: p.since(&start) });
        p.next_raw();
    }
    (!out.is_empty()).then_some(out)
}

fn test(enclosed: Enclosed<'_>) -> Option<Test> {
    let Enclosed::Function(name, args) = enclosed else { return None };
    match &*name.to_ascii_lowercase() {
        "supports" => Some(Test::Supports(evaluate_supports_test(args, Namespaces::NONE))),
        "media" => MediaList::from_test(args).map(Test::Media),
        "style" => StyleQuery::parse(args).map(Test::Style),
        _ => None,
    }
}

impl Branch<'_> {
    /// Verdadero si es la rama que toca. Las anteriores ya se han descartado. `depth` son los bloques que hay alrededor.
    pub fn holds(&self, references: &mut dyn References, depth: u16) -> bool {
        let Some(condition) = &self.condition else { return true };
        let evaluate = &mut |test: &Test| match test {
            Test::Supports(supported) => Truth::from(*supported),
            Test::Media(media) => references.media(media).into(),
            Test::Style(query) => query.evaluate(&mut |feature| {
                let own = references.variable(&feature.name, depth).map(str::to_owned);
                match &feature.value {
                    None => own.is_some(),
                    Some(wanted) => own == text_of(wanted, references),
                }
            }),
        };
        condition.evaluate(evaluate).is_true()
    }
}

/// El valor con el que se compara. Una palabra global no es ninguno, como el de una variable que no existe.
fn text_of(wanted: &CustomDeclaration, references: &mut dyn References) -> Option<String> {
    match wanted {
        CustomDeclaration::Text(text, false) => Some(text.to_string()),
        CustomDeclaration::Text(text, true) => {
            let mut out = String::new();
            with_parser(text, |p| substitute(*p, references, &mut out)).map(|()| out)
        }
        CustomDeclaration::Wide(_) => None,
    }
}
