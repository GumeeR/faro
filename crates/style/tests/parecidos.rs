//! Dos elementos que se parecen comparten el estilo, y nunca lo comparten dos que no deben.
//!
//! En las pruebas, cada vez que `faro-css` da un estilo aprovechado calcula también el de verdad y exige que sean iguales. Aquí se le ponen
//! delante páginas y reglas al azar, escogidas para que casi todo se parezca a algo y casi nada sea lo mismo.

use std::ops::RangeInclusive;
use std::rc::Rc;
use std::sync::Arc;

use faro_base::Size;
use faro_css::{Device, ElementState, ParseContext, PseudoElement, RuleSet, SheetSource, Stylesheet};
use faro_dom::{Document, NodeId, Recording, ShadowInit};
use faro_style::{Host, StyleTree, document_state};

struct Dice(u64);

impl Dice {
    fn roll(&mut self, sides: usize) -> usize {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        usize::try_from(self.0 >> 33).unwrap() % sides
    }

    fn pick<'a>(&mut self, from: &[&'a str]) -> &'a str {
        from[self.roll(from.len())]
    }
}

const TAGS: &[&str] = &["div", "p", "li", "span", "a", "input", "svg", "option", "table", "td"];
const COMPOUNDS: &[&str] = &[
    "div",
    "p",
    "li",
    "*",
    "span",
    ".a",
    ".b",
    ".c",
    ".A",
    "#x",
    "[t]",
    "[t=\"1\"]",
    "[t~=\"2\" i]",
    "div.a",
    ".a.b",
    ":hover",
    ".a:hover",
    ":first-child",
    ":last-child",
    ".b:only-child",
    ":empty",
    ":not(.a)",
    ":not(:hover)",
    ":not(:first-child)",
    ":is(.a, p)",
    ":is(.a .b, .c)",
    ":where(div > .b)",
    ":not(.a > .b)",
    ":nth-child(2)",
    ":nth-of-type(2n)",
    ":has(> .c)",
    ":root",
    ":read-only",
    ":enabled",
    ":link",
    "a[href]",
    ".c:lang(es)",
    ":lang(es)",
    ":not(:lang(en))",
    ":is(.a:lang(en), .b)",
    ":nth-child(1 of .a)",
    ":nth-last-child(2 of :not(.b))",
    "svg",
    "option",
    ":is(:first-child, .b)",
    "input:checked",
];
const JOINTS: &[&str] = &[" ", " ", " > ", " > ", " + ", " ~ "];
const PSEUDOS: &[&str] = &["", "", "", "", "", "", "::before", "::after", "::marker", "::first-line"];
const DECLARATIONS: &[&str] = &[
    "color: red",
    "color: inherit",
    "font-size: 1.5em",
    "font-size: 20px",
    "width: 2em",
    "width: 3rem",
    "display: flex",
    "display: contents",
    "display: none",
    "display: list-item",
    "display: inline",
    "display: grid",
    "position: absolute",
    "float: left",
    "box-sizing: inherit",
    "border: 1px solid",
    "border-color: inherit",
    "margin: inherit",
    "--v: 3px",
    "--v: inherit",
    "--w: var(--v)",
    "padding: var(--v, 7px)",
    "content: 'x'",
    "content: attr(t)",
    "content: none",
    "width: calc(1px * sibling-index())",
    "zoom: 1.5",
    "justify-items: legacy center",
    "writing-mode: vertical-rl",
    "color: red !important",
    "background: currentcolor",
    "all: unset",
    "direction: rtl",
    "width: 5vw",
    "text-align: center",
    "height: 1lh",
    "container-type: inline-size",
    "list-style-position: inside",
];

/// Donde empiezan y donde acaban los ámbitos.
const EDGES: &[&str] = &[
    ".a",
    ".b",
    "div",
    "p, li",
    "[t]",
    ":scope",
    ":scope > .b",
    ":scope.a, .c",
    ":not(:scope)",
    ".a .b",
    ".a + .b",
    ":is(.a, :scope > p)",
    ":has(> .c)",
    ":lang(es)",
    ":nth-child(1 of .a)",
    "body",
];

