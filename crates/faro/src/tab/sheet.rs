//! El lienzo de una pestaña, que va y viene entre su hilo y la ventana.
//!
//! Hay dos dando vueltas: mientras la ventana enseña uno, la pestaña dibuja en el otro. Cada uno lleva apuntado lo que tiene dibujado, así que al
//! volver, dos fotogramas más viejo, solo se repite lo que ha cambiado desde entonces.

use std::ops::Range;
use std::sync::Arc;

use faro_base::{Color, Rect, Sides};
use faro_gfx::Surface;
use faro_paint::{DisplayList, Rasterizer, Update};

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

impl Drawing {
    /// Lo que hay que hacer para tener este dibujo donde está `old`. `None` si sale más a cuenta dibujarlo entero.
    fn update_since(&self, old: &Drawing) -> Option<Update> {
        let is_same = old.scale == self.scale && old.size == self.size;
        is_same.then(|| self.list.update_since(&old.list, self.scale, self.whole().size()))?
    }
}

/// Un lienzo.
pub(crate) struct Sheet {
    pub surface: Surface,
    drawn: Option<Arc<Drawing>>,
    /// De cada fila, entre qué columnas hay algo que se vea. Solo se apunta en los que dejan ver lo de debajo.
    ink: Vec<Range<usize>>,
}

impl Sheet {
    /// Uno que no ocupa nada.
    pub fn blank() -> Sheet {
        Sheet { surface: Surface::new(1, 1), drawn: None, ink: Vec::new() }
    }

    /// Lo que se ve de una fila, y en qué columna empieza.
    pub fn seen(&self, y: usize) -> (usize, &[[u8; 4]]) {
        let Some(ink) = self.ink.get(y) else { return (0, &[]) };
        (ink.start, &self.surface.row(y as u32)[ink.clone()])
    }

    /// Mira qué hay en las filas que se acaban de dibujar.
    fn note_ink(&mut self, rows: Range<i32>) {
        self.ink.resize(self.surface.height() as usize, 0..0);
        for y in rows {
            let row = self.surface.row(y as u32);
            let start = row.iter().position(|p| p[3] > 0).unwrap_or(0);
            let end = row.iter().rposition(|p| p[3] > 0).map_or(start, |last| last + 1);
            self.ink[y as usize] = start..end;
        }
    }

    /// Deja en él un dibujo. Si `is_clear`, lo que no dibuje se queda transparente.
    pub(super) fn draw(&mut self, drawing: &Arc<Drawing>, rasterizer: &Rasterizer, is_clear: bool) {
        let old = self.drawn.replace(drawing.clone());
        let update = old.and_then(|old| drawing.update_since(&old));
        let drawn = if let Some(Update { moved, mut dirty }) = update {
            if let Some((area, rows)) = moved {
                self.surface.slide(area, rows);
            }
            rasterizer.draw_parts(&drawing.list, &mut self.surface, drawing.scale, &dirty);
            dirty.extend(moved.map(|(area, _)| area));
            dirty
        } else {
            if (self.surface.width(), self.surface.height()) != drawing.size {
                self.surface = Surface::new(drawing.size.0, drawing.size.1);
            } else if is_clear {
                self.surface.fill(Color::TRANSPARENT);
            }
            rasterizer.draw(&drawing.list, &mut self.surface, drawing.scale);
            vec![drawing.whole()]
        };
        if is_clear {
            drawn.iter().for_each(|area| self.note_ink(area.y..area.bottom()));
        }
    }
}
