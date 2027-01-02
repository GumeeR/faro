//! La cascada entera contra Chromium: hojas pequeñas sobre el árbol de `arbol.json` y lo que vale cada propiedad.
//!
//! Los datos los escribe `herramientas/css_cascada.mjs` a partir de `tests/casos/cascada.txt`.

use std::collections::HashMap;

use crate::comun::arbol::{Handle, Tree as Document};
use crate::comun::pagina::Page;
use crate::comun::{Known, Report, read};
use faro_base::{Json, Sides, Size};
use faro_css::properties::Change;
use faro_css::values::ToCss;
use faro_css::{
    AncestorFilter, ComputedStyle, Container, DeclarationBlock, Device, Element, FontMetrics, Highlight, Matcher,
    ParseContext, PseudoElement, Relation, RuleSet, SheetSource, StyleRequest, Stylesheet, Stylist, Tree, UsedValues,
};

const DEVICE: Size = Size { width: 800.0, height: 600.0 };

/// Los estilos de todo un documento, de la raíz a las hojas, como los calculará `style`.
struct Styled<'a> {
    document: &'a Document,
    trees: [Tree<'a>; 1],
    stylist: &'a Stylist,
    matcher: Matcher,
    inline: Attached,
    hints: Attached,
    styles: Vec<ComputedStyle>,
}

/// Declaraciones que lleva puestas cada elemento, por su posición.
type Attached = HashMap<usize, DeclarationBlock>;

fn metrics(style: &ComputedStyle) -> FontMetrics {
    let size = style.font_size().px;
    FontMetrics { line_height: (size * 1.125).round(), ..FontMetrics::fallback(size) }
}

/// Medidas de un contenedor de los casos, que siempre tienen un ancho fijo.
fn container(style: &ComputedStyle) -> Container<'_> {
    let width = style.width().to_css_string().strip_suffix("px").and_then(|width| width.parse().ok());
    Container { style, width, height: None }
}

impl<'a> Styled<'a> {
    fn new(
        document: &'a Document,
        rules: &'a RuleSet,
        stylist: &'a Stylist,
        [inline, hints]: [Attached; 2],
    ) -> Styled<'a> {
        let trees = [Tree { rules, relation: Relation::Contains, host: None }];
        let mut out =
            Styled { document, trees, stylist, matcher: Matcher::new(false), inline, hints, styles: Vec::new() };
        let mut filters: Vec<AncestorFilter> = Vec::new();
        for element in document.elements() {
            let parent = element.parent();
            let filter = parent.map_or(AncestorFilter::EMPTY, |parent| filters[parent.index].with(&parent));
            let style = out.request(&element, &filter, |request| stylist.style(request));
            // El filtro solo ahorra trabajo: sin él sale lo mismo.
            let unfiltered = out.request(&element, &AncestorFilter::FULL, |request| stylist.style(request));
            assert_eq!(
                style.change_to(&unfiltered),
                Change::None,
                "el filtro cambia el estilo del elemento {}",
                element.index
            );
            filters.push(filter);
            out.styles.push(style);
        }
        out
    }

    fn request<T>(
        &self,
        element: &Handle<'_>,
        filter: &AncestorFilter,
        f: impl FnOnce(&StyleRequest<'_, Handle<'_>>) -> T,
    ) -> T {
        let ancestors = std::iter::successors(element.parent(), Element::parent);
        let containers: Vec<Container<'_>> =
            ancestors.map(|ancestor| container(&self.styles[ancestor.index])).collect();
        let mut request = StyleRequest::new(element, &self.trees, &self.matcher, &metrics);
        request.parent = containers.first().map(|container| container.style);
        request.root = self.styles.first();
        request.filter = filter;
        request.inline = self.inline.get(&element.index);
        request.hints = self.hints.get(&element.index);
        request.query_containers = &containers;
        f(&request)
    }

    fn value(&self, index: usize, pseudo: &str, property: &str) -> String {
        let own = &self.styles[index];
        let Some(pseudo) = PseudoElement::from_name(pseudo) else { return own.resolved_value(property, None) };
        let element = self.document.elements().nth(index).expect("el guion solo pregunta por los que hay");
        if let Some(highlight) = self.highlight(&element, &pseudo) {
            return highlight.style().resolved_value(property, None);
        }
        self.request(&element, &AncestorFilter::FULL, |request| {
            self.stylist.computed_pseudo_style(request, own, &pseudo)
        })
        .resolved_value(property, None)
    }

    /// Un resaltado del texto, que se hereda de la raíz hacia abajo.
    fn highlight(&self, element: &Handle<'_>, pseudo: &PseudoElement) -> Option<Highlight> {
        let outer = element.parent().and_then(|parent| self.highlight(&parent, pseudo));
        self.request(element, &AncestorFilter::FULL, |request| {
            self.stylist.highlight(request, &self.styles[element.index], outer.as_ref(), pseudo)
        })
    }
}

