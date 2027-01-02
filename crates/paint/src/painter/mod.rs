//! Recorre el árbol de cajas en el orden en que se pinta y escribe la lista de dibujo.

mod asked;
mod backgrounds;
mod borders;
mod boxes;
pub(crate) mod controls;
mod decorations;
pub(crate) mod effects;
mod gradients;
mod lines;
pub(crate) mod media;
mod moving;
mod outlines;
mod replaced;
mod sight;
mod solid;
mod tables;
mod text;

use faro_base::hash::HashMap;
use std::cell::RefCell;
use std::rc::Rc;

use faro_base::{Affine, Color, Lu, Point, Rect, Sides, Size};
use faro_css::ComputedStyle;
use faro_css::values::{BackfaceVisibility, ClipMarginBox, Contain, Matrix4, Overflow, Visibility};
use faro_dom::{Document, NodeId, names};
use faro_font::FontContext;
use faro_gfx::{BlendMode, Layer, Projection};
use faro_layout::{
    BoxId, BoxKind, Broods, LayerId, LayoutTree, Phases, ScrollOffsets, Span, StackingTree, paint_order_children,
};

pub use sight::Overview;
use sight::Sight;

use crate::builder::Builder;
use crate::list::{ClipId, DisplayList, Draw, FAR, Group, Paint, Radii, Shape, SpaceId};
use crate::sheet::{Sheet, from_pixel, pixel};
use crate::source::PaintSource;

/// Todo lo que hace falta para pintar una página.
#[derive(Clone, Copy)]
pub struct Scene<'a> {
    /// El documento.
    pub document: &'a Document,
    /// Sus cajas.
    pub tree: &'a LayoutTree,
    /// Qué va encima de qué.
    pub stacking: &'a StackingTree,
    /// Lo que se ha desplazado cada caja con barra.
    pub scroll: &'a ScrollOffsets,
    /// Imágenes, controles y selección.
    pub source: &'a dyn PaintSource,
    /// Las fuentes, para las marcas de énfasis.
    pub fonts: &'a FontContext,
    /// Píxeles de la pantalla por píxel de CSS. Los bordes de las cajas caen siempre en píxeles enteros de la pantalla.
    pub scale: f32,
    /// Donde la página no pinta nada no se pone blanco: queda transparente.
    pub is_transparent: bool,
    /// La parte de la página que se va a enseñar. Lo que quede fuera puede faltar en la lista. `None` si hace falta entera.
    pub visible: Option<Rect>,
    /// Lo que se sabe de las cajas desde la última vez que se maquetó. Si no se da, se averigua.
    pub overview: Option<&'a Overview>,
}

/// Escribe la lista de dibujo de una página, en píxeles de CSS y con el origen en la esquina de la ventana.
///
/// Es lo que se ve por un [`Roll`](crate::Roll) sin nada de más.
pub fn paint(scene: &Scene<'_>) -> DisplayList {
    write(scene, Size::default(), &[]).into_list()
}

/// Escribe una página de forma que cada caja con barra se pueda desplazar `margin` por cada lado sin que falte nada.
pub(crate) fn write(scene: &Scene<'_>, margin: Size, asked: &[NodeId]) -> Sheet {
    let own = if scene.visible.is_some() && scene.overview.is_none() {
        Overview::new(scene.tree)
    } else {
        Overview::default()
    };
    let overview = scene.overview.unwrap_or(&own);
    let mut painter = Painter {
        scene: *scene,
        tree: scene.tree,
        out: Builder::for_view(scene.visible, margin, scene.scale),
        places: HashMap::default(),
        planes: vec![Plane { base: SpaceId::default(), since: Matrix4::IDENTITY, is_upright: true, is_deep: false }],
        bars: HashMap::default(),
        contents: HashMap::default(),
        pegs: HashMap::default(),
        moves: HashMap::default(),
        blends: blending_contexts(scene),
        canvas: None,
        is_page_grouped: false,
        only_text: false,
        strips: HashMap::default(),
        solids: Vec::new(),
        sight: scene.visible.map(|_| Sight { overview, filtered: 0 }),
    };
    painter.out.set_hour(scene.source.hour());
    painter.add_window();
    painter.page_background();
    painter.layer(scene.stacking.root());
    if painter.is_page_grouped {
        painter.out.end();
    }
    painter.gather_asked(asked);
    painter.out.sheet()
}

/// Dónde se pinta una caja.
#[derive(Clone, Copy, Debug)]
struct Place {
    /// En qué coordenadas.
    space: SpaceId,
    /// La esquina de su caja de borde. En una caja en línea, la de la caja que contiene sus líneas. Lo que se ha desplazado cada caja con barra lo ponen
    /// las coordenadas.
    at: Point<Lu>,
    /// Lo que la recorta.
    clip: ClipId,
    /// La columna en la que está, si las hay.
    column: Option<Column>,
}

