//! SVG: los que van dentro de la página y los que llegan como imagen.

use faro_base::hash::HashMap;
use std::cell::RefCell;
use std::rc::Rc;
use std::sync::Arc;

use faro_base::Size;
use faro_css::values::BoxSize;
use faro_css::{ComputedStyle, Device};
use faro_dom::{Document, Element, Namespace, NodeId, names};
use faro_font::{FontContext, FontRequest};
use faro_gfx::Canvas;
use faro_layout::{NaturalSize, font_request};
use faro_style::{Host, StyleTree};
use faro_svg::{Elsewhere, Source};
use faro_url::Url;

use crate::core::StyleHost;
use crate::images::Loaded;
use crate::network::read_local;
use crate::sheets::{Sheets, resolver};

/// Imágenes SVG que pueden ir unas dentro de otras.
const MAX_NESTED: u32 = 4;
/// Las veces que puede ocupar un archivo lo que ocupa su texto, contando lo que se copia aparte.
const MAX_COPIES: usize = 4;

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
    /// Lo que señala un `<use>` que no empieza por `#`.
    pub elsewhere: &'a dyn Fn(NodeId, &str) -> Option<Elsewhere>,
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

    fn elsewhere(&mut self, user: NodeId, href: &str) -> Option<Elsewhere> {
        (self.elsewhere)(user, href)
    }
}

/// Un documento con sus hojas de estilos puestas, sin haber calculado todavía el estilo de nadie.
fn dressed(document: &Document, url: &Url, window: Size) -> (StyleTree, bool) {
    let mut styles = StyleTree::new(Device::new(window), false, Some(resolver(url)));
    let mut sheets = Sheets::default();
    sheets.invalidate();
    // Lo que importe de fuera no se pide.
    sheets.sync(document, url, false, &mut |_, _| 0);
    sheets.apply(document, &mut styles);
    (styles, sheets.owners(document.root()).next().is_some())
}

/// Una imagen que el dibujo lleva dentro, en una dirección `data:`.
fn carried(href: &str, fonts: &FontContext, depth: u32) -> Option<faro_svg::Picture> {
    let url = Url::parse(href).ok().filter(|u| u.scheme() == "data")?;
    Loaded::open(read_local(&url).ok()?, fonts, depth)?.still()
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
    let (mut styles, _) = dressed(&document, &url, Size::new(300.0, 150.0));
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
    let find = |href: &str| carried(href, fonts, depth + 1);
    let mut source = VectorSource {
        document: &document,
        styles: &mut styles,
        host: &host,
        fonts,
        find: &find,
        elsewhere: &|_, _| None,
    };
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
        (Some(w), Some(h)) if h > 0.0 => Some(Size::new(w, h)),
        _ => view,
    };
    NaturalSize { width, height, ratio }
}

fn view_size(text: &str) -> Option<Size> {
    let mut parts = text.split(|c: char| c == ',' || c.is_ascii_whitespace()).filter(|p| !p.is_empty());
    let mut next = || parts.next()?.parse::<f32>().ok().filter(|n| n.is_finite());
    let [_, _, width, height] = [next()?, next()?, next()?, next()?];
    (width > 0.0 && height > 0.0).then_some(Size::new(width, height))
}

/// Un archivo del que la página copia dibujos con `<use href="iconos.svg#lupa">`.
///
/// No se ejecuta nada suyo ni puede pedir nada, aunque sus dibujos nombren otros archivos. De la página solo recibe lo que se hereda: sus hojas de estilos no llegan hasta aquí, y las de aquí no salen.
pub(crate) struct Sprite {
    url: Url,
    document: RefCell<Document>,
    styles: RefCell<StyleTree>,
    has_sheets: bool,
    /// Los nodos que puede llegar a tener, contando las copias.
    most_nodes: usize,
    /// Los elementos que se han copiado aparte, con su copia.
    stand_ins: RefCell<HashMap<NodeId, NodeId>>,
    /// Las imágenes que lleva dentro, ya leídas.
    pictures: RefCell<HashMap<Box<str>, Option<faro_svg::Picture>>>,
}

impl Sprite {
    /// Lo que se entienda del texto: si está mal escrito, lo que hay antes del error.
    pub fn new(text: &str, url: Url, page: &Device) -> Sprite {
        let (document, _) = faro_html::read_xml(text);
        // Una consulta de medios no ve la ventana de la página, ni si prefiere los colores oscuros.
        let (mut styles, has_sheets) = dressed(&document, &url, Size::default());
        // Las medidas como `vw`, sí: son cosa de quien copia. Las hojas ya están puestas, y se quedan como están.
        let _ = styles.set_device(page.clone());
        let most_nodes = document.len() * MAX_COPIES;
        let (document, styles) = (RefCell::new(document), RefCell::new(styles));
        let (stand_ins, pictures) = (RefCell::default(), RefCell::default());
        Sprite { url, document, styles, has_sheets, most_nodes, stand_ins, pictures }
    }

    /// El elemento que se copia al señalar a ese `id` o, sin él, al archivo entero.
    pub fn target(&self, id: Option<&str>) -> Option<NodeId> {
        let found = {
            let document = self.document.borrow();
            let is_svg = |element: &Element| *element.namespace() == Namespace::Svg;
            match id {
                Some(id) => document.element_by_id(id).filter(|node| document.element(*node).is_some_and(is_svg)),
                None => document.document_element(document.root()).filter(|node| is_root(&document, *node)),
            }?
        };
        self.set_apart(found);
        Some(self.stand_in(found))
    }

