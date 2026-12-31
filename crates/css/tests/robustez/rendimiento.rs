//! Cuánto se tarda en dar estilo a una página grande:
//!
//! `cargo test --release -p faro-css --test robustez -- --ignored --nocapture rendimiento`

use std::fmt::Write;
use std::time::{Duration, Instant};

use faro_base::Size;
use faro_base::rng::Rng;
use faro_css::{
    AncestorFilter, ComputedStyle, Device, Element, FontMetrics, Matcher, ParseContext, Relation, RuleSet, SheetSource,
    StyleRequest, Stylesheet, Stylist, Tree,
};

use crate::arbol::Document;

const RULES: usize = 5_000;
const ELEMENTS: usize = 5_000;
const CLASSES: usize = 1_500;

/// Una hoja con el reparto de selectores y de declaraciones de las hojas de verdad.
fn sheet(rng: &mut Rng, with_variables: bool) -> String {
    let tags = ["a", "li", "div", "span", "p", "h2", "button", "img", "ul"];
    let declarations = [
        "color: #1a2b3c",
        "margin: 0 auto",
        "padding: 8px 16px",
        "display: flex",
        "font-size: 14px",
        "background: url(x.png) no-repeat 50% 50% / cover, rgb(0 0 0 / 50%)",
        "border: 1px solid #ccc",
        "border-radius: 4px",
        "width: calc(100% - 20px)",
        "transition: opacity .2s ease-in-out, transform .3s",
        "box-shadow: 0 1px 3px rgba(0,0,0,.12), 0 1px 2px rgba(0,0,0,.24)",
        "position: absolute",
        "top: 50%",
        "transform: translate(-50%, -50%)",
        "font: 700 1.25rem/1.5 system-ui, -apple-system, 'Segoe UI', Roboto, sans-serif",
        "line-height: 1.4",
        "grid-template-columns: repeat(auto-fill, minmax(200px, 1fr))",
        "opacity: .8",
        "text-decoration: none",
        "overflow: hidden",
        "z-index: 10",
        "flex: 1 1 auto",
    ];
    let variables = [
        "color: var(--text)",
        "background-color: rgb(var(--accent) / var(--alpha, 1))",
        "padding: var(--space) calc(var(--space) * 2)",
        "border: 1px solid var(--line)",
        "--alpha: .5",
        "font-size: var(--size, 1rem)",
    ];
    let mut out = String::from(
        ":root { --text: #222; --accent: 13 110 253; --space: 8px; --line: rgb(0 0 0 / 10%); --size: 15px }\n",
    );
    for _ in 0..RULES {
        let class = |rng: &mut Rng| format!(".c{}", rng.below(CLASSES));
        let (first, second) = (class(rng), class(rng));
        let tag = *rng.pick(&tags);
        out += &match rng.below(20) {
            0..=7 => first,
            8..=11 => format!("{first} {second}"),
            12..=13 => format!("{first} > {tag}"),
            14 => format!("{first}:hover, {second}:focus"),
            15 => format!("{first} {tag}:not(:last-child)"),
            16 => format!("#id{}", rng.below(ELEMENTS)),
            17 => format!("{first}:nth-child(2n+1)"),
            18 => format!("{tag}{first}::before"),
            _ => format!("{first} + {second} {tag}"),
        };
        out += " { ";
        for _ in 0..rng.between(1, 6) {
            let from = if with_variables && rng.chance(0.6) { &variables[..] } else { &declarations[..] };
            let _ = write!(out, "{}; ", rng.pick(from));
        }
        out += "}\n";
    }
    out
}

/// Un tema como los que ponen ahora casi todas las páginas grandes: más de mil variables en la raíz, unas cuantas registradas que no se
/// heredan y muchos componentes que añaden alguna.
fn themed_sheet(rng: &mut Rng) -> String {
    let mut out = String::from(":root {");
    for i in 0..1_500 {
        let _ = write!(out, " --theme-{i}: #{:06x};", i * 37);
    }
    out += " }\n";
    for i in 0..100 {
        let _ = writeln!(out, "@property --own-{i} {{ syntax: '*'; inherits: false; initial-value: {i} }}");
    }
    for _ in 0..RULES {
        let (class, theme, own) = (rng.below(CLASSES), rng.below(1_500), rng.below(100));
        let _ = writeln!(
            out,
            ".c{class} {{ --local-{class}: var(--theme-{theme}); --own-{own}: {class}; color: var(--local-{class}); \
             width: calc(var(--own-{own}) * 1px) }}"
        );
    }
    out
}

