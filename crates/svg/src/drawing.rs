//! Un dibujo ya resuelto, y cómo se pasa a píxeles.

use std::cell::Cell;
use std::sync::Arc;

use faro_base::{Affine, Color, FillRule, Path, Point, Rect, Size};
use faro_dom::NodeId;
use faro_font::{Font, GlyphId};
use faro_gfx::{BlendMode, Canvas, Filter, Gradient, ImageOptions, Layer, Pattern, Stroke, Surface};

use crate::glyphs::ColorGlyphs;
use crate::smoothing::smoothed;
use crate::view::Fit;

/// Lado máximo de la copia de un patrón, en píxeles.
const MAX_TILE: f32 = 2048.0;

/// Una imagen dentro de un dibujo.
#[derive(Clone)]
pub enum Picture {
    /// Píxeles.
    Bitmap(Arc<Surface>),
    /// Otro dibujo.
    Drawing(Arc<Drawing>),
}

impl Picture {
    pub(crate) fn size(&self) -> Size {
        match self {
            Picture::Bitmap(image) => Size::new(image.width() as f32, image.height() as f32),
            Picture::Drawing(drawing) => drawing.size,
        }
    }
}

/// Un `<svg>` listo para dibujar.
pub struct Drawing {
    pub(crate) root: Group,
    /// La parte que se ve y cómo encaja, si lo dice.
    pub(crate) view: Option<(Rect, Fit)>,
    /// El tamaño para el que se compiló.
    pub(crate) size: Size,
    /// Las imágenes de sus emoji.
    pub(crate) glyphs: ColorGlyphs,
}

impl Drawing {
    /// Se dibuja en un sitio de ese tamaño con la esquina en el origen.
    pub fn draw(&self, canvas: &mut Canvas<'_>, size: Size) {
        let painter = Painter::new(canvas, &self.glyphs);
        canvas.save();
        canvas.concat(&self.fit(size));
        painter.group(canvas, &self.root);
        canvas.restore();
    }

    /// El mismo dibujo, que si no dice cómo encajar en otro tamaño se estira: es lo que hace una imagen SVG sin `viewBox`.
    #[must_use]
    pub fn stretching(mut self) -> Drawing {
        let whole = Rect::new(0.0, 0.0, self.size.width, self.size.height);
        if self.view.is_none() && whole.width > 0.0 && whole.height > 0.0 {
            self.view = Some((whole, Fit::STRETCH));
        }
        self
    }

    /// Lleva las coordenadas del dibujo a las de su sitio.
    fn fit(&self, size: Size) -> Affine {
        match self.view {
            Some((view, fit)) => fit.transform(view, size),
            // Sin `viewBox` no se adapta: se ve lo que quepa.
            None => Affine::IDENTITY,
        }
    }

    /// El elemento que hay en un punto de su sitio, contando el tamaño que tiene.
    pub fn hit(&self, at: Point, size: Size) -> Option<NodeId> {
        self.root.hit(self.fit(size).invert()?.apply(at))
    }

    /// Lo que ocupa un elemento en sus propias coordenadas, sin contar el trazo, y lo que lleva esas coordenadas a las del sitio.
    pub fn bounds(&self, node: NodeId, size: Size) -> Option<(Rect, Affine)> {
        self.root.find(node, &self.fit(size))
    }
}

/// Con qué se pinta.
#[derive(Clone)]
pub(crate) enum Ink {
    Color(Color),
    Gradient(Arc<Gradient>, f32),
    Pattern(Arc<Tile>, f32),
}

impl Ink {
    /// Un color liso que hace sus veces en lo que no se puede pintar con degradados.
    pub fn flat(&self) -> Color {
        match self {
            Ink::Color(color) => *color,
            Ink::Gradient(_, opacity) | Ink::Pattern(_, opacity) => Color { a: *opacity, ..Color::BLACK },
        }
    }
}

/// Un trozo de dibujo que se repite.
pub(crate) struct Tile {
    pub content: Group,
    /// La parte que se repite, en las coordenadas del patrón.
    pub area: Rect,
    /// De las coordenadas del patrón a las de la figura.
    pub transform: Affine,
}

/// Lo que recorta un grupo.
pub(crate) enum Clip {
    /// Una sola figura.
    Path(Path, FillRule),
    /// Lo que cubran varias, cada una quizá con sus propios recortes.
    Cover(Box<Group>),
}

pub(crate) struct Mask {
    pub content: Group,
    pub area: Rect,
    pub is_luminance: bool,
}

/// Lo que se pinta de una vez.
#[derive(Default)]
pub(crate) struct Group {
    pub node: Option<NodeId>,
    /// Lo que lleva dentro es una copia de otra parte del documento: hacia fuera, todo es este elemento.
    pub is_copy: bool,
    pub transform: Affine,
    /// El borde de una ventana, como la de un `<svg>` dentro de otro.
    pub window: Option<Rect>,
    pub clip: Vec<Clip>,
    pub mask: Option<Box<Mask>>,
    pub layer: Layer,
    pub items: Vec<Item>,
}

