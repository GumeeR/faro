//! Poco texto que pide mucho trabajo, mucha memoria o mucha pila. Cada caso crece desde un tamaño normal, y ninguno puede tardar.

use std::time::{Duration, Instant};

use faro_base::Size;
use faro_css::{
    ComputedStyle, DeclarationBlock, Device, FontMetrics, Matcher, MediaList, ParseContext, Relation, RuleSet,
    SelectorList, SheetSource, StyleRequest, Stylesheet, Stylist, Tree,
};

use crate::arbol::Document;

/// Lo que se le concede a cada caso. Sin optimizar y en una máquina ocupada; a un caso que explota no le bastaría ni con un año.
const PATIENCE: Duration = Duration::from_secs(4);

fn timed<T>(name: &str, f: impl FnOnce() -> T) -> T {
    let start = Instant::now();
    let out = f();
    let elapsed = start.elapsed();
    println!("{name}: {elapsed:?}");
    assert!(elapsed < PATIENCE, "{name} ha tardado {elapsed:?}");
    out
}

/// El estilo de cada elemento de un documento con esa hoja.
fn style_all(document: &Document, css: &str) -> Vec<ComputedStyle> {
    let sheet = Stylesheet::parse(css, &ParseContext::default());
    let device = Device::new(Size { width: 800.0, height: 600.0 });
    let rules = RuleSet::new(&[SheetSource { sheet: &sheet, media: None, owner: None }], &device);
    let stylist = Stylist::new(device, false);
    let matcher = Matcher::new(false);
    let trees = [Tree { rules: &rules, relation: Relation::Contains, host: None }];
    let metrics = |style: &ComputedStyle| FontMetrics::fallback(style.font_size().px);
    let mut styles: Vec<ComputedStyle> = Vec::new();
    for element in document.elements() {
        let mut request = StyleRequest::new(&element, &trees, &matcher, &metrics);
        request.parent = faro_css::Element::parent(&element).map(|parent| &styles[parent.index]);
        request.root = styles.first();
        let style = stylist.style(&request);
        styles.push(style);
    }
    styles
}

/// `depth` elementos uno dentro de otro.
fn tower(depth: usize, name: &str) -> Document {
    let mut document = Document::default();
    let mut parent = None;
    for _ in 0..depth {
        parent = Some(document.add(parent, name));
    }
    document
}

/// `text(n)` metido dentro de sí mismo tantas veces.
fn nested(times: usize, innermost: &str, wrap: impl Fn(String) -> String) -> String {
    (0..times).fold(innermost.to_owned(), |inside, _| wrap(inside))
}

#[test]
fn selectores_que_vuelven_atras() {
    let document = tower(200, "b");
    for levels in [5, 20, 60, 120] {
        // Nadie se llama `a`: hay que probar todos los antecesores en todos los niveles.
        let selector = nested(levels, "a", |inside| format!(":is({inside} b)"));
        timed(&format!("{levels} :is() anidados"), || style_all(&document, &format!("{selector} b {{ color: red }}")));
        let rules = nested(levels, "color: red", |inside| format!("& & {{ {inside} }}"));
        timed(&format!("{levels} reglas anidadas"), || style_all(&document, &format!("b {{ {rules} }}")));
        let rules = nested(levels, "color: red", |inside| format!("&, & {{ {inside} }}"));
        timed(&format!("{levels} listas anidadas"), || style_all(&document, &format!("b {{ {rules} }}")));
    }
    let long = "b ".repeat(900);
    timed("un selector de 900 partes", || style_all(&document, &format!("a {long} {{ color: red }}")));
    assert!(SelectorList::parse(&"b ".repeat(200_000)).is_err());
    let has = ".a:has(b b b b b)";
    timed(":has() en todos", || style_all(&document, &format!("{has} {{ color: red }} :has(~ a) {{ color: red }}")));
}

