//! Qué se recalcula cuando cambia el documento, comparado siempre con calcularlo todo de nuevo.

use faro_base::Size;
use faro_css::properties::Change;
use faro_css::{Device, ElementState, ParseContext, PseudoElement, SheetSource, Stylesheet};
use faro_dom::{Document, NodeId, Recording};
use faro_style::{Host, StyleTree, document_state};

/// Un documento con sus estilos.
struct Page {
    document: Document,
    styles: StyleTree,
    hovered: Option<NodeId>,
}

struct Mouse(Option<NodeId>);

impl Host for Mouse {
    fn state(&self, document: &Document, node: NodeId) -> ElementState {
        let hovered = self.0.is_some_and(|over| document.inclusive_ancestors(over).any(|id| id == node));
        document_state(document, node) | if hovered { ElementState::HOVER } else { ElementState::NONE }
    }
}

impl Page {
    /// `<html><body>` con lo que haga `fill`.
    fn new(css: &str, fill: impl FnOnce(&mut Document, NodeId)) -> Page {
        let mut document = Document::new();
        let (html, body) = (document.create_element("html"), document.create_element("body"));
        document.append_child(document.root(), html).unwrap();
        document.append_child(html, body).unwrap();
        fill(&mut document, body);
        document.set_recording(Recording::Changes);
        let mut page = Page { document, styles: new_tree(css), hovered: None };
        page.update();
        page
    }

    /// Recalcula lo pendiente y comprueba que da lo mismo que empezar de cero.
    fn update(&mut self) -> Change {
        let mutations = self.document.take_mutations();
        self.styles.note(&self.document, &mutations);
        self.styles.update(&self.document, &Mouse(self.hovered)).level
    }

    fn get(&self, id: &str, property: &str) -> String {
        let node = self.document.element_by_id(id).expect("existe");
        self.styles.style(node).map_or_else(String::new, |s| s.resolved_value(property, None))
    }
}

fn new_tree(css: &str) -> StyleTree {
    let mut styles = StyleTree::new(Device::new(Size::new(800.0, 600.0)), false, None);
    let sheet = Stylesheet::parse(css, &ParseContext::default());
    // El documento siempre es el primer nodo de la arena.
    styles.set_sheets(Document::new().root(), &[SheetSource { sheet: &sheet, media: None, owner: None }]);
    styles
}

fn element(document: &mut Document, parent: NodeId, tag: &str, id: &str) -> NodeId {
    let node = document.create_element(tag);
    if !id.is_empty() {
        document.set_attr(node, "id", id);
    }
    document.append_child(parent, node).unwrap();
    node
}

#[test]
fn los_estilos_bajan_por_el_arbol() {
    let page = Page::new("#a { color: red; font-size: 20px } #b { font-size: 2em }", |d, body| {
        let a = element(d, body, "div", "a");
        element(d, a, "p", "b");
        let c = element(d, a, "table", "c");
        d.set_attr(c, "width", "50%");
        d.set_attr(c, "style", "color: blue");
    });
    assert_eq!(page.get("b", "color"), "rgb(255, 0, 0)");
    assert_eq!(page.get("b", "font-size"), "40px");
    assert_eq!(page.get("b", "display"), "block");
    assert_eq!(page.get("c", "color"), "rgb(0, 0, 255)");
    assert_eq!(
        page.styles.style(page.document.element_by_id("c").unwrap()).unwrap().resolved_value("width", None),
        "50%"
    );
}

