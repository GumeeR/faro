//! Juntar en la ventana lo que han dibujado la página y la interfaz.

use faro_gfx::Surface;

use super::*;

impl Browser {
    /// La primera fila de píxeles de la página.
    pub(super) fn top_row(&self) -> usize {
        (TOP * self.scale).round() as usize
    }

    /// Estas filas de la ventana ya no valen.
    pub(super) fn touch(&mut self, rows: Range<usize>) {
        self.changed = if self.changed.is_empty() {
            rows
        } else {
            self.changed.start.min(rows.start)..self.changed.end.max(rows.end)
        };
    }

    /// Las filas en las que está la raya de escribir.
    pub(super) fn touch_caret(&mut self) {
        let Some(caret) = self.side(self.focus).and_then(|side| side.caret) else { return };
        let top = if self.focus == Part::Page { TOP } else { 0.0 };
        let at = |v: f64| (v * self.scale).max(0.0);
        let (from, to) = (at(f64::from(caret.rect.y) + top), at(f64::from(caret.rect.bottom()) + top));
        self.touch(from.floor() as usize..to.ceil() as usize + 1);
    }

    /// Enseña lo que haya cambiado: la página, con la interfaz encima.
    pub(super) fn refresh(&mut self, window: &Window) {
        let rows = if self.is_dirty { 0..usize::MAX } else { std::mem::take(&mut self.changed) };
        if rows.is_empty() && !self.has_new_films {
            return;
        }
        (self.is_dirty, self.changed, self.has_new_films) = (false, 0..0, false);
        // Cada fila se junta al entregarla: guardar la ventana entera son otros quince megas, y pasar por ellos dos veces en cada fotograma.
        let layers = self.layers(window.scale());
        window.present(window.pixel_size(), rows, &self.films(), &mut |y, row| layers.row(y, row));
    }

    /// Lo que se tiene que estar viendo, entero.
    pub(super) fn composed(&self, window: &Window) -> Vec<u8> {
        let (layers, (width, height)) = (self.layers(window.scale()), window.pixel_size());
        let mut pixels = vec![[0; 4]; width * height];
        for (y, row) in pixels.chunks_exact_mut(width.max(1)).enumerate() {
            if let Some(ready) = layers.row(y, row) {
                row.copy_from_slice(ready);
            }
        }
        pixels.into_flattened()
    }

    fn layers(&self, scale: f64) -> Layers<'_> {
        let is_blinking = self.is_focused && self.is_caret_on;
        let caret = self.side(self.focus).filter(|_| is_blinking).and_then(|side| side.caret);
        let tab = self.tab();
        Layers {
            page: tab.and_then(|tab| tab.frame.as_ref()).map(|sheet| &sheet.surface),
            top: self.top_row(),
            part: tab.and_then(|tab| tab.part),
            cover: self.interface.as_ref().and_then(|side| side.frame.as_ref()),
            caret: caret.map(|caret| Bar::new(caret, scale, if self.focus == Part::Page { TOP } else { 0.0 })),
            empty: if self.is_dark { [0x1c, 0x1c, 0x1f, 255] } else { [255; 4] },
            scale,
        }
    }

    /// Los vídeos de la página, colocados en la ventana.
    pub(super) fn films(&self) -> Vec<Film> {
        let top = self.top_row() as f64;
        let down = |film: &Film| Film {
            frame: film.frame.clone(),
            rect: {
                let [x, y, w, h] = film.rect;
                [x, y + top, w, h]
            },
        };
        self.tab().map(|tab| tab.films.iter().map(down).collect()).unwrap_or_default()
    }
}

/// Lo que se ve en la ventana, de abajo arriba.
struct Layers<'a> {
    page: Option<&'a Surface>,
    /// La primera fila de la página.
    top: usize,
    /// Qué parte de la página se ve, para la barra.
    part: Option<(f32, f32)>,
    /// La interfaz. Casi toda deja ver la página.
    cover: Option<&'a Sheet>,
    /// La raya de escribir.
    caret: Option<Bar>,
    /// Lo que se ve donde no hay nada.
    empty: [u8; 4],
    scale: f64,
}