#[test]
fn anidamiento_sin_fin() {
    let device = Device::new(Size { width: 800.0, height: 600.0 });
    let cx = ParseContext::default();
    for depth in [10, 200, 20_000] {
        for (open, inner, close) in [
            ("a { ", "color: red", "}"),
            ("@media all { ", "a { color: red }", "}"),
            ("@layer { ", "a { color: red }", "}"),
            ("@scope (a) { ", "a { color: red }", "}"),
            ("@supports (color: red) { ", "a { color: red }", "}"),
            ("@container (width > 0) { ", "a { color: red }", "}"),
            ("a:is(", "b", ") { color: red }"),
            ("(", "", ")"),
            ("[", "", ""),
        ] {
            let text = format!("{}{inner}{}", open.repeat(depth), close.repeat(depth));
            timed(&format!("{depth} × {open}"), || {
                let sheet = Stylesheet::parse(&text, &cx);
                let _ = RuleSet::new(&[SheetSource { sheet: &sheet, media: None, owner: None }], &device);
                sheet.rules().iter().for_each(|id| drop(sheet.css_text(*id)));
            });
        }
        for (property, open, inner, close) in [
            ("width", "calc(", "1px", ")"),
            ("width", "(", "1px", ")"),
            ("width", "calc(1px + (", "1px", "))"),
            ("width", "min(1px, max(2vw, ", "3px", "))"),
            ("width", "abs(-1px - ", "3px", ")"),
            ("color", "color-mix(in srgb, red, ", "blue", ")"),
            ("color", "rgb(from ", "red", " r g b)"),
            ("color", "light-dark(red, ", "blue", ")"),
            ("--x", "((", "", "))"),
            ("width", "var(--a, ", "1px", ")"),
            ("width", "if(style(--a): 1px; else: ", "2px", ")"),
            ("background-image", "image-set(", "'a' 1x", " 1x)"),
            ("transition-timing-function", "linear(", "0, 1", ")"),
        ] {
            let text = format!("{property}: {}{inner}{}", open.repeat(depth), close.repeat(depth));
            timed(&format!("{depth} × {property}: {open}"), || {
                let block = DeclarationBlock::parse(&text, &cx);
                drop(ComputedStyle::initial().with(&block).computed_text(faro_css::properties::LonghandId::Width));
                drop(block.css_text());
            });
        }
        let query = format!("{}(width){}", "(not ".repeat(depth), ")".repeat(depth));
        timed(&format!("{depth} × (not"), || MediaList::parse(&query).matches(&device));
    }
}

#[test]
fn reglas_metidas_a_mano_unas_dentro_de_otras() {
    let mut sheet = Stylesheet::parse("a {}", &ParseContext::default());
    let mut parent = sheet.rules()[0];
    // Una hoja no puede traer tantos niveles escritos, pero con `insertRule()` se van añadiendo de uno en uno.
    while let Ok(inner) = sheet.insert_rule(Some(parent), "b {}", 0) {
        parent = inner;
    }
    timed("reglas metidas a mano", || {
        let device = Device::new(Size { width: 800.0, height: 600.0 });
        let _ = RuleSet::new(&[SheetSource { sheet: &sheet, media: None, owner: None }], &device);
        assert!(sheet.css_text(sheet.rules()[0]).len() < 1_000_000);
    });
}

