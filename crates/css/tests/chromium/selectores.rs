//! Selectores contra `querySelectorAll` de Chromium sobre un árbol de prueba.
//!
//! Los datos los escribe `herramientas/css_selectores.mjs` a partir de `tests/casos/selectores/`.

use crate::comun::arbol::Tree;
use crate::comun::{Known, Report, fields, read};
use faro_css::{Element, Matcher, ParseContext, Rule, SelectorList, Stylesheet};

/// Posiciones separadas por comas de los elementos que cumplen algo.
fn positions(tree: &Tree, matches: impl Fn(&crate::comun::arbol::Handle<'_>) -> bool) -> String {
    let found: Vec<String> = tree.elements().filter(matches).map(|e| e.key().to_string()).collect();
    found.join(",")
}

#[test]
fn contra_query_selector_all() {
    let tree = Tree::load("arbol.json");
    let mut report = Report::new(Known::load("diferencias-selectores.txt"));
    for line in read("selectores.tsv").lines() {
        let row = fields(line);
        let [selector, text, matched, specificity] = &row[..] else { panic!("fila incompleta: {line}") };
        let parsed = SelectorList::parse(selector);
        let difference = match &parsed {
            // Un selector a medias, como `[title`, vale en querySelector pero no como regla, porque el bloque se queda dentro.
            Err(_) if text.is_empty() && matched == "x" => None,
            Err(_) => Some(format!("    esperado {text} → {matched}\n    obtenido: no es válido")),
            Ok(list) if text.is_empty() && matched == "x" => {
                Some(format!("    esperado: no es válido\n    obtenido {list}"))
            }
            Ok(list) => {
                let matcher = Matcher::new(false);
                let own = (list.to_string(), positions(&tree, |e| matcher.matches(list, e, None)));
                let own_specificity: Vec<String> =
                    list.specificities().map(|s| format!("{},{},{}", s.ids, s.classes, s.types)).collect();
                let same = (text.is_empty() || *text == own.0)
                    && *matched == own.1
                    && (specificity.is_empty() || own_specificity == [specificity.as_str()]);
                (!same).then(|| {
                    format!(
                        "    esperado {text} → {matched} ({specificity})\n    obtenido {} → {} ({})",
                        own.0,
                        own.1,
                        own_specificity.join(" ")
                    )
                })
            }
        };
        report.case(selector, difference);
    }
    report.finish("selectores");
}

#[test]
fn anidados() {
    let tree = Tree::load("arbol.json");
    let mut report = Report::new(Known::load("diferencias-anidados.txt"));
    for line in read("anidados.tsv").lines() {
        let row = fields(line);
        let [parent, child, text, matched, specificity] = &row[..] else { panic!("fila incompleta: {line}") };
        let sheet = Stylesheet::parse(&format!("{parent} {{ {child} {{ color: red }} }}"), &ParseContext::default());
        let inner =
            sheet.rules().first().and_then(|outer| sheet.children(*outer).first()).map(|inner| sheet.rule(*inner));
        let own = match inner {
            Some(Rule::Style(rule)) => {
                let matcher = Matcher::new(false);
                // De una lista solo se sabe el peso del selector que casa.
                let weight =
                    rule.selectors.specificities().map(|s| format!("{},{},{}", s.ids, s.classes, s.types)).next();
                let weight = weight.filter(|_| !specificity.is_empty()).unwrap_or_default();
                (rule.selectors.to_string(), positions(&tree, |e| matcher.matches(&rule.selectors, e, None)), weight)
            }
            _ => Default::default(),
        };
        let expected = (text.clone(), matched.clone(), specificity.clone());
        report.case(
            &format!("{parent}\t{child}"),
            (own != expected).then(|| format!("    esperado {expected:?}\n    obtenido {own:?}")),
        );
    }
    report.finish("anidados");
}
