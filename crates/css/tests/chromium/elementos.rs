//! La hoja del navegador contra la de Chromium, elemento por elemento.
//!
//! Los datos los escribe `herramientas/css_elementos.mjs` a partir de `tests/casos/elementos.html`.

use std::collections::{BTreeMap, HashMap};

use crate::comun::arbol::{Handle, Tree};
use crate::comun::{Known, Report, fields, read};
use faro_base::Size;
use faro_css::values::ToCss;
use faro_css::{
    ComputedStyle, DeclarationBlock, Device, Element, FontMetrics, Matcher, ParseContext, PseudoElement, Relation,
    RuleSet, SheetSource, StyleRequest, Stylesheet, Stylist, Tree as Scope,
};

/// Los primeros elementos del árbol son los únicos que se dibujan, y Chromium contesta con sus medidas de verdad.
const RENDERED: usize = 5;
const HTML: &str = "http://www.w3.org/1999/xhtml";
const MEASURED: [&str; 6] = ["width", "height", "inline-size", "block-size", "perspective-origin", "transform-origin"];

fn properties(text: &str) -> BTreeMap<&str, &str> {
    text.split(" ¦ ").filter_map(|declaration| declaration.split_once(": ")).collect()
}

/// Una manera de ver la misma página.
struct Variant {
    name: &'static str,
    quirks: bool,
    /// Atributo `style` de la raíz.
    root: &'static str,
    /// Lo que cambia respecto a `elementos.tsv`.
    data: Option<&'static str>,
    known: &'static str,
}

/// La página con todos los elementos.
struct Page {
    tree: Tree,
    /// El atributo `style` de cada uno, y su idioma, que `style` da como sugerencia, igual que los demás atributos.
    attached: Vec<[Option<DeclarationBlock>; 2]>,
    stylist: Stylist,
    matcher: Matcher,
}

fn metrics(style: &ComputedStyle) -> FontMetrics {
    FontMetrics::fallback(style.font_size().px)
}

impl Page {
    fn new(root: &str, quirks: bool) -> Page {
        let tree = Tree::load("elementos.json");
        let block = |text: &str| DeclarationBlock::parse(text, &ParseContext::default());
        let attached = tree.elements().map(|element| {
            let inline = if element.index == 0 { Some(root) } else { element.attribute("style") };
            let language = element.attribute("lang").map(|lang| block(&format!("-webkit-locale: \"{lang}\"")));
            [inline.map(block), language]
        });
        let attached = attached.collect();
        let mut device = Device::new(Size { width: 800.0, height: 600.0 });
        device.dark = true;
        Page { tree, attached, stylist: Stylist::new(device, quirks), matcher: Matcher::new(quirks) }
    }

