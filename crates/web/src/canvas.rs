//! Los píxeles de los `<canvas>`, y lo que hace falta para entender los colores y las fuentes que se les ponen.

use faro_base::hash::HashMap;
use std::cell::RefCell;
use std::rc::{Rc, Weak};
use std::sync::Arc;

use faro_base::{Color, Image, Point, Rect};
use faro_css::{ComputedStyle, Device, supports_declaration};
use faro_dom::{Document, NodeId, Recording, names};
use faro_font::{FontContext, FontRequest};
use faro_gfx::{Filter, Surface};
use faro_js::Reservation;
use faro_layout::font_request;
use faro_style::StyleTree;

use crate::core::StyleHost;

/// Lado máximo de un lienzo, y píxeles que puede tener: los de Chromium.
const MAX_SIDE: u32 = 32_767;
const MAX_PIXELS: u64 = 16_384 * 16_384 / 4;
/// Lo que ocupa cada uno.
const PIXEL: usize = 4;

/// Los píxeles de un `<canvas>`.
pub(crate) struct Sheet {
    /// Los comparte con lo último que se pintó: solo se copian si se dibuja encima antes de que se suelten.
    surface: Arc<Surface>,
    /// Las medidas que dicen sus atributos. Si son enormes, la superficie está vacía.
    pub width: u32,
    pub height: u32,
    /// Cambia cada vez que se vacía por cambiar de tamaño: el contexto vuelve entonces a su estado inicial.
    pub epoch: u32,
    /// Los sujeta un objeto pequeño de JavaScript: sin contar lo que ocupan, el motor no sabría que urge soltarlo.
    memory: Option<Reservation>,
}

impl Sheet {
    fn new(width: u32, height: u32, epoch: u32) -> Sheet {
        let fits = width <= MAX_SIDE && height <= MAX_SIDE && u64::from(width) * u64::from(height) <= MAX_PIXELS;
        let memory = fits.then(|| Reservation::try_new(width as usize * height as usize * PIXEL)).flatten();
        // Si ya no cabe se queda vacía, como una enorme.
        let surface =
            memory.as_ref().and_then(|_| Surface::try_new(width, height)).unwrap_or_else(|| Surface::new(0, 0));
        Sheet { surface: Arc::new(surface), width, height, epoch, memory }
    }

    /// Lo que hay dibujado.
    pub fn surface(&self) -> &Arc<Surface> {
        &self.surface
    }

    /// Cambia los píxeles por otros, que pueden ser más o menos.
    pub fn show(&mut self, image: &Image) {
        let (width, height) = (image.width(), image.height());
        if (self.surface.width(), self.surface.height()) != (width, height) {
            self.memory = None;
            *self = Sheet::new(width, height, self.epoch + 1);
        }
        let all = Rect::new(0, 0, width as i32, height as i32);
        self.surface_mut().write(image, Point::new(0, 0), Some(all));
    }

    /// Para dibujar encima.
    pub fn surface_mut(&mut self) -> &mut Surface {
        Arc::make_mut(&mut self.surface)
    }
}

/// Los lienzos de una página que tienen contexto. Los píxeles son del contexto: aquí solo se sabe cuáles hay.
#[derive(Default)]
pub(crate) struct Canvases {
    sheets: HashMap<NodeId, Weak<RefCell<Sheet>>>,
}

impl Canvases {
    /// Los píxeles de un lienzo, que se crean la primera vez.
    pub fn open(&mut self, document: &Document, node: NodeId) -> Rc<RefCell<Sheet>> {
        if let Some(sheet) = self.get(node) {
            return sheet;
        }
        self.sheets.retain(|_, sheet| sheet.strong_count() > 0);
        let (width, height) = size(document, node);
        let sheet = Rc::new(RefCell::new(Sheet::new(width, height, 0)));
        self.sheets.insert(node, Rc::downgrade(&sheet));
        sheet
    }

    /// Apunta de quién son unos que ya existen.
    pub fn keep(&mut self, node: NodeId, sheet: &Rc<RefCell<Sheet>>) {
        self.sheets.insert(node, Rc::downgrade(sheet));
    }

    /// Los de uno que ya los tenga.
    pub fn get(&self, node: NodeId) -> Option<Rc<RefCell<Sheet>>> {
        self.sheets.get(&node)?.upgrade()
    }

    /// Le han puesto medidas, aunque sean las que tenía: se vacía.
    pub fn reset(&mut self, document: &Document, node: NodeId) {
        if let Some(sheet) = self.get(node) {
            let (width, height) = size(document, node);
            let mut sheet = sheet.borrow_mut();
            // Los de antes ya no cuentan al mirar si caben.
            sheet.memory = None;
            *sheet = Sheet::new(width, height, sheet.epoch + 1);
        }
    }
}

