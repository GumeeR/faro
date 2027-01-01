//! Efectos que se aplican al resultado de pintar una caja con todo lo que contiene: opacidad, filtros, recortes, máscaras y mezclas.

use std::sync::Arc;

use faro_base::{Affine, Lu, Point, Rect, Sides, Size};
use faro_css::ComputedStyle;
use faro_css::values::{MaskMode, NoneOr};
use faro_dom::{Document, NodeId};
use faro_gfx::{BlendMode, Canvas, Filter, Layer};
use faro_layout::{BoxId, LayerId, LayoutTree, Source};
use faro_svg::{Effects, css_filter};

use super::{Painter, Place};
use crate::list::{ClipId, Draw, Drawing, Group, Shape, SpaceId};

/// Los grupos que ha abierto una capa.
#[derive(Clone, Default)]
pub(super) struct Groups {
    /// Cuántos hay que cerrar.
    open: u32,
    /// Lleva máscara, que se pinta al final.
    is_masked: bool,
    /// Alguno lleva filtros.
    pub is_filtered: bool,
    /// Lo que toma de un SVG, y las coordenadas en las que está.
    borrowed: Option<(Arc<Effects>, SpaceId)>,
}

impl Painter<'_> {
    /// Abre los grupos que pide el estilo de una capa.
    pub(super) fn begin_effects(&mut self, id: LayerId, root: BoxId, places: &[Place]) -> Groups {
        let mut groups = Groups::default();
        let Some(place) = places.first() else { return groups };
        let tree = self.tree;
        if root == tree.root() {
            return groups;
        }
        let style = self.style(root);
        // Casi todas son capas por cómo están colocadas y no piden nada.
        let fade = self.fade_alone(root, place);
        if !style.makes_group() && !self.blends.contains(&id) && fade.is_none() {
            return groups;
        }
        // Lo que viene de un SVG se mide desde la esquina de la caja.
        let effects = match tree[root].source {
            Source::Element(node) => self.scene.source.effects(node),
            _ => None,
        };
        let (mut space, mut corner) = (place.space, Point::default());
        if let Some(effects) = &effects {
            corner = border_box(tree, root).translate(place.at).origin().to_f32();
            space = self.shifted(space, corner);
            groups.borrowed = Some((effects.clone(), space));
        }
        let effects = effects.as_deref();
        let to_space = Affine::translate(place.at.x.to_f32() - corner.x, place.at.y.to_f32() - corner.y);
        let filters = effects.and_then(Effects::filters).map_or_else(|| filters(style), <[Filter]>::to_vec);
        let borrowed_clip = effects.and_then(Effects::clip_path).map(|(path, rule)| (path.clone(), rule));
        let own_clip = tree.clip_path(root).map(|(path, rule)| (path.transform(&to_space), rule));
        let clip = borrowed_clip.or(own_clip).map(|(path, rule)| Shape::Path(Arc::new(path), rule));
        groups.is_masked = style.mask_image().iter().any(|image| !matches!(image, NoneOr::None));
        groups.is_filtered = !filters.is_empty();
        let backdrop: Vec<Filter> =
            style.backdrop_filter().iter().filter_map(|filter| css_filter(filter, *style.color())).collect();
        let backdrop = (!backdrop.is_empty()).then(|| {
            let area = self.snap(self.stretched(tree[root].decorated_box().translate(place.at), place));
            let area = area.translate(Point::new(-corner.x, -corner.y));
            (backdrop.into(), Shape::rounded(area, tree.corner_radii(root)))
        });
        // Con máscara, o con un recorte que hay que dibujar, los filtros van en su propio grupo: se aplican antes.
        let has_stencil = groups.is_masked || effects.is_some_and(|e| e.cover().is_some());
        let layer = Layer {
            opacity: *style.opacity(),
            blend: BlendMode::from_name(style.mix_blend_mode().as_str()).unwrap_or_default(),
            filters: if has_stencil { Vec::new() } else { filters.clone() },
        };
        let is_alike = Layer { opacity: 1.0, ..layer.clone() } == Layer::default();
        let is_thin = is_alike && clip.is_none() && backdrop.is_none() && !has_stencil;
        // El grupo de `<html>` lleva también el fondo de la página y ya está abierto.
        let isolates =
            self.blends.contains(&id) && !(self.is_page_grouped && tree.container(root) == Some(tree.root()));
        if is_thin && layer.opacity == 1.0 && !isolates && fade.is_none() {
            return groups;
        }
        let is_thin = is_thin && !isolates && fade.is_some();
        let group = Group { layer, clip, backdrop, fade, is_thin, ..Group::default() };
        // Lo que no se transforma está en las coordenadas de lo que lo contiene, que puede ser lo que se inclina.
        if tree[root].is_transformed() && self.out.is_tilted(place.space) {
            self.out.begin_tilted(space, place.clip, group);
        } else {
            self.out.begin(space, place.clip, group);
        }
        groups.open = 1;
        if has_stencil && !filters.is_empty() {
            self.out.begin(
                space,
                place.clip,
                Group { layer: Layer { filters, ..Layer::default() }, ..Group::default() },
            );
            groups.open = 2;
        }
        groups
    }

    /// Pinta una capa de `mask-image` que es un `<mask>`.
    pub(super) fn mask_element(&mut self, (effects, space): &(Arc<Effects>, SpaceId), layer: usize) {
        if let Some((area, _)) = effects.mask(layer) {
            self.out.add(*space, ClipId::default(), Stencil::draw(effects, Part::Mask(layer), area));
        }
    }

    /// Cierra los grupos de una capa y le pone la máscara.
    pub(super) fn end_effects(&mut self, groups: Groups, root: BoxId, places: &[Place]) {
        if groups.open == 2 {
            self.out.end();
        }
        let stencil = || Group {
            layer: Layer { blend: BlendMode::DestinationIn, ..Layer::default() },
            is_mask: true,
            ..Group::default()
        };
        if let Some((effects, space)) = &groups.borrowed
            && let Some(area) = effects.cover()
        {
            self.out.begin(*space, ClipId::default(), stencil());
            self.out.add(*space, ClipId::default(), Stencil::draw(effects, Part::Clip, area));
            self.out.end();
        }
        if groups.is_masked
            && let Some(place) = places.first()
        {
            self.out.begin(place.space, place.clip, stencil());
            for place in places {
                self.mask_layers(root, place, groups.borrowed.as_ref());
            }
            self.out.end();
        }
        if groups.open > 0 {
            self.out.end();
        }
    }
}