#[test]
fn una_clase_solo_recalcula_lo_que_puede_cambiar() {
    let mut page = Page::new(".on { color: red } .on > .hijo { margin: 1px } .otro { padding: 2px }", |d, body| {
        let a = element(d, body, "div", "a");
        let b = element(d, a, "div", "b");
        d.set_attr(b, "class", "hijo");
        element(d, body, "div", "c");
    });
    let a = page.document.element_by_id("a").unwrap();
    let c = page.document.element_by_id("c").unwrap();
    let before = page.styles.style(c).unwrap().clone();

    page.document.set_attr(a, "class", "on");
    assert_eq!(page.update(), Change::Layout);
    assert_eq!((page.get("a", "color"), page.get("b", "color")), ("rgb(255, 0, 0)".into(), "rgb(255, 0, 0)".into()));
    assert_eq!(page.get("b", "margin-top"), "1px");
    assert!(std::sync::Arc::ptr_eq(&before, page.styles.style(c).unwrap()), "a «c» no le toca nada");

    page.document.set_attr(a, "class", "desconocida");
    page.update();
    assert_eq!(page.get("b", "margin-top"), "0px");

    page.document.set_attr(a, "class", "tampoco");
    assert_eq!(page.update(), Change::None, "ninguna regla habla de esas clases");
}

#[test]
fn una_clase_llega_a_los_nietos_aunque_ella_no_cambie_nada() {
    let mut page = Page::new("#c { display: none } .on #c { display: block }", |d, body| {
        let a = element(d, body, "div", "a");
        let b = element(d, a, "div", "b");
        element(d, b, "div", "c");
    });
    let a = page.document.element_by_id("a").unwrap();
    page.document.set_attr(a, "class", "on");
    page.update();
    assert_eq!(page.get("c", "display"), "block");
}

#[test]
fn el_raton_encima_solo_repinta() {
    let mut page = Page::new("#a:hover { color: red } #a:hover #b { background: blue }", |d, body| {
        let a = element(d, body, "div", "a");
        element(d, a, "div", "b");
    });
    let a = page.document.element_by_id("a").unwrap();
    page.hovered = Some(a);
    page.styles.note_state(&page.document, a, ElementState::HOVER);
    assert_eq!(page.update(), Change::Paint);
    assert_eq!(page.get("b", "background-color"), "rgb(0, 0, 255)");
}

#[test]
fn lo_que_no_se_dibuja_no_tiene_estilo_pero_se_puede_preguntar() {
    let mut page = Page::new("#a { display: none; color: red }", |d, body| {
        let a = element(d, body, "div", "a");
        element(d, a, "b", "b");
    });
    let b = page.document.element_by_id("b").unwrap();
    assert!(page.styles.style(b).is_none());
    let style = page.styles.compute_for(&page.document, &(), b, None).unwrap();
    assert_eq!(style.resolved_value("color", None), "rgb(255, 0, 0)");
    assert_eq!(style.resolved_value("font-weight", None), "700");

    let a = page.document.element_by_id("a").unwrap();
    page.document.set_attr(a, "style", "display: block");
    assert_eq!(page.update(), Change::Rebuild);
    assert!(page.styles.style(b).is_some());
}

#[test]
fn lo_que_no_se_dibuja_se_recuerda_mientras_no_cambie_nada() {
    let css = "#a { display: none; margin-left: 1rem } .on #c { color: red } .x + #b { padding: 3px }
        #c { width: attr(data-w px, 5px); height: 2rem } #otro { font-size: 30px }";
    let mut page = Page::new(css, |d, body| {
        let a = element(d, body, "div", "a");
        element(d, a, "i", "antes");
        let b = element(d, a, "div", "b");
        element(d, b, "p", "c");
        element(d, a, "div", "otro");
    });
    let of = |page: &Page, id: &str| page.document.element_by_id(id).unwrap();
    let ask = |page: &mut Page, id: &str| {
        page.update();
        let node = of(page, id);
        page.styles.compute_for(&page.document, &Mouse(page.hovered), node, None).unwrap()
    };
    let first = ask(&mut page, "c");
    assert_eq!(first.resolved_value("width", None), "5px");
    assert!(std::sync::Arc::ptr_eq(&first, &ask(&mut page, "c")), "no se vuelve a calcular");
    let outside = of(&page, "otro");
    page.document.set_attr(outside, "class", "nadie habla de ella");
    assert!(std::sync::Arc::ptr_eq(&first, &ask(&mut page, "c")), "lo que cambia no tiene que ver");

    // Lo suyo, lo de un hermano, lo de uno que lo contiene y se dibuja, y lo de la raíz.
    let (c, before, body) = (of(&page, "c"), of(&page, "antes"), page.document.parent(of(&page, "a")).unwrap());
    page.document.set_attr(c, "data-w", "9");
    assert_eq!(ask(&mut page, "c").resolved_value("width", None), "9px");
    page.document.set_attr(before, "class", "x");
    assert_eq!(ask(&mut page, "b").resolved_value("padding-top", None), "3px");
    page.document.set_attr(body, "class", "on");
    assert_eq!(ask(&mut page, "c").resolved_value("color", None), "rgb(255, 0, 0)");
    page.document.set_attr(body, "style", "letter-spacing: 4px");
    assert_eq!(ask(&mut page, "c").resolved_value("letter-spacing", None), "4px");
    let html = page.document.parent(body).unwrap();
    page.document.set_attr(html, "style", "font-size: 10px");
    assert_eq!(ask(&mut page, "c").resolved_value("height", None), "20px");
    assert_eq!(ask(&mut page, "a").resolved_value("margin-left", None), "10px");

    // Si se va a otro sitio, recibe lo de allí.
    page.document.append_child(outside, c).unwrap();
    assert_eq!(ask(&mut page, "c").resolved_value("font-size", None), "30px");
    page.styles.set_sheets(page.document.root(), &[]);
    assert_eq!(ask(&mut page, "c").resolved_value("font-size", None), "10px");
}

