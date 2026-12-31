//! Pseudoelementos: qué propiedades aceptan y de quién heredan.
//!
//! Los datos los escribe `herramientas/css_dorar.mjs pseudoelementos`.

use crate::comun::pagina::Page;
use crate::comun::{Known, Report, fields, read};
use faro_css::values::Display;
use faro_css::{ComputedStyle, DeclarationBlock, ParseContext, PseudoElement};

/// El estilo que tiene un pseudoelemento del elemento de la página con esa hoja.
fn pseudo_style(page: &mut Page, css: &str, pseudo: &str, parent: Option<&ComputedStyle>) -> ComputedStyle {
    page.set_css(css);
    let inline = DeclarationBlock::default();
    let own = page.style(&inline);
    let pseudo = PseudoElement::from_name(pseudo).expect("se conoce");
    page.with_request(&inline, |request| page.stylist.computed_pseudo_style(request, parent.unwrap_or(&own), &pseudo))
}

#[test]
fn las_propiedades_que_aceptan() {
    let mut page = Page::new("");
    let mut report = Report::new(Known::load("diferencias-pseudoelementos.txt"));
    for line in read("pseudoelementos.tsv").lines() {
        let row = fields(line);
        let [pseudo, property, value, expected] = &row[..] else { panic!("fila incompleta: {line}") };
        let before = pseudo_style(&mut page, "", pseudo, None).resolved_value(property, None);
        let css = format!("div{pseudo} {{ {property}: {value} }}");
        let own = Some(pseudo_style(&mut page, &css, pseudo, None).resolved_value(property, None));
        let own = own.filter(|own| *own != before).unwrap_or_default();
        let difference = (own != *expected).then(|| format!("    esperado {expected}\n    obtenido {own}"));
        report.case(&format!("{pseudo} {property}\t{value}"), difference);
    }
    report.finish("pseudoelementos");
}

/// `getComputedStyle` contesta con el padre de verdad: la primera letra hereda de la primera línea.
#[test]
fn la_primera_linea_y_la_primera_letra_heredan_de_donde_caen() {
    let mut page = Page::new("");
    let css = "div { font-size: 30px; color: red; text-decoration: underline }
               div::first-line { color: green; font-size: 2em; opacity: 0.5 }
               div::first-letter { font-size: 2em; float: left }";
    let line = pseudo_style(&mut page, css, "first-line", None);
    assert_eq!(line.resolved_value("color", None), "rgb(0, 128, 0)");
    assert_eq!(line.resolved_value("font-size", None), "60px");
    let letter = pseudo_style(&mut page, css, "first-letter", Some(&line));
    assert_eq!(letter.resolved_value("color", None), "rgb(0, 128, 0)");
    assert_eq!(letter.resolved_value("font-size", None), "120px");
    // Lo que no se hereda no pasa de una a otra.
    assert_eq!(letter.resolved_value("opacity", None), "1");
    assert_eq!((letter.display(), letter.original_display()), (&Display::BLOCK, &Display::INLINE));
    // Un elemento en línea que cae en la primera línea: lo suyo sigue siendo suyo, y lo demás sale de ella.
    page.set_css("");
    page.parent = line;
    let inside = page.style(&DeclarationBlock::parse("font-weight: bold", &ParseContext::default()));
    assert_eq!(inside.resolved_value("font-size", None), "60px");
    assert_eq!(inside.resolved_value("font-weight", None), "700");
    assert_eq!(inside.resolved_value("opacity", None), "1");
}
