//! Lo que un estilo dice de sí mismo para no tener que calcularlo todo otra vez: de qué depende y si los hijos heredan lo mismo. Aquí no
//! hace falta preguntar a nadie: se calcula dos veces, con algo cambiado, y se mira si había avisado.

use crate::comun::pagina::Page;
use crate::comun::{fields, read};
use faro_base::Size;
use faro_base::rng::{Rng, check};
use faro_css::properties::Change;
use faro_css::{
    ComputedStyle, Container, DeclarationBlock, Dependencies, Device, FontMetrics, ParseContext, StyleRequest,
};

/// Todas las declaraciones de los casos que valen algo.
fn declarations() -> Vec<String> {
    let text = read("declaraciones.tsv");
    let rows = text.lines().map(fields).filter(|row| !row[2].is_empty());
    rows.map(|row| format!("{}: {}", row[0], row[1])).collect()
}

fn block(css: &str) -> DeclarationBlock {
    DeclarationBlock::parse(css, &ParseContext::default())
}

fn are_equal(a: &ComputedStyle, b: &ComputedStyle) -> bool {
    a.change_to(b) == Change::None && a.variables() == b.variables()
}

/// Si no lo dijera, al cambiar la ventana de tamaño se quedaría como estaba.
#[test]
fn lo_que_depende_del_entorno_lo_dice() {
    let page = Page::new("");
    let mut resized = Page::new("");
    let mut device = Device::new(Size { width: 510.0, height: 930.0 });
    device.dark = true;
    resized.stylist.set_device(device);
    let root = page.parent.with(&block("font-size: 37px; line-height: 3"));
    let parent = page.parent.with(&block("width: 7px; margin: 3px 5px; border: 3px solid; opacity: .3; top: 9px"));
    let box_style = ComputedStyle::initial().with(&block("container-type: size"));
    let containers = [Container { style: &box_style, width: Some(123.0), height: Some(77.0) }];
    let metrics = |style: &ComputedStyle| {
        let size = style.font_size().px;
        FontMetrics {
            x_height: size * 0.7,
            zero_advance: size * 0.8,
            line_height: size * 2.0,
            ..FontMetrics::fallback(size)
        }
    };
    for css in declarations() {
        let own = block(&css);
        let style = page.style(&own);
        let cases = [
            (Dependencies::VIEWPORT, "la ventana", resized.style(&own)),
            (
                Dependencies::ROOT_FONT,
                "la letra de la raíz",
                page.with_request(&own, |request| page.stylist.style(&StyleRequest { root: Some(&root), ..*request })),
            ),
            (
                Dependencies::PARENT,
                "el padre",
                page.with_request(&own, |request| {
                    page.stylist.style(&StyleRequest { parent: Some(&parent), ..*request })
                }),
            ),
            (
                Dependencies::CONTAINER,
                "el contenedor",
                page.with_request(&own, |request| {
                    page.stylist.style(&StyleRequest { query_containers: &containers, ..*request })
                }),
            ),
            (
                Dependencies::FONT_METRICS,
                "la fuente",
                page.with_request(&own, |request| page.stylist.style(&StyleRequest { metrics: &metrics, ..*request })),
            ),
        ];
        for (dependency, name, other) in cases {
            let says_so = style.dependencies().intersects(dependency);
            assert!(says_so || are_equal(&style, &other), "`{css}` cambia con {name} y no lo dice");
        }
    }
}

/// Un padre que dice que deja a sus hijos como estaban tiene que dejarlos.
#[test]
fn los_hijos_que_no_se_recalculan_estan_bien() {
    let all = declarations();
    let page = Page::new("");
    let some = |rng: &mut Rng| {
        let picked: Vec<&str> = (0..rng.between(1, 3)).map(|_| rng.pick(&all).as_str()).collect();
        picked.join("; ")
    };
    check("hijos sin recalcular", 20_000, |rng| {
        let (before, after, child) = (some(rng), some(rng), some(rng));
        let [old, new] = [&before, &after].map(|css| page.style(&block(css)));
        if !old.inherits_the_same(&new) {
            return;
        }
        let own = block(&child);
        let inside = |parent: &ComputedStyle| {
            page.with_request(&own, |request| page.stylist.style(&StyleRequest { parent: Some(parent), ..*request }))
        };
        let (style, other) = (inside(&old), inside(&new));
        let says_so = style.dependencies().intersects(Dependencies::PARENT);
        assert!(says_so || are_equal(&style, &other), "`{child}` cambia si el padre pasa de `{before}` a `{after}`");
    });
}

#[test]
fn lo_que_hay_que_rehacer() {
    let page = Page::new("");
    for (before, after, change) in [
        ("cursor: auto", "cursor: pointer", Change::None),
        ("--x: 1", "--x: 2", Change::None),
        ("color: red", "color: blue", Change::Paint),
        ("opacity: 1", "opacity: .5", Change::Paint),
        ("width: 1px", "width: 2px", Change::Layout),
        ("display: block", "display: flex", Change::Rebuild),
        ("color: red; width: 1px", "color: blue; width: 2px", Change::Layout),
        // Dentro de algo transformado los descendientes fijos ya no se colocan en la ventana.
        ("transform: none", "transform: translateX(1px)", Change::Layout),
        ("transform: translateX(1px)", "transform: translateX(2px)", Change::Paint),
        ("transform: translateX(1px)", "rotate: 1deg", Change::Paint),
        ("filter: blur(1px)", "filter: none", Change::Layout),
        ("will-change: auto", "will-change: -webkit-transform", Change::Layout),
        ("will-change: auto", "will-change: opacity", Change::Paint),
        // Lo escondido sigue ocupando su sitio, pero una fila plegada no.
        ("visibility: visible", "visibility: hidden", Change::Paint),
        ("visibility: hidden", "visibility: collapse", Change::Layout),
    ] {
        let [old, new] = [before, after].map(|css| page.style(&block(css)));
        assert_eq!((old.change_to(&new), new.change_to(&old)), (change, change), "de `{before}` a `{after}`");
    }
}