/// Una columna de un reparto en varias, en las coordenadas en que se pinta. Lo que contiene está colocado como si la columna fuera infinita: aquí
/// solo se ve lo que hay entre `top` y `cut`.
#[derive(Clone, Copy, Debug)]
struct Column {
    top: Lu,
    cut: Lu,
    /// Dónde acaba la columna. Una caja que sigue en la siguiente se alarga hasta aquí.
    end: Lu,
    /// El recorte de la caja con el de la columna. Solo hace falta para lo que tiene fondo: las líneas van enteras en una u otra.
    clip: ClipId,
}

/// El plano en el que están unas coordenadas.
#[derive(Clone, Copy)]
struct Plane {
    /// Las de fuera, desde las que se ven. En un contexto 3D, las de antes de que empiece.
    base: SpaceId,
    /// Lo que hay desde esas, con la profundidad.
    since: Matrix4,
    /// Entre ellas y la ventana no hay más que desplazamientos.
    is_upright: bool,
    /// Está a su profundidad en un contexto 3D. Si no, aplastado en lo que lo contiene.
    is_deep: bool,
}

/// Los sitios de algo: casi siempre uno solo, y entonces no hace falta reservar nada.
type Sites = std::iter::Chain<std::option::IntoIter<Place>, std::vec::IntoIter<Place>>;

fn one(place: Place) -> Sites {
    Some(place).into_iter().chain(Vec::new())
}

struct Painter<'a> {
    scene: Scene<'a>,
    tree: &'a LayoutTree,
    out: Builder,
    /// Dónde se pinta cada caja por la que ya se ha preguntado: las que crean capa y sus contenedores.
    places: HashMap<BoxId, Rc<[Place]>>,
    /// Uno por cada una de las coordenadas de la lista.
    planes: Vec<Plane>,
    /// Lo que se sabe de cada caja que se puede desplazar.
    bars: HashMap<BoxId, moving::Bar>,
    /// Las coordenadas de lo que lleva dentro cada una, según en cuáles esté ella.
    contents: HashMap<(SpaceId, BoxId), SpaceId>,
    /// El puesto de cada caja `sticky` que se mueve. `None` en las que no.
    pegs: HashMap<BoxId, Option<u32>>,
    /// El puesto de cada caja que se mueve sola. Si está en varias columnas, el del primer sitio.
    moves: HashMap<BoxId, u32>,
    /// Las capas dentro de las que algo se mezcla con lo de debajo: tienen que estar aisladas.
    blends: Vec<LayerId>,
    /// La caja cuyo fondo se ha pintado en toda la ventana.
    canvas: Option<BoxId>,
    /// La página va en un grupo, porque algo se mezcla con ella.
    is_page_grouped: bool,
    /// Se está dibujando la máscara de `background-clip: text`: solo cuentan las letras.
    only_text: bool,
    /// Las cajas en línea partidas en varias líneas de las que ya se sabe cuánto ocupan sus trozos.
    strips: HashMap<BoxId, lines::Strip>,
    /// Los contextos 3D que se están pintando, unos dentro de otros.
    solids: Vec<solid::Solid>,
    /// Qué se va a ver.
    sight: Option<Sight<'a>>,
}