#[test]
fn listas_largas() {
    let cx = ParseContext::default();
    for count in [100, 20_000] {
        for (property, first, more) in [
            ("width", "calc(1px", " + min(1em, 2vw)"),
            ("width", "calc(1px", " + 1px"),
            ("width", "calc(1px", " * 1.0001"),
            ("width", "calc(1em", " / 1px * 1px"),
            ("width", "calc(1em", " + 1em * 1px / 1px"),
            ("width", "hypot(1px", ", 1em"),
            ("width", "max(1px", ", 1em"),
            ("background-image", "none", ", none"),
            ("background", "none", ", none"),
            ("mask", "none", ", none"),
            ("font-family", "a", ", a"),
            ("transform", "rotate(1deg)", " rotate(1deg)"),
            ("filter", "blur(1px)", " blur(1px)"),
            ("box-shadow", "1px 1px", ", 1px 1px"),
            ("transition", "top 1s", ", top 1s"),
            ("animation", "a 1s", ", a 1s"),
            ("grid-template-columns", "[a] 1px", " [a] 1px"),
            ("grid-template-areas", "\"a\"", " \"a\""),
            ("font-feature-settings", "\"abcd\"", ", \"abcd\""),
            ("clip-path", "polygon(1px 1px", ", 1px 1px"),
            ("d", "path(\"M0 0", " 1 1"),
            ("transition-timing-function", "linear(0", ", 1"),
            ("content", "\"a\"", " \"a\""),
            ("counter-reset", "a", " a"),
            ("will-change", "top", ", top"),
            ("background-image", "linear-gradient(red", ", red"),
            ("stroke-dasharray", "1", ", 1"),
            ("quotes", "'a' 'b'", " 'a' 'b'"),
            ("color", "red", " red"),
            ("color", "color-mix(in srgb, red", ", red"),
            ("cursor", "url(a)", ", url(a)"),
            ("background-image", "image-set(url(a) 1x", ", url(a) 1x"),
            ("font-variation-settings", "\"abcd\" 1", ", \"abcd\" 1"),
            ("grid-template-columns", "repeat(9999999, 1px)", " repeat(9999999, 1px)"),
            ("transition-property", "a", ", b"),
            ("shape-outside", "polygon(1px 1px", ", 1em 1px"),
            ("container-name", "a", " b"),
            ("text-shadow", "1px 1px", ", 1px 1px"),
        ] {
            let text = format!("{property}: {first}{}", more.repeat(count));
            timed(&format!("{count} × {property}: {more}"), || {
                let block = DeclarationBlock::parse(&text, &cx);
                let style = ComputedStyle::initial().with(&block);
                drop((block.css_text(), style.resolved_value(property, None)));
            });
        }
        let many = "color: red; ".repeat(count);
        timed(&format!("{count} declaraciones iguales"), || drop(DeclarationBlock::parse(&many, &cx).css_text()));
        let many: String = (0..count).map(|i| format!("--v{i}: {i}; ")).collect();
        timed(&format!("{count} variables"), || drop(DeclarationBlock::parse(&many, &cx).css_text()));
        let many: String = (0..count).map(|i| format!("@layer a{i} {{ b {{ color: red }} }} ")).collect();
        let document = tower(3, "b");
        timed(&format!("{count} capas"), || style_all(&document, &many));
        let many = format!("{}b {{ color: red }}", "b, ".repeat(count));
        timed(&format!("{count} selectores en una regla"), || style_all(&document, &many));
        for (name, start, repeated, end) in [
            ("consultas de medios", "", "@media (width > 1px) { b { color: red } } ", ""),
            ("condiciones de medios", "@media (width)", " and (width)", " { b { color: red } }"),
            ("condiciones de @supports", "@supports (color: red)", " or (color: red)", " { b { color: red } }"),
            ("condiciones de contenedor", "@container (width)", " and (width)", " { b { color: red } }"),
            ("reglas anidadas", "a { ", "& b { color: red } ", "}"),
            ("reglas anidadas sin punto y coma", "a { ", "b:hover { color: red } ", "}"),
            ("clases en un selector", "b", ".a", " { color: red }"),
            ("negaciones", "b", ":not(.a)", " { color: red }"),
            ("alternativas", "b:is(a", ", a", ") { color: red }"),
            ("fotogramas", "@keyframes a { ", "1% { color: red } ", "}"),
            ("momentos de un fotograma", "@keyframes a { 1%", ", 1%", " { color: red } }"),
            ("fuentes", "", "@font-face { font-family: a; src: url(b) } ", ""),
            ("orígenes de una fuente", "@font-face { font-family: a; src: url(b)", ", url(b)", " }"),
            ("letras de una fuente", "@font-face { font-family: a; src: url(b); unicode-range: U+1", ", U+1", " }"),
            ("subcapas", "@layer a", ".a", " { b { color: red } }"),
            ("espacios de nombres", "", "@namespace a url(b); ", "a|b { color: red }"),
            ("símbolos", "@counter-style a { symbols: a", " a", " }"),
            ("comentarios", "", "/**/", "b { color: red }"),
            ("reglas que no se entienden", "", "@a b {} ", ""),
            ("cierres que sobran", "", "}", " b { color: red }"),
            ("cadenas sin cerrar", "", "\"\n", " b { color: red }"),
        ] {
            let text = format!("{start}{}{end}", repeated.repeat(count));
            timed(&format!("{count} {name}"), || style_all(&document, &text));
        }
    }
}

