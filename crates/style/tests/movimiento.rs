//! Lo que se recalcula cuando algo se mueve: solo lo que cambia, y sin maquetar si no hace falta.

use faro_base::Size;
use faro_css::properties::Change;
use faro_css::values::{AnimationComposition, Easing};
use faro_css::{AnimatedValues, Device, ElementState, ParseContext, SheetSource, Stylesheet};
use faro_dom::{Document, NodeId, Recording};
use faro_style::{Cause, Damage, Host, Imposed, Moment, Mover, StyleTree, document_state};

struct Nobody;

impl Host for Nobody {
    fn state(&self, document: &Document, node: NodeId) -> ElementState {
        document_state(document, node)
    }
}

/// Mueve un elemento según los fotogramas `k`, y apunta por quién le preguntan.
struct Hand {
    node: NodeId,
    progress: Option<f64>,
    asked: Vec<(NodeId, Cause)>,
}

impl Mover for Hand {
    fn settle(&mut self, moment: &Moment<'_>) -> Option<Imposed> {
        if moment.pseudo.is_some() {
            return None;
        }
        self.asked.push((moment.node, moment.cause));
        let progress = self.progress.filter(|_| moment.node == self.node)?;
        let mut animations = AnimatedValues::new();
        for name in ["k", "otra"] {
            let Some(keyframes) = moment.keyframes(name) else { continue };
            let timeline = moment.timeline(keyframes, &Easing::LINEAR);
            timeline.sample(progress, moment.base, AnimationComposition::Replace, &mut animations);
            animations.stir(timeline.stirring());
        }
        Some(Imposed { animations, transitions: AnimatedValues::new() })
    }
}

struct Scene {
    document: Document,
    styles: StyleTree,
    hand: Hand,
    child: NodeId,
}

impl Scene {
    /// Cien párrafos, y uno de ellos, con un hijo, se mueve.
    fn new(css: &str) -> Scene {
        let mut document = Document::new();
        let (html, body) = (document.create_element("html"), document.create_element("body"));
        document.append_child(document.root(), html).unwrap();
        document.append_child(html, body).unwrap();
        let paragraphs: Vec<NodeId> = (0..100).map(|_| document.create_element("p")).collect();
        for p in &paragraphs {
            document.append_child(body, *p).unwrap();
        }
        let child = document.create_element("b");
        document.append_child(paragraphs[50], child).unwrap();
        document.set_recording(Recording::Changes);
        let mut styles = StyleTree::new(Device::new(Size::new(800.0, 600.0)), false, None);
        let sheet = Stylesheet::parse(css, &ParseContext::default());
        styles.set_sheets(document.root(), &[SheetSource { sheet: &sheet, media: None, owner: None }]);
        let hand = Hand { node: paragraphs[50], progress: None, asked: Vec::new() };
        let mut scene = Scene { document, styles, hand, child };
        scene.update();
        scene
    }

    fn update(&mut self) -> Damage {
        self.hand.asked.clear();
        self.styles.update_moving(&self.document, &Nobody, &mut self.hand)
    }

    fn step(&mut self, progress: Option<f64>) -> Damage {
        self.hand.progress = progress;
        self.styles.note_time(&self.document, self.hand.node);
        self.update()
    }

    fn get(&self, node: NodeId, property: &str) -> String {
        self.styles.style(node).expect("se dibuja").resolved_value(property, None)
    }
}

#[test]
fn lo_que_no_ocupa_sitio_solo_se_repinta() {
    for (frames, level) in [
        ("opacity: 0", Change::Paint),
        ("transform: rotate(90deg)", Change::Paint),
        ("background-color: red", Change::Paint),
        ("width: 1px", Change::Layout),
    ] {
        let start = "p { opacity: .9; transform: rotate(1deg); width: 5px }";
        let mut scene = Scene::new(&format!("{start} @keyframes k {{ to {{ {frames} }} }}"));
        scene.step(Some(0.25));
        let damage = scene.step(Some(0.5));
        assert_eq!(damage.level, level, "{frames}");
        assert_eq!(scene.hand.asked, [(scene.hand.node, Cause::Time)], "{frames}: solo le toca a él");
    }
}