impl<'a> Painter<'a> {
    fn style(&self, id: BoxId) -> &'a ComputedStyle {
        let tree = self.tree;
        &tree[id].style
    }

    fn is_visible(&self, id: BoxId) -> bool {
        *self.style(id).visibility() == Visibility::Visible
    }

    /// Lleva los bordes de un rectángulo a píxeles enteros de la pantalla. Dos cajas que se tocan se siguen tocando.
    fn snap(&self, rect: Rect<Lu>) -> Rect {
        let scale = self.scene.scale;
        if scale == 1.0 {
            // En coma fija, que es exacto: en coma flotante, una mitad lejos del origen puede caer a cualquier lado.
            let [l, t, r, b] = [rect.x, rect.y, rect.right(), rect.bottom()].map(|v| v.round() as f32);
            return Rect::from_edges(l, t, r, b);
        }
        let edge = |v: Lu| (pixel(v, scale) / f64::from(scale)) as f32;
        Rect::from_edges(edge(rect.x), edge(rect.y), edge(rect.right()), edge(rect.bottom()))
    }

    // ------------------------------------------------------------------------------------------ dónde está cada cosa

    /// Los sitios en los que se pinta una caja: casi siempre uno, y varios si está repartida en columnas. Ninguno si está de espaldas.
    fn places(&mut self, id: BoxId) -> Rc<[Place]> {
        if let Some(found) = self.places.get(&id) {
            return found.clone();
        }
        let found: Rc<[Place]> = match self.tree.step(id) {
            None => {
                let (space, clip) = (SpaceId::default(), ClipId::default());
                Rc::new([Place { space, at: Point::default(), clip, column: None }])
            }
            Some(container) => {
                let around = self.places(container);
                let shift = self.tree.position_in(id, container);
                let is_fixed = self.tree.is_fixed_to_viewport(id);
                let inside = |painter: &mut Self, outer: &Place| {
                    if is_fixed { *outer } else { painter.inside(container, outer) }
                };
                if let [outer] = &*around
                    && self.tree[container].columns.is_none()
                {
                    // Lo de casi siempre, sin listas por el camino.
                    let inner = inside(self, outer);
                    match self.put(id, container, outer, inner, shift) {
                        Some(place) => Rc::new([place]),
                        None => Rc::new([]),
                    }
                } else {
                    let (mut found, mut columns) = (Vec::new(), Vec::new());
                    for outer in around.iter() {
                        let inner = inside(self, outer);
                        self.in_columns(container, &inner, id, &mut columns);
                        found.extend(columns.drain(..).filter_map(|at| self.put(id, container, outer, at, shift)));
                    }
                    found.into()
                }
            }
        };
        self.places.insert(id, found.clone());
        found
    }

    /// Pone una caja dentro de su contenedor, que está en `outer`. `place` es el sitio de lo que contiene, y `shift`, dónde la ha puesto la maquetación.
    /// `None` si no se ve de ninguna manera.
    fn put(&mut self, id: BoxId, container: BoxId, outer: &Place, mut place: Place, shift: Point<Lu>) -> Option<Place> {
        place.at = place.at + shift;
        self.stick(id, container, &mut place);
        self.moor(id, container, &mut place);
        let mut place = self.enter(id, container, outer, place)?;
        if let Some(clip) = self.tree.clip_rect(id) {
            self.clip_to(&mut place, clip);
        }
        Some(place)
    }

    /// Lo que contiene una caja: se desplaza con su barra, si la tiene, y lo recorta ella.
    fn inside(&mut self, id: BoxId, place: &Place) -> Place {
        let b = &self.tree[id];
        let mut inner = *place;
        if b.clips() && id != self.tree.root() {
            inner.clip = self.content_clip(id, place);
            if let Some(column) = &mut inner.column {
                column.clip = self.column_clip(place.space, inner.clip, column.top, column.end, column.cut);
            }
        }
        if b.can_scroll() {
            self.scrolled(id, place, &mut inner);
        }
        inner
    }

    /// Recorta un sitio a un rectángulo de la caja que está en él.
    fn clip_to(&mut self, place: &mut Place, rect: Rect<Lu>) {
        let rect = self.snap(rect.translate(place.at));
        place.clip = self.out.clip(place.clip, place.space, Shape::Rect(rect));
        if let Some(column) = &mut place.column {
            column.clip = self.column_clip(place.space, place.clip, column.top, column.end, column.cut);
        }
    }

    /// El recorte de `overflow`: la caja de relleno, con las esquinas redondeadas por dentro del borde.
    fn content_clip(&mut self, id: BoxId, place: &Place) -> ClipId {
        let tree = self.tree;
        let b = &tree[id];
        let style = &*b.style;
        let contains = style.contain().contains(Contain::PAINT);
        let [clips_x, clips_y] = b.overflow.map(|o| contains || o != Overflow::Visible);
        let outer = b.decorated_box().translate(place.at);
        let mut area = outer.inset(b.border);
        let is_rounded = clips_x && clips_y;
        let margin = style.overflow_clip_margin();
        let grows = !b.is_scroll_container() && margin.length.0 > 0.0;
        if !b.is_scroll_container() {
            area = match margin.reference {
                ClipMarginBox::BorderBox => outer,
                ClipMarginBox::PaddingBox => area,
                ClipMarginBox::ContentBox => area.inset(b.padding),
            }
            .outset(Sides::all(Lu::from_f32(margin.length.0)));
        }
        let snapped = self.snap(self.stretched(area, place));
        if is_rounded && !grows {
            let radii = inner_radii(tree.corner_radii(id), b.border.map(Lu::to_f32));
            let clip = self.out.clip(place.clip, place.space, Shape::rounded(snapped, radii));
            let view = b.view_box();
            if view == b.padding_box() {
                return clip;
            }
            // En un campo, las letras no llegan al relleno.
            return self.out.clip(clip, place.space, Shape::Rect(self.snap(view.translate(place.at))));
        }
        let (x, width) = if clips_x { (snapped.x, snapped.width) } else { (-FAR, 2.0 * FAR) };
        let (y, height) = if clips_y { (snapped.y, snapped.height) } else { (-FAR, 2.0 * FAR) };
        self.out.clip(place.clip, place.space, Shape::Rect(Rect::new(x, y, width, height)))
    }

    /// El recorte de una columna. La primera no tiene tope por arriba ni la última por abajo: ahí se puede salir algo.
    fn column_clip(&mut self, space: SpaceId, clip: ClipId, top: Lu, end: Lu, cut: Lu) -> ClipId {
        let top = if top == Lu::MIN { -FAR } else { top.to_f32() };
        let bottom = if cut == Lu::MAX { FAR } else { end.to_f32() };
        let edge = |v: f32| (v * self.scene.scale).round() / self.scene.scale;
        let rect = Rect::from_edges(-FAR, edge(top), FAR, edge(bottom));
        self.out.clip(clip, space, Shape::Rect(rect))
    }

    /// Reparte lo que hay dentro de una caja con columnas: un sitio por columna. Si `child` no va en columnas, o no las hay, es el mismo.
    fn in_columns(&mut self, container: BoxId, inner: &Place, child: BoxId, out: &mut Vec<Place>) {
        let tree = self.tree;
        let Some(columns) = tree[container].columns.as_deref().filter(|_| tree.flows_in_columns(child, container))
        else {
            out.push(*inner);
            return;
        };
        let last = columns.slices.len().saturating_sub(1);
        // Entre qué alturas está la hija. Con miles de columnas y miles de hijas no se puede preparar cada columna para cada una.
        let mut here = 0..columns.slices.len();
        if !tree[child].is_fragmented() && last > 0 {
            let area = tree[child].extent.union(&tree[child].border_box()).translate(tree[child].rect.origin());
            here.start = columns.slices.partition_point(|s| s.flow.bottom() < area.y).min(last);
            here.end = columns.slices.partition_point(|s| s.flow.y <= area.bottom()).max(here.start + 1);
        }
        for (i, slice) in columns.slices.iter().enumerate().take(here.end).skip(here.start) {
            let at = inner.at + slice.shift;
            let (mut top, mut cut) = (slice.flow.y + at.y, slice.flow.bottom() + at.y);
            let mut end = slice.flow.y + slice.height + at.y;
            if i == 0 {
                top = Lu::MIN;
            }
            if i == last {
                cut = Lu::MAX;
            }
            if let Some(outer) = &inner.column {
                top = top.max(outer.top);
                if outer.cut < cut {
                    (cut, end) = (outer.cut, outer.end);
                }
            }
            let clip = self.column_clip(inner.space, inner.clip, top, end, cut);
            out.push(Place { at, column: Some(Column { top, cut, end, clip }), ..*inner });
        }
    }

    /// Un rectángulo que sigue en la columna siguiente llega hasta el final de la suya.
    fn stretched(&self, rect: Rect<Lu>, place: &Place) -> Rect<Lu> {
        match &place.column {
            Some(column) if rect.y < column.cut && rect.bottom() > column.cut => {
                // Lo que sobra queda por debajo del recorte: así no se ve su borde de abajo.
                Rect { height: rect.height + (column.end - column.cut).non_negative(), ..rect }
            }
            _ => rect,
        }
    }

    /// Verdadero si algo de esas alturas se ve en la columna de un sitio.
    fn is_in_column(&self, rect: Rect<Lu>, place: &Place) -> bool {
        place.column.as_ref().is_none_or(|column| {
            let is_empty = rect.height == Lu::ZERO;
            rect.y < column.cut && (rect.bottom() > column.top || (is_empty && rect.y >= column.top))
        })
    }

    /// Los sitios de una hija que va en la misma capa que su madre.
    fn child_places(&mut self, parent: BoxId, at: &Place, child: BoxId) -> Sites {
        let tree = self.tree;
        let shift = if tree[child].is_fragmented() { Point::default() } else { tree[child].rect.origin() };
        if tree[parent].is_fragmented() {
            return one(Place { at: at.at + shift, ..*at });
        }
        let inner = self.inside(parent, at);
        let Some(columns) = &tree[parent].columns else {
            return one(Place { at: inner.at + shift, ..inner });
        };
        let mut out = Vec::new();
        self.in_columns(parent, &inner, child, &mut out);
        out.iter_mut().for_each(|place| place.at = place.at + shift);
        if columns.slices.len() > 1 && !tree[child].is_fragmented() && tree.flows_in_columns(child, parent) {
            let extent = tree[child].extent.union(&tree[child].border_box());
            out.retain(|place| self.is_in_column(extent.translate(place.at), place));
        }
        None.into_iter().chain(out)
    }

    /// Entra en las coordenadas propias de una caja, si tiene alguna transformación. `outer` es el sitio de su contenedor.
    fn enter(&mut self, id: BoxId, container: BoxId, outer: &Place, place: Place) -> Option<Place> {
        let tree = self.tree;
        let own = tree.transform(id);
        let is_hideable = *self.style(id).backface_visibility() == BackfaceVisibility::Hidden;
        let has_depth = self.has_depth(id);
        if !has_depth && !is_hideable {
            return Some(place);
        }
        if own.is_some()
            && let Some(motion) = self.scene.source.motion(id).filter(|motion| motion.turns())
        {
            if let Some(moved) = self.move_alone(id, motion, &place) {
                return Some(moved);
            }
            self.out.refuse(id);
        }
        // En un contexto 3D cada caja se pone respecto a donde empieza, y no a la que la contiene.
        let (is_deep, joins) = (tree.keeps_depth(container), self.shares_depth(container));
        let around = self.plane(place.space);
        let mut step = Matrix4::IDENTITY;
        let mut inner = place;
        if let Some(own) = &own {
            // Lo que se mueve en píxeles enteros se saca de la transformación. La fracción que queda solo se conserva si no se va a deformar.
            let ([x, y], rest) = self.corner(place.at);
            step = Matrix4::translate(x, y, 0.0).then_inner(own);
            inner.at = if own.is_translation() { rest } else { Point::default() };
        }
        if let Some(perspective) = tree.perspective(container).filter(|_| has_depth) {
            let base = translation(outer.at).then_inner(&perspective).then_inner(&translation(-outer.at));
            step = base.then_inner(&step);
        }
        let (base, since) = if joins { (around.base, around.since.then_inner(&step)) } else { (place.space, step) };
        if is_hideable && is_facing_away(&since) {
            return None;
        }
        if own.is_none() {
            if has_depth {
                // Ella se ve igual, pero lo que lleva y se acerca o se aleja, no.
                inner.space = self.out.space_in(place.space, Affine::IDENTITY);
                self.planes.push(Plane { base, since, is_upright: around.is_upright, is_deep });
            }
            return Some(inner);
        }
        if let Some(column) = &mut inner.column {
            // Dentro de una transformación no se corta por columnas.
            inner.clip = column.clip;
            inner.column = None;
        }
        let size = tree[id].border_box().to_f32().size();
        inner.space = match seen_flat(&since, size) {
            // De canto, o encogida hasta desaparecer, no se ve.
            View::Flat(flat) if (self.out.to_page(base).determinant() * flat.determinant()).abs().max(0.0) > 1e-9 => {
                self.out.space_in(base, flat)
            }
            View::Tilted(projection) => self.out.tilted(base, projection, size, inner.clip),
            // Lo que lleva puede estar en otro plano: un cubo de lado sigue siendo un cubo.
            _ if tree.keeps_depth(id) => self.out.space_in(base, Affine::scale(0.0, 0.0)),
            _ => return None,
        };
        self.planes.push(Plane { base, since, is_upright: false, is_deep });
        Some(inner)
    }

    /// El píxel de la pantalla más cercano a una esquina, en píxeles de CSS, y lo que le falta para llegar a ella.
    fn corner(&self, at: Point<Lu>) -> ([f64; 2], Point<Lu>) {
        let scale = self.scene.scale;
        let [x, y] = [at.x, at.y].map(|v| pixel(v, scale));
        let whole = Point::new(from_pixel(x, scale), from_pixel(y, scale));
        ([x, y].map(|v| v / f64::from(scale)), at - whole)
    }

    /// Lo transformado que contiene una caja comparte con lo que la rodea un espacio que ya ha empezado: el suyo, si está transformada, o el de alguna de
    /// fuera. Si solo lo empieza ella, sin transformarse, es como si no lo compartiera: se cuenta desde donde está ella.
    fn shares_depth(&self, container: BoxId) -> bool {
        let mut at = Some(container);
        while let Some(id) = at.filter(|id| self.tree.keeps_depth(*id)) {
            if self.has_depth(id) {
                return true;
            }
            at = self.tree.step(id);
        }
        false
    }

    /// Una caja tiene coordenadas propias: está transformada, o lo que lleva se ve con la perspectiva de quien la contiene.
    fn has_depth(&self, id: BoxId) -> bool {
        let tree = self.tree;
        let sees_perspective = || tree.step(id).is_some_and(|around| tree.perspective(around).is_some());
        tree[id].is_transformed() || (tree.keeps_depth(id) && sees_perspective())
    }

    fn plane(&self, space: SpaceId) -> Plane {
        self.planes[space.index().min(self.planes.len() - 1)]
    }

    // ------------------------------------------------------------------------------------------ la página

    /// Lo que se ve donde nadie pinta nada, y encima el fondo de `<html>`, que llena toda la ventana. Si no tiene, vale el de `<body>` (CSS
    /// Backgrounds 3 §2.11).
    fn page_background(&mut self) {
        let (tree, document) = (self.tree, self.scene.document);
        let view = tree[tree.root()].border_box().to_f32();
        let page = Place { space: SpaceId::default(), at: Point::default(), clip: ClipId::default(), column: None };
        let html = document.document_element(document.root()).and_then(|html| Some((html, tree.box_of(html)?)));
        let is_dark =
            html.is_some_and(|(_, id)| self.style(id).color_scheme().is_dark(self.scene.source.prefers_dark()));
        let base = if is_dark { Color::from_hex(0x121212) } else { Color::WHITE };
        if !self.scene.is_transparent {
            self.fill(&page, Shape::Rect(view), base);
        }
        let Some((html, root)) = html else { return };
        // Lo que se mezcla con la página ve su fondo, pero no el blanco que hay detrás.
        self.is_page_grouped = self.scene.stacking.layer_at(root).is_some_and(|layer| self.blends.contains(&layer));
        if self.is_page_grouped {
            self.out.begin(page.space, page.clip, Group::default());
        }
        let has_background = |id: BoxId| {
            let style = self.style(id);
            !style.background_color().to_srgb(*style.color()).is_transparent()
                || style.background_image().iter().any(|image| !image.is_keyword())
        };
        let mut from = root;
        if !has_background(root) && document.is_html(html, &names::HTML) {
            let body = document.children(html).find(|child| document.is_html(*child, &names::BODY));
            match body.and_then(|body| tree.box_of(body)) {
                Some(body) if has_background(body) => from = body,
                _ => return,
            }
        }
        self.canvas = Some(from);
        if !self.is_visible(from) {
            return;
        }
        let Some(place) = self.places(root).first().copied() else { return };
        let b = &tree[root];
        // El fondo se coloca respecto a `<html>` aunque sea el de `<body>`.
        let origin = boxes::Frame {
            rect: self.snap(b.border_box().translate(place.at)),
            radii: crate::list::SQUARE,
            border: b.border.map(Lu::to_f32),
            padding: b.padding.map(Lu::to_f32),
        };
        self.canvas_background(self.style(from), &origin, &page);
    }

    // ------------------------------------------------------------------------------------------ capas

    /// Una capa con todo lo que lleva dentro. Los pasos están en [`Layer`](faro_layout::Layer).
    fn layer(&mut self, id: LayerId) {
        let stacking = self.scene.stacking;
        let layer = stacking.layer(id);
        let root = layer.root;
        let places = self.places(root);
        if places.is_empty() {
            return;
        }
        let begins_solid = self.begin_solid(root, &places[0]);
        let groups = self.begin_effects(id, root, &places);
        if let Some(sight) = &mut self.sight {
            sight.filtered += u32::from(groups.is_filtered);
        }
        let is_box = !self.tree[root].is_fragmented();
        if is_box {
            for place in places.iter() {
                self.decorations(root, place);
            }
        }
        for below in &layer.below {
            self.layer(*below);
        }
        let mut parts = Vec::new();
        for part in &layer.parts {
            let places = self.places(*part);
            let seen = places.iter().filter(|place| !self.is_branch_out_of_sight(*part, place));
            parts.extend(seen.map(|place| (*part, *place)));
        }
        if !parts.is_empty() {
            self.contents(root, &parts);
        }
        if is_box {
            for place in places.iter() {
                self.outline(root, place);
            }
        }
        for above in &layer.above {
            self.layer(*above);
        }
        if let Some(sight) = &mut self.sight {
            sight.filtered -= u32::from(groups.is_filtered);
        }
        self.end_effects(groups, root, &places);
        if begins_solid {
            self.end_solid();
        }
    }

    /// Lo que contiene una caja que se pinta entera, sin sus capas: los fondos de todos los bloques, los flotantes y después las líneas.
    fn contents(&mut self, root: BoxId, parts: &[(BoxId, Place)]) {
        let (stacking, tree) = (self.scene.stacking, self.tree);
        let mut phases: Vec<Phases<Place>> = Vec::with_capacity(parts.len());
        let mut broods = Broods::new(self.asks());
        for (part, place) in parts {
            // Lo que se mira de casi todas las cajas es lo mismo.
            let known = std::cell::Cell::new((place.space, self.heights_in_sight(place.space)));
            let painter = RefCell::new(&mut *self);
            // Lo que se ve de una caja en la columna en la que está o, si no hay columnas, en la ventana.
            let span = |id: BoxId, at: &Place| {
                if tree[id].is_fragmented() || tree[id].columns.is_some() {
                    return None;
                }
                let inner = if tree[id].can_scroll() { painter.borrow_mut().inside(id, at) } else { *at };
                let ((top, bottom), asks) = match &at.column {
                    Some(column) => ((column.top, column.cut), false),
                    None => {
                        if known.get().0 != inner.space {
                            known.set((inner.space, painter.borrow().heights_in_sight(inner.space)));
                        }
                        (known.get().1?, true)
                    }
                };
                Some(Span { top: top - inner.at.y, bottom: bottom - inner.at.y, asks })
            };
            let child = |parent: BoxId, at: &Place, child: BoxId| painter.borrow_mut().child_places(parent, at, child);
            phases.push(stacking.phases(tree, *part, *place, &mut broods, span, child));
        }
        for phase in &phases {
            self.block_backgrounds(&phase.blocks, root);
        }
        for (id, place) in phases.iter().flat_map(|phase| &phase.floats) {
            self.whole(*id, place);
        }
        for ((part, place), phase) in parts.iter().zip(&phases) {
            if tree[*part].is_fragmented() {
                self.lines(*part, place, Some(*part));
            }
            for (id, place) in &phase.blocks {
                self.foreground(*id, place);
            }
        }
        for ((part, place), phase) in parts.iter().zip(&phases) {
            if tree[*part].is_fragmented() {
                self.inline_outlines(*part, place, Some(*part));
            }
            for (id, place) in &phase.blocks {
                self.block_outlines(*id, place, *id != root);
            }
        }
    }

    /// Una caja con todo lo suyo, como si creara un contexto: un flotante, un `inline-block`, un elemento de una rejilla.
    fn whole(&mut self, id: BoxId, place: &Place) {
        if self.is_branch_out_of_sight(id, place) {
            return;
        }
        self.decorations(id, place);
        self.contents(id, &[(id, *place)]);
        self.outline(id, place);
    }

    fn block_backgrounds(&mut self, blocks: &[(BoxId, Place)], root: BoxId) {
        let tree = self.tree;
        // Los bordes compartidos de una tabla van encima de los fondos de todo lo que contiene.
        let mut tables: Vec<(BoxId, Place)> = Vec::new();
        for (id, place) in blocks {
            while let Some((table, at)) = tables.last().copied()
                && !tree.ancestors(*id).any(|a| a == table)
            {
                tables.pop();
                self.collapsed_borders(table, &at);
            }
            if *id != root {
                self.decorations(*id, place);
            }
            if matches!(&tree[*id].kind, BoxKind::Table(table) if !table.collapsed.is_empty()) {
                tables.push((*id, *place));
            }
        }
        for (table, at) in tables.iter().rev() {
            self.collapsed_borders(*table, at);
        }
    }

    /// Las líneas de un bloque, o los elementos si es un contenedor flexible o una rejilla.
    fn foreground(&mut self, id: BoxId, place: &Place) {
        let tree = self.tree;
        match &tree[id].kind {
            BoxKind::Replaced(_) | BoxKind::Marker(_) => {
                self.content(id, place);
                return;
            }
            BoxKind::Flex | BoxKind::Grid => {
                for child in paint_order_children(tree, id) {
                    if self.scene.stacking.layer_at(child).is_none() && !tree[child].is_fragmented() {
                        for at in self.child_places(id, place, child) {
                            self.whole(child, &at);
                        }
                    }
                }
            }
            _ => {}
        }
        if !tree[id].lines.is_empty() {
            for at in self.line_places(id, place) {
                self.lines(id, &at, None);
            }
        }
    }

    /// Los sitios en los que se pintan las líneas de un bloque: uno por columna.
    fn line_places(&mut self, id: BoxId, place: &Place) -> Sites {
        let (tree, inner) = (self.tree, self.inside(id, place));
        let mut letters = tree[id].children().iter().filter(|child| tree[**child].is_fragmented());
        match letters.next().filter(|_| tree[id].columns.is_some()) {
            Some(child) => {
                let mut out = Vec::new();
                self.in_columns(id, &inner, *child, &mut out);
                None.into_iter().chain(out)
            }
            None => one(inner),
        }
    }

    // ------------------------------------------------------------------------------------------ atajos

    /// El recorte de lo que se corta por columnas.
    fn cut_clip(&self, place: &Place) -> ClipId {
        place.column.map_or(place.clip, |column| column.clip)
    }

    /// Las mismas coordenadas con el origen en otro sitio.
    fn shifted(&mut self, space: SpaceId, by: Point) -> SpaceId {
        let is_upright = self.plane(space).is_upright;
        self.planes.push(Plane {
            base: space,
            since: Matrix4::translate(by.x.into(), by.y.into(), 0.0),
            is_upright,
            is_deep: false,
        });
        self.out.space_in(space, Affine::translate(by.x, by.y))
    }

    /// Pinta un fondo que solo se ve a través de unas letras (`background-clip: text`).
    fn clipped_to_text(&mut self, place: &Place, fill: impl FnOnce(&mut Self), letters: impl FnOnce(&mut Self)) {
        self.out.begin(place.space, place.clip, Group::default());
        fill(self);
        let layer = Layer { blend: BlendMode::DestinationIn, ..Layer::default() };
        self.out.begin(place.space, place.clip, Group { layer, is_mask: true, ..Group::default() });
        let before = std::mem::replace(&mut self.only_text, true);
        letters(self);
        self.only_text = before;
        self.out.end();
        self.out.end();
    }

    fn fill(&mut self, place: &Place, shape: Shape, color: Color) {
        if !color.is_transparent() {
            self.out.add(place.space, self.cut_clip(place), Draw::Fill(shape, Paint::Color(color)));
        }
    }
}

