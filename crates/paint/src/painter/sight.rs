//! Lo que no se llega a ver no hace falta escribirlo.
//!
//! En una página larga casi todo está fuera de la ventana, y la lista se vuelve a escribir en cada fotograma: basta un punto que late, o un paso de la
//! rueda. Aquí se decide qué se puede saltar sin que se note. Ante la duda, se dibuja.
//!
//! De cada caja se sabe hasta dónde llega todo lo que lleva dentro ([`extent`](faro_layout::LayoutBox::extent)). Con eso se puede saltar una rama entera,
//! y entre miles de hermanas ir derecho a las que se ven.

use faro_base::{Lu, Rect, Sides};
use faro_css::ComputedStyle;
use faro_css::values::{NoneOr, Shadow};
use faro_layout::{BoxId, BoxKind, LayoutTree, ReplacedKind, Restyled};

use super::outlines::has_outline;
use super::{Painter, Place};
use crate::list::SpaceId;

/// Lo que hay que saber de todas las cajas para no mirar las que no se ven. Vale mientras no se vuelva a maquetar.
#[derive(Clone, Default, Debug)]
pub struct Overview {
    reach: Reach,
    /// De cada caja, si hay que pasar por ella aunque no se vea, por algo suyo o de lo que lleva dentro.
    asks: Vec<bool>,
}

/// Cuánto puede salirse de su sitio lo que se pinta de cualquier caja, en sus coordenadas.
#[derive(Clone, Copy, Default, Debug)]
struct Reach {
    /// La tinta de las letras, desde su línea.
    ink: f32,
    /// Todo: la tinta, las sombras y los contornos.
    all: f32,
}

impl Reach {
    fn of(style: &ComputedStyle) -> Reach {
        let ink = ink_of(style);
        let outline = if has_outline(style) { outline_of(style) } else { 0.0 };
        Reach { ink, all: ink.max(shadows_of(style)).max(outline) }
    }

    fn include(&mut self, other: Reach) {
        *self = Reach { ink: self.ink.max(other.ink), all: self.all.max(other.all) };
    }
}

impl Overview {
    /// Mira todas las cajas.
    pub fn new(tree: &LayoutTree) -> Overview {
        let mut out = Overview { reach: Reach::default(), asks: vec![false; tree.len()] };
        // Las cajas de al lado suelen repetir los mismos estilos.
        let mut known: [(*const ComputedStyle, bool); 64] = [(std::ptr::null(), false); 64];
        // Las hijas van siempre detrás de su madre.
        for id in tree.ids().rev() {
            let b = &tree[id];
            let style: *const ComputedStyle = &*b.style;
            let slot = &mut known[(style as usize >> 4) % 61];
            if slot.0 != style {
                *slot = (style, has_images(&b.style));
                out.reach.include(Reach::of(&b.style));
            }
            let asks = out.asks[id.index()] || slot.1 || is_live(&b.kind);
            out.asks[id.index()] = asks;
            if let Some(parent) = b.parent().filter(|_| asks) {
                out.asks[parent.index()] = true;
            }
        }
        out
    }

    /// Con esto se salta como mucho lo mismo que con `other`.
    pub fn is_careful_as(&self, other: &Overview) -> bool {
        let (own, reach) = (self.reach, other.reach);
        own.ink >= reach.ink
            && own.all >= reach.all
            && self.asks.len() == other.asks.len()
            && self.asks.iter().zip(&other.asks).all(|(own, asks)| *own || !asks)
    }

    /// Pone al día lo que se sabía después de cambiar algún estilo sin mover nada. Puede quedarse corto en lo que se salta, pero nunca pasarse.
    pub fn note(&mut self, tree: &LayoutTree, restyled: &Restyled) {
        for id in &restyled.boxes {
            let style = &*tree[*id].style;
            self.reach.include(Reach::of(style));
            if has_images(style) {
                for id in std::iter::once(*id).chain(tree.ancestors(*id)) {
                    if std::mem::replace(&mut self.asks[id.index()], true) {
                        break;
                    }
                }
            }
        }
    }
}

/// Un vídeo lo pone el sistema por debajo de la ventana, y tiene que saber dónde está aunque no se vea.
fn is_live(kind: &BoxKind) -> bool {
    matches!(kind, BoxKind::Replaced(replaced) if replaced.kind == ReplacedKind::Video)
}

/// Hasta dónde se mira.
pub(super) struct Sight<'a> {
    /// La parte de la página que se va a ver.
    pub area: Rect,
    pub overview: &'a Overview,
    /// En cuántos grupos con filtros se está. Un filtro puede traer a la vista algo que estaba fuera, así que dentro se dibuja todo.
    pub filtered: u32,
}

