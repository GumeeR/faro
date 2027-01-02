//! Lo que comparten el ejemplo `captura` y la prueba que compara páginas con Chromium: cargar una página con sus imágenes y dibujarla.

use std::cell::RefCell;
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::Arc;

use faro_base::{Image, Lu, Point, Rect, Size};
use faro_css::values;
use faro_dom::{Document, NodeId, names};
use faro_gfx::Surface;
use faro_layout::{ContentSource, NaturalSize};
use faro_paint::{DisplayList, PaintSource, Picture, Rasterizer, Roll, Scene, paint, unroll};

#[path = "../../../layout/tests/comun/mod.rs"]
#[allow(dead_code)]
mod layout;

#[allow(dead_code)]
pub mod azar;
mod vector;

pub use layout::Fonts;
use layout::{Page, lay_out};

/// Las imágenes de una página, leídas de los archivos que tiene al lado, y sus `<svg>`.
struct Files {
    dir: PathBuf,
    vectors: RefCell<vector::Vectors>,
    /// Las de los `<img>`.
    elements: HashMap<NodeId, Option<Arc<Surface>>>,
    seen: RefCell<HashMap<String, Option<Arc<Surface>>>>,
}

impl Files {
    fn new(page: &Path, document: &Document, size: Size, fonts: &Fonts) -> Files {
        let dir = page.parent().unwrap_or(Path::new(".")).to_path_buf();
        let vectors = RefCell::new(vector::Vectors::new(document, size, fonts));
        let mut files = Files { dir, vectors, elements: HashMap::new(), seen: RefCell::default() };
        for node in document.descendants(document.root()).filter(|n| document.is_html(*n, &names::IMG)) {
            let image = document.attr(node, &names::SRC).and_then(|src| files.get(src));
            files.elements.insert(node, image);
        }
        files
    }

    fn get(&self, url: &str) -> Option<Arc<Surface>> {
        let mut seen = self.seen.borrow_mut();
        let read = || {
            let data = std::fs::read(self.dir.join(url)).ok()?;
            let image = faro_image::decode(&data).ok()?;
            Some(Arc::new(Surface::from_image(image.image())))
        };
        seen.entry(url.to_owned()).or_insert_with(read).clone()
    }
}

fn size_of(image: Option<Arc<Surface>>, density: f32) -> NaturalSize {
    image.map_or(NaturalSize::default(), |i| {
        NaturalSize::new(Size::new(i.width() as f32 / density, i.height() as f32 / density))
    })
}

impl ContentSource for Files {
    fn natural_size(&self, node: NodeId) -> NaturalSize {
        size_of(self.elements.get(&node).cloned().flatten(), 1.0)
    }

    fn image_size(&self, image: &values::Image) -> NaturalSize {
        match image.select(1.0, |_| true) {
            Some((values::Image::Url(url), density)) => size_of(self.get(url.as_str()), density),
            _ => NaturalSize::default(),
        }
    }

    fn is_broken(&self, node: NodeId) -> bool {
        self.elements.get(&node).is_some_and(Option::is_none)
    }
}

impl PaintSource for Files {
    fn image(&self, url: &values::Url) -> Option<Picture> {
        self.get(url.as_str()).map(Picture::Bitmap)
    }

    fn effects(&self, node: NodeId) -> Option<Arc<faro_svg::Effects>> {
        self.vectors.borrow().effects.get(&node).cloned()
    }

    fn content(&self, node: NodeId, _: Size) -> Option<Picture> {
        let drawing = || self.vectors.borrow().drawings.get(&node).cloned().map(Picture::Drawing);
        self.elements.get(&node).cloned().flatten().map(Picture::Bitmap).or_else(drawing)
    }
}

/// Carga las fuentes de las reglas escritas como `@font-face{font-family:Nombre;src:url(archivo)}`, sin nada más dentro. Se quedan para las páginas
/// que vengan después, así que cada una tiene que llamar a las suyas de otra manera.
fn load_faces(html: &str, page: &Path, fonts: &Fonts) {
    for rule in html.split("@font-face{font-family:").skip(1) {
        let parts = rule.split_once(";src:url(").and_then(|(name, rest)| Some((name, rest.split_once(")}")?.0)));
        let Some((name, url)) = parts else { continue };
        let data = std::fs::read(page.with_file_name(url)).expect("la fuente de la página está");
        fonts.0.add(faro_font::FaceRule::new(name), data).expect("la fuente de la página se entiende");
    }
}

