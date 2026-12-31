//! Miles de declaraciones, válidas e inválidas, con lo que contesta Chromium a cada una.
//!
//! Los datos los escribe `herramientas/css_dorar.mjs declaraciones` a partir de `tests/casos/*.txt`.

use crate::comun::pagina::Page;
use crate::comun::{Known, Report, differs_only_in, fields, is_close, read};
use faro_base::{Json, Size};
use faro_css::values::ToCss;
use faro_css::{DeclarationBlock, ParseContext, UsedValues, parse_legacy_color};

/// Largas que Faro no tiene y que Chromium reinicia al usar `animation` y `columns`: no se piden en los repartos.
const MISSING_LONGHANDS: [&str; 5] =
    ["animation-range-end", "animation-range-start", "animation-timeline", "column-height", "column-wrap"];

/// `larga: valor` de cada declaración del bloque, en orden.
fn longhands(block: &DeclarationBlock) -> Vec<String> {
    (0..block.len())
        .filter_map(|i| block.item(i))
        .map(|name| format!("{name}: {}", block.property_value(name)))
        .collect()
}

#[test]
fn lo_declarado() {
    let mut report = Report::new(Known::load("diferencias-declaraciones.txt"));
    let filter = std::env::var("FILTRO").unwrap_or_default();
    for line in read("declaraciones.tsv").lines() {
        let row = fields(line);
        let [property, value, css_text, ..] = &row[..] else { panic!("fila incompleta: {line}") };
        if !property.starts_with(&filter) {
            continue;
        }
        let mut block = DeclarationBlock::default();
        block.set_property(property, value, false, &ParseContext::default());
        let own = block.css_text();
        let mut difference = (own != *css_text).then(|| format!("    esperado {css_text}\n    obtenido {own}"));
        if difference.is_none()
            && let Some(expansion) = row.get(4)
        {
            let present = |text: &&str| !MISSING_LONGHANDS.iter().any(|name| text.starts_with(name));
            let expected: Vec<&str> = expansion.split(" ¦ ").filter(present).collect();
            let own = longhands(&block);
            if own != expected {
                difference = Some(format!("    esperado {expected:?}\n    obtenido {own:?}"));
            }
        }
        report.case(&format!("{property}\t{value}"), difference);
    }
    report.finish("declaraciones");
}

/// Ejecuta sobre un bloque los pasos de una línea de `casos/bloques.txt` y devuelve las propiedades que nombra.
fn modify<'a>(block: &mut DeclarationBlock, steps: &'a str) -> Vec<&'a str> {
    let mut named = Vec::new();
    for step in steps.split(" ¦ ") {
        let property = if let Some(property) = step.strip_prefix("quitar ") {
            block.remove_property(property);
            property
        } else {
            let plain = step.strip_prefix("! ").unwrap_or(step);
            let (property, value) = plain.split_once(": ").unwrap_or_else(|| panic!("paso sin valor: {step}"));
            block.set_property(property, value, plain.len() != step.len(), &ParseContext::default());
            property
        };
        if !named.contains(&property) {
            named.push(property);
        }
    }
    named
}

#[test]
fn bloques_que_se_van_cambiando() {
    let page = Page::new("");
    let mut report = Report::new(Known::load("diferencias-bloques.txt"));
    let mut computed_report = Report::new(Known::load("diferencias-bloques-calculados.txt"));
    for line in read("bloques.tsv").lines() {
        let row = fields(line);
        let [steps, css_text, values, computed] = &row[..] else { panic!("fila incompleta: {line}") };
        let mut block = DeclarationBlock::default();
        let named = modify(&mut block, steps);
        let list = |value: &dyn Fn(&str) -> String| {
            named.iter().map(|p| format!("{p}: {}", value(p))).collect::<Vec<_>>().join(" ¦ ")
        };
        let own = (block.css_text(), list(&|property| block.property_value(property)));
        let same = own.0 == *css_text && own.1 == *values;
        let difference = || {
            format!("    esperado {css_text}\n             {values}\n    obtenido {}\n             {}", own.0, own.1)
        };
        report.case(steps, (!same).then(difference));
        let style = page.style(&block);
        let own = list(&|property| style.resolved_value(property, None));
        let difference = || format!("    esperado {computed}\n    obtenido {own}");
        computed_report.case(steps, (!is_close(&own, computed)).then(difference));
    }
    report.finish("bloques modificados");
    computed_report.finish("bloques modificados, ya calculados");
}