    fn stand_in(&self, node: NodeId) -> NodeId {
        self.stand_ins.borrow().get(&node).copied().unwrap_or(node)
    }

    /// Prepara una copia suelta de un elemento y de los que copie él. Para las reglas del archivo, lo copiado no está dentro de nada ni tiene hermanos:
    /// `.grupo .pieza` solo vale si se copia también el grupo. Sin reglas da igual, y se usa el original.
    fn set_apart(&self, node: NodeId) {
        let is_known = |node: &NodeId| self.stand_ins.borrow().contains_key(node);
        // Con el navegador sí hay una regla que cuenta: lo que se sale de un `<svg>` se ve si es la raíz, y su copia no lo es.
        let needs_it =
            |document: &Document| self.has_sheets || document.document_element(document.root()) == Some(node);
        if is_known(&node) || !needs_it(&self.document.borrow()) {
            return;
        }
        // Solo está prestado si, pintando algo de aquí con un patrón de la página, ese patrón copia otra cosa de aquí.
        let Ok(mut document) = self.document.try_borrow_mut() else { return };
        let mut pending = vec![node];
        while let Some(node) = pending.pop() {
            // Con elementos unos dentro de otros, copiarlos todos ocuparía muchas veces lo que el archivo.
            if is_known(&node) || document.len() > self.most_nodes {
                continue;
            }
            let Ok(copy) = document.clone_node(node, true) else { continue };
            self.stand_ins.borrow_mut().insert(node, copy);
            for element in document.inclusive_descendants(copy).filter_map(|node| document.element(node)) {
                let href = use_href(element).filter(|_| is_use(element));
                let id = href.and_then(|href| href.strip_prefix('#').map(str::to_owned).or_else(|| self.own(href)));
                pending.extend(id.and_then(|id| document.element_by_id(&id)));
            }
        }
    }

    /// El `id` al que apunta una dirección, si es la de este mismo archivo.
    fn own(&self, href: &str) -> Option<String> {
        let url = self.url.join(href).ok()?;
        fragment(href).filter(|_| url.eq_ignoring_fragment(&self.url))
    }
}

fn is_root(document: &Document, node: NodeId) -> bool {
    document.element(node).is_some_and(|element| element.is_svg(&names::SVG))
}

/// Un archivo abierto con las fuentes de la página.
pub(crate) struct Opened {
    pub sprite: Rc<Sprite>,
    pub fonts: Rc<FontContext>,
}

impl faro_svg::File for Opened {
    fn open(&self, work: &mut dyn FnMut(&Document, &mut dyn Source)) {
        let document = self.sprite.document.borrow();
        work(&document, &mut SpriteSource { opened: self, document: &document });
    }
}

/// De dónde sale lo de uno de estos archivos. Los estilos se piden y se sueltan cada vez: mientras se copia un dibujo puede hacer falta otro del mismo.
struct SpriteSource<'a> {
    opened: &'a Opened,
    document: &'a Document,
}

impl Source for SpriteSource<'_> {
    fn style(&mut self, node: NodeId) -> Option<Arc<ComputedStyle>> {
        let host = StyleHost::new(&self.opened.fonts);
        self.opened.sprite.styles.borrow_mut().compute_for(self.document, &host, node, None)
    }

    fn style_under(&mut self, node: NodeId, parent: &Arc<ComputedStyle>) -> Arc<ComputedStyle> {
        let host = StyleHost::new(&self.opened.fonts);
        self.opened.sprite.styles.borrow_mut().style_under(self.document, &host, node, parent)
    }

    fn fonts(&self) -> &FontContext {
        &self.opened.fonts
    }

    fn font_request(&self, style: &ComputedStyle) -> FontRequest {
        font_request(style)
    }

    fn image(&mut self, href: &str) -> Option<faro_svg::Picture> {
        let mut pictures = self.opened.sprite.pictures.borrow_mut();
        if let Some(known) = pictures.get(href) {
            return known.clone();
        }
        let picture = carried(href, &self.opened.fonts, 1);
        pictures.insert(href.into(), picture.clone());
        picture
    }

    fn elsewhere(&mut self, _: NodeId, href: &str) -> Option<Elsewhere> {
        self.opened.sprite.own(href).map(Elsewhere::Here)
    }

    fn stand_in(&self, target: NodeId) -> NodeId {
        self.opened.sprite.stand_in(target)
    }
}

/// El `id` que señala una dirección, con los escapes deshechos.
pub(crate) fn fragment(href: &str) -> Option<String> {
    let (_, id) = href.split_once('#').filter(|(_, id)| !id.is_empty())?;
    Some(faro_url::percent::decode_lossy(id))
}

pub(crate) fn is_use(element: &Element) -> bool {
    element.is_svg(&names::USE)
}

/// La dirección de un `<use>`, o la del antiguo `xlink:href`.
pub(crate) fn use_href(element: &Element) -> Option<&str> {
    element.attr(&names::HREF).or_else(|| element.attr_ns(&Namespace::XLink, "href")).map(str::trim)
}
