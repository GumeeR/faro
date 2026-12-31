//! Lo que no se llega a ver no hace falta escribirlo.
//!
//! En una página larga casi todo está fuera de la ventana, y la lista se vuelve a escribir en cada fotograma: basta un punto que late, o un paso de la
//! rueda. Aquí se decide qué se puede saltar sin que se note. Ante la duda, se dibuja.

use faro_base::{Lu, Rect, Sides};
use faro_css::ComputedStyle;
use faro_css::values::{NoneOr, Shadow};
use faro_layout::LayoutTree;

use super::{Painter, Place};

/// Hasta dónde se mira.
pub(super) struct Sight {
    /// La parte de la página que se va a ver.
    area: Rect,
    /// Cuánto se puede salir de su línea la tinta de cualquier letra, en las coordenadas de su caja.
    ink: f32,
    /// En cuántos grupos con filtros se está. Un filtro puede traer a la vista algo que estaba fuera, así que dentro se dibuja todo.
    pub filtered: u32,
}

impl Sight {
    pub fn new(area: Rect, tree: &LayoutTree) -> Sight {
        let mut ink = 0.0_f32;
        let mut last: *const ComputedStyle = std::ptr::null();
        for id in tree.ids() {
            let style = &*tree[id].style;
            if !std::ptr::eq(style, last) {
                ink = ink.max(ink_of(style));
                last = style;
            }
        }
        Sight { area, ink, filtered: 0 }
    }
}

/// Lo que puede sobresalir una letra: los adornos muy altos, las tildes amontonadas, el subrayado y las sombras.
fn ink_of(style: &ComputedStyle) -> f32 {
    let shadow = style.text_shadow().0.iter().map(reach).fold(0.0, f32::max);
    let line = style.text_underline_offset().value().map_or(0.0, |offset| offset.resolve(style.font_size().px).abs());
    4.0 * style.font_size().px + shadow + line
}

/// Hasta dónde llega una sombra desde lo que la da.
fn reach(shadow: &Shadow) -> f32 {
    shadow.x.0.abs().max(shadow.y.0.abs()) + shadow.spread.0.abs() + 2.0 * shadow.blur.0
}

impl Painter<'_> {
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
        let ink = self.sight.as_ref().map_or(0.0, |sight| sight.ink);
        self.is_out_of_sight(rect, ink, place)
    }

    /// Lo mismo para el fondo, el borde y las sombras de una caja. Las que llevan imágenes cuentan siempre como que se ven: así se siguen pidiendo a
    /// la vez que las demás.
    pub(super) fn is_box_out_of_sight(&self, style: &ComputedStyle, rect: Rect<Lu>, place: &Place) -> bool {
        self.sight.is_some() && !has_images(style) && {
            let shadows = style.box_shadow().iter().map(reach).fold(0.0, f32::max);
            self.is_out_of_sight(rect, shadows + 4.0, place)
        }
    }

    /// Lo mismo para su contorno.
    pub(super) fn is_outline_out_of_sight(&self, style: &ComputedStyle, rect: Rect<Lu>, place: &Place) -> bool {
        let margin = style.outline_width().0 + style.outline_offset().0.abs() + 8.0;
        self.is_out_of_sight(rect, margin, place)
    }
}

pub(super) fn has_images(style: &ComputedStyle) -> bool {
    style.background_image().iter().any(|image| !matches!(image, NoneOr::None))
        || !matches!(style.border_image_source(), NoneOr::None)
}
