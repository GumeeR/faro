//! Del documento al dibujo.

use std::sync::Arc;

use faro_base::{Affine, FillRule, Point, Rect, Size};
use faro_css::ComputedStyle;
use faro_css::values::{
    ClipPath, Display, FillRuleKeyword, Filter as CssFilter, GeometryBox, Image, LineCap, LineJoin, MaskType, NoneOr,
    NormalOr, Overflow, PaintLayer, PaintOrder, PointerEvents, TransformBox, VectorEffect, Visibility, combined_matrix,
};
use faro_dom::{Document, Element, Name, Namespace, NodeId, names};
use faro_font::{FontContext, FontRequest};
use faro_gfx::{BlendMode, Layer, Stroke};

use crate::drawing::{Catches, Clip, Drawing, Group, Ink, Item, Mask, Picture, Shape, layer};
use crate::file::{Elsewhere, File, Lender};
use crate::glyphs::ColorGlyphs;
use crate::shapes::{Outline, outline, rect, size as size_of};
use crate::units::{Axis, fraction, length, percent_base};
use crate::view::{Fit, view_box};

/// Elementos que se pueden crear entre todos los `<use>`, patrones y marcadores.
const MAX_ELEMENTS: u32 = 200_000;

/// Elementos anidados, contando los que se copian.
const MAX_DEPTH: usize = 256;

/// Lo que hace falta de fuera para resolver un dibujo.
pub trait Source {
    /// El estilo de un elemento, se dibuje o no.
    fn style(&mut self, node: NodeId) -> Option<Arc<ComputedStyle>>;

    /// El que tendría si colgara de un elemento con el estilo `parent`.
    fn style_under(&mut self, node: NodeId, parent: &Arc<ComputedStyle>) -> Arc<ComputedStyle>;

    /// Las fuentes.
    fn fonts(&self) -> &FontContext;

    /// La fuente que pide un estilo.
    fn font_request(&self, style: &ComputedStyle) -> FontRequest;

    /// La imagen de una dirección tal como está escrita, si ha llegado.
    fn image(&mut self, href: &str) -> Option<Picture>;

    /// Lo que señala un `<use>` cuyo `href` no empieza por `#`. `None` si no hay nada que copiar, o si aún no ha llegado.
    fn elsewhere(&mut self, _user: NodeId, _href: &str) -> Option<Elsewhere> {
        None
    }

    /// El elemento que se copia cuando un `<use>` señala a este: el mismo, salvo que haya otro preparado para hacer sus veces.
    fn stand_in(&self, target: NodeId) -> NodeId {
        target
    }
}

/// Resuelve un `<svg>` que ocupa `size` píxeles de CSS. `None` si el elemento no es un `<svg>`.
pub fn compile(document: &Document, svg: NodeId, size: Size, source: &mut dyn Source) -> Option<Drawing> {
    let element = document.element(svg).filter(|e| e.is_svg(&names::SVG))?;
    let view = view_box(element.attr(&names::VIEW_BOX))
        .map(|view| (view, Fit::parse(element.attr(&names::PRESERVE_ASPECT_RATIO))));
    let scope = Scope {
        viewport: view.map_or(size, |(view, _)| view.size()),
        copied_from: None,
        is_clip: false,
        context: None,
    };
    let mut builder = Builder::new(document, source);
    // La opacidad, la máscara y lo demás del propio `<svg>` son cosa de quien pinta su caja.
    let items = builder.children(svg, &scope);
    Some(Drawing {
        root: Group { node: Some(svg), items, ..Group::default() },
        view,
        size,
        glyphs: ColorGlyphs::default(),
    })
}

/// Lo que cambia según dónde se esté.
#[derive(Clone)]
pub(crate) struct Scope {
    /// Lo que mide el cien por cien.
    pub viewport: Size,
    /// El estilo del padre, si se está copiando con `<use>`.
    pub copied_from: Option<Arc<ComputedStyle>>,
    /// Se está dentro de un `<clipPath>`: solo cuenta la figura.
    pub is_clip: bool,
    /// Los colores de la figura que lleva el marcador que se está dibujando.
    pub context: Option<Arc<Inks>>,
}

