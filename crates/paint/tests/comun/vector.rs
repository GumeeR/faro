//! Los `<svg>` de una página de prueba: lo que en el navegador hace `faro-web`.

use std::collections::HashMap;
use std::sync::Arc;

use faro_base::Size;
use faro_css::{ComputedStyle, Device, ParseContext, SheetSource, Stylesheet};
use faro_dom::{Document, NodeId, names};
use faro_font::{FontContext, FontRequest};
use faro_gfx::Canvas;
use faro_layout::{BoxKind, ReplacedKind, font_request};
use faro_paint::resolve_effects;
use faro_style::StyleTree;

use super::layout::{Fonts, Page};

pub struct Vectors {
    styles: StyleTree,
    pub drawings: HashMap<NodeId, Arc<dyn faro_paint::Drawing>>,
    pub effects: HashMap<NodeId, Arc<faro_svg::Effects>>,
    viewport: Size,
}

struct Inline(faro_svg::Drawing);

impl faro_paint::Drawing for Inline {
    fn draw(&self, canvas: &mut Canvas<'_>, size: Size) {
        self.0.draw(canvas, size);
    }
}

struct Source<'a> {
    document: &'a Document,
    styles: &'a mut StyleTree,
    fonts: &'a Fonts,
    image: &'a dyn Fn(&str) -> Option<faro_svg::Picture>,
}

impl faro_svg::Source for Source<'_> {
    fn style(&mut self, node: NodeId) -> Option<Arc<ComputedStyle>> {
        self.styles.compute_for(self.document, self.fonts, node, None)
    }

    fn style_under(&mut self, node: NodeId, parent: &Arc<ComputedStyle>) -> Arc<ComputedStyle> {
        self.styles.style_under(self.document, self.fonts, node, parent)
    }

    fn fonts(&self) -> &FontContext {
        &self.fonts.0
    }

    fn font_request(&self, style: &ComputedStyle) -> FontRequest {
        font_request(style)
    }

    fn image(&mut self, href: &str) -> Option<faro_svg::Picture> {
        (self.image)(href)
    }
}

impl Vectors {
    pub fn new(document: &Document, viewport: Size, fonts: &Fonts) -> Vectors {
        let sheets: Vec<Stylesheet> = document
            .descendants(document.root())
            .filter(|node| document.element(*node).is_some_and(|e| *e.local_name() == names::STYLE))
            .map(|node| Stylesheet::parse(&document.text_content(node).unwrap_or_default(), &ParseContext::default()))
            .collect();
        let sources: Vec<SheetSource<'_>> =
            sheets.iter().map(|sheet| SheetSource { sheet, media: None, owner: None }).collect();
        let mut styles = StyleTree::new(Device::new(viewport), false, None);
        styles.set_sheets(document.root(), &sources);
        styles.update(document, fonts);
        Vectors { styles, drawings: HashMap::new(), effects: HashMap::new(), viewport }
    }

    /// Resuelve los `<svg>` de una página ya maquetada.
    pub fn compile(&mut self, page: &Page, fonts: &Fonts, image: &dyn Fn(&str) -> Option<faro_svg::Picture>) {
        let (document, tree) = (&page.document, &page.tree);
        let mut source = Source { document, styles: &mut self.styles, fonts, image };
        for id in tree.ids() {
            if let Some((node, effects)) = resolve_effects(document, tree, id, self.viewport, &mut source) {
                self.effects.insert(node, Arc::new(effects));
            }
            let b = &tree[id];
            if let BoxKind::Replaced(replaced) = &b.kind
                && replaced.kind == ReplacedKind::Svg
                && let faro_layout::Source::Element(node) = b.source
                && let Some(drawing) = faro_svg::compile(document, node, b.content_box().size().to_f32(), &mut source)
            {
                self.drawings.insert(node, Arc::new(Inline(drawing)));
            }
        }
    }
}
