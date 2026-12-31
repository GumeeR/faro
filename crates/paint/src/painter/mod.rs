//! Recorre el árbol de cajas en el orden en que se pinta y escribe la lista de dibujo.

mod backgrounds;
mod borders;
mod boxes;
pub(crate) mod controls;
mod decorations;
pub(crate) mod effects;
mod gradients;
mod lines;
pub(crate) mod media;
mod outlines;
mod replaced;
mod sight;
mod tables;
mod text;

use faro_base::hash::HashMap;
use std::rc::Rc;

use faro_base::{Affine, Color, Lu, Point, Rect, Sides};
use faro_css::ComputedStyle;
use faro_css::values::{BackfaceVisibility, ClipMarginBox, Contain, Matrix4, Overflow, TransformStyle, Visibility};
use faro_dom::{Document, names};
use faro_font::FontContext;
use faro_gfx::{BlendMode, Layer};
use faro_layout::{
    BoxId, BoxKind, Broods, LayerId, LayoutTree, Phases, ScrollOffsets, Span, StackingTree, paint_order_children,
};

pub use sight::Overview;
use sight::Sight;

use crate::list::{Builder, ClipId, DisplayList, Draw, FAR, Group, Paint, Radii, Shape, SpaceId};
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
pub fn paint(scene: &Scene<'_>) -> DisplayList {
    let own = if scene.visible.is_some() && scene.overview.is_none() {
        Overview::new(scene.tree)
    } else {
        Overview::default()
    };
    let overview = scene.overview.unwrap_or(&own);
    let mut painter = Painter {
        scene: *scene,
        tree: scene.tree,
        out: Builder::new(),
        places: HashMap::default(),
        planes: vec![Plane { to_page: Matrix4::IDENTITY, turned: Matrix4::IDENTITY }],
        blends: blending_contexts(scene),
        canvas: None,
        is_page_grouped: false,
        only_text: false,
        strips: HashMap::default(),
        sight: scene.visible.map(|area| Sight { area, overview, filtered: 0 }),
    };
    painter.page_background();
    painter.layer(scene.stacking.root());
    if painter.is_page_grouped {
        painter.out.end();
    }
    let mut list = painter.out.finish();
    if let Some(visible) = scene.visible {
        list.keep_only(visible);
    }
    list
}