/// Verdadero si una capa de máscara cuenta por su luz y no por su opacidad. `own` es lo que hace si no se pide nada: solo un `<mask>` cuenta por su luz.
pub(super) fn is_luminance(style: &ComputedStyle, layer: usize, own: bool) -> bool {
    match style.mask_mode().cycled(layer) {
        MaskMode::MatchSource => own,
        mode => *mode == MaskMode::Luminance,
    }
}

/// Los filtros que pide un estilo, menos los de SVG (`url()`).
pub fn filters(style: &ComputedStyle) -> Vec<Filter> {
    style.filter().iter().filter_map(|filter| css_filter(filter, *style.color())).collect()
}

/// Los efectos que una caja toma de un SVG del documento con `url(#…)`, y el elemento al que pertenecen. `None` si no toma ninguno. `viewport` es lo
/// que mide la ventana.
///
/// Dependen del estilo de la caja, de su tamaño y de los elementos a los que apunta: hay que rehacerlos si algo de eso cambia.
pub fn resolve_effects(
    document: &Document,
    tree: &LayoutTree,
    id: BoxId,
    viewport: Size,
    source: &mut dyn faro_svg::Source,
) -> Option<(NodeId, Effects)> {
    let b = &tree[id];
    let Source::Element(node) = b.source else { return None };
    if !Effects::are_needed(&b.style) {
        return None;
    }
    let style = b.style.clone();
    Some((node, Effects::new(document, &style, border_box(tree, id).size().to_f32(), viewport, source)?))
}

/// El borde de una caja, o lo que ocupan entre todos sus trozos, en las coordenadas de su sitio.
pub(super) fn border_box(tree: &LayoutTree, id: BoxId) -> Rect<Lu> {
    let b = &tree[id];
    if b.is_fragmented() {
        tree.fragments(id).into_iter().reduce(|a, b| a.union(&b)).unwrap_or_default()
    } else {
        b.decorated_box()
    }
}

/// Lo que se dibuja de unos efectos.
enum Part {
    Clip,
    Mask(usize),
}

/// Un recorte o una máscara de SVG, para ponerlo en una lista.
struct Stencil {
    effects: Arc<Effects>,
    part: Part,
    area: Rect,
}

impl Stencil {
    /// La orden que lo dibuja, en las coordenadas de la caja.
    fn draw(effects: &Arc<Effects>, part: Part, area: Rect) -> Draw {
        // Con un poco de sitio de más: del borde se encarga el propio dibujo.
        let area = area.outset(Sides::all(2.0));
        Draw::Drawing(Arc::new(Stencil { effects: effects.clone(), part, area }), area)
    }
}

impl Drawing for Stencil {
    fn draw(&self, canvas: &mut Canvas<'_>, _: Size) {
        canvas.save();
        canvas.concat(&Affine::translate(-self.area.x, -self.area.y));
        match self.part {
            Part::Clip => self.effects.draw_clip(canvas),
            Part::Mask(layer) => self.effects.draw_mask(layer, canvas),
        }
        canvas.restore();
    }

    fn key(&self) -> Option<usize> {
        // Una dirección distinta por cada parte. Más allá de lo que ocupan los efectos podría haber otra cosa.
        let part = if let Part::Mask(layer) = self.part { layer + 1 } else { 0 };
        (part < size_of::<Effects>()).then(|| Arc::as_ptr(&self.effects) as usize + part)
    }
}