#[test]
fn los_pseudoelementos_aparecen_y_desaparecen() {
    let mut page = Page::new(".x::before { content: 'hola' } li::marker { color: red }", |d, body| {
        element(d, body, "p", "a");
        let ul = element(d, body, "ul", "");
        element(d, ul, "li", "b");
    });
    let (a, b) = (page.document.element_by_id("a").unwrap(), page.document.element_by_id("b").unwrap());
    assert!(page.styles.pseudo(a, &PseudoElement::Before).is_none());
    let marker = page.styles.pseudo(b, &PseudoElement::Marker).expect("un `<li>` lleva viñeta");
    assert_eq!(marker.resolved_value("color", None), "rgb(255, 0, 0)");
    page.document.set_attr(a, "class", "x");
    assert_eq!(page.update(), Change::Rebuild);
    assert!(page.styles.pseudo(a, &PseudoElement::Before).is_some());
}

#[test]
fn los_que_solo_tienen_algunos_no_se_calculan_en_los_demas() {
    use PseudoElement::{Backdrop, FileSelectorButton, Placeholder};
    let css = "::placeholder { color: red } ::backdrop { color: red } ::file-selector-button { color: red } #modal { opacity: 0.5 }";
    let mut page = Page::new(css, |d, body| {
        for (tag, id) in
            [("p", "p"), ("dialog", "modal"), ("input", "campo"), ("textarea", "area"), ("input", "archivo")]
        {
            element(d, body, tag, id);
        }
        d.set_attr(d.element_by_id("modal").unwrap(), "open", "");
        d.set_attr(d.element_by_id("archivo").unwrap(), "type", "FILE");
    });
    let has = |page: &Page, id: &str| {
        let node = page.document.element_by_id(id).unwrap();
        [Placeholder, Backdrop, FileSelectorButton].map(|which| page.styles.pseudo(node, &which).is_some())
    };
    assert_eq!(has(&page, "p"), [false; 3]);
    assert_eq!(has(&page, "modal"), [false; 3]);
    assert_eq!([has(&page, "campo"), has(&page, "area")], [[true, false, false]; 2]);
    assert_eq!(has(&page, "archivo"), [true, false, true]);
    // Si un guion pregunta por ellos, se lo dicen igual.
    let p = page.document.element_by_id("p").unwrap();
    for which in [Placeholder, Backdrop, FileSelectorButton] {
        let style = page.styles.compute_for(&page.document, &Mouse(None), p, Some(&which)).expect("hay una regla");
        assert_eq!(style.resolved_value("color", None), "rgb(255, 0, 0)", "{which:?}");
    }
    // Y aparecen en cuanto el elemento los puede tener.
    page.document.set_attr(page.document.element_by_id("campo").unwrap(), "type", "file");
    page.update();
    assert_eq!(has(&page, "campo"), [true, false, true]);
}