#[test]
fn listas_dentro_de_listas() {
    let document = tower(3, "b");
    for (selectors, rules) in [(100, 100), (2_000, 1_000), (9_000, 1_000)] {
        // Cada regla de dentro lleva la lista entera de la de fuera.
        for selector in ["b", "b, b::before", ".a", ".a b"] {
            let list = vec![selector; selectors].join(", ");
            let css = format!("{list} {{ {} }}", "& { color: red } &:hover { color: red } ".repeat(rules / 2));
            timed(&format!("{selectors} × {selector} por {rules}"), || style_all(&document, &css));
        }
    }
}

#[test]
fn variables_que_se_multiplican() {
    let document = tower(3, "b");
    for levels in [5, 30, 2_000] {
        // Cada una cita dos veces a la anterior.
        let mut css = "b { --v0: aaaaaaaaaaaaaaaa;".to_owned();
        (1..levels).for_each(|i| css += &format!("--v{i}: var(--v{}) var(--v{});", i - 1, i - 1));
        css += &format!("content: var(--v{}); }}", levels - 1);
        timed(&format!("{levels} variables que se citan dos veces"), || style_all(&document, &css));
        // Muchas que citan a la misma, que ya es enorme.
        let mut css = format!("b {{ --v: {};", "a".repeat(500_000));
        (0..levels).for_each(|i| css += &format!("--w{i}: var(--v);"));
        timed(&format!("{levels} copias de una variable enorme"), || style_all(&document, &format!("{css} }}")));
        // En cadena y dentro de muchos paréntesis.
        let mut css = "b { --v0: a;".to_owned();
        (1..levels).for_each(|i| css += &format!("--v{i}: {}var(--v{}){};", "(".repeat(100), i - 1, ")".repeat(100)));
        timed(&format!("{levels} variables en cadena"), || style_all(&document, &format!("{css} }}")));
    }
}

/// Lo que se recuerda de unos elementos vale para sus hermanos y para los que llevan dentro: preguntar por todos cuesta lo que son.
#[test]
fn muchos_hermanos_y_muchos_antepasados() {
    let mut flat = Document::default();
    let root = flat.add(None, "main");
    (0..60_000).for_each(|i| _ = flat.add(Some(root), if i % 2 == 0 { "i.par" } else { "b" }));
    flat.add(Some(root), "b.ultimo");
    let deep = tower(500, "div");
    for selector in [
        ":nth-child(3n + 1)",
        ":nth-last-child(3n + 1)",
        ":nth-of-type(odd)",
        ":nth-last-of-type(2n)",
        ":nth-last-child(2n of .par)",
        ":only-of-type",
        "u ~ b",
        "u ~ i ~ b",
        "u ~ i + b",
        "main:has(u) b",
        "b:has(~ u)",
        "i:has(~ b ~ u)",
        "i:has(+ b ~ u)",
        "i:has(~ .ultimo)",
        "i:has(~ b + .ultimo)",
        "i:has(+ b ~ .ultimo)",
        "main:has(> b ~ u) b",
        "u b",
    ] {
        timed(selector, || style_all(&flat, &format!("{selector} {{ color: red }}")));
    }
    for selector in
        ["u div", "u div div div div", "div:has(u)", "div:has(div div div u)", ":not(u div) > div:not(:has(u))"]
    {
        timed(selector, || style_all(&deep, &format!("{selector} {{ color: red }}")));
    }
    timed("sibling-index()", || style_all(&flat, "b { width: calc(sibling-index() * 1px / sibling-count()) }"));
}

/// Cada `@scope` puede tener una raíz en cada nivel, y cada una se compara con las de fuera.
#[test]
fn ambitos_uno_dentro_de_otro() {
    let document = tower(300, "div");
    for levels in [1, 4, 12] {
        let rules = nested(levels, "div { color: red }", |inside| format!("@scope (div) {{ {inside} }}"));
        timed(&format!("{levels} @scope anidados"), || style_all(&document, &rules));
        let limited = nested(levels, "div { color: red }", |inside| format!("@scope (div) to (b) {{ {inside} }}"));
        timed(&format!("{levels} @scope con límite"), || style_all(&document, &limited));
    }
    timed("con :scope", || {
        style_all(&document, "@scope (div) { :scope div { color: red } :scope > div > div { color: blue } }")
    });
}