impl<'a> Layers<'a> {
    /// Junta una fila de la ventana. Si es la de la página tal cual, la da sin copiarla.
    fn row(&self, y: usize, row: &mut [[u8; 4]]) -> Option<&'a [[u8; 4]]> {
        let page = self.page.filter(|page| y >= self.top && y - self.top < page.height() as usize);
        let from = page.map_or(&[][..], |page| page.row((y - self.top) as u32));
        let is_covered = self.cover.is_some_and(|cover| !cover.seen(y).1.is_empty())
            || self.caret.as_ref().is_some_and(|caret| caret.rows.contains(&y))
            || page
                .zip(self.part)
                .is_some_and(|(page, part)| thumb(y - self.top, page.height() as usize, part, self.scale).is_some());
        if !is_covered && from.len() == row.len() {
            return Some(from);
        }
        let (shown, rest) = row.split_at_mut(from.len().min(row.len()));
        shown.copy_from_slice(&from[..shown.len()]);
        rest.fill(self.empty);
        if let (Some(page), Some(part)) = (page, self.part) {
            draw_thumb(shown, y - self.top, page.height() as usize, part, self.scale);
        }
        if let Some((start, over)) = self.cover.map(|cover| cover.seen(y)) {
            lay_over(row.get_mut(start..).unwrap_or_default(), over);
        }
        if let Some(caret) = self.caret.as_ref().filter(|caret| caret.rows.contains(&y)) {
            let end = caret.columns.end.min(row.len());
            row[caret.columns.start.min(end)..end].fill(caret.color);
        }
        None
    }
}

/// La raya de escribir, en píxeles de la ventana.
struct Bar {
    rows: Range<usize>,
    columns: Range<usize>,
    color: [u8; 4],
}

impl Bar {
    fn new(caret: Caret, scale: f64, top: f64) -> Bar {
        let at = |v: f64| (v * scale).round().max(0.0) as usize;
        let (x, y) = (at(f64::from(caret.rect.x)), at(f64::from(caret.rect.y) + top));
        let [r, g, b, _] = caret.color.to_rgba8();
        Bar { rows: y..y + at(f64::from(caret.rect.height)), columns: x..x + at(1.0).max(1), color: [r, g, b, 255] }
    }
}

/// Pone una fila premultiplicada encima de otra opaca.
fn lay_over(row: &mut [[u8; 4]], over: &[[u8; 4]]) {
    for (under, over) in row.iter_mut().zip(over) {
        match over[3] {
            0 => {}
            255 => *under = *over,
            alpha => {
                let rest = 255 - u32::from(alpha);
                for (u, o) in under.iter_mut().zip(over) {
                    *u = (u32::from(*o) + (u32::from(*u) * rest + 127) / 255).min(255) as u8;
                }
            }
        }
    }
}

/// El trozo que le toca a una fila de la barra que dice por dónde se va.
fn draw_thumb(row: &mut [[u8; 4]], y: usize, height: usize, part: (f32, f32), scale: f64) {
    let Some(cut) = thumb(y, height, part, scale) else { return };
    let (scale, radius) = (scale as f32, 3.0 * scale as f32);
    let right = row.len() as f32 - 2.0 * scale;
    let (left, right) =
        ((right - 2.0 * radius + cut).max(0.0).round() as usize, (right - cut).max(0.0).round() as usize);
    if left < right {
        // Un gris que se distingue de lo claro y de lo oscuro.
        let over = vec![[0x46, 0x46, 0x46, 0x90]; right - left];
        lay_over(&mut row[left..right], &over);
    }
}

/// Cuánto se estrecha esa barra por cada lado en una fila, porque acaba en redondo. `None` si no llega a ella.
fn thumb(y: usize, height: usize, (from, size): (f32, f32), scale: f64) -> Option<f32> {
    let (height, scale) = (height as f32, scale as f32);
    let track = height - 4.0 * scale;
    let length = (track * size).max(36.0 * scale);
    // Con una página muy larga la barra no se queda en nada, así que recorre menos.
    let start = 2.0 * scale + (track - length) * (from / (1.0 - size)).clamp(0.0, 1.0);
    let y = y as f32 + 0.5;
    let radius = 3.0 * scale;
    let inside = (y - start).min(start + length - y);
    let round = || radius - (radius.powi(2) - (radius - inside).powi(2)).max(0.0).sqrt();
    (inside >= 0.0).then(|| if inside < radius { round() } else { 0.0 })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn lo_transparente_deja_ver_la_pagina() {
        let mut row = [[10, 20, 30, 255], [10, 20, 30, 255], [200, 200, 200, 255]];
        lay_over(&mut row, &[[0; 4], [1, 2, 3, 255], [64, 0, 0, 128]]);
        assert_eq!(row, [[10, 20, 30, 255], [1, 2, 3, 255], [164, 100, 100, 255]]);
    }
}
