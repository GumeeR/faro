//! SVG: los que van dentro de la página y los que llegan como imagen.

use std::sync::Arc;

use faro_base::Size;
use faro_css::values::BoxSize;
use faro_css::{ComputedStyle, Device};
use faro_dom::{Document, NodeId, names};
use faro_font::{FontContext, FontRequest};
use faro_gfx::Canvas;
use faro_layout::{NaturalSize, font_request};
use faro_style::{Host, StyleTree};
use faro_svg::Source;
use faro_url::Url;

use crate::core::StyleHost;
use crate::images::Loaded;
use crate::network::read_local;
use crate::sheets::{Sheets, resolver};

/// Imágenes SVG que pueden ir unas dentro de otras.
const MAX_NESTED: u32 = 4;

/// Un SVG listo para que lo dibuje el pintado.
#[derive(Clone)]
pub(crate) struct Vector {
    pub drawing: Arc<faro_svg::Drawing>,
    pub natural: NaturalSize,
}

impl faro_paint::Drawing for Vector {
    fn draw(&self, canvas: &mut Canvas<'_>, size: Size) {
        self.drawing.draw(canvas, size);
    }

    fn key(&self) -> Option<usize> {
        Some(Arc::as_ptr(&self.drawing).addr())
    }

    fn natural_size(&self) -> NaturalSize {
        self.natural
    }
}

/// De dónde salen los estilos, las fuentes y las imágenes de un SVG.
pub(crate) struct VectorSource<'a> {
    pub document: &'a Document,
    pub styles: &'a mut StyleTree,
    pub host: &'a dyn Host,
    pub fonts: &'a FontContext,
    /// Busca una imagen por su dirección tal como está escrita.
    pub find: &'a dyn Fn(&str) -> Option<faro_svg::Picture>,
}

impl Source for VectorSource<'_> {
    fn style(&mut self, node: NodeId) -> Option<Arc<ComputedStyle>> {
        self.styles.compute_for(self.document, self.host, node, None)
    }

    fn style_under(&mut self, node: NodeId, parent: &Arc<ComputedStyle>) -> Arc<ComputedStyle> {
        self.styles.style_under(self.document, self.host, node, parent)
    }

    fn fonts(&self) -> &FontContext {
        self.fonts
    }

    fn font_request(&self, style: &ComputedStyle) -> FontRequest {
        font_request(style)
    }

    fn image(&mut self, href: &str) -> Option<faro_svg::Picture> {
        (self.find)(href)
    }
}

/// Lee una imagen SVG. No puede pedir nada de fuera: solo lo que lleve dentro en direcciones `data:`.
pub(crate) fn load(text: &str, fonts: &FontContext, depth: u32) -> Option<Vector> {
    if depth > MAX_NESTED {
        return None;
    }
    let document = faro_html::parse_xml(text).ok()?;
    let svg = document.document_element(document.root())?;
    document.element(svg).filter(|e| e.is_svg(&names::SVG))?;
    let url = Url::parse("about:blank").ok()?;
    let mut styles = StyleTree::new(Device::new(Size::new(300.0, 150.0)), false, Some(resolver(&url)));
    let mut sheets = Sheets::default();
    sheets.invalidate();
    sheets.sync(&document, &url, false, &mut |_, _| 0);
    sheets.apply(&document, &mut styles);
    let host = StyleHost::new(fonts);
    styles.update(&document, &host);
    let style = styles.style(svg)?.clone();
    let natural = natural(&document, svg, &style);
    let view = document.attr(svg, &names::VIEW_BOX).and_then(view_size);
    let fallback = view.unwrap_or(Size::new(300.0, 150.0));
    let ratio = fallback.width / fallback.height;
    let size = match (natural.width, natural.height) {
        (Some(w), Some(h)) => Size::new(w, h),
        (Some(w), None) => Size::new(w, w / ratio),
        (None, Some(h)) => Size::new(h * ratio, h),
        (None, None) => fallback,
    };
    let find = |href: &str| {
        let url = Url::parse(href).ok().filter(|u| u.scheme() == "data")?;
        let answer = read_local(&url).ok()?;
        Loaded::decode(&answer, fonts, depth + 1)?.still()
    };
    let mut source = VectorSource { document: &document, styles: &mut styles, host: &host, fonts, find: &find };
    let drawing = faro_svg::compile(&document, svg, size, &mut source)?.stretching();
    Some(Vector { drawing: Arc::new(drawing), natural })
}

/// Las medidas que dice tener un `<svg>`.
fn natural(document: &Document, svg: NodeId, style: &ComputedStyle) -> NaturalSize {
    let px = |v: &BoxSize| match v {
        BoxSize::Length(length) => length.as_length(),
        _ => None,
    };
    let (width, height) = (px(style.width()), px(style.height()));
    let view = document.attr(svg, &names::VIEW_BOX).and_then(view_size);
    let ratio = match (width, height) {
        (Some(w), Some(h)) if h > 0.0 => Some(w / h),
        _ => view.map(|v| v.width / v.height),
    };
    NaturalSize { width, height, ratio }
}

fn view_size(text: &str) -> Option<Size> {
    let mut parts = text.split(|c: char| c == ',' || c.is_ascii_whitespace()).filter(|p| !p.is_empty());
    let mut next = || parts.next()?.parse::<f32>().ok().filter(|n| n.is_finite());
    let [_, _, width, height] = [next()?, next()?, next()?, next()?];
    (width > 0.0 && height > 0.0).then_some(Size::new(width, height))
}