/// Un ámbito, y quizá otros alrededor.
fn scoped(dice: &mut Dice, rule: &str) -> String {
    let mut css = rule.to_owned();
    for _ in 0..1 + dice.roll(3) {
        css = match dice.roll(6) {
            0 => format!("@scope {{ {css} }}"),
            1 | 2 => format!("@scope ({}) {{ {css} }}", dice.pick(EDGES)),
            _ => format!("@scope ({}) to ({}) {{ {css} }}", dice.pick(EDGES), dice.pick(EDGES)),
        };
    }
    css + "\n"
}

fn stylesheet(dice: &mut Dice) -> String {
    let mut css = String::from("@property --w { syntax: '*'; inherits: false }\n");
    for _ in 0..10 + dice.roll(25) {
        let mut selector = dice.pick(COMPOUNDS).to_owned();
        for _ in 0..dice.roll(3) {
            selector = format!("{selector}{}{}", dice.pick(JOINTS), dice.pick(COMPOUNDS));
        }
        if dice.roll(6) == 0 {
            selector = format!("{}{selector}", dice.pick(&[":scope ", ":scope > ", "> ", ":host > ", ":host, "]));
        }
        if dice.roll(6) == 0 {
            selector = dice.pick(ACROSS).to_owned();
        }
        let (pseudo, first, second) = (dice.pick(PSEUDOS), dice.pick(DECLARATIONS), dice.pick(DECLARATIONS));
        let rule = format!("{selector}{pseudo} {{ {first}; {second} }}");
        css += &match dice.roll(14) {
            0 => format!("@layer capa {{ {rule} }}\n"),
            1 => format!("@container (min-width: 1px) {{ {rule} }}\n"),
            2..=4 => scoped(dice, &rule),
            _ => rule + "\n",
        };
    }
    css
}

/// Los que pasan de un árbol a otro.
const ACROSS: &[&str] = &[
    ":host",
    ":host(.a)",
    ":host(:hover)",
    ":host(.b) p",
    ":host(:first-child) .a",
    ":host-context(.a) p",
    "::slotted(*)",
    "::slotted(.b)",
    "slot.a::slotted(p)",
    "::part(x)",
    ".b::part(x)",
    "p::part(y):hover",
];

struct Mouse(Option<NodeId>);

impl Host for Mouse {
    fn state(&self, document: &Document, node: NodeId) -> ElementState {
        let hovered = self.0.is_some_and(|over| document.inclusive_ancestors(over).any(|id| id == node));
        document_state(document, node) | if hovered { ElementState::HOVER } else { ElementState::NONE }
    }
}

fn dress(document: &mut Document, node: NodeId, dice: &mut Dice) {
    match dice.roll(9) {
        0 | 1 => document.set_attr(node, "class", dice.pick(&["a", "b", "a b", "c", "b a", "A", "otra", ""])),
        2 => document.set_attr(node, "id", dice.pick(&["x", "y"])),
        3 if dice.roll(3) == 0 => _ = document.remove_attribute(node, "class"),
        3 => document.set_attr(node, "t", dice.pick(&["1", "2", "1 2", ""])),
        4 => document.set_attr(node, "style", dice.pick(&["color: blue", "", "display: none", "--v: 9px"])),
        5 => document.set_attr(node, "href", "/"),
        6 => document.set_attr(node, "type", dice.pick(&["checkbox", "submit", "date"])),
        7 if dice.roll(2) == 0 => document.set_attr(node, "part", dice.pick(&["x", "y", "x y"])),
        7 if dice.roll(2) == 0 => document.set_attr(node, "exportparts", dice.pick(&["x", "y: x"])),
        7 => document.set_attr(node, "width", "50"),
        _ => document.set_attr(node, "lang", dice.pick(&["es", "en", "es-CO", ""])),
    }
}

fn grow(document: &mut Document, parents: &mut Vec<NodeId>, shadows: usize, dice: &mut Dice) {
    let parent = parents[dice.roll(parents.len())];
    let node = document.create_element(dice.pick(TAGS));
    for _ in 0..dice.roll(3) {
        dress(document, node, dice);
    }
    document.append_child(parent, node).unwrap();
    if dice.roll(shadows) == 0
        && let Ok(shadow) = document.attach_shadow(node, ShadowInit::default())
    {
        for tag in ["p", "slot"] {
            let inside = document.create_element(tag);
            document.set_attr(inside, "class", "a");
            document.append_child(shadow, inside).unwrap();
            if tag == "p" {
                parents.push(inside);
            }
        }
    }
    parents.push(node);
}