/// El ancho y el alto que pide un elemento, si los pide.
type Asked = (Option<f32>, Option<f32>);

/// El relleno y el trazo de una figura.
pub(crate) type Inks = (Option<Ink>, Option<Ink>);

impl Scope {
    /// El de los hijos de un elemento con ese estilo.
    pub fn inside(&self, style: &Arc<ComputedStyle>) -> Scope {
        Scope { copied_from: self.copied_from.as_ref().map(|_| style.clone()), ..self.clone() }
    }
}

pub(crate) struct Builder<'a> {
    pub document: &'a Document,
    pub source: &'a mut dyn Source,
    /// Elementos que todavía se pueden crear.
    pub left: u32,
    /// Lo que se está copiando: si aparece otra vez dentro de sí mismo, no se dibuja.
    open: Vec<NodeId>,
    pub depth: usize,
    /// Los `feImage` en los que se está: cada uno dibuja en su propia superficie.
    pub pictures: u32,
    /// Si se está copiando algo de otro archivo, quien lo copia.
    pub lender: Option<Lender<'a>>,
}

impl<'a> Builder<'a> {
    pub fn new(document: &'a Document, source: &'a mut dyn Source) -> Builder<'a> {
        Builder { document, source, left: MAX_ELEMENTS, open: Vec::new(), depth: 0, pictures: 0, lender: None }
    }

    pub fn style(&mut self, node: NodeId, scope: &Scope) -> Option<Arc<ComputedStyle>> {
        match &scope.copied_from {
            Some(parent) => Some(self.source.style_under(node, parent)),
            None => self.source.style(node),
        }
    }

    /// Hace algo con un elemento al que apunta otro, salvo que ya se esté dentro de él.
    pub fn enter<T>(&mut self, node: NodeId, work: impl FnOnce(&mut Self) -> Option<T>) -> Option<T> {
        if self.open.contains(&node) || self.open.len() >= MAX_DEPTH {
            return None;
        }
        self.open.push(node);
        let out = work(self);
        self.open.pop();
        out
    }

    /// El elemento de SVG al que apunta un `url(#…)`.
    pub fn target(&self, fragment: Option<&str>) -> Option<NodeId> {
        self.document
            .element_by_id(fragment?)
            .filter(|n| self.document.element(*n).is_some_and(|e| *e.namespace() == Namespace::Svg))
    }

    pub fn children(&mut self, node: NodeId, scope: &Scope) -> Vec<Item> {
        let children: Vec<NodeId> = self.document.element_children(node).collect();
        children.into_iter().filter_map(|child| self.item(child, scope)).collect()
    }

    pub fn item(&mut self, node: NodeId, scope: &Scope) -> Option<Item> {
        self.left = self.left.checked_sub(1)?;
        if self.depth >= MAX_DEPTH {
            return None;
        }
        self.depth += 1;
        let item = self.element(node, scope);
        self.depth -= 1;
        item
    }

    fn element(&mut self, node: NodeId, scope: &Scope) -> Option<Item> {
        let document = self.document;
        let element = document.element(node).filter(|e| *e.namespace() == Namespace::Svg)?;
        let name = element.local_name().as_str();
        let is_container = matches!(name, "g" | "a" | "svg" | "switch");
        // En un recorte los grupos no cuentan (CSS Masking 1 §6.1).
        if (is_container && scope.is_clip)
            || !(is_container
                || matches!(name, "path" | "rect" | "circle" | "ellipse" | "line" | "polyline" | "polygon")
                || matches!(name, "text" | "use" | "image"))
        {
            return None;
        }
        let style = self.style(node, scope)?;
        if *style.display() == Display::None {
            return None;
        }
        match name {
            "g" | "a" => {
                let items = self.children(node, &scope.inside(&style));
                self.wrap(node, &style, scope, items, Affine::IDENTITY)
            }
            "switch" => {
                let suits = |n: &NodeId| {
                    let language = document.get_attribute(*n, "systemLanguage");
                    language.is_none_or(|l| l.split(',').any(|l| l.trim().to_ascii_lowercase().starts_with("es")))
                };
                let chosen = document.element_children(node).find(suits)?;
                let items = self.item(chosen, &scope.inside(&style)).into_iter().collect();
                self.wrap(node, &style, scope, items, Affine::IDENTITY)
            }
            "svg" => {
                let place = self.window_place(node, &style, scope, (None, None));
                let window = self.window(element, node, &style, place, scope);
                self.wrap(node, &style, scope, vec![Item::Group(window)], Affine::IDENTITY)
            }
            "use" => {
                let copied = href(element).and_then(|href| match href.strip_prefix('#') {
                    Some(id) => Some(Elsewhere::Here(id.to_owned())),
                    None => self.source.elsewhere(node, href),
                });
                let at = rect(&style, scope.viewport);
                let asked = self.asked_size(node, &style, scope);
                let items = match copied {
                    Some(Elsewhere::Here(id)) => self.target(Some(&id)).and_then(|target| {
                        let target = self.source.stand_in(target);
                        self.enter(target, |b| b.copy(target, asked, &style, scope))
                    }),
                    Some(Elsewhere::File(file, target)) => self.copy_from(&*file, target, asked, &style, scope),
                    None => None,
                };
                let items = items.unwrap_or_default();
                if items.is_empty() && !scope.is_clip {
                    // Aunque no copie nada, está en algún sitio.
                    let to_place = transform_of(&style, Rect::default(), scope.viewport)
                        .then_inner(&Affine::translate(at.x, at.y));
                    let empty = Group { node: Some(node), is_copy: true, transform: to_place, ..Group::default() };
                    return Some(Item::Group(empty));
                }
                let mut item = self.wrap(node, &style, scope, items, Affine::translate(at.x, at.y));
                if let Some(Item::Group(group)) = &mut item {
                    group.is_copy = true;
                }
                item
            }
            "text" => {
                let items = self.text(node, &style, scope);
                self.wrap(node, &style, scope, items, Affine::IDENTITY)
            }
            "image" => {
                let picture = self.source.image(href(element)?)?;
                let own = picture.size();
                let (width, height) = size_of(&style, scope.viewport);
                let ratio = own.width / own.height.max(f32::MIN_POSITIVE);
                let (width, height) = match (width, height) {
                    (Some(w), Some(h)) => (w, h),
                    (Some(w), None) => (w, w / ratio),
                    (None, Some(h)) => (h * ratio, h),
                    (None, None) => (own.width, own.height),
                };
                let at = rect(&style, scope.viewport).origin();
                let area = Rect::new(at.x, at.y, width, height);
                if width <= 0.0 || height <= 0.0 || *style.visibility() != Visibility::Visible {
                    return None;
                }
                let fit = Fit::parse(element.attr(&names::PRESERVE_ASPECT_RATIO));
                self.wrap(node, &style, scope, vec![Item::Image(node, picture, area, fit)], Affine::IDENTITY)
            }
            _ => {
                let outline = outline(element, &style, scope.viewport)?;
                let items = self.shape(node, &style, scope, outline);
                self.wrap(node, &style, scope, items, Affine::IDENTITY)
            }
        }
    }

    /// Lo que copia un `<use>` que pide ese tamaño y tiene el estilo `using`.
    fn copy(&mut self, target: NodeId, asked: Asked, using: &Arc<ComputedStyle>, scope: &Scope) -> Option<Vec<Item>> {
        let inner = Scope { copied_from: Some(using.clone()), ..scope.clone() };
        let element = self.document.element(target)?;
        let is_symbol = element.local_name().as_str() == "symbol";
        if !is_symbol && element.local_name().as_str() != "svg" {
            return Some(self.item(target, &inner).into_iter().collect());
        }
        if scope.is_clip {
            return None;
        }
        self.left = self.left.checked_sub(1)?;
        let style = self.style(target, &inner)?;
        if *style.display() == Display::None {
            return None;
        }
        // El tamaño lo puede poner quien copia.
        let place = self.window_place(target, &style, scope, asked);
        let window = self.window(element, target, &style, place, &inner);
        Some(self.wrap(target, &style, &inner, vec![Item::Group(window)], Affine::IDENTITY).into_iter().collect())
    }

    /// Lo mismo, cuando lo que copia está en otro archivo. De ahí no sale ningún `NodeId`: lo que se devuelve va dentro del `<use>`, que responde por todo.
    fn copy_from(
        &mut self,
        file: &dyn File,
        target: NodeId,
        asked: Asked,
        using: &Arc<ComputedStyle>,
        scope: &Scope,
    ) -> Option<Vec<Item>> {
        let mut found = None;
        file.open(&mut |document, source| {
            let mut inner = Builder::new(document, source);
            inner.take_over(self);
            inner.lender = Some(Lender::new(&mut *self, using.clone()));
            found = inner.enter(target, |b| b.copy(target, asked, using, scope));
            self.left = inner.left;
        });
        // En un grupo, para que nadie tome una figura de allí por una de aquí: sus números pueden coincidir.
        found.map(|items| vec![Item::Group(Group { items, ..Group::default() })])
    }

    /// Lo que dicen `width` y `height`, si dicen algo.
    fn asked_size(&self, node: NodeId, style: &ComputedStyle, scope: &Scope) -> Asked {
        let get = |name: &Name, axis: Axis| {
            length(self.document.attr(node, name), percent_base(axis, scope.viewport), style).map(|v| v.max(0.0))
        };
        (get(&names::WIDTH, Axis::X), get(&names::HEIGHT, Axis::Y))
    }

    /// Dónde va un `<svg>` o un `<symbol>` dentro de otro. Lo que pida quien lo copia va antes que lo suyo.
    ///
    /// Su tamaño es el de los atributos aunque una hoja de estilos diga otro: `svg { width: 100% }` solo va con los de fuera. Es lo que hacen los
    /// navegadores.
    fn window_place(&self, node: NodeId, style: &ComputedStyle, scope: &Scope, asked: Asked) -> Rect {
        let own = self.asked_size(node, style, scope);
        let at = rect(style, scope.viewport);
        Rect::new(
            at.x,
            at.y,
            asked.0.or(own.0).unwrap_or(scope.viewport.width),
            asked.1.or(own.1).unwrap_or(scope.viewport.height),
        )
    }

    /// El contenido de un elemento que establece sus propias coordenadas, puesto en su sitio.
    fn window(
        &mut self,
        element: &Element,
        node: NodeId,
        style: &Arc<ComputedStyle>,
        place: Rect,
        scope: &Scope,
    ) -> Group {
        let view = view_box(element.attr(&names::VIEW_BOX));
        let mut inner = scope.inside(style);
        inner.viewport = view.map_or(place.size(), |view| view.size());
        let to_place = Affine::translate(place.x, place.y);
        let fit = Fit::parse(element.attr(&names::PRESERVE_ASPECT_RATIO));
        let transform = view.map_or(to_place, |view| to_place.then_inner(&fit.transform(view, place.size())));
        let is_empty = place.width <= 0.0 || place.height <= 0.0;
        let clips = *style.overflow_x() != Overflow::Visible;
        let window = transform.invert().filter(|_| clips).map(|back| back.apply_rect(&place));
        let items = if is_empty { Vec::new() } else { self.children(node, &inner) };
        Group { transform, window, items, ..Group::default() }
    }

    /// Pone a unas figuras la transformación y los efectos de su elemento. Si no tiene, y es una sola, la deja como está.
    fn wrap(
        &mut self,
        node: NodeId,
        style: &Arc<ComputedStyle>,
        scope: &Scope,
        mut items: Vec<Item>,
        shift: Affine,
    ) -> Option<Item> {
        if items.is_empty() {
            return None;
        }
        let mut group = Group { node: Some(node), items: Vec::new(), ..Group::default() };
        let clip = style.clip_path();
        let mask = match style.mask_image().iter().next() {
            Some(NoneOr::Value(Image::Url(url))) => self.target(url.local_fragment()).filter(|_| !scope.is_clip),
            _ => None,
        };
        let has_transform = !matches!(
            (style.translate(), style.rotate(), style.scale(), style.transform()),
            (NoneOr::None, NoneOr::None, NoneOr::None, list) if list.iter().next().is_none()
        );
        let has_filter = !scope.is_clip && style.filter().iter().any(|filter| matches!(filter, CssFilter::Url(_)));
        let needs_bounds = has_transform || has_filter || *clip != ClipPath::None || mask.is_some();
        group.items = std::mem::take(&mut items);
        let bounds = if needs_bounds { group.bounds().unwrap_or_default() } else { Rect::default() };
        // Lo que ocupa se mide en las coordenadas del elemento, y el desplazamiento de un `<use>` va por dentro de ellas.
        let bounds = shift.apply_rect(&bounds);
        if has_transform {
            group.transform = transform_of(style, bounds, scope.viewport);
        }
        if !scope.is_clip {
            let blend = BlendMode::from_name(style.mix_blend_mode().as_str()).unwrap_or_default();
            group.layer = layer(*style.opacity(), blend, self.filters(style, bounds, scope));
        }
        if *clip != ClipPath::None {
            group.clip.extend(self.clip(clip, bounds, scope));
        }
        if let Some(mask) = mask {
            group.mask = self.enter(mask, |b| b.mask(mask, bounds, scope)).map(Box::new);
        }
        let is_plain = group.transform == Affine::IDENTITY
            && group.clip.is_empty()
            && group.mask.is_none()
            && group.layer == Layer::default();
        if shift != Affine::IDENTITY {
            let inner = Group { transform: shift, items: std::mem::take(&mut group.items), ..Group::default() };
            group.items.push(Item::Group(inner));
        } else if is_plain && group.items.len() == 1 && matches!(&group.items[0], Item::Shape(s) if s.node == node) {
            return group.items.pop();
        }
        Some(Item::Group(group))
    }

    fn shape(&mut self, node: NodeId, style: &Arc<ComputedStyle>, scope: &Scope, outline: Outline) -> Vec<Item> {
        let bounds = outline.path.bounds().unwrap_or_default();
        let Outline { path, ends } = outline;
        let shape = self.dressed(node, style, scope, path, bounds);
        let order = paint_order(style);
        let mut markers = Vec::new();
        if !scope.is_clip && *style.visibility() == Visibility::Visible {
            let inks = Arc::new((shape.fill.clone(), shape.stroke.as_ref().map(|(_, ink)| ink.clone())));
            markers = self.markers(node, style, scope, &shape.path, &ends, inks);
        }
        let mut items = vec![Item::Shape(shape)];
        if order[0] == PaintLayer::Markers {
            markers.append(&mut items);
            return markers;
        }
        items.append(&mut markers);
        items
    }

    /// Un trazado con el relleno y el trazo de un estilo. `bounds` es a lo que se refieren los degradados.
    pub fn dressed(
        &mut self,
        node: NodeId,
        style: &Arc<ComputedStyle>,
        scope: &Scope,
        path: faro_base::Path,
        bounds: Rect,
    ) -> Shape {
        let is_visible = *style.visibility() == Visibility::Visible;
        let rule = |rule: &FillRuleKeyword| match rule {
            FillRuleKeyword::Nonzero => FillRule::NonZero,
            FillRuleKeyword::Evenodd => FillRule::EvenOdd,
        };
        let mut shape = Shape {
            node,
            path: Arc::new(path),
            rule: rule(if scope.is_clip { style.clip_rule() } else { style.fill_rule() }),
            fill: None,
            stroke: None,
            bounds: None,
            smooth_size: None,
            is_stroke_first: false,
            is_fixed_stroke: *style.vector_effect() == VectorEffect::NonScalingStroke,
            catches: Catches { fill: false, stroke: false },
        };
        if scope.is_clip {
            shape.fill = is_visible.then_some(Ink::Color(faro_base::Color::BLACK));
            shape.catches.fill = is_visible;
            return shape;
        }
        let order = paint_order(style);
        let place = |wanted| order.iter().position(|l| *l == wanted);
        shape.is_stroke_first = place(PaintLayer::Stroke) < place(PaintLayer::Fill);
        if is_visible {
            shape.fill = self.ink(style.fill(), *style.fill_opacity(), style, bounds, scope);
            let stroke = stroke(style, scope.viewport, self.length_factor(node, &shape));
            if stroke.width > 0.0 {
                shape.stroke =
                    self.ink(style.stroke(), *style.stroke_opacity(), style, bounds, scope).map(|i| (stroke, i));
            }
        }
        shape.catches = catches(*style.pointer_events(), is_visible, shape.fill.is_some(), shape.stroke.is_some());
        shape
    }

    /// Cuánto mide de verdad el trazado por cada unidad de lo que dice `pathLength`.
    fn length_factor(&self, node: NodeId, shape: &Shape) -> f32 {
        let wanted = self.document.get_attribute(node, "pathLength").and_then(|v| v.trim().parse::<f32>().ok());
        let Some(wanted) = wanted.filter(|w| *w > 0.0) else { return 1.0 };
        let mut total = 0.0;
        shape.path.walk(0.05, |a, b| total += (b - a).length());
        total / wanted
    }

    /// El recorte de un elemento.
    pub fn clip(&mut self, clip: &ClipPath, bounds: Rect, scope: &Scope) -> Option<Clip> {
        match clip {
            ClipPath::None => None,
            ClipPath::Url(url) => {
                let node = self.target(url.local_fragment())?;
                let is_clip = self.document.element(node)?.local_name().as_str() == "clipPath";
                // Uno que se recorta a sí mismo es un error, y no se dibuja nada.
                let empty = || Clip::Cover(Box::default());
                is_clip.then(|| self.enter(node, |b| b.clip_element(node, bounds, scope)).unwrap_or_else(empty))
            }
            ClipPath::Shape(shape, reference) => {
                let area = match reference {
                    GeometryBox::ViewBox => Rect::new(0.0, 0.0, scope.viewport.width, scope.viewport.height),
                    _ => bounds,
                };
                Some(match shape {
                    Some(shape) => {
                        let (path, rule) = shape.to_path(area);
                        Clip::Path(path, rule)
                    }
                    None => Clip::Path(faro_base::Path::rect(area), FillRule::NonZero),
                })
            }
        }
    }

    fn clip_element(&mut self, node: NodeId, bounds: Rect, scope: &Scope) -> Option<Clip> {
        let element = self.document.element(node)?;
        let style = self.source.style(node)?;
        let inner = Scope { is_clip: true, copied_from: None, context: None, viewport: scope.viewport };
        let items = self.children(node, &inner);
        let mut group = Group { items, transform: transform_of(&style, bounds, scope.viewport), ..Group::default() };
        if element.attr(&names::CLIP_PATH_UNITS) == Some("objectBoundingBox") {
            group.transform = group.transform.then_inner(&to_box(bounds));
        }
        if *style.clip_path() != ClipPath::None {
            group.clip.extend(self.clip(style.clip_path(), bounds, scope));
        }
        Some(match single_path(&group) {
            Some((path, rule)) => Clip::Path(path, rule),
            None => Clip::Cover(Box::new(group)),
        })
    }

    pub fn mask(&mut self, node: NodeId, bounds: Rect, scope: &Scope) -> Option<Mask> {
        let element = self.document.element(node).filter(|e| e.local_name().as_str() == "mask")?;
        let style = self.source.style(node)?;
        let is_box = element.attr(&names::MASK_UNITS) != Some("userSpaceOnUse");
        let area = region(element, &style, is_box, bounds, scope.viewport, [-0.1, -0.1, 1.2, 1.2]);
        let inner = Scope { copied_from: None, context: None, ..scope.clone() };
        let mut content = Group { items: self.children(node, &inner), ..Group::default() };
        if element.attr(&names::MASK_CONTENT_UNITS) == Some("objectBoundingBox") {
            content.transform = to_box(bounds);
        }
        Some(Mask { content, area, is_luminance: *style.mask_type() == MaskType::Luminance })
    }
}

