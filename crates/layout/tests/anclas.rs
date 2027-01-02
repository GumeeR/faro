//! Recolocar lo anclado después de cambiar o desplazar algo da lo mismo que hacerlo todo de nuevo.

#[path = "comun/anclas.rs"]
mod anclas;
#[path = "comun/fuentes.rs"]
mod fuentes;

use std::sync::Arc;

use anclas::Rules;
use faro_base::{Lu, Point, Rng, Size};
use faro_css::{ComputedStyle, Device, ParseContext, SheetSource, Stylesheet};
use faro_dom::{Document, NodeId, Recording, names};
use faro_layout::{
    Changes, ContentSource, LayoutTree, Recall, ScrollOffsets, Source, TextMemory, layout, layout_again,
    layout_anchored, layout_changes,
};
use faro_style::StyleTree;
use fuentes::Fonts;

const VIEWPORT: Size<Lu> = Size::new(Lu::px(400), Lu::px(300));
const SHEET: &str = "
@position-try --x { position-area: bottom; margin: 3px; }
@position-try --y { inset: auto; left: anchor(right, 4px); bottom: anchor(top); width: anchor-size(width); }
* { font: 10px/10px Arial; }
body { margin: 0; }";
/// Lo que se le pone a una caja de las que tienen otras a los lados.
const PLACES: [&str; 16] = [
    "",
    "anchor-name:--a",
    "anchor-name:--b",
    "anchor-name:--a;position:relative;left:20px;top:7px",
    "anchor-name:--a,--b;margin:12px 0 0 90px;width:60px",
    "anchor-name:--a;transform:translate(9px,5px)",
    "anchor-name:--b;position:sticky;top:0",
    "anchor-name:--b;display:inline-block;padding:4px",
    "anchor-scope:--a",
    "position:relative",
    "position:relative;height:70px;overflow:auto",
    "height:60px;overflow:hidden",
    "display:none",
    "height:140px;color:red",
    "color:blue",
    "display:flex;gap:5px",
];
/// Lo que se le pone a una anclada.
const HELD: [&str; 20] = [
    "position-anchor:--a;position-area:bottom",
    "position-anchor:--a;position-area:right span-bottom;position-try-fallbacks:flip-inline,--x",
    "position-anchor:--b;position-area:top;position-try-fallbacks:flip-block",
    "position-anchor:--b;left:anchor(left);top:anchor(bottom)",
    "position-anchor:--a;bottom:anchor(top);right:anchor(right);position-try-fallbacks:flip-block flip-inline,--y",
    "left:anchor(--a right, 5px);top:anchor(--b bottom, 9px)",
    "position-anchor:--b;place-self:anchor-center",
    "position-anchor:--b;justify-self:anchor-center;top:anchor(bottom);min-width:anchor-size(width)",
    "position-anchor:--a;position-area:bottom;position-visibility:no-overflow",
    "position-anchor:--a;position-area:left;position-try-fallbacks:right,top,bottom;position-try-order:most-height",
    "position-anchor:--a;position-area:bottom;position:fixed",
    "position-anchor:--b;position-area:end;position:fixed;position-try-fallbacks:flip-start,flip-block",
    "position-anchor:--a;position-area:bottom;anchor-name:--b",
    "position-anchor:--a;position-area:bottom;color:red",
    "position-anchor:--a;position-area:bottom;color:green;background:yellow",
    "position-anchor:--a;height:50%;bottom:0",
    "position-try-fallbacks:--x,--y;top:-20px",
    "width:200px;position-anchor:--a;position-area:right;position-try-fallbacks:flip-inline",
    "color:red",
    "",
];

/// Lo que sabe una página de sus cajas ancladas.
struct Moved<'a> {
    rules: Rules<'a>,
    scroll: &'a ScrollOffsets,
    recalls: &'a [(Source, Recall)],
}

impl ContentSource for Moved<'_> {
    fn scroll(&self) -> Option<&ScrollOffsets> {
        Some(self.scroll)
    }

    fn recall(&self, source: Source) -> Option<&Recall> {
        self.recalls.iter().find(|(known, _)| *known == source).map(|(_, recall)| recall)
    }

    fn placement(&self, source: Source, base: &ComputedStyle, name: &str) -> Option<ComputedStyle> {
        self.rules.placement(source, base, name)
    }

    fn insisting(&self, source: Source, base: &ComputedStyle, option: ComputedStyle) -> ComputedStyle {
        self.rules.insisting(source, base, option)
    }
}

/// Un árbol al azar con anclas y cajas ancladas.
fn grow(rng: &mut Rng, depth: u64) -> String {
    let mut out = String::new();
    for _ in 0..=rng.below(3) {
        match rng.below(5) {
            0 | 1 => {
                let inside = ["a", "ab cd", "<span>a</span>"][rng.below(3)];
                out += &format!("<div class='h' style='position:absolute;{}'>{inside}</div>", rng.pick(&HELD));
            }
            2 if depth > 0 => out += &format!("<span style='{}'>texto</span>", rng.pick(&PLACES)),
            _ if depth > 0 => {
                out += &format!("<div style='{}'>{}</div>", rng.pick(&PLACES), grow(rng, depth - 1));
            }
            _ => out += "<div style='height:30px'>fin</div>",
        }
    }
    out
}