#[test]
fn contra_get_computed_style() {
    let document = Document::load("arbol.json");
    let cases = Json::parse(&read("cascada.json")).expect("lo escribe un guion nuestro");
    let text = |json: &Json| json.as_str().expect("es un texto").to_owned();
    let index = |json: &Json| json.as_f64().expect("es una posición") as usize;
    let list = |json: &Json, key: &str| json.get(key).and_then(Json::as_array).expect("es una lista").to_vec();
    let cx = ParseContext::default();
    let mut report = Report::new(Known::load("diferencias-cascada.txt"));
    for case in cases.as_array().expect("es una lista") {
        let sheet = Stylesheet::parse(&text(case.get("hoja").expect("tiene hoja")), &cx);
        let mut device = Device::new(DEVICE);
        device.dark = true;
        let rules = RuleSet::new(&[SheetSource { sheet: &sheet, media: None, owner: None }], &device);
        let mut stylist = Stylist::new(device, false);
        stylist.set_registered_properties(rules.registered_properties());
        let attached = |key: &str, cx: &ParseContext| -> Attached {
            let items = list(case, key).into_iter().map(|item| {
                let [element, style] = item.as_array().expect("son dos") else { panic!("son dos") };
                (index(element), DeclarationBlock::parse(&text(style), cx))
            });
            items.collect()
        };
        let styled = Styled::new(&document, &rules, &stylist, [attached("linea", &cx), attached("atributos", &cx)]);
        for expected in list(case, "espera") {
            let [element, pseudo, property, value] = expected.as_array().expect("son cuatro") else {
                panic!("son cuatro")
            };
            let (pseudo, property, value) = (text(pseudo), text(property), text(value));
            let own = styled.value(index(element), &pseudo, &property);
            let name =
                format!("{}{pseudo}", styled.document.elements().nth(index(element)).expect("existe").describe());
            let key = format!("{}\t{name} {property}", case.get("nombre").map(text).unwrap_or_default());
            report.case(&key, (own != value).then(|| format!("    esperado {value}\n    obtenido {own}")));
        }
    }
    report.finish("cascada");
}

#[test]
fn se_recuerda_la_caja_que_habria_sido() {
    let mut page = Page::new("");
    let style = |page: &Page, css: &str| page.style(&DeclarationBlock::parse(css, &ParseContext::default()));
    let check = |page: &Page, css: &str, expected: [&str; 2]| {
        let style = style(page, css);
        assert_eq!([style.original_display().to_css_string(), style.display().to_css_string()], expected, "{css}");
    };
    check(&page, "display: inline", ["inline", "inline"]);
    check(&page, "display: inline; position: absolute", ["inline", "block"]);
    check(&page, "display: block; position: fixed", ["block", "block"]);
    check(&page, "display: inline-flex; float: left", ["inline-flex", "flex"]);
    check(&page, "display: table-cell; position: absolute", ["table-cell", "block"]);
    check(&page, "display: none; float: left", ["none", "none"]);
    // Lo que cambia por cómo es la caja, y no por dónde está, cuenta como si se hubiera escrito así.
    let clamped =
        "display: -webkit-inline-box; -webkit-box-orient: vertical; -webkit-line-clamp: 3; position: absolute";
    check(&page, clamped, ["inline-block", "block"]);
    page.parent = style(&page, "display: grid");
    check(&page, "display: inline", ["inline", "block"]);
    check(&page, "display: inline-table; position: absolute", ["inline-table", "table"]);

    // No se ve en lo calculado, pero mueve lo que se sale del flujo.
    let [inline, block] =
        ["inline", "block"].map(|display| style(&page, &format!("display: {display}; position: absolute")));
    assert_eq!(inline.change_to(&block), Change::Layout);
}

