//! Juntar en la ventana lo que han dibujado la página y la interfaz.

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

    /// Vuelve a juntar lo que haya cambiado.
    pub(super) fn refresh(&mut self, window: &Window) {
        if self.is_dirty || !self.changed.is_empty() {
            let rows = if self.is_dirty { 0..usize::MAX } else { self.changed.clone() };
            (self.is_dirty, self.changed) = (false, 0..0);
            self.compose(window, rows);
        } else if self.has_new_films {
            let (width, height) = self.composed;
            if !self.pixels.is_empty() {
                window.present(&self.pixels, width, height, 0..0, &self.films());
            }
        }
        self.has_new_films = false;
    }

    /// Pone la interfaz encima de la página y lo enseña. Solo hace falta que estén bien esas filas: las demás no han cambiado.
    pub(super) fn compose(&mut self, window: &Window, rows: Range<usize>) {
        let (width, height) = window.pixel_size();
        if width == 0 || height == 0 {
            return;
        }
        let scale = window.scale();
        let mut pixels = std::mem::take(&mut self.pixels);
        let empty: [u8; 4] = if self.is_dark { [0x1c, 0x1c, 0x1f, 255] } else { [255; 4] };
        let rows = if pixels.len() == width * height * 4 { rows } else { 0..height };
        let rows = rows.start.min(height)..rows.end.min(height);
        pixels.resize(width * height * 4, 255);
        let page = self.tab().and_then(|tab| tab.frame.as_ref()).map(|sheet| &sheet.surface);
        let part = self.tab().and_then(|tab| tab.part);
        let cover = self.interface.as_ref().and_then(|side| side.frame.as_ref()).map(|sheet| &sheet.surface);
        let top = (TOP * scale).round() as usize;
        for (y, row) in pixels.chunks_exact_mut(width * 4).enumerate().take(rows.end).skip(rows.start) {
            let under = page.filter(|page| y >= top && y - top < page.height() as usize);
            let shown = under.map_or(0, |page| {
                let from = page.row((y - top) as u32).as_flattened();
                let shown = from.len().min(row.len());
                row[..shown].copy_from_slice(&from[..shown]);
                shown
            });
            row[shown..].as_chunks_mut::<4>().0.fill(empty);
            if let (Some(page), Some(part)) = (under, part) {
                draw_thumb(&mut row[..shown], y - top, page.height() as usize, part, scale);
            }
            if let Some(cover) = cover.filter(|cover| y < cover.height() as usize) {
                lay_over(row, cover.row(y as u32).as_flattened());
            }
        }
        if self.is_focused
            && self.is_caret_on
            && let Some(caret) = self.side(self.focus).and_then(|side| side.caret)
        {
            let top = if self.focus == Part::Page { TOP } else { 0.0 };
            draw_caret(&mut pixels, width, caret, scale, top);
        }
        window.present(&pixels, width, height, rows, &self.films());
        (self.pixels, self.composed) = (pixels, (width, height));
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

/// Pone una fila premultiplicada encima de otra opaca.
pub(super) fn lay_over(row: &mut [u8], over: &[u8]) {
    for (under, over) in row.as_chunks_mut::<4>().0.iter_mut().zip(over.as_chunks::<4>().0) {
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
pub(super) fn draw_thumb(row: &mut [u8], y: usize, height: usize, (from, size): (f32, f32), scale: f64) {
    let (height, scale) = (height as f32, scale as f32);
    let track = height - 4.0 * scale;
    let length = (track * size).max(36.0 * scale);
    // Con una página muy larga la barra no se queda en nada, así que recorre menos.
    let start = 2.0 * scale + (track - length) * (from / (1.0 - size)).clamp(0.0, 1.0);
    let y = y as f32 + 0.5;
    let radius = 3.0 * scale;
    let inside = (y - start).min(start + length - y);
    if inside < 0.0 {
        return;
    }
    let cut = if inside < radius { radius - (radius.powi(2) - (radius - inside).powi(2)).max(0.0).sqrt() } else { 0.0 };
    let width = row.len() / 4;
    let right = width as f32 - 2.0 * scale;
    let (left, right) =
        ((right - 2.0 * radius + cut).max(0.0).round() as usize, (right - cut).max(0.0).round() as usize);
    if left < right {
        // Un gris que se distingue de lo claro y de lo oscuro.
        let over = [0x46, 0x46, 0x46, 0x90].repeat(right - left);
        lay_over(&mut row[left * 4..right * 4], &over);
    }
}

pub(super) fn draw_caret(pixels: &mut [u8], width: usize, caret: Caret, scale: f64, top: f64) {
    let at = |v: f64| (v * scale).round().max(0.0) as usize;
    let (x, y) = (at(f64::from(caret.rect.x)), at(f64::from(caret.rect.y) + top));
    let (thick, tall) = (at(1.0).max(1), at(f64::from(caret.rect.height)));
    let [r, g, b, _] = caret.color.to_rgba8();
    for row in pixels.chunks_exact_mut(width * 4).skip(y).take(tall) {
        let end = (x + thick).min(width);
        if x < end {
            row[x * 4..end * 4].as_chunks_mut::<4>().0.fill([r, g, b, 255]);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn lo_transparente_deja_ver_la_pagina() {
        let mut row = [10, 20, 30, 255, 10, 20, 30, 255, 200, 200, 200, 255];
        lay_over(&mut row, &[0, 0, 0, 0, 1, 2, 3, 255, 64, 0, 0, 128]);
        assert_eq!(row, [10, 20, 30, 255, 1, 2, 3, 255, 164, 100, 100, 255]);
    }
}