/// La dirección de `href`, o la del antiguo `xlink:href`.
pub(crate) fn href(element: &Element) -> Option<&str> {
    element.attr(&names::HREF).or_else(|| element.attr_ns(&Namespace::XLink, "href")).map(str::trim)
}

/// Lleva el cuadrado de lado uno a un rectángulo.
pub(crate) fn to_box(r: Rect) -> Affine {
    Affine::new(r.width, 0.0, 0.0, r.height, r.x, r.y)
}

/// El rectángulo de `x`, `y`, `width` y `height`, en proporción a la figura o en unidades del usuario.
pub(crate) fn region(
    element: &Element,
    style: &ComputedStyle,
    is_box: bool,
    bounds: Rect,
    viewport: Size,
    default: [f32; 4],
) -> Rect {
    let get = |i: usize| {
        let (name, axis) =
            [(names::X, Axis::X), (names::Y, Axis::Y), (names::WIDTH, Axis::X), (names::HEIGHT, Axis::Y)][i].clone();
        let base = percent_base(axis, viewport);
        let text = element.attr(&name);
        if is_box {
            fraction(text).unwrap_or(default[i])
        } else {
            length(text, base, style).unwrap_or(default[i] * base)
        }
    };
    let r = Rect::new(get(0), get(1), get(2).max(0.0), get(3).max(0.0));
    if is_box { to_box(bounds).apply_rect(&r) } else { r }
}