fn sheets(styles: &mut StyleTree, document: &Document, css: &str) {
    let sheet = Stylesheet::parse(css, &ParseContext::default());
    styles.set_sheets(document.root(), &[SheetSource { sheet: &sheet, media: None, owner: None }]);
}

/// Unas pocas listas de hojas que se reparten entre los árboles de sombra.
struct Shadows {
    lists: Vec<String>,
    /// Cuál le ha tocado a cada uno. La que no existe es no tener ninguna.
    of: Vec<(NodeId, usize)>,
}

impl Shadows {
    /// Reparte entre los que aún no tienen.
    fn deal(&mut self, document: &Document, nodes: &[NodeId], dice: &mut Dice) {
        for shadow in nodes.iter().filter_map(|node| document.shadow_root(*node)) {
            if !self.of.iter().any(|(known, _)| *known == shadow) {
                self.of.push((shadow, dice.roll(self.lists.len() + 1)));
            }
        }
    }

    /// Las pone como lo hace la página: cada lista se prepara una vez, y solo se recalcula lo que puede cambiar.
    fn share(&self, styles: &mut StyleTree, document: &Document, prepared: &mut [Option<Rc<RuleSet>>]) {
        for (shadow, list) in &self.of {
            let rules = self.lists.get(*list).map(|css| {
                let fresh = || {
                    let sheet = Stylesheet::parse(css, &ParseContext::default());
                    Rc::new(styles.prepare(&[SheetSource { sheet: &sheet, media: None, owner: None }]))
                };
                prepared[*list].get_or_insert_with(fresh).clone()
            });
            styles.set_rules(document, *shadow, rules);
        }
    }

    /// Las pone una por una, y se recalcula todo.
    fn set(&self, styles: &mut StyleTree) {
        for (shadow, list) in &self.of {
            if let Some(css) = self.lists.get(*list) {
                let sheet = Stylesheet::parse(css, &ParseContext::default());
                styles.set_sheets(*shadow, &[SheetSource { sheet: &sheet, media: None, owner: None }]);
            }
        }
    }
}

/// Lo que se nota de los estilos de todo el documento.
fn look(styles: &mut StyleTree, document: &Document, mouse: &Mouse, nodes: &[NodeId]) -> Vec<String> {
    let mut out = Vec::new();
    for node in nodes.iter().filter(|node| document.is_connected(**node)) {
        for pseudo in [None, Some(PseudoElement::Before), Some(PseudoElement::Marker)] {
            let style = styles.compute_for(document, mouse, *node, pseudo.as_ref());
            let value = |name| style.as_ref().map(|style| style.resolved_value(name, None));
            let names = [
                "color",
                "font-size",
                "width",
                "display",
                "padding-left",
                "content",
                "--v",
                "--w",
                "box-sizing",
                "margin-top",
            ];
            out.push(format!("{node:?} {pseudo:?} {:?}", names.map(value)));
        }
    }
    out
}

#[test]
fn lo_que_se_comparte_es_lo_que_habria_salido() {
    check(1..=800, 30, 14);
}

#[test]
fn y_tambien_entre_componentes() {
    check(1..=500, 45, 4);
}

