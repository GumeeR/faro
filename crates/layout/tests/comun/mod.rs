//! Lo que comparten las pruebas que comparan la maquetación con la de Chromium.

use std::collections::HashMap;

use faro_base::json::Json;
use faro_base::{Lu, Point, Rect, Size};
use faro_css::{Device, ParseContext, SheetSource, Stylesheet};
use faro_dom::{Document, NodeId, QuirksMode, names};
use faro_layout::{ContentSource, LayoutTree, ScrollOffsets, StackingTree, layout};
use faro_style::StyleTree;

pub use self::fuentes::Fonts;
use anclas::Rules;

mod anclas;
mod fuentes;

/// Lo que nos podemos desviar de Chromium, en píxeles: un paso de su punto fijo por cada suma.
const TOLERANCE: f64 = 0.035;

/// Una página ya maquetada.
pub struct Page {
    pub document: Document,
    pub tree: LayoutTree,
    pub stacking: StackingTree,
    pub scroll: ScrollOffsets,
}

/// Analiza y maqueta una página sin imágenes.
pub fn load(html: &str, viewport: Size, fonts: &Fonts) -> Page {
    let document = faro_html::parse_document(html, faro_html::Options::default());
    lay_out(document, viewport, fonts, None)
}

/// Maqueta una página ya analizada. Sin `content` no tiene imágenes, pero sí sus reglas `@position-try`.
pub fn lay_out(document: Document, viewport: Size, fonts: &Fonts, content: Option<&dyn ContentSource>) -> Page {
    let quirks = document.quirks() == QuirksMode::Quirks;
    let mut cx = ParseContext::default();
    cx.quirks = quirks;
    let sheets: Vec<Stylesheet> = document
        .inclusive_descendants(document.root())
        .filter(|node| document.is_html(*node, &names::STYLE))
        .map(|node| Stylesheet::parse(&document.text_content(node).unwrap_or_default(), &cx))
        .collect();
    let sources: Vec<SheetSource<'_>> =
        sheets.iter().map(|sheet| SheetSource { sheet, media: None, owner: None }).collect();
    let mut styles = StyleTree::new(Device::new(viewport), quirks, None);
    styles.set_sheets(document.root(), &sources);
    styles.update(&document, fonts);
    let size = Size::new(Lu::from_f32(viewport.width), Lu::from_f32(viewport.height));
    let rules = Rules { document: &document, styles: &styles, fonts };
    let tree = layout(&document, &styles, content.unwrap_or(&rules), &fonts.0, size);
    let stacking = StackingTree::new(&tree);
    Page { document, tree, stacking, scroll: ScrollOffsets::default() }
}

/// La misma ruta que escribe el oráculo: `html:1>body:2>p:3`.
fn path_of(document: &Document, node: NodeId) -> String {
    let mut parts: Vec<String> = document
        .inclusive_ancestors(node)
        .filter_map(|id| {
            let name = document.element(id)?.local_name().as_str().to_owned();
            let before =
                std::iter::successors(document.previous_element_sibling(id), |s| document.previous_element_sibling(*s));
            Some(format!("{name}:{}", before.count() + 1))
        })
        .collect();
    parts.reverse();
    parts.join(">")
}

fn numbers(json: Option<&Json>) -> Vec<f64> {
    json.and_then(Json::as_array).into_iter().flatten().filter_map(Json::as_f64).collect()
}

fn rects(json: Option<&Json>) -> Vec<Vec<f64>> {
    json.and_then(Json::as_array).into_iter().flatten().map(|r| numbers(Some(r))).collect()
}

fn list(r: &Rect) -> Vec<f64> {
    [r.x, r.y, r.width, r.height].map(f64::from).to_vec()
}

fn ints(r: Rect<i32>) -> Vec<f64> {
    [r.x, r.y, r.width, r.height].map(f64::from).to_vec()
}

fn same(a: &[f64], b: &[f64]) -> bool {
    a.len() == b.len() && a.iter().zip(b).all(|(a, b)| (a - b).abs() <= TOLERANCE)
}

/// Un entero que sale de redondear una mitad puede caer de cualquiera de los dos lados.
fn same_rounded(a: &[f64], b: &[f64]) -> bool {
    a.len() == b.len() && a.iter().zip(b).all(|(a, b)| (a - b).abs() < 0.5)
}

fn show(v: &[f64]) -> String {
    v.iter().map(|n| format!("{}", (n * 1000.0).round() / 1000.0)).collect::<Vec<_>>().join(" ")
}

/// Los trozos que tienen área, si hay alguno, con los que están pegados en una misma línea hechos uno. De una caja en línea sin borde ni fondo
/// Chromium da un trozo por cada cosa que contiene, y de los vacíos cada navegador da los que quiere.
fn visible(rects: Vec<Vec<f64>>) -> Vec<Vec<f64>> {
    let has_area = |r: &Vec<f64>| r[2] > 0.0 && r[3] > 0.0;
    if !rects.iter().any(has_area) {
        return rects;
    }
    let mut out: Vec<Vec<f64>> = Vec::new();
    for r in rects.into_iter().filter(has_area) {
        match out.last_mut() {
            Some(last) if last[1] == r[1] && last[3] == r[3] && (last[0] + last[2] - r[0]).abs() < 0.05 => {
                last[2] += r[2]
            }
            _ => out.push(r),
        }
    }
    out
}