#[test]
fn lo_heredado_llega_a_los_hijos_y_a_nadie_mas() {
    let mut scene = Scene::new("p { color: rgb(0, 0, 0) } @keyframes k { to { color: rgb(200, 0, 0) } }");
    scene.step(Some(0.5));
    let (node, child) = (scene.hand.node, scene.child);
    assert_eq!(scene.hand.asked, [(node, Cause::Time), (child, Cause::Time)]);
    assert_eq!(
        (scene.get(node, "color"), scene.get(child, "color")),
        ("rgb(100, 0, 0)".into(), "rgb(100, 0, 0)".into())
    );
    scene.step(None);
    assert_eq!((scene.get(node, "color"), scene.get(child, "color")), ("rgb(0, 0, 0)".into(), "rgb(0, 0, 0)".into()));
}

#[test]
fn si_da_lo_mismo_no_hay_nada_que_hacer() {
    let mut scene = Scene::new("p { opacity: 1 } @keyframes k { from { opacity: 0 } to { opacity: 0 } }");
    assert_eq!(scene.step(Some(0.1)).level, Change::Paint);
    assert_eq!(scene.step(Some(0.2)).level, Change::None);
}

/// Al empezar y al acabar cambia lo que va encima de qué y quién contiene lo fijo, aunque lo que se anima valga lo que ya valía.
#[test]
fn estar_en_marcha_ya_cambia_algo() {
    for (frames, level) in [
        ("opacity: 1", Change::Paint),
        ("clip-path: none", Change::Paint),
        ("filter: none", Change::Paint),
        ("transform: none", Change::Layout),
        ("translate: none", Change::Layout),
        ("mask-image: none", Change::None),
        ("left: auto", Change::None),
    ] {
        let mut scene = Scene::new(&format!("@keyframes k {{ from, to {{ {frames} }} }}"));
        let node = scene.hand.node;
        let levels = [Some(0.1), Some(0.2), None].map(|progress| scene.step(progress).level);
        assert_eq!(levels, [level, Change::None, level], "{frames}");
        scene.step(Some(0.5));
        assert_eq!(scene.get(node, "will-change"), "auto", "{frames}: eso es lo que ha puesto la página");
    }
}

#[test]
fn lo_importante_manda_mas_que_una_animacion() {
    let mut scene =
        Scene::new("p { width: 5px !important; height: 5px } @keyframes k { to { width: 9px; height: 9px } }");
    scene.step(Some(0.5));
    let node = scene.hand.node;
    assert_eq!((scene.get(node, "width"), scene.get(node, "height")), ("5px".into(), "7px".into()));
}

/// Un `em` de un fotograma es el del elemento en ese instante, aunque otra animación le esté cambiando la letra. Lo que contesta Chromium.
#[test]
fn los_em_siguen_a_la_letra_que_se_anima() {
    let letters = "from { font-size: 10px } to { font-size: 30px }";
    let width = "from { width: 1em } to { width: calc(3em + 4px) }";
    for (k, other) in [(letters, width), (width, letters)] {
        let mut scene =
            Scene::new(&format!("p {{ font-size: 16px }} @keyframes k {{ {k} }} @keyframes otra {{ {other} }}"));
        scene.step(Some(0.5));
        assert_eq!(scene.get(scene.hand.node, "width"), "42px");
        scene.step(Some(0.75));
        assert_eq!(scene.get(scene.hand.node, "width"), "65.5px");
    }
    // Lo mismo si las dos cosas las dice un solo fotograma, y con lo que se mide con la letra de partida.
    let mut scene = Scene::new(
        "p { font-size: 16px; width: 10px; height: 2em } @keyframes k { to { font-size: 40px; width: 2em } }",
    );
    scene.step(Some(0.5));
    assert_eq!(
        (scene.get(scene.hand.node, "width"), scene.get(scene.hand.node, "height")),
        ("33px".into(), "56px".into())
    );
    let mut scene = Scene::new(
        "p { font-size: 0 } @keyframes k { from { font-size: 0; width: 2em } to { font-size: 20px; width: 2em } }",
    );
    scene.step(Some(0.5));
    assert_eq!(scene.get(scene.hand.node, "width"), "20px");
}