#[test]
fn los_rem_siguen_a_la_raiz() {
    let mut page = Page::new("#a { width: 2rem }", |d, body| {
        element(d, body, "div", "a");
    });
    assert_eq!(page.get("a", "width"), "32px");
    let html = page.document.document_element(page.document.root()).unwrap();
    page.document.set_attr(html, "style", "font-size: 10px");
    page.update();
    assert_eq!(page.get("a", "width"), "20px");
}

#[test]
fn recalcular_a_trozos_da_lo_mismo_que_empezar_de_cero() {
    const CSS: &str = "
        .a { color: red } .b .c { margin-top: 3px } .a + .b { padding-left: 4px } .c ~ .a .b { border: 1px solid }
        #n1 { font-size: 20px } #n2 .a { font-size: 2em } p:first-child { color: green } div:nth-child(2n) { width: 5px }
        .b:empty { height: 7px } [title] { opacity: 0.5 } [title='x'] > * { color: blue } .d { display: none }
        .c > .a { all: inherit } .b { --v: 1px } .a .c { margin-left: var(--v, 9px) } .a::before { content: 'x' }
        div:has(.d) { letter-spacing: 1px } .e .c { z-index: 4 }
        div:has(> .a) .b { word-spacing: 1px } .a:has(+ .c) { text-indent: 2px } p:has(~ .e) ~ * { orphans: 5 }
        :not(:has(:empty)) + .c { widows: 6 } .e:has(.a + .b, [title='y']) > .d ~ * { line-height: 7px }
        p:last-child .a { order: 4 } .b:empty + * { border-spacing: 2px } div:only-child > .c { tab-size: 3 }
        .a:not(:nth-last-child(2)) { text-indent: 9px } .c:first-of-type ~ .b .a { orphans: 7 } #n3 + .a { widows: 8 }
        body:has(.a .c) > * { order: 3 } :is(.b:has(.e), .c) { flex-grow: 2 } p:nth-child(1 of .a) { flex-shrink: 3 }";
    faro_base::rng::check("recálculo", 200, |rng| {
        let mut page = Page::new(CSS, |d, body| {
            element(d, body, "div", "n0");
        });
        let body = page.document.body(page.document.root()).unwrap();
        let mut count = 1;
        for _ in 0..rng.between(5, 60) {
            let all: Vec<NodeId> =
                page.document.inclusive_descendants(body).filter(|n| page.document.element(*n).is_some()).collect();
            let node = *rng.pick(&all);
            match rng.below(8) {
                0..=2 => {
                    let id = format!("n{count}");
                    count += 1;
                    let tag = *rng.pick(&["div", "p", "span"]);
                    element(&mut page.document, node, tag, &id);
                }
                3 | 4 => {
                    let class: Vec<&str> = ["a", "b", "c", "d", "e"].into_iter().filter(|_| rng.chance(0.3)).collect();
                    page.document.set_attr(node, "class", class.join(" "));
                }
                5 => page.document.set_attr(node, "title", *rng.pick(&["x", "y"])),
                6 if node != body => page.document.detach(node),
                _ => {
                    page.document.remove_attr(node, &faro_dom::names::TITLE);
                }
            }
            if rng.chance(0.4) {
                page.update();
            }
        }
        page.update();

        let mut fresh = new_tree(CSS);
        fresh.update(&page.document, &());
        for node in page.document.inclusive_descendants(page.document.root()) {
            let (a, b) = (page.styles.style(node), fresh.style(node));
            assert_eq!(a.is_some(), b.is_some(), "{:?}", page.document.node_name(node));
            if let (Some(a), Some(b)) = (a, b) {
                assert_eq!(a.change_to(b), Change::None, "{}", page.document.outline(body));
                assert!(a.inherits_the_same(b));
                let before = |t: &StyleTree| t.pseudo(node, &PseudoElement::Before).is_some();
                assert_eq!(before(&page.styles), before(&fresh));
            }
        }
    });
}

