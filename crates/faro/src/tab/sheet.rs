//! El lienzo de una pestaña, que va y viene entre su hilo y la ventana.
//!
//! Hay dos dando vueltas: mientras la ventana enseña uno, la pestaña dibuja en el otro. Cada uno lleva apuntado lo que tiene dibujado, así que al
//! volver, dos fotogramas más viejo, solo se repite lo que ha cambiado desde entonces.

use std::sync::Arc;

use faro_base::{Color, Rect, Sides};
use faro_gfx::Surface;
use faro_paint::{DisplayList, Rasterizer};

/// Un dibujo de la página, con la escala y las medidas en píxeles.
pub(super) struct Drawing {
    pub list: DisplayList,
    pub scale: f32,
    pub size: (u32, u32),
}

impl Drawing {
    fn whole(&self) -> Rect<i32> {
        Rect::new(0, 0, self.size.0 as i32, self.size.1 as i32)
    }

    /// Los píxeles que cambian si ahora se ve `old`. `None` si ninguno.
    pub fn changes_since(&self, old: Option<&Drawing>) -> Option<Rect<i32>> {
        let Some(old) = old.filter(|old| old.scale == self.scale && old.size == self.size) else {
            return Some(self.whole());
        };
        let area = self.list.changes_since(&old.list)?;
        let area =
            Rect::new(area.x * self.scale, area.y * self.scale, area.width * self.scale, area.height * self.scale);
        // Lo que asoma del borde al suavizarlo.
        area.outset(Sides::all(1.0)).round_out().intersect(&self.whole())
    }
}

/// Un lienzo.
pub(crate) struct Sheet {
    pub surface: Surface,
    drawn: Option<Arc<Drawing>>,
}

impl Sheet {
    /// Uno que no ocupa nada.
    pub fn blank() -> Sheet {
        Sheet { surface: Surface::new(1, 1), drawn: None }
    }

    /// Deja en él un dibujo. Si `is_clear`, lo que no dibuje se queda transparente.
    pub(super) fn draw(&mut self, drawing: &Arc<Drawing>, rasterizer: &Rasterizer, is_clear: bool) {
        let old = self.drawn.replace(drawing.clone());
        let Some(area) = drawing.changes_since(old.as_deref()) else { return };
        drop(old);
        let count = |r: Rect<i32>| i64::from(r.width) * i64::from(r.height);
        // Si es casi todo, sale más a cuenta de una vez.
        if count(area) * 4 < count(drawing.whole()) * 3 {
            return rasterizer.draw_part(&drawing.list, &mut self.surface, drawing.scale, area);
        }
        if (self.surface.width(), self.surface.height()) != drawing.size {
            self.surface = Surface::new(drawing.size.0, drawing.size.1);
        } else if is_clear {
            self.surface.fill(Color::TRANSPARENT);
        }
        rasterizer.draw(&drawing.list, &mut self.surface, drawing.scale);
    }
}