/// Las medidas que dicen los atributos.
fn size(document: &Document, node: NodeId) -> (u32, u32) {
    let side = |name, default| {
        let digits = document.attr(node, name).map(str::trim_start).unwrap_or("");
        let digits = digits.strip_prefix('+').unwrap_or(digits);
        let end = digits.find(|c: char| !c.is_ascii_digit()).unwrap_or(digits.len());
        digits[..end].parse().ok().filter(|n| *n <= i32::MAX as u32).unwrap_or(default)
    };
    (side(&names::WIDTH, 300), side(&names::HEIGHT, 150))
}

/// Una fuente ya entendida.
#[derive(Clone)]
pub(crate) struct CanvasFont {
    pub request: FontRequest,
    /// Como la devuelve `ctx.font`.
    pub text: Rc<str>,
}

/// Entiende valores de CSS sueltos. Los pone en un elemento que no está en ningún documento y mira qué estilo le sale.
pub(crate) struct Probe {
    document: Document,
    element: NodeId,
    styles: StyleTree,
    colors: HashMap<String, Option<Color>>,
    fonts: HashMap<String, Option<CanvasFont>>,
}

impl Probe {
    pub fn new(device: Device) -> Probe {
        let mut document = Document::new();
        let element = document.create_element(names::SPAN);
        document.set_recording(Recording::Changes);
        Probe {
            document,
            element,
            styles: StyleTree::new(device, false, None),
            colors: HashMap::default(),
            fonts: HashMap::default(),
        }
    }

    /// El estilo de un elemento con esa declaración, dentro de otro con el estilo `parent`.
    fn style(&mut self, fonts: &FontContext, parent: &Arc<ComputedStyle>, css: String) -> Arc<ComputedStyle> {
        self.document.set_attr(self.element, names::STYLE, css);
        let changes = self.document.take_mutations();
        self.styles.note(&self.document, &changes);
        self.styles.style_under(&self.document, &StyleHost::new(fonts), self.element, parent)
    }

    fn accepts(&self, property: &str, value: &str) -> bool {
        // Las palabras que valen para cualquier propiedad no son valores sueltos.
        let is_wide = ["inherit", "initial", "unset", "revert", "revert-layer"]
            .iter()
            .any(|w| value.trim().eq_ignore_ascii_case(w));
        !is_wide && !value.contains("var(") && !value.contains(';') && supports_declaration(property, value)
    }

    /// Un color.
    pub fn color(&mut self, fonts: &FontContext, parent: &Arc<ComputedStyle>, text: &str) -> Option<Color> {
        let depends = text.to_ascii_lowercase().contains("currentcolor");
        if let Some(known) = self.colors.get(text).filter(|_| !depends) {
            return *known;
        }
        let color =
            self.accepts("color", text).then(|| self.style(fonts, parent, format!("color:{text}")).color().to_srgb());
        if self.colors.len() > 4096 {
            self.colors.clear();
        }
        self.colors.insert(text.to_owned(), color);
        color
    }

    /// Una fuente, como en la propiedad `font`.
    pub fn font(&mut self, fonts: &FontContext, parent: &Arc<ComputedStyle>, text: &str) -> Option<CanvasFont> {
        let key = format!("{}|{text}", parent.font_size().px);
        if let Some(known) = self.fonts.get(&key) {
            return known.clone();
        }
        let font = self.accepts("font", text).then(|| {
            let style = self.style(fonts, parent, format!("font:{text};line-height:normal"));
            CanvasFont { request: font_request(&style), text: style.resolved_value("font", None).into() }
        });
        if self.fonts.len() > 512 {
            self.fonts.clear();
        }
        self.fonts.insert(key, font.clone());
        font
    }

    /// Una lista de filtros.
    pub fn filters(&mut self, fonts: &FontContext, parent: &Arc<ComputedStyle>, text: &str) -> Option<Vec<Filter>> {
        let is_valid = self.accepts("filter", text);
        is_valid.then(|| faro_paint::filters(&self.style(fonts, parent, format!("filter:{text}"))))
    }

    /// Una medida, como en `letter-spacing`.
    pub fn length(&mut self, fonts: &FontContext, parent: &Arc<ComputedStyle>, text: &str) -> Option<f32> {
        let is_valid = self.accepts("text-indent", text) && !text.contains('%');
        is_valid.then(|| self.style(fonts, parent, format!("letter-spacing:{text}")).letter_spacing().0.resolve(0.0))
    }
}