/// Lo que puede sobresalir una letra: los adornos muy altos, las tildes amontonadas, el subrayado y las sombras.
fn ink_of(style: &ComputedStyle) -> f32 {
    let shadow = style.text_shadow().0.iter().map(reach).fold(0.0, f32::max);
    let line = style.text_underline_offset().value().map_or(0.0, |offset| offset.resolve(style.font_size().px).abs());
    4.0 * style.font_size().px + shadow + line
}

/// Las sombras de una caja.
fn shadows_of(style: &ComputedStyle) -> f32 {
    style.box_shadow().iter().map(reach).fold(0.0, f32::max) + 4.0
}

/// Su contorno.
fn outline_of(style: &ComputedStyle) -> f32 {
    style.outline_width().0 + style.outline_offset().0.abs() + 8.0
}

/// Hasta dónde llega una sombra desde lo que la da.
fn reach(shadow: &Shadow) -> f32 {
    shadow.x.0.abs().max(shadow.y.0.abs()) + shadow.spread.0.abs() + 2.0 * shadow.blur.0
}

impl<'a> Painter<'a> {
    /// Verdadero si no se va a ver nada de una caja ni de lo que lleva dentro, sin contar lo que va en otras capas. Hay que pasar igual por las que
    /// piden algo.
    pub(super) fn is_branch_out_of_sight(&self, id: BoxId, place: &Place) -> bool {
        let Some(sight) = &self.sight else { return false };
        let b = &self.tree[id];
        !sight.overview.asks[id.index()]
            && !b.is_fragmented()
            && self.is_out_of_sight(
                b.extent.union(&b.border_box()).translate(place.at),
                sight.overview.reach.all,
                place,
            )
    }

    /// Entre qué alturas hay que mirar en unas coordenadas para no perderse nada. `None` si no se sabe.
    pub(super) fn heights_in_sight(&self, space: SpaceId) -> Option<(Lu, Lu)> {
        let sight = self.sight.as_ref().filter(|sight| sight.filtered == 0)?;
        let area = self.out.to_page(space).invert()?.apply_rect(&sight.area);
        let margin = sight.overview.reach.all + 1.0;
        Some((Lu::from_f32(area.y - margin), Lu::from_f32(area.bottom() + margin)))
    }

    /// De cada caja del árbol, si hay que pasar por ella aunque no se vea.
    pub(super) fn asks(&self) -> &'a [bool] {
        self.sight.as_ref().map_or(&[], |sight| &sight.overview.asks)
    }

    /// Verdadero si nada de lo que hay a menos de `margin` de un rectángulo se va a ver.
    fn is_out_of_sight(&self, rect: Rect<Lu>, margin: f32, place: &Place) -> bool {
        let Some(sight) = self.sight.as_ref().filter(|sight| sight.filtered == 0) else { return false };
        let rect = rect.to_f32().outset(Sides::all(margin));
        let rect = self.out.to_page(place.space).apply_rect(&rect);
        let area = &sight.area;
        rect.right() < area.x || rect.x > area.right() || rect.bottom() < area.y || rect.y > area.bottom()
    }

    /// Lo mismo para una línea de texto o un trozo de ella, sin contar las cajas atómicas que lleve dentro.
    pub(super) fn is_text_out_of_sight(&self, rect: Rect<Lu>, place: &Place) -> bool {
        let ink = self.sight.as_ref().map_or(0.0, |sight| sight.overview.reach.ink);
        self.is_out_of_sight(rect, ink, place)
    }

    /// Lo mismo para el fondo, el borde y las sombras de una caja. Las que llevan imágenes cuentan siempre como que se ven: así se siguen pidiendo a
    /// la vez que las demás.
    pub(super) fn is_box_out_of_sight(&self, style: &ComputedStyle, rect: Rect<Lu>, place: &Place) -> bool {
        self.sight.is_some() && !has_images(style) && self.is_out_of_sight(rect, shadows_of(style), place)
    }

    /// Lo mismo para su contorno.
    pub(super) fn is_outline_out_of_sight(&self, style: &ComputedStyle, rect: Rect<Lu>, place: &Place) -> bool {
        self.is_out_of_sight(rect, outline_of(style), place)
    }
}

pub(super) fn has_images(style: &ComputedStyle) -> bool {
    style.background_image().iter().any(|image| !matches!(image, NoneOr::None))
        || !matches!(style.border_image_source(), NoneOr::None)
}
