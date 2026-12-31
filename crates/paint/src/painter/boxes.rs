//! El marco de una caja: sus tres rectángulos y las curvas de sus esquinas.

use faro_base::{Rect, Sides};
use faro_css::ComputedStyle;
use faro_css::values::Corners;

use super::inner_radii;
use crate::list::{Radii, SQUARE};

/// Una caja lista para pintar, en píxeles.
#[derive(Clone, Copy, Debug)]
pub(super) struct Frame {
    /// Caja de borde.
    pub rect: Rect,
    /// Radios de las esquinas de la caja de borde.
    pub radii: Radii,
    /// Anchos de borde.
    pub border: Sides,
    /// Rellenos.
    pub padding: Sides,
}

impl Frame {
    /// Una caja con las esquinas que diga su estilo.
    pub fn new(rect: Rect, style: &ComputedStyle, border: Sides, padding: Sides) -> Frame {
        Frame { rect, radii: radii(style, rect.width, rect.height), border, padding }
    }

    /// La caja de borde.
    pub fn border_box(&self) -> (Rect, Radii) {
        (self.rect, self.radii)
    }

    /// La caja de relleno, con la curva que queda por dentro del borde.
    pub fn padding_box(&self) -> (Rect, Radii) {
        (inset(self.rect, self.border), inner_radii(self.radii, self.border))
    }

    /// La caja de contenido.
    pub fn content_box(&self) -> (Rect, Radii) {
        let sides = self.border + self.padding;
        (inset(self.rect, sides), inner_radii(self.radii, sides))
    }

    /// Tiene alguna esquina redondeada.
    pub fn is_rounded(&self) -> bool {
        self.radii != SQUARE
    }
}

/// Un rectángulo encogido por cada lado, sin llegar a darse la vuelta.
pub(super) fn inset(rect: Rect, sides: Sides) -> Rect {
    let r = rect.inset(sides);
    Rect { width: r.width.max(0.0), height: r.height.max(0.0), ..r }
}

/// Los radios de un estilo para una caja de ese tamaño, reducidos si no caben.
pub(super) fn radii(style: &ComputedStyle, width: f32, height: f32) -> Radii {
    let corners = Corners {
        top_left: style.border_top_left_radius().clone(),
        top_right: style.border_top_right_radius().clone(),
        bottom_right: style.border_bottom_right_radius().clone(),
        bottom_left: style.border_bottom_left_radius().clone(),
    };
    if corners.is_square() {
        return SQUARE;
    }
    corners.resolve(width, height).map(|r| if r.0 <= 0.0 || r.1 <= 0.0 { (0.0, 0.0) } else { r })
}
