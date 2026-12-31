//! Maquetar otra vez aprovechando el texto de la anterior da lo mismo que hacerlo todo de nuevo, se cambie lo que se cambie entre medias.

#[path = "comun/fuentes.rs"]
mod fuentes;

use std::path::Path;

use faro_base::json::Json;
use faro_base::{Lu, Rng, Size};
use faro_css::{Device, ParseContext, SheetSource, Stylesheet};
use faro_dom::{Document, NodeId, QuirksMode, Recording, names};
use faro_font::FaceRule;
use faro_layout::{Changes, LayoutTree, TextMemory, layout, layout_again, layout_changes};
use faro_style::StyleTree;
use fuentes::Fonts;

const TEXTS: [&str; 6] = ["", " ", "uno dos", "tres-cuatro\ncinco", "שלום a ", "largo largo largo largo largo"];
const STYLES: [&str; 8] = [
    "",
    "font-size:23px",
    "display:inline-block",
    "white-space:nowrap",
    "float:left",
    "direction:rtl",
    "position:absolute",
    "letter-spacing:2px;overflow-wrap:anywhere",
];

/// Todo lo que se decide al maquetar, en texto.
fn describe(tree: &LayoutTree) -> Vec<String> {
    tree.ids()
        .map(|id| {
            let b = &tree[id];
            format!("{:?} {:?} {:?} {:?} {:?}", b.source, b.rect, b.extent, b.scrollable, b.lines)
        })
        .collect()
}

/// Cambia algo del documento.
fn change(document: &mut Document, rng: &mut Rng) {
    let all: Vec<NodeId> = document.inclusive_descendants(document.root()).collect();
    let is_visible = |id: &NodeId| {
        let inside = |tag| document.inclusive_ancestors(*id).any(|a| document.is_html(a, tag));
        inside(&names::BODY) && !document.is_html(*id, &names::BODY)
    };
    let visible: Vec<NodeId> = all.into_iter().filter(is_visible).collect();
    if visible.is_empty() {
        return;
    }
    let mut any = || *rng.pick(&visible);
    let (node, other) = (any(), any());
    let is_element = document.element(node).is_some();
    match rng.below(5) {
        0 => {
            let text = document.create_text(*rng.pick(&TEXTS));
            let _ = document.insert_before(document.parent(node).expect("está en <body>"), text, Some(node));
        }
        // Meterlo dentro de sí mismo no se puede, y no pasa nada.
        1 => drop(document.append_child(if document.element(other).is_some() { other } else { return }, node)),
        2 if is_element => document.set_attr(node, "style", *rng.pick(&STYLES)),
        3 if !is_element => document.set_data(node, *rng.pick(&TEXTS)),
        _ => document.detach(node),
    }
}

#[test]
fn aprovechar_el_texto_da_lo_mismo_que_empezar_de_cero() {
    let fonts = Fonts::for_tests();
    let dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/azar");
    // La misma memoria para todas: tampoco importa que venga de otra página.
    let (mut memory, mut rng) = (TextMemory::new(), Rng::new(7));
    for theme in ["bloques", "flotantes", "intrinseco", "lineas", "listas", "mezcla", "posicion", "sentidos", "tablas"]
    {
        let data = std::fs::read_to_string(dir.join(theme).with_extension("json")).expect("se lee");
        let data = Json::parse(&data).expect("es JSON");
        let prefix = data.get("antes").and_then(Json::as_str).unwrap_or_default();
        let cases = data.get("casos").and_then(Json::as_array).unwrap_or_default();
        for case in cases.iter().step_by(5) {
            let own = case.get("html").and_then(Json::as_str).unwrap_or_default();
            let mut document = faro_html::parse_document(&format!("{prefix}{own}"), faro_html::Options::default());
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
            let mut styles = StyleTree::new(Device::new(Size::new(400.0, 300.0)), quirks, None);
            styles.set_sheets(document.root(), &sources);
            document.set_recording(Recording::Changes);
            for step in 0..8 {
                let mutations = document.take_mutations();
                styles.note(&document, &mutations);
                styles.update(&document, &fonts);
                let size = Size::new(Lu::px(400), Lu::px(300));
                let again = layout_again(&document, &styles, &(), &fonts.0, size, &mut memory);
                let fresh = layout(&document, &styles, &(), &fonts.0, size);
                assert_eq!(describe(&again), describe(&fresh), "{theme}, paso {step}: {own}");
                change(&mut document, &mut rng);
            }
        }
    }
}