pub(crate) enum Item {
    Group(Group),
    Shape(Shape),
    Image(NodeId, Picture, Rect, Fit),
    Glyph(Glyph),
}

/// Una letra con colores propios. Del ratón y de lo que ocupa se encarga la figura del texto en el que va.
#[derive(Clone)]
pub(crate) struct Glyph {
    pub font: Arc<Font>,
    pub id: GlyphId,
    /// De sus coordenadas, con el lápiz en el origen, a las del texto.
    pub place: Affine,
    /// El color del texto: cuentan su opacidad y las partes de la letra que lo usan.
    pub color: Color,
}

pub(crate) struct Shape {
    pub node: NodeId,
    pub path: Arc<Path>,
    pub rule: FillRule,
    pub fill: Option<Ink>,
    pub stroke: Option<(Stroke, Ink)>,
    /// Lo que ocupa, si no es lo que ocupa el trazado: el texto cuenta la altura de la letra.
    pub bounds: Option<Rect>,
    /// El tamaño de la letra, si es un texto con el suavizado de macOS.
    pub smooth_size: Option<f32>,
    pub is_stroke_first: bool,
    /// El grosor del trazo no cambia con la escala.
    pub is_fixed_stroke: bool,
    /// Atrapa el ratón, y cómo.
    pub catches: Catches,
}

/// Qué parte de una figura nota el ratón.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(crate) struct Catches {
    pub fill: bool,
    pub stroke: bool,
}

impl Shape {
    pub fn bounds(&self) -> Option<Rect> {
        self.bounds.or_else(|| self.path.bounds())
    }

    fn hit(&self, at: Point) -> bool {
        // Del texto cuenta la celda de cada letra, y no solo la tinta.
        let is_inside = || self.bounds.map_or_else(|| self.path.contains(at, self.rule), |cell| cell.contains(at));
        (self.catches.fill && is_inside())
            || (self.catches.stroke
                && self.stroke.as_ref().is_some_and(|(stroke, _)| stroke.contains(&self.path, &Affine::IDENTITY, at)))
    }
}

impl Item {
    /// Lo que ocupa en las coordenadas de quien lo contiene.
    fn bounds(&self) -> Option<Rect> {
        match self {
            Item::Group(group) => group.bounds().map(|r| group.transform.apply_rect(&r)),
            Item::Shape(shape) => shape.bounds(),
            Item::Image(_, _, area, _) => Some(*area),
            Item::Glyph(_) => None,
        }
    }
}

impl Group {
    /// Lo que ocupa lo que lleva dentro, en sus propias coordenadas.
    pub fn bounds(&self) -> Option<Rect> {
        // Una raya recta no tiene grosor, pero cuenta.
        let join = |a: Rect, b: Rect| {
            Rect::from_edges(a.x.min(b.x), a.y.min(b.y), a.right().max(b.right()), a.bottom().max(b.bottom()))
        };
        self.items.iter().filter_map(Item::bounds).reduce(join)
    }

    fn hit(&self, at: Point) -> Option<NodeId> {
        let at = self.transform.invert()?.apply(at);
        if self.window.is_some_and(|w| !w.contains(at)) {
            return None;
        }
        let is_inside = |clip: &Clip| match clip {
            Clip::Path(path, rule) => path.contains(at, *rule),
            Clip::Cover(group) => group.hit(at).is_some(),
        };
        if !self.clip.iter().all(is_inside) {
            return None;
        }
        let found = self.items.iter().rev().find_map(|item| match item {
            Item::Group(group) => group.hit(at),
            Item::Shape(shape) => shape.hit(at).then_some(shape.node),
            Item::Image(node, _, area, _) => area.contains(at).then_some(*node),
            Item::Glyph(_) => None,
        });
        if self.is_copy { found.and(self.node) } else { found }
    }

    fn find(&self, node: NodeId, outer: &Affine) -> Option<(Rect, Affine)> {
        let here = outer.then_inner(&self.transform);
        if self.node == Some(node) {
            return Some((self.bounds().unwrap_or_default(), here));
        }
        if self.is_copy {
            return None;
        }
        self.items.iter().find_map(|item| match item {
            Item::Group(group) => group.find(node, &here),
            Item::Shape(shape) if shape.node == node => Some((shape.bounds().unwrap_or_default(), here)),
            Item::Image(id, _, area, _) if *id == node => Some((*area, here)),
            _ => None,
        })
    }
}