/// Las capas que contienen alguna que se mezcla con lo de debajo.
fn blending_contexts(scene: &Scene<'_>) -> Vec<LayerId> {
    let mut out = Vec::new();
    let mut pending = vec![scene.stacking.root()];
    while let Some(id) = pending.pop() {
        let layer = scene.stacking.layer(id);
        let inside = layer.below.iter().chain(&layer.above);
        let blends = |l: &LayerId| {
            let root = scene.stacking.layer(*l).root;
            *scene.tree[root].style.mix_blend_mode() != faro_css::values::BlendMode::Normal
        };
        if id != scene.stacking.root() && inside.clone().any(blends) {
            out.push(id);
        }
        pending.extend(inside);
    }
    out
}

/// Radios de la curva que queda por dentro de un borde de esos anchos.
fn inner_radii(radii: Radii, border: Sides) -> Radii {
    let [tl, tr, br, bl] = radii;
    let shrink = |r: (f32, f32), x: f32, y: f32| if r.0 <= x || r.1 <= y { (0.0, 0.0) } else { (r.0 - x, r.1 - y) };
    [
        shrink(tl, border.left, border.top),
        shrink(tr, border.right, border.top),
        shrink(br, border.right, border.bottom),
        shrink(bl, border.left, border.bottom),
    ]
}