#[test]
fn lo_calculado() {
    let page = Page::new("");
    let cx = ParseContext::default();
    let mut report = Report::new(Known::load("diferencias-calculado.txt"));
    let filter = std::env::var("FILTRO").unwrap_or_default();
    for line in read("declaraciones.tsv").lines() {
        let row = fields(line);
        let [property, value, css_text, computed, ..] = &row[..] else { panic!("fila incompleta: {line}") };
        if css_text.is_empty() || !property.starts_with(&filter) {
            continue;
        }
        let mut block = DeclarationBlock::default();
        if !block.set_property(property, value, false, &cx) {
            continue;
        }
        let own = page.style(&block).resolved_value(property, None);
        let difference = (!is_close(&own, computed)).then(|| format!("    esperado {computed}\n    obtenido {own}"));
        report.case(&format!("{property}\t{value}"), difference);
    }
    report.finish("calculado");
}

#[test]
fn lo_que_depende_de_la_caja() {
    let page = Page::new("");
    let used = UsedValues { border_box: Size { width: 120.0, height: 80.0 }, ..UsedValues::default() };
    let mut report = Report::new(Known::none());
    for line in read("cajas.tsv").lines() {
        let row = fields(line);
        let [property, value, resolved] = &row[..] else { panic!("fila incompleta: {line}") };
        let inline = DeclarationBlock::parse(&format!("{property}: {value}"), &ParseContext::default());
        let own = page.style(&inline).resolved_value(property, Some(&used));
        let same = differs_only_in(&own, resolved, |a, b| (a - b).abs() <= 1e-5_f64.max(b.abs() * 1e-5));
        report.case(
            &format!("{property}\t{value}"),
            (!same).then(|| format!("    esperado {resolved}\n    obtenido {own}")),
        );
    }
    report.finish("cajas");
}

#[test]
fn colores_de_los_atributos_viejos() {
    let mut report = Report::new(Known::load("diferencias-colores-viejos.txt"));
    for line in read("colores-viejos.tsv").lines() {
        let row = fields(line);
        let [json, expected] = &row[..] else { panic!("fila incompleta: {line}") };
        let text =
            Json::parse(json).ok().and_then(|json| json.as_str().map(str::to_owned)).expect("es un texto en JSON");
        let own = parse_legacy_color(&text).map_or_else(String::new, |color| color.to_css_string());
        report.case(json, (own != *expected).then(|| format!("    esperado {expected}\n    obtenido {own}")));
    }
    report.finish("colores de atributos viejos");
}

/// Lo que cambia en una propiedad al darle cada valor con las licencias de `cx`, vacío si no cambia nada.
fn check_effects(name: &str, cx: &ParseContext) {
    let page = Page::new("");
    let mut report = Report::new(Known::load(&format!("diferencias-{name}.txt")));
    for line in read(&format!("{name}.tsv")).lines() {
        let row = fields(line);
        let [property, value, expected] = &row[..] else { panic!("fila incompleta: {line}") };
        let resolved = |style: &str| page.style(&DeclarationBlock::parse(style, cx)).resolved_value(property, None);
        let own =
            Some(resolved(&format!("{property}: {value}"))).filter(|own| *own != resolved("")).unwrap_or_default();
        report.case(
            &format!("{property}\t{value}"),
            (own != *expected).then(|| format!("    esperado {expected}\n    obtenido {own}")),
        );
    }
    report.finish(name);
}

#[test]
fn en_modo_de_compatibilidad() {
    let mut cx = ParseContext::default();
    cx.quirks = true;
    check_effects("quirks", &cx);
}

#[test]
fn en_atributos_de_svg() {
    let mut cx = ParseContext::default();
    cx.svg_attribute = true;
    check_effects("atributos-svg", &cx);
}
