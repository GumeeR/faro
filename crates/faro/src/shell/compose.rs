//! Colocar en la ventana lo que han dibujado la página y la interfaz. De juntarlo se encarga el sistema.

use faro_window::{Bar, Level, Scene};

use super::*;

impl Browser {
    /// La primera fila de píxeles de la página.
    pub(super) fn top_row(&self) -> usize {
        (self.top() * self.scale).round() as usize
    }

    /// Enseña lo que haya cambiado: la página, con la interfaz encima.
    pub(super) fn refresh(&mut self, window: &Window) {
        if !std::mem::take(&mut self.is_dirty) {
            return;
        }
        self.look_through();
        let films = self.films();
        window.show(&self.scene(&films, window.scale()));
        let (depth, rows) = (self.tab().map_or(0.0, |tab| tab.depth), std::mem::take(&mut self.changed));
        if let Some(notebook) = &mut self.notebook {
            notebook.frame(depth, rows);
        }
    }

    /// Lo que se tiene que estar viendo, juntado aquí: para comprobar que es lo que enseña el sistema.
    pub(super) fn composed(&self, window: &Window, films: &[Film]) -> Vec<u8> {
        self.scene(films, window.scale()).draw(window.pixel_size())
    }

    /// Lo que hay en la ventana, de abajo arriba.
    fn scene<'a>(&'a self, films: &'a [Film], scale: f64) -> Scene<'a> {
        let (tab, top) = (self.tab(), self.top_row());
        let page = tab.and_then(|tab| tab.frame.as_ref());
        let part = page.zip(tab.and_then(|tab| tab.part));
        let is_blinking = self.is_focused && self.is_caret_on;
        let caret = self.side(self.focus).filter(|_| is_blinking).and_then(|side| side.caret);
        let caret = caret.map(|caret| line(&caret, if self.focus == Part::Page { self.top() } else { 0.0 }, scale));
        // Encima de un vídeo que ocupa toda la pantalla, una capa en la que no hay nada también cuesta.
        let cover = self.interface.as_ref().and_then(|side| side.frame.as_ref()).filter(|_| !self.is_clear());
        Scene {
            empty: if self.taste.is_dark { [0x1c, 0x1c, 0x1f] } else { [255; 3] },
            films,
            levels: [
                Level { shown: page, top, bar: part.map(|(page, part)| thumb(page.size(), top, part, scale)) },
                // La interfaz. Casi toda deja ver la página.
                Level { shown: cover, top: 0, bar: caret },
            ],
        }
    }

    /// Los vídeos de la página colocados en la ventana, cada uno con su última imagen.
    pub(super) fn films(&self) -> Vec<Film> {
        let top = self.top_row() as f64;
        self.tab().map(|tab| tab.films.iter().filter_map(|film| film.now(top)).collect()).unwrap_or_default()
    }
}

/// La raya de escribir. `top` es dónde empieza, en puntos, lo que se está escribiendo.
fn line(caret: &Caret, top: f64, scale: f64) -> Bar {
    let at = |v: f64| (v * scale).round().max(0.0);
    let [r, g, b, _] = caret.color.to_rgba8();
    let [x, y, height] = [caret.rect.x, caret.rect.y, caret.rect.height].map(f64::from);
    Bar { rect: [at(x), at(y + top), at(1.0).max(1.0), at(height)], radius: 0.0, color: [r, g, b, 255] }
}

/// La barra que dice por dónde se va en una página que mide eso en la pantalla y empieza en la fila `top`.
fn thumb((width, height): (usize, usize), top: usize, (from, size): (f32, f32), scale: f64) -> Bar {
    let (from, size) = (f64::from(from), f64::from(size));
    let (gap, thick) = (2.0 * scale, 6.0 * scale);
    let track = height as f64 - 2.0 * gap;
    // Con una página muy larga no se queda en nada, así que recorre menos.
    let length = (track * size).max(36.0 * scale).round();
    let start = (gap + (track - length) * (from / (1.0 - size)).clamp(0.0, 1.0)).round();
    let rect = [(width as f64 - gap - thick).max(0.0).round(), top as f64 + start, thick, length];
    // Un gris que se distingue de lo claro y de lo oscuro.
    Bar { rect, radius: thick / 2.0, color: [124, 124, 124, 144] }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn la_barra_dice_por_donde_se_va() {
        let place = |from, size| {
            let Bar { rect: [x, y, width, height], .. } = thumb((1000, 600), 84, (from, size), 2.0);
            [x, y, width, height]
        };
        assert_eq!(place(0.0, 0.5), [984.0, 88.0, 12.0, 296.0]);
        assert_eq!(place(0.5, 0.5), [984.0, 384.0, 12.0, 296.0], "al final, y sin tocar el borde");
        assert_eq!(place(0.0, 0.001)[3], 72.0, "por larga que sea la página");
        let end = place(0.999, 0.001);
        assert_eq!(end[1] + end[3], 84.0 + 596.0);
    }
}