/// Muchas webs tienen algún `:has()`, y no por eso hay que recalcular la página entera cada vez que entra un nodo.
#[test]
fn con_has_solo_se_recalcula_si_cambia_la_respuesta() {
    let mut page = Page::new("body:has(.aviso) p { color: red } div:has(> i) { opacity: 0.5 }", |d, body| {
        for i in 0..50 {
            element(d, body, "p", &format!("p{i}"));
        }
        element(d, body, "div", "caja");
    });
    let node = |page: &Page, id: &str| page.document.element_by_id(id).unwrap();
    let body = page.document.body(page.document.root()).unwrap();
    let count = |page: &mut Page| {
        let changes = page.document.take_mutations();
        page.styles.note(&page.document, &changes);
        assert!(page.styles.is_dirty());
        page.styles.update(&page.document, &()).nodes.len()
    };
    element(&mut page.document, body, "b", "nada");
    assert_eq!(count(&mut page), 1, "solo el que entra");
    let caja = node(&page, "caja");
    element(&mut page.document, caja, "i", "dentro");
    assert_eq!(count(&mut page), 2, "el que entra y la caja");
    page.document.set_attr(node(&page, "nada"), "class", "aviso");
    assert_eq!(count(&mut page), 50, "ahora sí cambian todos los párrafos");
    assert_eq!(page.get("p7", "color"), "rgb(255, 0, 0)");
    page.document.detach(node(&page, "nada"));
    assert_eq!(count(&mut page), 50);
    assert_eq!(page.get("p7", "color"), "rgb(0, 0, 0)");
}

/// Los estilos se preparan antes de leer la página, cuando todavía no se sabe si empieza por `<!DOCTYPE html>`.
#[test]
fn el_modo_de_compatibilidad_se_sabe_despues() {
    let mut page = Page::new(".Aviso { color: red } #Pie { color: blue }", |document, body| {
        let div = element(document, body, "div", "pie");
        document.set_attr(div, faro_dom::names::CLASS, "x");
        let table = element(document, body, "table", "tabla");
        document.set_attr(table, faro_dom::names::CLASS, "aviso");
        document.set_attr(body, faro_dom::names::STYLE, "font-size: 40px; width: 100");
    });
    let body = page.document.body(page.document.root()).expect("hay uno");
    let width = |page: &Page| page.styles.style(body).map(|s| s.resolved_value("width", None));
    assert_eq!(page.get("tabla", "color"), "rgb(0, 0, 0)");
    assert_eq!(page.get("tabla", "font-size"), "40px");
    assert_eq!(width(&page).as_deref(), Some("auto"));

    let root = page.document.root();
    page.document.set_quirks(root, faro_dom::QuirksMode::Quirks);
    page.styles.invalidate();
    page.update();
    assert_eq!(page.get("tabla", "font-size"), "16px", "las tablas no heredan la letra");
    assert_eq!(page.get("tabla", "color"), "rgb(255, 0, 0)", "las clases no distinguen mayúsculas");
    assert_eq!(page.get("pie", "color"), "rgb(0, 0, 255)", "ni los id");
    assert_eq!(width(&page).as_deref(), Some("100px"), "ni hacen falta las unidades");

    // Y al cambiar una clase se encuentra a quién le importa, esté como esté escrita.
    let pie = page.document.element_by_id("pie").expect("existe");
    let table = page.document.element_by_id("tabla").expect("existe");
    page.document.set_attr(table, faro_dom::names::CLASS, "otra");
    page.document.set_attr(pie, faro_dom::names::CLASS, "AVISO");
    page.update();
    assert_eq!(page.get("tabla", "color"), "rgb(0, 0, 0)");
}