/// Dónde se pinta una caja.
#[derive(Clone, Copy, Debug)]
struct Place {
    /// En qué coordenadas.
    space: SpaceId,
    /// La esquina de su caja de borde. En una caja en línea, la de la caja que contiene sus líneas, contando lo que se ha desplazado.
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

/// El plano en el que está lo que hay dentro de una caja transformada.
#[derive(Clone, Copy)]
struct Plane {
    /// De sus coordenadas a las de la página, con la profundidad.
    to_page: Matrix4,
    /// Lo mismo, solo desde que empezó su contexto 3D: dice si se ve por delante o por detrás.
    turned: Matrix4,
}

struct Painter<'a> {
    scene: Scene<'a>,
    tree: &'a LayoutTree,
    out: Builder,
    /// Dónde se pinta cada caja por la que ya se ha preguntado: las que crean capa y sus contenedores.
    places: HashMap<BoxId, Rc<[Place]>>,
    /// Uno por espacio de la lista.
    planes: Vec<Plane>,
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
        let edge = |v: Lu| (v.to_f32() * scale + 0.5).floor() / scale;
        Rect::from_edges(edge(rect.x), edge(rect.y), edge(rect.right()), edge(rect.bottom()))
    }

    // ------------------------------------------------------------------------------------------ dónde está cada cosa

    /// Los sitios en los que se pinta una caja: casi siempre uno, y varios si está repartida en columnas. Ninguno si está de espaldas.
    fn places(&mut self, id: BoxId) -> Rc<[Place]> {
        if let Some(found) = self.places.get(&id) {
            return found.clone();
        }
        let mut found = Vec::new();
        match self.tree.step(id) {
            None => found.push(Place {
                space: SpaceId::default(),
                at: Point::default(),
                clip: ClipId::default(),
                column: None,
            }),
            Some(container) => {
                let shift = self.tree.position_in(id, container) + self.tree.stuck_offset(id, self.scene.scroll);
                let is_fixed = self.tree.is_fixed_to_viewport(id);
                for outer in self.places(container).iter() {
                    let inner = if is_fixed { *outer } else { self.inside(container, outer) };
                    let from = found.len();
                    self.in_columns(container, &inner, id, &mut found);
                    for place in &mut found[from..] {
                        place.at = place.at + shift;
                    }
                    let mut entered: Vec<Place> =
                        found.drain(from..).filter_map(|place| self.enter(id, container, outer, place)).collect();
                    if let Some(clip) = self.tree.clip_rect(id) {
                        entered.iter_mut().for_each(|place| self.clip_to(place, clip));
                    }
                    found.extend(entered);
                }
            }
        }
        let found: Rc<[Place]> = found.into();
        self.places.insert(id, found.clone());
        found
    }

    /// Lo que contiene una caja: se desplaza con su barra y lo recorta ella.
    fn inside(&mut self, id: BoxId, place: &Place) -> Place {
        let b = &self.tree[id];
        let mut inner = *place;
        if b.clips() && id != self.tree.root() {
            inner.clip = self.content_clip(id, place);
            if let Some(column) = &mut inner.column {
                column.clip = self.column_clip(place.space, inner.clip, column.top, column.end, column.cut);
            }
        }
        inner.at = inner.at - self.tree.scroll_offset(id, self.scene.scroll);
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
            return self.out.clip(place.clip, place.space, Shape::rounded(snapped, radii));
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
    fn child_places(&mut self, parent: BoxId, at: &Place, child: BoxId) -> Vec<Place> {
        let tree = self.tree;
        let mut out = Vec::with_capacity(1);
        let is_split = tree[parent].columns.as_ref().is_some_and(|columns| columns.slices.len() > 1);
        if tree[parent].is_fragmented() {
            out.push(*at);
        } else {
            let inner = self.inside(parent, at);
            self.in_columns(parent, &inner, child, &mut out);
        }
        if !tree[child].is_fragmented() {
            let shift = tree[child].rect.origin();
            for place in &mut out {
                place.at = place.at + shift;
            }
            if is_split && tree.flows_in_columns(child, parent) {
                let extent = tree[child].extent.union(&tree[child].border_box());
                out.retain(|place| self.is_in_column(extent.translate(place.at), place));
            }
        }
        out
    }

    /// Entra en las coordenadas propias de una caja, si tiene alguna transformación. `outer` es el sitio de su contenedor.
    fn enter(&mut self, id: BoxId, container: BoxId, outer: &Place, place: Place) -> Option<Place> {
        let tree = self.tree;
        let own = tree.transform(id);
        let is_in_3d = *self.style(container).transform_style() == TransformStyle::Preserve3d;
        let around = self.planes[self.space_index(place.space)];
        let mut step = Matrix4::IDENTITY;
        let mut inner = place;
        if let Some(own) = &own {
            // Lo que se mueve en píxeles enteros se saca de la transformación. La fracción que queda solo se conserva si no se va a deformar.
            let is_shift = own.is_2d() && {
                let m = own.to_affine();
                (m.a, m.b, m.c, m.d) == (1.0, 0.0, 0.0, 1.0)
            };
            let whole = Point::new(round(place.at.x), round(place.at.y));
            step = translation(whole).then_inner(own);
            inner.at = if is_shift { place.at - whole } else { Point::default() };
            if let Some(perspective) = tree.perspective(container) {
                let base = translation(outer.at).then_inner(&perspective).then_inner(&translation(-outer.at));
                step = base.then_inner(&step);
            }
        }
        let turned = if is_in_3d { around.turned.then_inner(&step) } else { step };
        if *self.style(id).backface_visibility() == BackfaceVisibility::Hidden && is_facing_away(&turned) {
            return None;
        }
        if own.is_none() {
            return Some(inner);
        }
        let to_page = around.to_page.then_inner(&if is_in_3d { step } else { flattened(&step) });
        let flat = flattened(&to_page).to_affine();
        if flat.determinant().abs().max(0.0) <= 1e-9 {
            // Está de canto, o encogida hasta desaparecer.
            return None;
        }
        inner.space = self.out.space(flat);
        self.planes.push(Plane { to_page, turned });
        if let Some(column) = &mut inner.column {
            // Dentro de una transformación no se corta por columnas.
            inner.clip = column.clip;
            inner.column = None;
        }
        Some(inner)
    }

    fn space_index(&self, space: SpaceId) -> usize {
        space.index().min(self.planes.len() - 1)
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
        self.background(self.style(from), &origin, &page, &backgrounds::Backdrop { origin, area: Some(view) });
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
        let mut parts = Vec::with_capacity(layer.parts.len());
        for part in &layer.parts {
            parts.extend(self.places(*part).iter().map(|place| (*part, *place)));
        }
        parts.retain(|(part, place)| !self.is_branch_out_of_sight(*part, place));
        self.contents(root, &parts);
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
    }

    /// Lo que contiene una caja que se pinta entera, sin sus capas: los fondos de todos los bloques, los flotantes y después las líneas.
    fn contents(&mut self, root: BoxId, parts: &[(BoxId, Place)]) {
        let (stacking, tree) = (self.scene.stacking, self.tree);
        let mut phases: Vec<Phases<Place>> = Vec::with_capacity(parts.len());
        let mut broods = Broods::new(self.asks());
        let scroll = self.scene.scroll;
        for (part, place) in parts {
            let heights = self.heights_in_sight(place.space);
            // Lo que se ve de una caja en la columna en la que está o, si no hay columnas, en la ventana.
            let span = |id: BoxId, at: &Place| {
                if tree[id].is_fragmented() || tree[id].columns.is_some() {
                    return None;
                }
                let ((top, bottom), asks) = match &at.column {
                    Some(column) => ((column.top, column.cut), false),
                    None => (heights?, true),
                };
                let from = at.at.y - tree.scroll_offset(id, scroll).y;
                Some(Span { top: top - from, bottom: bottom - from, asks })
            };
            let child = |parent: BoxId, at: &Place, child: BoxId| self.child_places(parent, at, child);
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
    fn line_places(&mut self, id: BoxId, place: &Place) -> Vec<Place> {
        let inner = self.inside(id, place);
        let mut out = Vec::with_capacity(1);
        match self.tree[id].children().iter().find(|child| self.tree[**child].is_fragmented()) {
            Some(child) => self.in_columns(id, &inner, *child, &mut out),
            None => out.push(inner),
        }
        out
    }

    // ------------------------------------------------------------------------------------------ atajos

    /// El recorte de lo que se corta por columnas.
    fn cut_clip(&self, place: &Place) -> ClipId {
        place.column.map_or(place.clip, |column| column.clip)
    }

    /// Las mismas coordenadas con el origen en otro sitio.
    fn shifted(&mut self, space: SpaceId, by: Point) -> SpaceId {
        let to_page = self.out.to_page(space).then_inner(&Affine::translate(by.x, by.y));
        self.planes.push(self.planes[self.space_index(space)]);
        self.out.space(to_page)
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

/// Lo que se ve de una transformación en el plano de quien la contiene: se pierde la profundidad.
fn flattened(m: &Matrix4) -> Matrix4 {
    let mut out = *m;
    for i in 0..4 {
        out.0[8 + i] = 0.0;
        out.0[4 * i + 2] = 0.0;
    }
    out.0[10] = 1.0;
    out
}

/// Se ve por detrás.
fn is_facing_away(m: &Matrix4) -> bool {
    m.invert().is_some_and(|inverse| inverse.0[10] < 0.0)
}