/// Compara una página y devuelve las diferencias, una por línea, y cuántas cosas ha mirado.
pub fn compare(page: &Page, golden: &Json) -> (Vec<String>, usize) {
    let Page { document, tree, stacking, scroll } = page;
    let mut out = Vec::new();
    let mut checked = 0;
    let nodes: HashMap<String, NodeId> = document
        .inclusive_descendants(document.root())
        .filter(|n| document.element(*n).is_some())
        .map(|n| (path_of(document, n), n))
        .collect();
    let boxes = golden.get("cajas").and_then(Json::as_array).unwrap_or_default();
    let name = |c: &Json| {
        let path = c.get("ruta").and_then(Json::as_str).unwrap_or_default();
        c.get("id")
            .and_then(Json::as_str)
            .map_or_else(|| path.rsplit('>').next().unwrap_or(path).to_owned(), |id| format!("#{id}"))
    };
    for c in boxes {
        let path = c.get("ruta").and_then(Json::as_str).unwrap_or_default();
        let Some(&node) = nodes.get(path) else {
            out.push(format!("falta {path}"));
            continue;
        };
        if document.element(node).is_some_and(|e| *e.namespace() == faro_dom::Namespace::Svg) {
            // Lo de dentro de un SVG no es cosa de la maquetación.
            continue;
        }
        let mut results: Vec<(&str, Vec<f64>, Vec<f64>, bool)> = Vec::new();
        let mut check = |what, ours, theirs, rounded| results.push((what, ours, theirs, rounded));
        let number = |key| c.get(key).and_then(Json::as_f64).unwrap_or_default();
        check("caja", list(&tree.bounding_rect(node, scroll)), ["x", "y", "w", "h"].map(number).to_vec(), false);
        if c.get("rects").is_some() {
            let ours: Vec<Vec<f64>> = tree.client_rects(node, scroll).iter().map(|r| list(r).to_vec()).collect();
            check("trozos", visible(ours).concat(), visible(rects(c.get("rects"))).concat(), false);
        }
        if c.get("off").is_some() {
            check("offset", ints(tree.offset_rect(document, node, scroll)), numbers(c.get("off")), true);
            let parent = tree.offset_parent(document, node).map_or_else(String::new, |p| path_of(document, p));
            let expected = c.get("padre").and_then(Json::as_str).unwrap_or_default();
            if parent != expected {
                out.push(format!("{} offsetParent: {parent} ≠ {expected}", name(c)));
            }
        }
        check("client", ints(tree.client_area(document, node)), numbers(c.get("cli")), true);
        if c.get("scr").is_some() {
            let size = tree.scroll_size(document, node);
            check("scroll", vec![size.width.into(), size.height.into()], numbers(c.get("scr")), true);
        }
        checked += results.len();
        for (what, ours, theirs, rounded) in results {
            if !(if rounded { same_rounded(&ours, &theirs) } else { same(&ours, &theirs) }) {
                out.push(format!("{} {what}: {} ≠ {}", name(c), show(&ours), show(&theirs)));
            }
        }
    }
    for t in golden.get("textos").and_then(Json::as_array).unwrap_or_default() {
        let path = t.get("ruta").and_then(Json::as_str).unwrap_or_default();
        let index = t.get("n").and_then(Json::as_f64).unwrap_or_default() as usize;
        let node = nodes.get(path).and_then(|parent| document.children(*parent).nth(index));
        let ours = node.map_or_else(Vec::new, |node| {
            let len = document.text(node).map_or(0, str::len) as u32;
            tree.text_rects(node, 0..len, scroll).iter().map(|r| list(r).to_vec()).collect()
        });
        checked += 1;
        let (ours, theirs) = (visible(ours).concat(), visible(rects(t.get("rects"))).concat());
        if !same(&ours, &theirs) {
            let text: String = node.and_then(|n| document.text(n)).unwrap_or_default().chars().take(20).collect();
            let split = |v: &[f64]| v.chunks(4).map(show).collect::<Vec<_>>().join(" | ");
            out.push(format!(
                "texto «{}» en {}: {} ≠ {}",
                text.trim(),
                path.rsplit('>').next().unwrap_or(path),
                split(&ours),
                split(&theirs)
            ));
        }
    }
    if let Some(points) = golden.get("puntos") {
        let at = |key| points.get(key).and_then(Json::as_f64).unwrap_or_default();
        let columns = at("nx") as usize;
        // Los que están en el borde de algo van con un -2.
        for (i, expected) in numbers(points.get("caja")).into_iter().enumerate().filter(|(_, n)| *n > -2.0) {
            let p = Point::new(
                (at("x0") + (i % columns) as f64 * at("dx")) as f32,
                (at("y0") + (i / columns) as f64 * at("dy")) as f32,
            );
            let hit = tree.hit_test(stacking, scroll, p).map(|hit| tree.node_of(hit.id));
            let element =
                hit.and_then(|n| if document.element(n).is_some() { Some(n) } else { document.parent_element(n) });
            let ours = element.map_or_else(String::new, |n| path_of(document, n));
            let theirs = boxes.get(expected as usize).filter(|_| expected >= 0.0);
            let path = theirs.and_then(|c| c.get("ruta")).and_then(Json::as_str).unwrap_or_default();
            checked += 1;
            if ours != path && !(path.is_empty() && matches!(&*ours, "" | "html:1")) && !path.contains("svg:") {
                out.push(format!("punto {} {}: {ours} ≠ {path}", p.x, p.y));
            }
        }
    }
    (out, checked)
}
