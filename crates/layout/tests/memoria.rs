//! Maquetar otra vez aprovechando el texto de la anterior da lo mismo que hacerlo todo de nuevo, se cambie lo que se cambie entre medias.

#[path = "comun/fuentes.rs"]
mod fuentes;

use std::path::Path;

use faro_base::json::Json;
use faro_base::{Lu, Rng, Size};
use faro_css::{Device, ParseContext, SheetSource, Stylesheet};
use faro_dom::{Document, Name, NodeId, QuirksMode, Recording, names};
use faro_font::FaceRule;
use faro_layout::{Changes, LayoutTree, TextMemory, layout, layout_again, layout_changes};
use faro_style::StyleTree;
use fuentes::Fonts;

const TEXTS: [&str; 6] = ["", " ", "uno dos", "tres-cuatro\ncinco", "שלום a ", "largo largo largo largo largo"];
const STYLES: [&str; 37] = [
    "",
    "font-size:23px",
    "display:inline-block",
    "white-space:nowrap",
    "float:left",
    "direction:rtl",
    "position:absolute",
    "letter-spacing:2px;overflow-wrap:anywhere",
    "color:red",
    "color:blue;position:relative;z-index:2",
    "display:none",
    "display:contents",
    "display:flex",
    "display:grid",
    "display:list-item;color:green",
    "display:block;margin:7px 0 9px",
    "display:block;margin:-6px 3%",
    "display:block;height:50%",
    "display:block;min-height:30px;padding-top:10%",
    "display:block;overflow:hidden",
    "display:block;clear:both",
    "display:block;columns:2",
    "display:inline",
    "display:table",
    "display:flow-root;margin:4px",
    "position:sticky;top:3px",
    "position:relative;top:4px;left:-3px",
    "position:fixed;bottom:2px",
    "transform:rotate(20deg)",
    "float:right;width:40%",
    "text-box:trim-both cap alphabetic",
    "display:block;text-box:trim-start ex text",
    "display:block;text-box-trim:trim-end;padding-bottom:1px",
    "display:grid;grid-template-columns:subgrid;grid-column:span 2",
    "display:grid;grid-template:subgrid/subgrid;grid-row:span 2;gap:3px;padding:2px",
    "display:grid;grid-template-rows:subgrid;align-items:baseline;grid-row:1/3",
    "display:grid;grid-template:auto 20px/1fr auto",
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
    match rng.below(9) {
        // Uno nuevo igual que otro, como al llegar un mensaje.
        5 | 6 => {
            if let Ok(copy) = document.clone_node(other, true) {
                let parent = document.parent(node).expect("está en <body>");
                let next = if rng.below(2) == 0 { Some(node) } else { document.next_sibling(node) };
                let _ = document.insert_before(parent, copy, next);
            }
        }
        7 | 8 if is_element => document.set_attr(node, "style", *rng.pick(&STYLES)),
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
    for theme in [
        "bloques",
        "flotantes",
        "intrinseco",
        "lineas",
        "listas",
        "mezcla",
        "posicion",
        "sentidos",
        "subgrid",
        "tablas",
    ] {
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

    /// El primer elemento con esa etiqueta.
    fn first(&self, tag: &Name) -> NodeId {
        let document = &self.document;
        document.inclusive_descendants(document.root()).find(|node| document.is_html(*node, tag)).expect("está")
    }

    /// Recoloca lo que haya cambiado y lo compara con hacerlo todo.
    fn check(&mut self, fonts: &Fonts, what: &dyn Fn() -> String) {
        let Changing { document, styles, tree, memory, parts } = self;
        let mutations = document.take_mutations();
        let mut changes = Changes::default();
        changes.note(document, &mutations);
        styles.note(document, &mutations);
        let damage = styles.update(document, fonts);
        changes.note_styles(&damage);
        let is_part = layout_changes(tree, &changes, document, styles, &(), &fonts.0, memory);
        if is_part {
            let restyled: Vec<NodeId> = damage.nodes.iter().map(|(node, _)| *node).collect();
            tree.refresh_styles(document, styles, &restyled);
            *parts += 1;
        } else {
            *tree = layout_again(document, styles, &(), &fonts.0, VIEWPORT, memory);
        }
        let whole = layout(document, styles, &(), &fonts.0, VIEWPORT);
        let differences = tree.differences(&whole);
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
                for _ in 0..[1, 1, 1, 2, 5][rng.below(5) as usize] {
                    change(&mut page.document, &mut rng);
                }
                page.check(&fonts, &|| format!("{}, caso {i}, paso {step}: {own}", path.display()));
                all += 1;
            }
            parts += page.parts;
        }
    }
    eprintln!("{parts} de {all} recolocaciones han sido de una parte");
    assert!(parts * 8 > all, "solo {parts} de {all}");
}