#[test]
fn una_fuente_nueva_cambia_el_texto_que_ya_estaba() {
    let fonts = Fonts::for_tests();
    let document = faro_html::parse_document(
        "<!DOCTYPE html><p style='font:20px Nueva,Arial'>iiiiii</p>",
        faro_html::Options::default(),
    );
    let mut styles = StyleTree::new(Device::new(Size::new(400.0, 300.0)), false, None);
    styles.update(&document, &fonts);
    let mut memory = TextMemory::new();
    let size = Size::new(Lu::px(400), Lu::px(300));
    let mut lay_out = || describe(&layout_again(&document, &styles, &(), &fonts.0, size, &mut memory));
    let before = lay_out();
    assert_eq!(before, lay_out());
    let data = include_bytes!("../../../recursos/fuentes/faro-cuadros.ttf");
    fonts.0.add(FaceRule::new("Nueva"), data.to_vec()).expect("es buena");
    assert_ne!(before, lay_out());
}

/// Una página al azar que va cambiando.
struct Changing {
    document: Document,
    styles: StyleTree,
    tree: LayoutTree,
    memory: TextMemory,
    /// Cuántas veces ha bastado con recolocar una parte.
    parts: usize,
}

const VIEWPORT: Size<Lu> = Size::new(Lu::px(400), Lu::px(300));

impl Changing {
    fn open(html: &str, fonts: &Fonts) -> Changing {
        let mut document = faro_html::parse_document(html, faro_html::Options::default());
        let quirks = document.quirks() == QuirksMode::Quirks;
        let mut cx = ParseContext::default();
        cx.quirks = quirks;
        let is_style = |node: &NodeId| document.is_html(*node, &names::STYLE);
        let sheets: Vec<Stylesheet> = document
            .inclusive_descendants(document.root())
            .filter(is_style)
            .map(|node| Stylesheet::parse(&document.text_content(node).unwrap_or_default(), &cx))
            .collect();
        let sources: Vec<SheetSource<'_>> =
            sheets.iter().map(|sheet| SheetSource { sheet, media: None, owner: None }).collect();
        let mut styles = StyleTree::new(Device::new(Size::new(400.0, 300.0)), quirks, None);
        styles.set_sheets(document.root(), &sources);
        document.set_recording(Recording::Changes);
        styles.update(&document, fonts);
        let mut memory = TextMemory::new();
        let tree = layout_again(&document, &styles, &(), &fonts.0, VIEWPORT, &mut memory);
        Changing { document, styles, tree, memory, parts: 0 }
    }

    /// Recoloca lo que haya cambiado y lo compara con hacerlo todo.
    fn check(&mut self, fonts: &Fonts, what: &dyn Fn() -> String) {
        let Changing { document, styles, tree, memory, parts } = self;
        let mutations = document.take_mutations();
        let mut changes = Changes::default();
        changes.note(document, &mutations);
        styles.note(document, &mutations);
        changes.note_styles(&styles.update(document, fonts));
        let is_part = layout_changes(tree, &changes, document, styles, &(), &fonts.0, memory);
        if is_part {
            tree.refresh_styles(styles);
            *parts += 1;
        } else {
            *tree = layout_again(document, styles, &(), &fonts.0, VIEWPORT, memory);
        }
        let differences = tree.differences(&layout(document, styles, &(), &fonts.0, VIEWPORT));
        assert!(
            differences.is_empty(),
            "{} con {changes:?}: {}",
            what(),
            differences[..differences.len().min(3)].join("\n")
        );
    }
}

#[test]
fn recolocar_una_parte_da_lo_mismo_que_hacerlo_todo() {
    let fonts = Fonts::for_tests();
    let dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/azar");
    let every: usize = std::env::var("CADA").ok().and_then(|n| n.parse().ok()).unwrap_or(4);
    let mut rng = Rng::new(std::env::var("SEMILLA").ok().and_then(|n| n.parse().ok()).unwrap_or(11));
    let (mut parts, mut all) = (0, 0);
    for entry in std::fs::read_dir(&dir).expect("existe").flatten() {
        let path = entry.path();
        if path.extension().is_none_or(|e| e != "json") {
            continue;
        }
        let data = Json::parse(&std::fs::read_to_string(&path).expect("se lee")).expect("es JSON");
        let prefix = data.get("antes").and_then(Json::as_str).unwrap_or_default();
        let cases = data.get("casos").and_then(Json::as_array).unwrap_or_default();
        for (i, case) in cases.iter().enumerate().step_by(every) {
            let own = case.get("html").and_then(Json::as_str).unwrap_or_default();
            // La mitad, dentro de una caja que no crece: es donde más se aprovecha.
            let boxed = format!("<div style='width:300px;height:200px;overflow:auto'>{own}</div><p>detrás</p>");
            let mut page = Changing::open(&format!("{prefix}{}", if i % 8 == 0 { &boxed } else { own }), &fonts);
            for step in 0..10 {
                change(&mut page.document, &mut rng);
                page.check(&fonts, &|| format!("{}, caso {i}, paso {step}: {own}", path.display()));
                all += 1;
            }
            parts += page.parts;
        }
    }
    eprintln!("{parts} de {all} recolocaciones han sido de una parte");
    assert!(parts * 8 > all, "solo {parts} de {all}");
}