    /// Estilos de todos los elementos con esas reglas, de la raíz a las hojas.
    fn styles(&self, scopes: &[Scope<'_>]) -> Vec<ComputedStyle> {
        let mut styles: Vec<ComputedStyle> = Vec::with_capacity(self.tree.len());
        for (element, [inline, language]) in self.tree.elements().zip(&self.attached) {
            let mut request = StyleRequest::new(&element, scopes, &self.matcher, &metrics);
            request.parent = element.parent().map(|parent| &styles[parent.index]);
            request.root = styles.first();
            request.body = styles.get(3);
            (request.inline, request.hints) = (inline.as_ref(), language.as_ref());
            let style = self.stylist.style(&request);
            styles.push(style);
        }
        styles
    }

    /// Lo que hay en un sitio, `posición` o `posición::pseudoelemento`: su nombre y su estilo.
    fn at(&self, place: &str, scopes: &[Scope<'_>], styles: &[ComputedStyle]) -> (String, ComputedStyle) {
        let (index, pseudo) = place.split_once("::").map_or((place, None), |(index, name)| (index, Some(name)));
        let element = self.tree.elements().nth(index.parse().expect("es una posición")).expect("está en el árbol");
        let own = &styles[element.index];
        let Some(name) = pseudo else { return (element.describe(), own.clone()) };
        let mut request = StyleRequest::new(&element, scopes, &self.matcher, &metrics);
        request.root = styles.first();
        let pseudo = PseudoElement::from_name(name).expect("lo conocemos");
        (format!("{}::{name}", element.describe()), self.stylist.computed_pseudo_style(&request, own, &pseudo))
    }
}

fn compare(variant: &Variant) {
    let page = Page::new(variant.root, variant.quirks);
    let styles = page.styles(&[]);
    let standard = read("elementos.tsv");
    let mut rows: HashMap<String, String> =
        standard.lines().map(fields).map(|mut row| (row.remove(0), row.remove(0))).collect();
    if let Some(data) = variant.data {
        rows.extend(read(data).lines().map(fields).map(|mut row| (row.remove(0), row.remove(0))));
    }
    let reference = rows.remove("referencia").expect("la primera fila es la referencia");
    let reference = properties(&reference);

    let mut report = Report::new(Known::load(variant.known));
    let index = |key: &str| key.split("::").next().and_then(|index| index.parse::<usize>().ok());
    let mut keys: Vec<&String> = rows.keys().collect();
    keys.sort_by_key(|key| index(key));
    for key in keys {
        let expected = properties(&rows[key]);
        let (name, style) = page.at(key, &[], &styles);
        for (property, usual) in &reference {
            if index(key) < Some(RENDERED) && MEASURED.contains(property) {
                continue;
            }
            let own = style.resolved_value(property, None);
            let expected = expected.get(property).unwrap_or(usual);
            // Las que Faro no tiene están apuntadas en las diferencias de `declaraciones`.
            if !own.is_empty() || expected.is_empty() {
                let difference = (own != **expected).then(|| format!("    esperado {expected}\n    obtenido {own}"));
                report.case(&format!("{property}\t{name}"), difference);
            }
        }
    }
    report.finish(variant.name);
}

#[test]
fn hoja_del_navegador() {
    compare(&Variant { name: "elementos", quirks: false, root: "", data: None, known: "diferencias-elementos.txt" });
}

#[test]
fn modo_de_compatibilidad() {
    compare(&Variant {
        name: "elementos en modo de compatibilidad",
        quirks: true,
        root: "",
        data: Some("elementos-quirks.tsv"),
        known: "diferencias-elementos-quirks.txt",
    });
}

#[test]
fn esquema_oscuro() {
    compare(&Variant {
        name: "elementos con el esquema oscuro",
        quirks: false,
        root: "color-scheme: dark",
        data: Some("elementos-oscuros.tsv"),
        known: "diferencias-elementos-oscuros.txt",
    });
}

/// Lo que la página no puede cambiar, como el borde de una casilla o el desborde de un campo, y lo que un elemento no hereda.
#[test]
fn ajustes() {
    let page = Page::new("", false);
    let mut report = Report::new(Known::load("diferencias-ajustes.txt"));
    let pseudos = ["marker", "backdrop", "before", "after", "placeholder", "file-selector-button", "details-content"];
    let selector = pseudos.iter().fold("#todo *".to_owned(), |list, name| format!("{list}, #todo *::{name}"));
    // Todo lo que hay dentro de `<div id="todo">` y es de HTML.
    let is_probed = |place: &&str| {
        let index = place.split("::").next().and_then(|index| index.parse().ok()).unwrap_or(0);
        index >= RENDERED && page.tree.elements().nth(index).is_some_and(|element| element.namespace() == HTML)
    };
    let standard = read("elementos.tsv");
    let places: Vec<&str> =
        standard.lines().skip(1).filter_map(|line| line.split('\t').next()).filter(is_probed).collect();
    let data = read("ajustes.tsv");
    let rows: Vec<Vec<String>> = data.lines().map(fields).collect();
    for rows in rows.chunk_by(|a, b| a[0] == b[0]) {
        let written = &rows[0][0];
        let css = match written.strip_prefix("^ ") {
            Some(declarations) => format!(":root {{ {declarations} }}"),
            None => format!("{selector} {{ {written} }}"),
        };
        let sheet = Stylesheet::parse(&css, &ParseContext::default());
        let rules = RuleSet::new(&[SheetSource { sheet: &sheet, media: None, owner: None }], page.stylist.device());
        let scopes = [Scope { rules: &rules, relation: Relation::Contains, host: None }];
        let styles = page.styles(&scopes);
        let found: Vec<_> = places.iter().map(|place| page.at(place, &scopes, &styles)).collect();
        for row in rows {
            let [_, property, usual, others] = &row[..] else { panic!("fila incompleta: {row:?}") };
            let others = properties(others);
            let written = if written.starts_with('^') { format!("^ {property}") } else { written.clone() };
            for (place, (name, style)) in places.iter().zip(&found) {
                let own = style.resolved_value(property, None);
                let expected = others.get(place).copied().unwrap_or(usual);
                // Las propiedades que Faro no tiene no contestan nada.
                if !own.is_empty() || expected.is_empty() {
                    let difference = (own != expected).then(|| format!("    esperado {expected}\n    obtenido {own}"));
                    report.case(&format!("{written}\t{name}"), difference);
                }
            }
        }
    }
    report.finish("ajustes");
}

/// `getComputedStyle` enseña lo que dice la página, pero la caja es otra. Las respuestas salen de poner un texto a cada lado y mirar si
/// siguen los tres en la misma línea, y de dar un margen a lo de dentro y mirar si se sale.
#[test]
fn los_campos_son_cajas_enteras() {
    let page = Page::new("", false);
    for (declared, all) in [
        ("inline", "inline-block"),
        ("inline-block", "inline-block"),
        ("inline list-item", "inline-block"),
        ("inline-table", "inline-block"),
        ("ruby", "inline-block"),
        ("block", "flow-root"),
        ("list-item", "flow-root"),
        ("table", "flow-root"),
        ("table-cell", "flow-root"),
        ("ruby-text", "flow-root"),
        ("inline-flex", "inline-flex"),
        ("grid", "grid"),
        ("-webkit-box", "-webkit-box"),
        ("-webkit-inline-box", "-webkit-inline-box"),
        ("none", "none"),
    ] {
        let css = format!("form > * {{ appearance: none; display: {declared} }}");
        let sheet = Stylesheet::parse(&css, &ParseContext::default());
        let sources = [SheetSource { sheet: &sheet, media: None, owner: None }];
        let rules = RuleSet::new(&sources, page.stylist.device());
        let styles = page.styles(&[Scope { rules: &rules, relation: Relation::Contains, host: None }]);
        let mut fields = 0;
        // Uno escondido no se puede enseñar de ninguna manera.
        let is_hidden = |element: &Handle<'_>| element.attribute("type") == Some("hidden");
        for (element, style) in page.tree.elements().zip(&styles).filter(|(element, _)| !is_hidden(element)) {
            let is_field = matches!(element.local_name(), "button" | "fieldset" | "input" | "select" | "textarea");
            if is_field && element.parent().is_some_and(|parent| parent.local_name() == "form") {
                fields += 1;
                // Cómo se reparte lo de dentro solo lo decide la página en los grupos y, menos la caja antigua, en los botones.
                let expected = match (element.local_name(), all) {
                    ("input" | "select" | "textarea", "inline-flex") => "inline-block",
                    ("input" | "select" | "textarea", "grid") => "flow-root",
                    ("button" | "input" | "select" | "textarea", "-webkit-box") => "flow-root",
                    ("button" | "input" | "select" | "textarea", "-webkit-inline-box") => "inline-block",
                    _ => all,
                };
                assert_eq!(style.resolved_value("display", None), declared, "{}", element.describe());
                assert_eq!(style.display().to_css_string(), expected, "{}", element.describe());
            } else if !is_field {
                assert_eq!(style.display(), style.computed_display(), "{}", element.describe());
            }
        }
        assert!(fields > 20, "solo se han mirado {fields}");
    }
}