/// La figura de un recorte que solo tiene una y sin nada raro.
fn single_path(group: &Group) -> Option<(faro_base::Path, FillRule)> {
    if !group.clip.is_empty() || group.mask.is_some() || group.window.is_some() {
        return None;
    }
    let (path, rule) = match &group.items[..] {
        [] => (faro_base::Path::new(), FillRule::NonZero),
        [Item::Shape(shape)] if shape.fill.is_some() => ((*shape.path).clone(), shape.rule),
        [Item::Group(inner)] => single_path(inner)?,
        _ => return None,
    };
    Some((path.transform(&group.transform), rule))
}

pub(crate) fn transform_of(style: &ComputedStyle, bounds: Rect, viewport: Size) -> Affine {
    let reference = match style.transform_box() {
        TransformBox::ViewBox => Rect::new(0.0, 0.0, viewport.width, viewport.height),
        _ => bounds,
    };
    let m = combined_matrix(style.translate(), style.rotate(), style.scale(), style.transform(), reference.size());
    let origin = style.transform_origin();
    let at =
        Point::new(reference.x + origin.x.resolve(reference.width), reference.y + origin.y.resolve(reference.height));
    Affine::translate(at.x, at.y).then_inner(&m.to_affine()).then_inner(&Affine::translate(-at.x, -at.y))
}

