//! Hojas enteras contra Chromium: qué reglas quedan de cada una, cómo se escriben y qué pasa al meter otras.
//!
//! Los datos los escribe `herramientas/css_hojas.mjs` a partir de `tests/casos/hojas.txt` e `inserciones.txt`.

use crate::comun::{Known, Report, fields, read};
use faro_css::{ParseContext, RuleError, RuleId, Stylesheet};

fn texts(sheet: &Stylesheet) -> Vec<String> {
    sheet.rules().iter().map(|id| sheet.css_text(*id)).collect()
}

#[test]
fn reglas_y_su_texto() {
    let mut report = Report::new(Known::load("diferencias-hojas.txt"));
    for line in read("hojas.tsv").lines() {
        let row = fields(line);
        let (text, expected) = row.split_first().expect("cada fila empieza por la hoja");
        let sheet = Stylesheet::parse(text, &ParseContext::default());
        let own = texts(&sheet);
        let show = |rules: &[String]| rules.join(" ¦ ").replace('\n', "⏎");
        let difference =
            (own != expected).then(|| format!("    esperado {}\n    obtenido {}", show(expected), show(&own)));
        report.case(text, difference);
    }
    report.finish("hojas");
}

#[test]
fn meter_y_quitar_reglas() {
    let mut report = Report::new(Known::load("diferencias-inserciones.txt"));
    for line in read("inserciones.tsv").lines() {
        let row = fields(line);
        let [text, path, rule, expected @ ..] = &row[..] else { panic!("fila incompleta: {line}") };
        let original = Stylesheet::parse(text, &ParseContext::default());
        let child = |parent: Option<RuleId>, step: &str| {
            let siblings = parent.map_or(original.rules(), |id| original.children(id));
            Some(siblings[step.parse::<usize>().expect("el camino son números")])
        };
        let parent = path.split('.').filter(|step| !step.is_empty()).fold(None, child);
        let own: Vec<String> = (0..expected.len())
            .map(|index| {
                let mut sheet = original.clone();
                let result = if rule.is_empty() {
                    sheet.delete_rule(parent, index)
                } else {
                    sheet.insert_rule(parent, rule, index).map(|_| ())
                };
                match result {
                    Ok(()) => texts(&sheet).join(" ¦ "),
                    Err(RuleError::Syntax) => "SyntaxError".to_owned(),
                    Err(RuleError::IndexSize) => "IndexSizeError".to_owned(),
                    Err(RuleError::HierarchyRequest) => "HierarchyRequestError".to_owned(),
                    Err(RuleError::InvalidState) => "InvalidStateError".to_owned(),
                }
            })
            .collect();
        let wrong = (0..own.len()).find(|index| own[*index] != expected[*index]);
        let difference = wrong.map(|index| {
            let show = |list: &[String]| list[index].replace('\n', "⏎");
            format!("    en el sitio {index}\n    esperado {}\n    obtenido {}", show(expected), show(&own))
        });
        report.case(&format!("{text} ⟶ {path} ⟶ {rule}"), difference);
    }
    report.finish("inserciones");
}