/// Las respuestas son lo que da `getBoundingClientRect`, que mide lo que se ve y no lo calculado.
#[test]
fn las_medidas_llevan_puesto_el_zoom() {
    let mut page = Page::new("");
    let style = |page: &Page, css: &str| page.style(&DeclarationBlock::parse(css, &ParseContext::default()));
    let outside = page.parent.clone();
    for (outer, own, width) in [
        ("zoom: 2", "width: 10vw", 160.0),
        ("zoom: 2", "width: 10em; font-size: 20px", 400.0),
        ("zoom: 2", "width: 10rem", 320.0),
        ("zoom: 2", "width: 10ch; font-size: 16px", 160.0),
        ("font-size: 10px", "width: 1em; zoom: 2; font-size: 200%", 40.0),
        ("width: 100px", "width: inherit; zoom: 2", 200.0),
        ("zoom: 3", "width: 10px; zoom: 150%", 45.0),
        ("zoom: 3", "width: 10px; zoom: 0", 30.0),
        ("zoom: 3", "width: 10px; zoom: normal", 30.0),
        ("zoom: 3", "width: 10px; zoom: inherit", 90.0),
    ] {
        page.parent = outside.clone();
        page.parent = style(&page, outer);
        let own_style = style(&page, own);
        assert_eq!(own_style.width().to_css_string(), format!("{width}px"), "{outer} > {own}");
        // Lo que ya está maquetado se enseña a su tamaño natural.
        let used = UsedValues { size: Some(Size { width, height: 0.0 }), ..UsedValues::default() };
        assert_eq!(own_style.resolved_value("width", Some(&used)), own_style.resolved_value("width", None));
    }
    page.parent = outside.clone();
    let tracks = Some(("[a] 30px [15px] 7.5px".to_owned(), "none".to_owned()));
    let used = UsedValues { tracks, inset: Some(Sides::all(Some(3.0))), ..UsedValues::default() };
    let grid = style(&page, "display: grid; zoom: 1.5; grid-template-columns: [a] 20px 5px; position: relative");
    assert_eq!(grid.resolved_value("grid-template-columns", Some(&used)), "[a] 20px [15px] 5px");
    assert_eq!(grid.resolved_value("inset", Some(&used)), "2px");

    // Los hijos cambian aunque no hereden ninguna longitud, y una imagen sin medidas, también.
    let [natural, large] = ["", "zoom: 2"].map(|css| style(&page, css));
    assert!(!natural.inherits_the_same(&large));
    assert_eq!(natural.change_to(&large), Change::Layout);
}

/// Un botón deja de dibujarse como los del sistema en cuanto la página le pone borde o fondo. Desde JavaScript no se ve: las respuestas
/// salen de comparar capturas de un botón con cada declaración y de otro sin ninguna.
#[test]
fn la_pagina_viste_a_un_control() {
    let mut page = Page::new("");
    let is_restyled =
        |page: &Page, css: &str| page.style(&DeclarationBlock::parse(css, &ParseContext::default())).is_restyled();
    assert!(!is_restyled(&page, "background-color: red"), "no es un control");
    page.set_css("div { appearance: auto }");
    for css in [
        "background-color: ButtonFace",
        "background-image: none",
        "background-position-x: 0%",
        "background-size: auto",
        "background-attachment: scroll",
        "background-origin: padding-box",
        "background-clip: border-box",
        "border-top-color: ButtonBorder",
        "border-left-style: outset",
        "border-bottom-width: 2px",
        "border-top-left-radius: 0",
        "border-image-source: none",
        "border-image-width: 1",
        "border-inline-start-width: 2px",
        "background-color: initial",
        "background-color: ButtonFace !important",
        "background-color: var(--nada)",
        "all: unset; appearance: auto",
    ] {
        assert!(is_restyled(&page, css), "{css}");
    }
    for css in [
        "",
        "background-repeat: repeat",
        "background-blend-mode: normal",
        "outline-color: red",
        "box-shadow: none",
        "border-top-width: revert",
        "color: red",
        "all: revert; appearance: auto",
        // Así ya no hay ningún aspecto que quitar.
        "appearance: none; background-color: red",
    ] {
        assert!(!is_restyled(&page, css), "{css}");
    }
    // Lo que diga la hoja del navegador o un atributo de los antiguos no es de la página.
    let hint = DeclarationBlock::parse("background-color: red", &ParseContext::default());
    let own = DeclarationBlock::default();
    let style = page.with_request(&own, |request| page.stylist.style(&StyleRequest { hints: Some(&hint), ..*request }));
    assert!(!style.is_restyled());
}
