//! El lienzo de una pestaña. El pintor escribe en la misma memoria que enseña el sistema, y la ventana solo dice dónde va.
//!
//! Lleva apuntado lo que tiene dibujado. Con lo siguiente solo se repite lo que cambia; lo que se ha movido, o sigue igual en una franja en la que
//! cambia otra cosa, se copia de lo que se está viendo.

use std::ops::Range;
use std::sync::Arc;

use faro_base::{Rect, Sides};
use faro_gfx::Tile;
use faro_paint::{DisplayList, Rasterizer, Update};
use faro_window::{Pane, Seen, Shown};

/// Filas de cada trozo que se reparte entre los hilos.
const BAND: usize = 64;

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

    /// Verdadero si se ve igual que `old`.
    pub fn looks_like(&self, old: &Drawing) -> bool {
        if old.scale != self.scale || old.size != self.size {
            return false;
        }
        let Some(area) = self.list.changes_since(&old.list) else { return true };
        let area =
            Rect::new(area.x * self.scale, area.y * self.scale, area.width * self.scale, area.height * self.scale);
        // Lo que asoma del borde al suavizarlo.
        area.outset(Sides::all(1.0)).round_out().intersect(&self.whole()).is_none()
    }

    /// Lo que hay que hacer para tener este dibujo donde está `old`. `None` si sale más a cuenta dibujarlo entero.
    fn update_since(&self, old: &Drawing) -> Option<Update> {
        let is_same = old.scale == self.scale && old.size == self.size;
        is_same.then(|| self.list.update_since(&old.list, self.scale, self.whole().size()))?
    }
}

/// Un lienzo.
#[derive(Default)]
pub(super) struct Sheet {
    pane: Pane,
    drawn: Option<Arc<Drawing>>,
}

impl Sheet {
    /// Dibuja en él, y da lo que hay que enseñar. Si `is_clear`, lo que no dibuje se queda transparente y no ocupa memoria. `None` si no la hay: la próxima
    /// vez se dibuja entero.
    pub fn draw(&mut self, drawing: &Arc<Drawing>, rasterizer: &Rasterizer, is_clear: bool) -> Option<Shown> {
        let size = (drawing.size.0 as usize, drawing.size.1 as usize);
        let old = self.drawn.take().filter(|_| self.pane.has(size));
        let update = old.and_then(|old| drawing.update_since(&old));
        let Update { moved, dirty } = update.unwrap_or_else(|| Update { moved: None, dirty: vec![drawing.whole()] });
        let changed = || dirty.iter().chain(moved.iter().map(|(area, _)| area));
        let mut draft = self.pane.draft(size, |rows| changed().any(|area| has_rows(area, &rows)))?;
        let (seen, parts) = draft.parts(BAND);
        let tiles = parts.into_iter().map(|part| {
            let rows = part.rows.clone();
            for (y, row) in rows.clone().zip(part.pixels.chunks_mut(part.stride)) {
                keep(&seen, y as i32, &mut row[..size.0], moved, &dirty);
            }
            let rect = Rect::new(0, rows.start as i32, size.0 as i32, rows.len() as i32);
            Tile::over(part.pixels, part.stride, rect, drawing.whole().size())
        });
        rasterizer.draw_tiles(&drawing.list, tiles.collect(), drawing.whole().size(), drawing.scale, &dirty);
        let shown = draft.finish(is_clear);
        self.drawn = Some(drawing.clone());
        Some(shown)
    }

    /// Suelta la memoria que no se está viendo.
    pub fn trim(&mut self) {
        self.pane.trim();
    }
}

fn has_rows(area: &Rect<i32>, rows: &Range<usize>) -> bool {
    area.width > 0 && area.y < rows.end as i32 && (rows.start as i32) < area.bottom()
}