#[test]
fn lo_de_un_arbol_de_sombra_no_conserva_el_estilo_de_donde_estaba() {
    let mut page = Page::new("#oculto { display: none } .rojo { color: red }", |document, body| {
        let red = element(document, body, "div", "");
        document.set_attr(red, "class", "rojo");
        let host = element(document, red, "div", "anfitrion");
        let shadow = document.attach_shadow(host, faro_dom::ShadowInit::default()).unwrap();
        element(document, shadow, "p", "");
        element(document, body, "div", "oculto");
    });
    let host = page.document.element_by_id("anfitrion").unwrap();
    let inside = page.document.first_element_child(page.document.shadow_root(host).unwrap()).unwrap();
    let color = |page: &mut Page| {
        let style = page.styles.compute_for(&page.document, &(), inside, None);
        style.map(|style| style.resolved_value("color", None))
    };
    assert_eq!(color(&mut page).as_deref(), Some("rgb(255, 0, 0)"));
    let hidden = page.document.element_by_id("oculto").unwrap();
    page.document.append_child(hidden, host).unwrap();
    page.update();
    assert_eq!(color(&mut page).as_deref(), Some("rgb(0, 0, 0)"));
}

#[test]
fn lo_que_entra_por_un_hueco_esta_en_la_caja_del_que_lo_contiene() {
    let css = "slot { display: contents } #anfitrion { display: block } .fila { display: flex !important }";
    let mut page = Page::new(css, |document, body| {
        let host = element(document, body, "div", "anfitrion");
        let shadow = document.attach_shadow(host, faro_dom::ShadowInit::default()).unwrap();
        element(document, shadow, "slot", "");
        element(document, host, "i", "dentro");
    });
    assert_eq!(page.get("dentro", "display"), "inline");
    let host = page.document.element_by_id("anfitrion").unwrap();
    page.document.set_attr(host, "class", "fila");
    page.update();
    assert_eq!(page.get("dentro", "display"), "block");
}

/// Aunque veinte usen las mismas, cambiarlas en una no toca a las demás.
#[test]
fn las_reglas_de_una_raiz_solo_recalculan_su_componente() {
    let mut page = Page::new("p { margin: 0 }", |document, body| {
        for i in 0..20 {
            let host = element(document, body, "div", &format!("h{i}"));
            let shadow = document.attach_shadow(host, faro_dom::ShadowInit::default()).unwrap();
            element(document, shadow, "p", "");
        }
    });
    let shadow = |page: &Page, i: usize| {
        let host = page.document.element_by_id(&format!("h{i}")).unwrap();
        page.document.shadow_root(host).unwrap()
    };
    let prepare = |page: &Page, css: &str| {
        let sheet = Stylesheet::parse(css, &ParseContext::default());
        std::rc::Rc::new(page.styles.prepare(&[SheetSource { sheet: &sheet, media: None, owner: None }]))
    };
    let color = |page: &Page, i: usize| page.styles.style(shadow_child(page, i)).unwrap().resolved_value("color", None);
    let (red, blue) = (prepare(&page, "p { color: red }"), prepare(&page, "p { color: blue }"));
    for i in 0..20 {
        let scope = shadow(&page, i);
        assert!(page.styles.set_rules(&page.document, scope, Some(red.clone())));
    }
    page.update();
    assert!((0..20).all(|i| color(&page, i) == "rgb(255, 0, 0)"));

    let (scope, before) = (shadow(&page, 3), page.styles.style(shadow_child(&page, 7)).unwrap().clone());
    assert!(!page.styles.set_rules(&page.document, scope, Some(red)), "ya eran esas");
    assert!(!page.styles.is_dirty());
    assert!(page.styles.set_rules(&page.document, scope, Some(blue)));
    page.update();
    assert_eq!(color(&page, 3), "rgb(0, 0, 255)");
    assert_eq!(color(&page, 7), "rgb(255, 0, 0)");
    assert!(std::sync::Arc::ptr_eq(&before, page.styles.style(shadow_child(&page, 7)).unwrap()), "no se ha tocado");
    page.styles.set_rules(&page.document, scope, None);
    page.update();
    assert_eq!(color(&page, 3), "rgb(0, 0, 0)");
}

/// Lo primero que hay en el árbol de sombra de uno de los de arriba.
fn shadow_child(page: &Page, i: usize) -> NodeId {
    let host = page.document.element_by_id(&format!("h{i}")).unwrap();
    page.document.first_element_child(page.document.shadow_root(host).unwrap()).unwrap()
}