pub(crate) struct Painter<'a> {
    /// De los píxeles de CSS a los de la pantalla, sin la escala del dibujo.
    device: Affine,
    glyphs: &'a ColorGlyphs,
    /// Lo que queda por gastar, en píxeles.
    left: Cell<u64>,
}

/// Veces que se puede pasar por cada píxel del dibujo, de media. Con un kilobyte de máscaras que usan máscaras, o de `<use>` que copian `<use>`, un
/// SVG pide pasar cientos de miles: a partir de aquí lo que falte no se dibuja.
const MAX_PASSES: u64 = 1000;
/// Lo que se puede gastar por pequeño que sea el dibujo.
const MIN_BUDGET: u64 = 1 << 28;
/// Una capa hay que vaciarla, llenarla y juntarla con lo de debajo.
const LAYER_COST: u64 = 4;
/// De una figura se cuenta su rectángulo, y casi todas ocupan una parte pequeña de él.
const SHAPE_SHARE: u64 = 16;

impl<'a> Painter<'a> {
    /// Uno que dibuja en un lienzo con la transformación que tiene ahora.
    pub fn new(canvas: &Canvas<'_>, glyphs: &'a ColorGlyphs) -> Painter<'a> {
        let budget = area(&canvas.clip_bounds()).saturating_mul(MAX_PASSES).saturating_add(MIN_BUDGET);
        Painter { device: canvas.transform(), glyphs, left: Cell::new(budget) }
    }

    /// Descuenta unos píxeles. Falso si ya no quedan.
    fn spend(&self, pixels: u64) -> bool {
        let left = self.left.get().checked_sub(pixels);
        self.left.set(left.unwrap_or(0));
        left.is_some()
    }

    pub fn group(&self, canvas: &mut Canvas<'_>, group: &Group) {
        if group.layer.opacity <= 0.0 || self.left.get() == 0 {
            return;
        }
        canvas.save();
        canvas.concat(&group.transform);
        if let Some(window) = group.window {
            canvas.clip_rect(window);
        }
        let mut covers = Vec::new();
        for clip in &group.clip {
            match clip {
                Clip::Path(path, rule) => canvas.clip_path(path, *rule),
                Clip::Cover(cover) => covers.push(cover),
            }
        }
        if canvas.clip_bounds().is_empty() {
            canvas.restore();
            return;
        }
        let is_masked = !covers.is_empty() || group.mask.is_some();
        let has_layer = is_masked || group.layer != Layer::default();
        // Las de los recortes, la de la máscara, la de los filtros y la del propio grupo.
        let layers =
            covers.len() + usize::from(group.mask.is_some()) + group.layer.filters.len() + usize::from(has_layer);
        if has_layer && !self.spend(area(&canvas.clip_bounds()).saturating_mul(LAYER_COST * layers as u64)) {
            canvas.restore();
            return;
        }
        if has_layer {
            let filters = if is_masked { Vec::new() } else { group.layer.filters.clone() };
            canvas.push_layer(&Layer { filters, ..group.layer });
        }
        // Los filtros se aplican antes que los recortes y las máscaras.
        let has_inner = is_masked && !group.layer.filters.is_empty();
        if has_inner {
            canvas.push_layer(&Layer { filters: group.layer.filters.clone(), ..Layer::default() });
        }
        self.items(canvas, &group.items);
        if has_inner {
            canvas.pop_layer();
        }
        for cover in covers {
            canvas.push_layer(&Layer::mask(false));
            self.group(canvas, cover);
            canvas.pop_layer();
        }
        if let Some(mask) = &group.mask {
            canvas.push_layer(&Layer::mask(mask.is_luminance));
            canvas.save();
            canvas.clip_rect(mask.area);
            self.group(canvas, &mask.content);
            canvas.restore();
            canvas.pop_layer();
        }
        if has_layer {
            canvas.pop_layer();
        }
        canvas.restore();
    }

    fn items(&self, canvas: &mut Canvas<'_>, items: &[Item]) {
        for item in items {
            match item {
                Item::Group(group) => self.group(canvas, group),
                Item::Shape(shape) => self.shape(canvas, shape),
                Item::Image(_, picture, area, fit) => self.image(canvas, picture, *area, *fit),
                Item::Glyph(glyph) => {
                    canvas.save();
                    canvas.concat(&glyph.place);
                    self.glyphs.draw(canvas, &glyph.font, glyph.id, Point::default(), glyph.color);
                    canvas.restore();
                }
            }
        }
    }

    fn shape(&self, canvas: &mut Canvas<'_>, shape: &Shape) {
        let device = shape.path.bounds().map(|r| canvas.transform().apply_rect(&r)).unwrap_or_default();
        let (left, top) = (device.x.floor() as i32, device.y.floor() as i32);
        let (right, bottom) = (device.right().ceil() as i32, device.bottom().ceil() as i32);
        let clip = canvas.clip_bounds();
        let side = |from: i32, to: i32| u64::try_from(i64::from(to) - i64::from(from)).unwrap_or(0);
        let width = side(left.max(clip.x), right.min(clip.right()));
        let height = side(top.max(clip.y), bottom.min(clip.bottom()));
        if !self.spend(1 + width * height / SHAPE_SHARE) {
            return;
        }
        if shape.is_stroke_first {
            self.stroke(canvas, shape);
        }
        if let Some(fill) = &shape.fill {
            let scale = canvas.transform().mean_scale();
            let bold = shape.smooth_size.filter(|_| scale > 0.0).map(|size| smoothed(&shape.path, size * scale, scale));
            let path = bold.as_ref().unwrap_or(&shape.path);
            self.with_ink(canvas, fill, |canvas, paint| canvas.fill_path(path, shape.rule, paint));
        }
        if !shape.is_stroke_first {
            self.stroke(canvas, shape);
        }
    }

    fn stroke(&self, canvas: &mut Canvas<'_>, shape: &Shape) {
        let Some((stroke, ink)) = &shape.stroke else { return };
        if !shape.is_fixed_stroke {
            return self.with_ink(canvas, ink, |canvas, paint| canvas.stroke_path(&shape.path, stroke, paint));
        }
        let Some(back) = self.device.invert() else { return };
        let path = shape.path.transform(&back.then_inner(&canvas.transform()));
        canvas.save();
        canvas.set_transform(self.device);
        self.with_ink(canvas, ink, |canvas, paint| canvas.stroke_path(&path, stroke, paint));
        canvas.restore();
    }

    fn with_ink(&self, canvas: &mut Canvas<'_>, ink: &Ink, draw: impl FnOnce(&mut Canvas<'_>, faro_gfx::Paint<'_>)) {
        match ink {
            Ink::Color(color) => draw(canvas, (*color).into()),
            Ink::Gradient(gradient, opacity) => {
                canvas.save();
                canvas.set_opacity(*opacity);
                draw(canvas, (&**gradient).into());
                canvas.restore();
            }
            Ink::Pattern(tile, opacity) => {
                let Some((image, to_user)) = self.tile(tile, &canvas.transform()) else { return };
                canvas.save();
                canvas.set_opacity(*opacity);
                draw(canvas, Pattern { transform: to_user, ..Pattern::new(&image) }.into());
                canvas.restore();
            }
        }
    }

    /// Dibuja una copia de un patrón a la escala a la que se va a ver, y dice cómo ponerla en su sitio.
    fn tile(&self, tile: &Tile, to_device: &Affine) -> Option<(Surface, Affine)> {
        let area = tile.area;
        let m = to_device.then_inner(&tile.transform);
        let side = |length: f32, along: Point| {
            let pixels = length * m.apply_vector(along).length();
            pixels.is_finite().then(|| pixels.round().clamp(1.0, MAX_TILE))
        };
        let width = side(area.width, Point::new(1.0, 0.0))?;
        let height = side(area.height, Point::new(0.0, 1.0))?;
        if !self.spend(width as u64 * height as u64 * LAYER_COST) {
            return None;
        }
        let mut surface = Surface::try_new(width as u32, height as u32)?;
        let (sx, sy) = (width / area.width, height / area.height);
        let mut canvas = Canvas::new(&mut surface);
        canvas.set_transform(Affine::new(sx, 0.0, 0.0, sy, -area.x * sx, -area.y * sy));
        self.group(&mut canvas, &tile.content);
        drop(canvas);
        let place = Affine::new(1.0 / sx, 0.0, 0.0, 1.0 / sy, area.x, area.y);
        Some((surface, tile.transform.then_inner(&place)))
    }

    fn image(&self, canvas: &mut Canvas<'_>, picture: &Picture, area: Rect, fit: Fit) {
        let natural = picture.size();
        if natural.width <= 0.0 || natural.height <= 0.0 {
            return;
        }
        canvas.save();
        canvas.clip_rect(area);
        canvas.concat(&Affine::translate(area.x, area.y));
        let whole = Rect::new(0.0, 0.0, natural.width, natural.height);
        canvas.concat(&fit.transform(whole, area.size()));
        match picture {
            Picture::Bitmap(image) => canvas.draw_image(image, whole, whole, &ImageOptions::default()),
            Picture::Drawing(drawing) => drawing.draw(canvas, natural),
        }
        canvas.restore();
    }
}

/// Los píxeles que hay en un rectángulo.
fn area(r: &Rect<i32>) -> u64 {
    u64::from(r.width.max(0).unsigned_abs()) * u64::from(r.height.max(0).unsigned_abs())
}

/// Una capa con esos efectos.
pub(crate) fn layer(opacity: f32, blend: BlendMode, filters: Vec<Filter>) -> Layer {
    Layer { opacity, blend, filters }
}