fn round(v: Lu) -> Lu {
    Lu::px(v.round())
}

fn translation(by: Point<Lu>) -> Matrix4 {
    Matrix4::translate(by.x.to_f32().into(), by.y.to_f32().into(), 0.0)
}

/// Cómo se ve algo transformado en el plano de quien lo contiene.
pub(crate) enum View {
    /// Como con una matriz plana: no se deforma.
    Flat(Affine),
    /// Con los lados que convergen.
    Tilted(Projection),
    /// No se ve.
    Nothing,
}

/// Cómo se ve de frente una transformación de algo que mide `size`: se pierde la profundidad, pero no la perspectiva.
pub(crate) fn seen_flat(m: &Matrix4, size: Size) -> View {
    let flat = m.to_affine();
    let [x, y, w] = [m.0[3], m.0[7], m.0[15]];
    if (x, y, w) == (0.0, 0.0, 1.0) {
        return View::Flat(flat);
    }
    // Lo que se aleja un lado del otro no llega a verse: al empezar y al acabar un giro, o de tan lejos.
    let is_level = (x.abs() * f64::from(size.width) + y.abs() * f64::from(size.height)) <= w.abs() * 1e-5;
    if is_level {
        if w <= 0.0 {
            return View::Nothing;
        }
        let k = |v: f32| (f64::from(v) / w) as f32;
        return View::Flat(Affine::new(k(flat.a), k(flat.b), k(flat.c), k(flat.d), k(flat.e), k(flat.f)));
    }
    let projection = Projection::new([m.0[0], m.0[4], m.0[12], m.0[1], m.0[5], m.0[13], x, y, w]);
    if projection.invert().is_some() { View::Tilted(projection) } else { View::Nothing }
}

/// Se ve por detrás.
fn is_facing_away(m: &Matrix4) -> bool {
    m.invert().is_some_and(|inverse| inverse.0[10] < 0.0)
}