/// Un cambio cualquiera.
fn change(document: &mut Document, rng: &mut Rng) {
    let is_inside = |id: &NodeId| {
        document.element(*id).is_some() && document.ancestors(*id).any(|a| document.is_html(a, &names::BODY))
    };
    let all: Vec<NodeId> = document.inclusive_descendants(document.root()).filter(is_inside).collect();
    if all.is_empty() {
        return;
    }
    let node = *rng.pick(&all);
    let is_held = document.attr(node, &names::CLASS).is_some();
    match rng.below(8) {
        0 => document.detach(node),
        1 => {
            let copy = document.clone_node(node, true).expect("es un elemento");
            let parent = document.parent(node).expect("está en <body>");
            let _ = document.insert_before(parent, copy, Some(node));
        }
        2 => {
            let text = document.create_text("y más texto");
            let _ = document.append_child(node, text);
        }
        _ if is_held => {
            let kind = if rng.below(4) == 0 { "fixed" } else { "absolute" };
            document.set_attr(node, "style", format!("position:{kind};{}", rng.pick(&HELD)));
        }
        _ => document.set_attr(node, "style", *rng.pick(&PLACES)),
    }
}

/// Lo que se puede desplazar.
fn bars(document: &Document, tree: &LayoutTree) -> Vec<NodeId> {
    let inner = tree.ids().filter(|id| tree[*id].is_scroll_container()).filter_map(|id| match tree[id].source {
        Source::Element(node) => Some(node),
        _ => None,
    });
    inner.chain([document.root()]).collect()
}

#[test]
fn recolocar_lo_anclado_da_lo_mismo_que_hacerlo_todo() {
    let fonts = Fonts::for_tests();
    let number = |name: &str, or: u64| std::env::var(name).ok().and_then(|n| n.parse().ok()).unwrap_or(or);
    let mut rng = Rng::new(number("SEMILLA", 7));
    let (mut parts, mut all, mut moved) = (0, 0, 0);
    for page in 0..number("PAGINAS", 400) {
        let html = format!("<!DOCTYPE html><style>{SHEET}</style><body>{}", grow(&mut rng, 3));
        let mut document = faro_html::parse_document(&html, faro_html::Options::default());
        let sheet = Stylesheet::parse(SHEET, &ParseContext::default());
        let mut styles = StyleTree::new(Device::new(Size::new(400.0, 300.0)), false, None);
        styles.set_sheets(document.root(), &[SheetSource { sheet: &sheet, media: None, owner: None }]);
        document.set_recording(Recording::Changes);
        styles.update(&document, &fonts);
        let (mut memory, mut scroll) = (TextMemory::new(), ScrollOffsets::default());
        let mut recalls: Vec<(Source, Recall)> = Vec::new();
        let rules = Rules { document: &document, styles: &styles, fonts: &fonts };
        let content = Moved { rules, scroll: &scroll, recalls: &recalls };
        let mut tree = layout_again(&document, &styles, &content, &fonts.0, VIEWPORT, &mut memory);
        for step in 0..12 {
            let mut what = String::from("desplazar");
            if rng.below(3) == 0 {
                // Un fotograma: se recuerda lo que ha pasado y se sigue a lo que se ha desplazado.
                let to = Point::new(Lu::ZERO, Lu::px(rng.below(60) as i32));
                scroll.set(*rng.pick(&bars(&document, &tree)), to);
                let now = Arc::new(scroll.clone());
                let before = |source: Source| recalls.iter().find(|(known, _)| *known == source).map(|(_, r)| r);
                let own = tree.anchored().iter().map(|own| {
                    let source = tree[own.id()].source;
                    (source, own.recall(&now, before(source)))
                });
                recalls = own.collect();
                let rules = Rules { document: &document, styles: &styles, fonts: &fonts };
                let content = Moved { rules, scroll: &scroll, recalls: &recalls };
                layout_anchored(&mut tree, &document, &styles, &content, &fonts.0, &mut memory);
                moved += 1;
            } else {
                (0..=rng.below(2)).for_each(|_| change(&mut document, &mut rng));
                let mutations = document.take_mutations();
                let mut changes = Changes::default();
                changes.note(&document, &mutations);
                styles.note(&document, &mutations);
                let damage = styles.update(&document, &fonts);
                changes.note_styles(&damage);
                what = format!("{changes:?}");
                let rules = Rules { document: &document, styles: &styles, fonts: &fonts };
                let content = Moved { rules, scroll: &scroll, recalls: &recalls };
                if layout_changes(&mut tree, &changes, &document, &styles, &content, &fonts.0, &mut memory) {
                    let restyled: Vec<NodeId> = damage.nodes.iter().map(|(node, _)| *node).collect();
                    tree.refresh_styles(&document, &styles, &restyled);
                    parts += 1;
                } else {
                    tree = layout_again(&document, &styles, &content, &fonts.0, VIEWPORT, &mut memory);
                }
                all += 1;
            }
            let rules = Rules { document: &document, styles: &styles, fonts: &fonts };
            let content = Moved { rules, scroll: &scroll, recalls: &recalls };
            let whole = layout(&document, &styles, &content, &fonts.0, VIEWPORT);
            let differences = tree.differences(&whole);
            assert!(
                differences.is_empty(),
                "página {page}, paso {step}, {what}: {}\n{}",
                differences[..differences.len().min(3)].join("\n"),
                faro_html::serialize(&document, document.root())
            );
        }
    }
    eprintln!("{parts} de {all} recolocaciones han sido de una parte, y {moved} al desplazar");
    assert!(parts * 2 > all, "solo {parts} de {all}");
}