/// Páginas de `size` elementos, de los que uno de cada `shadows` tiene un árbol de sombra.
fn check(seeds: RangeInclusive<u64>, size: usize, shadows: usize) {
    for seed in seeds {
        let mut dice = Dice(seed.wrapping_mul(0x9e37_79b9_7f4a_7c15));
        let mut css = stylesheet(&mut dice);
        let mut document = Document::new();
        let (html, body) = (document.create_element("html"), document.create_element("body"));
        document.append_child(document.root(), html).unwrap();
        document.append_child(html, body).unwrap();
        let mut nodes = vec![body];
        for _ in 0..size {
            grow(&mut document, &mut nodes, shadows, &mut dice);
        }
        document.set_recording(Recording::Changes);
        let device = || Device::new(Size::new(800.0, 600.0));
        let mut styles = StyleTree::new(device(), false, None);
        sheets(&mut styles, &document, &css);
        let mut inner = Shadows { lists: (0..2).map(|_| stylesheet(&mut dice)).collect(), of: Vec::new() };
        let mut prepared = vec![None; inner.lists.len()];
        inner.deal(&document, &nodes, &mut dice);
        inner.share(&mut styles, &document, &mut prepared);
        let mut mouse = Mouse(None);
        for step in 0..6 {
            let mutations = document.take_mutations();
            styles.note(&document, &mutations);
            styles.update(&document, &mouse);
            let mut fresh = StyleTree::new(device(), false, None);
            sheets(&mut fresh, &document, &css);
            inner.set(&mut fresh);
            fresh.update(&document, &mouse);
            let (ours, theirs) =
                (look(&mut styles, &document, &mouse, &nodes), look(&mut fresh, &document, &mouse, &nodes));
            for (ours, theirs) in ours.iter().zip(&theirs) {
                let inner = inner.lists.join("\n-- o\n");
                assert_eq!(ours, theirs, "semilla {seed}, paso {step}\n{css}\n-- en la sombra\n{inner}");
            }
            // Casi siempre cambian varias cosas a la vez, también fuera del documento.
            if dice.roll(2) == 0 {
                let node = nodes[dice.roll(nodes.len())];
                dress(&mut document, node, &mut dice);
            }
            let node = nodes[dice.roll(nodes.len())];
            let action = dice.roll(9);
            if matches!(action, 0 | 4)
                && let Some(over) = mouse.0.take_if(|over| document.inclusive_ancestors(*over).any(|id| id == node))
            {
                // El ratón no se queda encima de lo que se va.
                let above: Vec<NodeId> = document.inclusive_ancestors(over).collect();
                above.into_iter().for_each(|id| styles.note_state(&document, id, ElementState::HOVER));
            }
            match action {
                0 if node != body => document.detach(node),
                1 => {
                    let was = std::mem::replace(&mut mouse.0, Some(node).filter(|node| document.is_connected(*node)));
                    for over in [was, mouse.0].into_iter().flatten() {
                        let above: Vec<NodeId> = document.inclusive_ancestors(over).collect();
                        above.into_iter().for_each(|id| styles.note_state(&document, id, ElementState::HOVER));
                    }
                }
                2 => {
                    css = stylesheet(&mut dice);
                    sheets(&mut styles, &document, &css);
                }
                3 => {
                    (0..3).for_each(|_| grow(&mut document, &mut nodes, shadows, &mut dice));
                    inner.deal(&document, &nodes, &mut dice);
                    inner.share(&mut styles, &document, &mut prepared);
                }
                // A otro sitio. Si cae dentro de sí mismo se queda donde estaba.
                4 if node != body => _ = document.append_child(nodes[dice.roll(nodes.len())], node),
                // Una raíz pasa a tener otra lista, o ninguna.
                5 if !inner.of.is_empty() => {
                    let (at, list) = (dice.roll(inner.of.len()), dice.roll(inner.lists.len() + 1));
                    inner.of[at].1 = list;
                    inner.share(&mut styles, &document, &mut prepared);
                }
                // Cambia una hoja, y con ella todas las que la usan.
                6 => {
                    let list = dice.roll(inner.lists.len());
                    (inner.lists[list], prepared[list]) = (stylesheet(&mut dice), None);
                    inner.share(&mut styles, &document, &mut prepared);
                }
                _ => dress(&mut document, node, &mut dice),
            }
        }
    }
}

#[test]
fn los_que_se_parecen_tienen_el_mismo_estilo() {
    let mut document = Document::new();
    let (html, body) = (document.create_element("html"), document.create_element("body"));
    document.append_child(document.root(), html).unwrap();
    document.append_child(html, body).unwrap();
    let mut texts = Vec::new();
    // Listas en sitios distintos, con clases de las que no habla nadie y un padre que solo se distingue en lo que no se hereda.
    for (i, tag) in ["div", "section", "div"].into_iter().enumerate() {
        let list = document.create_element(tag);
        document.set_attr(list, "class", format!("lista-{i}"));
        document.append_child(body, list).unwrap();
        for _ in 0..3 {
            let item = document.create_element("p");
            document.append_child(list, item).unwrap();
            let text = document.create_element("b");
            document.append_child(item, text).unwrap();
            texts.push(text);
        }
    }
    let mut styles = StyleTree::new(Device::new(Size::new(800.0, 600.0)), false, None);
    sheets(&mut styles, &document, ".lista-1 { width: 50px } p { margin: 1em } b { color: red }");
    styles.update(&document, &());
    let first = styles.style(texts[0]).unwrap();
    assert!(texts.iter().all(|text| Arc::ptr_eq(first, styles.style(*text).unwrap())));
}