/// Trae a una fila lo que ya estaba dibujado: lo que se ha movido, de donde estaba, y lo demás, de la misma. Lo que se va a volver a dibujar no hace
/// falta.
fn keep(seen: &Seen<'_>, y: i32, row: &mut [[u8; 4]], moved: Option<(Rect<i32>, i32)>, dirty: &[Rect<i32>]) {
    let has = |area: &Rect<i32>| (area.y..area.bottom()).contains(&y);
    let width = row.len();
    let is_whole = |area: &Rect<i32>| has(area) && area.x <= 0 && area.right() >= width as i32;
    if dirty.iter().any(is_whole) {
        return;
    }
    let mut bring = |from: i32, columns: Range<usize>| match usize::try_from(from).ok().and_then(|y| seen.row(y)) {
        Some(old) => row[columns.clone()].copy_from_slice(&old[columns]),
        None => row[columns].fill([0; 4]),
    };
    let moved = moved.filter(|(area, _)| has(area));
    if !moved.is_some_and(|(area, _)| is_whole(&area)) {
        bring(y, 0..width);
    }
    if let Some((area, rows)) = moved {
        bring(y - rows, area.x as usize..area.right() as usize);
    }
}

#[cfg(test)]
mod tests {
    use faro_base::{Color, Rng};
    use faro_gfx::Surface;
    use faro_paint::{Builder, ClipId, Draw, Paint, Shape, SpaceId};

    use super::*;

    const SIZE: (u32, u32) = (301, 500);

    /// Una página con rayas de colores, bajada `top` filas, y un cuadrado que no se mueve con ella.
    fn drawing(rng: &mut Rng, colors: &mut [Color], top: i32, is_clear: bool) -> Arc<Drawing> {
        let mut builder = Builder::new();
        let mut fill = |rect: Rect<i32>, color| {
            let draw = Draw::Fill(Shape::Rect(rect.to_f32()), Paint::Color(color));
            builder.add(SpaceId::default(), ClipId::default(), draw);
        };
        if !is_clear {
            fill(Rect::new(0, 0, 301, 500), Color::WHITE);
        }
        if rng.below(3) == 0 {
            let at = rng.below(colors.len());
            colors[at] = Color::rgb(rng.below(256) as f32 / 255.0, 0.5, 0.0);
        }
        for (at, color) in colors.iter().enumerate() {
            fill(Rect::new(20 + at as i32 % 7, at as i32 * 23 - top, 230, 9), *color);
        }
        fill(Rect::new(rng.below(2) as i32, 40, 60, 60), Color::rgba(0.0, 0.0, 1.0, 0.5));
        Arc::new(Drawing { list: builder.finish(), scale: 1.0, size: SIZE })
    }

    #[test]
    fn poner_al_dia_el_lienzo_es_como_dibujarlo_de_nuevo() {
        for is_clear in [false, true] {
            let (mut rng, mut sheet, rasterizer) = (Rng::new(5), Sheet::default(), Rasterizer::new());
            let (mut colors, mut top) = (vec![Color::BLACK; 60], 0);
            let mut held = Vec::new();
            for step in 0..80 {
                top = (top + [0, 0, 7, 31, -12, 200][rng.below(6)]).clamp(0, 800);
                let drawing = drawing(&mut rng, &mut colors, top, is_clear);
                let shown = sheet.draw(&drawing, &rasterizer, is_clear).expect("hay memoria");
                let mut expected = Surface::new(SIZE.0, SIZE.1);
                rasterizer.draw(&drawing.list, &mut expected, 1.0);
                assert!(shown.pixels() == expected.pixels(), "paso {step}, transparente: {is_clear}");
                // Lo que aún se está viendo no cambia, se suelte cuando se suelte.
                held.push((shown, expected));
                assert!(held.iter().all(|(shown, pixels)| shown.pixels() == pixels.pixels()), "paso {step}");
                if held.len() > rng.below(4) {
                    held.clear();
                }
                if rng.below(9) == 0 {
                    sheet.trim();
                }
            }
        }
    }
}