#[test]
fn al_vaciarse_un_bloque_lo_nota_quien_lo_contiene() {
    let fonts = Fonts::for_tests();
    let html = "<!DOCTYPE html><div style='float:left;position:relative'><p style='position:absolute'></p>\
                <canvas width=100 height=10 style='position:absolute'></canvas></div>";
    let mut page = Changing::open(html, &fonts);
    page.document.detach(page.first(&names::CANVAS));
    page.check(&fonts, &|| "sin el lienzo".to_owned());
    assert_eq!(page.parts, 1, "se ha hecho la página entera");
}

#[test]
fn se_recorta_la_linea_que_ahora_es_la_ultima() {
    let fonts = Fonts::for_tests();
    let html = "<!DOCTYPE html><style>div{font:20px/40px Cuadros;text-box:trim-both cap alphabetic}p{margin:0}</style>\
                <div><p>uno</p><section><p>dos</p></section></div><p>detrás</p>";
    let mut page = Changing::open(html, &fonts);
    let (first, last) = (page.first(&names::P), page.first(&names::SECTION));
    let container = page.document.parent(first).expect("está dentro");
    let height = |page: &Changing| page.tree[page.tree.box_of(container).expect("tiene caja")].rect.height;
    let whole = height(&page);
    page.document.detach(last);
    page.check(&fonts, &|| "sin la última".to_owned());
    assert_eq!(height(&page), whole - Lu::px(40));
    page.document.append_child(container, last).expect("cabe");
    page.check(&fonts, &|| "con ella otra vez".to_owned());
    page.document.set_attr(container, "style", "text-box-trim:none");
    page.check(&fonts, &|| "sin recortar".to_owned());
    assert_eq!(height(&page), Lu::px(80));
    page.document.set_attr(container, "style", "");
    page.check(&fonts, &|| "recortando".to_owned());
    page.document.set_attr(last, "style", "padding-bottom:1px");
    page.check(&fonts, &|| "con algo entre medias".to_owned());
    page.document.set_attr(last, "style", "float:left");
    page.check(&fonts, &|| "con la última fuera".to_owned());
    assert_eq!(height(&page), whole - Lu::px(40));
}

#[test]
fn las_columnas_se_cortan_por_donde_esta_ahora_lo_de_dentro() {
    let fonts = Fonts::for_tests();
    // Sin la de al lado se vuelve a medir con los anchos de antes. Se sabe lo que mide, pero lo de dentro está como lo dejó el último.
    let html = "<!DOCTYPE html><style>body{margin:0;font:10px/1 Cuadros}</style><div style='display:inline-flex;height:0'>\
                <p style='margin:0;min-width:20px'></p><div style='display:flex;flex-flow:column wrap'>\
                <div style='columns:2'><div style='display:grid'>bb ab-cd ggg. ab-cd p</div></div></div></div>";
    let mut page = Changing::open(html, &fonts);
    page.document.detach(page.first(&names::P));
    page.check(&fonts, &|| "sin la de al lado".to_owned());
    assert_eq!(page.parts, 1, "se ha hecho la página entera");
}

#[test]
fn lo_que_cuelga_de_una_caja_partida_se_muda_con_ella() {
    let fonts = Fonts::for_tests();
    let html = "<!DOCTYPE html><div><span style='position:relative'><p></p><i style='position:absolute'></i></span></div>\
                <div><b></b><section></section></div>";
    let mut page = Changing::open(html, &fonts);
    // Al quitar esto se rehace el sitio nuevo antes que el viejo, y por un momento está en los dos.
    page.document.detach(page.first(&names::B));
    let (new, moved) = (page.first(&names::SECTION), page.first(&names::SPAN));
    page.document.append_child(new, moved).expect("cabe");
    page.check(&fonts, &|| "en el sitio nuevo".to_owned());
    assert_eq!(page.parts, 1, "se ha hecho la página entera");
}

#[test]
fn que_haya_uno_sin_caja_no_obliga_a_hacerlo_todo() {
    let fonts = Fonts::for_tests();
    let html = "<!DOCTYPE html><style>i{display:contents}</style><p><i>uno</i></p><section></section><p>detrás</p>";
    let mut page = Changing::open(html, &fonts);
    let place = page.first(&names::SECTION);
    for n in 1..=3 {
        // Como un componente que llega con su hueco.
        let (outer, open) = (page.document.create_element("div"), page.document.create_element("i"));
        let text = page.document.create_text("dos");
        page.document.append_child(open, text).expect("cabe");
        page.document.append_child(outer, open).expect("cabe");
        page.document.append_child(place, outer).expect("cabe");
        page.check(&fonts, &|| format!("con {n} más"));
        assert_eq!(page.parts, n, "se ha hecho la página entera");
    }
}