/// Una página lista para dibujarse.
pub struct Loaded {
    page: Page,
    files: Files,
    size: Size,
    scale: f32,
}

#[allow(dead_code)]
impl Loaded {
    pub fn open(path: &Path, size: Size, scale: f32, fonts: &Fonts) -> Loaded {
        let html = std::fs::read_to_string(path).expect("se puede leer la página");
        load_faces(&html, path, fonts);
        Loaded::written(&html, path, size, scale, fonts)
    }

    /// Una página de la que se tiene el texto. Lo que pida lo busca al lado de `path`.
    pub fn written(html: &str, path: &Path, size: Size, scale: f32, fonts: &Fonts) -> Loaded {
        let document = faro_html::parse_document(html, faro_html::Options::default());
        let files = Files::new(path, &document, size, fonts);
        let page = lay_out(document, size, fonts, Some(&files));
        let image = |href: &str| files.get(href).map(faro_svg::Picture::Bitmap);
        files.vectors.borrow_mut().compile(&page, fonts, &image);
        Loaded { page, files, size, scale }
    }

    /// Las cajas que se pueden desplazar, y entre qué puntos cada una. La primera es la ventana.
    pub fn movable(&self) -> Vec<(NodeId, Point<Lu>, Point<Lu>)> {
        let tree = &self.page.tree;
        let boxes = tree.ids().filter(|id| tree[*id].can_scroll());
        let ranges = boxes.map(|id| (tree.node_of(id), tree[id].scroll_range()));
        ranges.filter(|(_, (min, max))| min != max).map(|(node, (min, max))| (node, min, max)).collect()
    }

    /// El `id` de un elemento. Vacío si no lo es o no tiene.
    pub fn name_of(&self, node: NodeId) -> String {
        self.page.document.attr(node, &names::ID).unwrap_or_default().to_owned()
    }

    /// El `id` de lo que hay en un punto de la ventana.
    pub fn name_at(&self, at: Point) -> String {
        let Page { tree, stacking, scroll, .. } = &self.page;
        tree.hit_test(stacking, scroll, at).map(|hit| self.name_of(tree.node_of(hit.id))).unwrap_or_default()
    }

    /// Desplaza una caja, a un píxel entero de la pantalla.
    pub fn scroll(&mut self, node: NodeId, to: Point<Lu>) {
        self.page.scroll.set(node, to);
        self.page.scroll = self.page.scroll.on_pixels(self.scale).into_owned();
    }

    /// Lo que se ha desplazado una caja.
    pub fn scrolled(&self, node: NodeId) -> Point<Lu> {
        self.page.scroll.get(node)
    }

    pub fn list(&self, fonts: &Fonts) -> DisplayList {
        self.list_of(fonts, None)
    }

    /// Lo que hace falta para ver esa parte.
    pub fn list_of(&self, fonts: &Fonts, visible: Option<Rect>) -> DisplayList {
        paint(&self.scene(fonts, visible))
    }

    /// Lo que se ve en la ventana, y lo que hay hasta esa distancia.
    pub fn roll(&self, fonts: &Fonts, margin: Size) -> Roll {
        unroll(&self.scene(fonts, Some(self.window())), margin, &[])
    }

    pub fn window(&self) -> Rect {
        Rect::from_parts(Point::default(), self.size)
    }

    /// Píxeles de la pantalla por píxel de CSS.
    pub fn scale(&self) -> f32 {
        self.scale
    }

    fn scene<'a>(&'a self, fonts: &'a Fonts, visible: Option<Rect>) -> Scene<'a> {
        Scene {
            document: &self.page.document,
            tree: &self.page.tree,
            stacking: &self.page.stacking,
            scroll: &self.page.scroll,
            source: &self.files,
            fonts: &fonts.0,
            scale: self.scale,
            is_transparent: false,
            visible,
            overview: None,
        }
    }

    pub fn draw(&self, list: &DisplayList, rasterizer: &Rasterizer) -> Image {
        let (width, height) = ((self.size.width * self.scale) as u32, (self.size.height * self.scale) as u32);
        let mut surface = Surface::new(width, height);
        rasterizer.draw(list, &mut surface, self.scale);
        surface.to_image()
    }
}