/// Una rama con esas etiquetas y clases (`p.a`), cada una dentro de la anterior.
fn branch(document: &mut Document, parent: NodeId, path: &str) -> Vec<NodeId> {
    let mut nodes = Vec::new();
    for step in path.split(' ') {
        let (tag, class) = step.split_once('.').unwrap_or((step, ""));
        let node = document.create_element(tag);
        if !class.is_empty() {
            document.set_attr(node, "class", class);
        }
        document.append_child(*nodes.last().unwrap_or(&parent), node).unwrap();
        nodes.push(node);
    }
    nodes
}

fn page() -> (Document, NodeId) {
    let mut document = Document::new();
    let nodes = branch(&mut document, Document::new().root(), "html body");
    (document, nodes[1])
}

fn colors(document: &Document, css: &str, nodes: &[NodeId]) -> Vec<String> {
    let mut styles = StyleTree::new(Device::new(Size::new(800.0, 600.0)), false, None);
    sheets(&mut styles, document, css);
    styles.update(document, &());
    nodes.iter().map(|node| styles.style(*node).unwrap().resolved_value("color", None)).collect()
}

#[test]
fn se_nota_cuantos_hay_en_medio_aunque_nadie_hable_de_ellos() {
    let (mut document, body) = page();
    let paths = ["p.a i b", "p.a i i b", "p.a i i i b", "p.a b"];
    let ends = paths.map(|path| *branch(&mut document, body, path).last().unwrap());
    let (red, black) = ("rgb(255, 0, 0)", "rgb(0, 0, 0)");
    assert_eq!(colors(&document, ".a > * > b { color: red }", &ends), [red, black, black, black]);
    assert_eq!(colors(&document, ".a > :not(.z) > * > b { color: red }", &ends), [black, red, black, black]);
    assert_eq!(colors(&document, ".a > :is(i, *) > b { color: red }", &ends), [red, black, black, black]);
}

#[test]
fn lo_que_hay_en_un_arbol_de_sombra_no_contiene_a_lo_de_fuera() {
    let (mut document, body) = page();
    // Dos caminos que de lejos son el mismo, pero en el segundo el `p.a` y el hueco son de un árbol de sombra.
    let inside = branch(&mut document, body, "div p.a slot section b");
    let host = branch(&mut document, body, "div")[0];
    let shadow = document.attach_shadow(host, ShadowInit::default()).unwrap();
    branch(&mut document, shadow, "p.a slot");
    let outside = branch(&mut document, host, "section b");
    let found = colors(&document, ".a b { color: red }", &[inside[4], outside[1]]);
    assert_eq!(found, ["rgb(255, 0, 0)", "rgb(0, 0, 0)"]);
}

#[test]
fn se_nota_que_idioma_habla_cada_uno_de_los_que_lo_contienen() {
    let (mut document, body) = page();
    let (red, black) = ("rgb(255, 0, 0)", "rgb(0, 0, 0)");
    document.set_attr(body, "lang", "ko");
    let mut speaks = |language: Option<&str>| {
        let nodes = branch(&mut document, body, "div p.a b");
        if let Some(language) = language {
            document.set_attr(nodes[0], "lang", language);
        }
        // El suyo es siempre el mismo, para que solo se distingan por quien los contiene.
        document.set_attr(nodes[2], "lang", "fr");
        nodes[2]
    };
    // De «en» no habla ninguna regla, pero con él se deja de hablar coreano.
    let ends = [speaks(None), speaks(Some("ko-KR")), speaks(Some("en")), speaks(Some(""))];
    assert_eq!(colors(&document, ".a:lang(ko) b { color: red }", &ends), [red, red, black, black]);
    assert_eq!(colors(&document, ".a:not(:lang(ko)) b { color: red }", &ends), [black, black, red, red]);
    assert_eq!(colors(&document, ":lang(en) b { color: red }", &ends), [black, black, red, black]);
    // El idioma lo tiene también aquel del que no se dice nada, y entonces importa cuántos hay.
    let ends = ["p.a i b", "p.a i i b"].map(|path| *branch(&mut document, body, path).last().unwrap());
    assert_eq!(colors(&document, ".a > :lang(ko) > b { color: red }", &ends), [red, black]);
}