fn paint_order(style: &ComputedStyle) -> [PaintLayer; 3] {
    match style.paint_order() {
        NormalOr::Normal => PaintOrder::NORMAL.0,
        NormalOr::Value(order) => order.0,
    }
}

pub(crate) fn stroke(style: &ComputedStyle, viewport: Size, factor: f32) -> Stroke {
    let base = percent_base(Axis::Both, viewport);
    Stroke {
        width: style.stroke_width().resolve(base),
        cap: match style.stroke_linecap() {
            LineCap::Butt => faro_gfx::LineCap::Butt,
            LineCap::Round => faro_gfx::LineCap::Round,
            LineCap::Square => faro_gfx::LineCap::Square,
        },
        join: match style.stroke_linejoin() {
            LineJoin::Miter => faro_gfx::LineJoin::Miter,
            LineJoin::Round => faro_gfx::LineJoin::Round,
            LineJoin::Bevel => faro_gfx::LineJoin::Bevel,
        },
        miter_limit: *style.stroke_miterlimit(),
        dash: style.stroke_dasharray().0.iter().map(|v| v.resolve(base) * factor).collect(),
        dash_offset: style.stroke_dashoffset().resolve(base) * factor,
    }
}

/// Qué nota el ratón según `pointer-events` (SVG 2 §15.6).
fn catches(events: PointerEvents, is_visible: bool, has_fill: bool, has_stroke: bool) -> Catches {
    use PointerEvents as P;
    let (fill, stroke) = match events {
        P::None => (false, false),
        P::Auto | P::VisiblePainted => (is_visible && has_fill, is_visible && has_stroke),
        P::VisibleFill => (is_visible, false),
        P::VisibleStroke => (false, is_visible),
        P::Visible => (is_visible, is_visible),
        P::Painted => (has_fill, has_stroke),
        P::Fill => (true, false),
        P::Stroke => (false, true),
        P::All | P::BoundingBox => (true, true),
    };
    Catches { fill, stroke }
}