fn document(rng: &mut Rng) -> Document {
    let tags = ["a", "li", "div", "div", "div", "span", "p", "h2", "button", "img", "ul"];
    let mut document = Document::default();
    document.add(None, "html");
    for i in 1..ELEMENTS {
        // Casi siempre se cuelga de los últimos: sale un árbol de la hondura de una página.
        let parent = if rng.chance(0.75) { i - 1 - rng.below(i.min(12)) } else { rng.below(i) };
        let mut name = rng.pick(&tags).to_string();
        if rng.chance(0.2) {
            let _ = write!(name, "#id{i}");
        }
        for _ in 0..rng.below(4) {
            let _ = write!(name, ".c{}", rng.below(CLASSES));
        }
        document.add(Some(parent), &name);
    }
    document
}

fn style_all(document: &Document, stylist: &Stylist, rules: &RuleSet) -> Vec<ComputedStyle> {
    let matcher = Matcher::new(false);
    let trees = [Tree { rules, relation: Relation::Contains, host: None }];
    let metrics = |style: &ComputedStyle| FontMetrics::fallback(style.font_size().px);
    let mut styles: Vec<ComputedStyle> = Vec::with_capacity(ELEMENTS);
    let mut filters: Vec<AncestorFilter> = Vec::with_capacity(ELEMENTS);
    for element in document.elements() {
        let parent = element.parent().map(|parent| parent.index);
        let filter = parent.map_or(AncestorFilter::EMPTY, |i| filters[i]);
        let mut request = StyleRequest::new(&element, &trees, &matcher, &metrics);
        request.parent = parent.map(|i| &styles[i]);
        request.root = styles.first();
        request.filter = &filter;
        let style = stylist.style(&request);
        filters.push(filter.with(&element));
        styles.push(style);
    }
    styles
}

fn best<T>(times: usize, mut f: impl FnMut() -> T) -> (Duration, T) {
    let mut run = || {
        let start = Instant::now();
        let out = f();
        (start.elapsed(), out)
    };
    let mut best = run();
    for _ in 1..times {
        let again = run();
        if again.0 < best.0 {
            best = again;
        }
    }
    best
}

#[test]
#[ignore = "solo dice algo compilado con --release"]
fn rendimiento_de_una_pagina_grande() {
    let kinds: [(&str, fn(&mut Rng) -> String); 4] = [
        ("una hoja corriente", |rng| sheet(rng, false)),
        ("la misma, con la página agrandada", |rng| sheet(rng, false) + "html { zoom: 110% }"),
        ("llena de variables", |rng| sheet(rng, true)),
        ("con un tema de mil quinientas variables", themed_sheet),
    ];
    for (name, write) in kinds {
        let mut rng = Rng::new(7);
        let css = write(&mut rng);
        let document = document(&mut rng);
        let cx = ParseContext::default();
        let device = Device::new(Size { width: 1280.0, height: 800.0 });
        let (parsing, sheet) = best(5, || Stylesheet::parse(&css, &cx));
        let source = [SheetSource { sheet: &sheet, media: None, owner: None }];
        let (indexing, rules) = best(5, || RuleSet::new(&source, &device));
        let mut stylist = Stylist::new(device.clone(), false);
        stylist.set_registered_properties(rules.registered_properties());
        let (styling, styles) = best(5, || style_all(&document, &stylist, &rules));
        let distinct = styles.iter().filter(|style| style.change_to(&styles[0]) != faro_css::properties::Change::None);
        println!("{name}: {} KB, {} de {ELEMENTS} con algo propio", css.len() / 1024, distinct.count());
        println!("  analizar la hoja        {parsing:?}");
        println!("  preparar {RULES} reglas   {indexing:?}");
        println!("  dar estilo              {styling:?}");
        let limit = Duration::from_millis(if cfg!(debug_assertions) { 2_000 } else { 100 });
        assert!(styling < limit, "ha tardado {styling:?}");
    }
}
