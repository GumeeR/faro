//! Lo que se pone en la ventana. El sistema junta cada cosa con las demás, y ninguna pasa por la memoria de otra.

use std::sync::Arc;

use faro_codec::Frame;

use crate::pane::Shown;

/// Lo que se ve en la ventana, de abajo arriba: un color, los vídeos y dos lienzos.
#[derive(Debug, Clone, Copy, Default)]
pub struct Scene<'a> {
    /// El color de lo que no tapa nadie: rojo, verde y azul.
    pub empty: [u8; 3],
    /// Los vídeos. Se ven por donde los lienzos sean transparentes, y son siempre todos los que hay.
    pub films: &'a [Film],
    /// Los lienzos, de abajo arriba.
    pub levels: [Level<'a>; 2],
}

/// Un lienzo en la ventana, y un rectángulo encima.
#[derive(Debug, Clone, Copy, Default)]
pub struct Level<'a> {
    /// El lienzo, si hay algo que enseñar.
    pub shown: Option<&'a Shown>,
    /// La fila de la ventana en la que empieza.
    pub top: usize,
    /// Lo que va encima de él.
    pub bar: Option<Bar>,
}

/// Un rectángulo de un color.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Bar {
    /// Izquierda, arriba, anchura y altura, en píxeles de la ventana.
    pub rect: [f64; 4],
    /// El radio de sus esquinas.
    pub radius: f64,
    /// Rojo, verde, azul y opacidad, sin multiplicar.
    pub color: [u8; 4],
}

/// Un fotograma y su sitio.
#[derive(Clone, Debug)]
pub struct Film {
    /// La imagen, en la memoria del chip que la ha descodificado.
    pub frame: Arc<Frame>,
    /// Izquierda, arriba, anchura y altura, en píxeles de la ventana.
    pub rect: [f64; 4],
}

impl Scene<'_> {
    /// La misma imagen que junta el sistema, hecha punto por punto: RGBA, por filas. Es lenta, y solo para comprobar.
    pub fn draw(&self, (width, height): (usize, usize)) -> Vec<u8> {
        let mut out = vec![[0; 4]; width * height];
        for Level { shown, top, bar } in &self.levels {
            if let Some(shown) = shown.filter(|shown| shown.size().0 > 0 && width > 0) {
                let from = shown.pixels();
                let rows = out.chunks_exact_mut(width).skip(*top);
                rows.zip(from.chunks_exact(shown.size().0)).for_each(|(row, from)| lay_over(row, from));
            }
            if let Some(bar) = bar.filter(|_| width > 0) {
                out.chunks_exact_mut(width).enumerate().for_each(|(y, row)| bar.lay_over(row, y));
            }
        }
        let mut out = out.into_flattened();
        self.films.iter().rev().for_each(|film| film.lay_under(&mut out, width));
        let [r, g, b] = self.empty;
        out.as_chunks_mut::<4>().0.iter_mut().for_each(|pixel| lay_under(pixel, [r, g, b, 255]));
        out
    }
}

/// Lo que queda de `value` con esa opacidad.
fn scaled(value: u8, by: u32) -> u32 {
    (u32::from(value) * by + 127) / 255
}

/// Pone una fila premultiplicada encima de otra.
fn lay_over(row: &mut [[u8; 4]], over: &[[u8; 4]]) {
    for (under, over) in row.iter_mut().zip(over) {
        let below = std::mem::replace(under, *over);
        lay_under(under, below);
    }
}

/// Pone un punto premultiplicado debajo de otro.
fn lay_under(over: &mut [u8; 4], under: [u8; 4]) {
    let rest = 255 - u32::from(over[3]);
    for (over, under) in over.iter_mut().zip(under) {
        *over = (u32::from(*over) + scaled(under, rest)).min(255) as u8;
    }
}

impl Bar {
    /// Pone encima de la fila `y` de la ventana lo que le toca.
    fn lay_over(&self, row: &mut [[u8; 4]], y: usize) {
        let [left, top, width, height] = self.rect;
        let (y, radius) = (y as f64 + 0.5, self.radius.min(width / 2.0).min(height / 2.0));
        let [r, g, b, a] = self.color;
        for (x, under) in row.iter_mut().enumerate() {
            let x = x as f64 + 0.5;
            // Cuánto hay desde su borde hasta el centro del punto.
            let (dx, dy) =
                ((left + radius - x).max(x - left - width + radius), (top + radius - y).max(y - top - height + radius));
            let far = if dx > 0.0 && dy > 0.0 { dx.hypot(dy) } else { dx.max(dy) };
            let seen = (radius - far + 0.5).clamp(0.0, 1.0);
            if seen > 0.0 {
                let alpha = (f64::from(a) * seen).round() as u32;
                lay_over(
                    std::slice::from_mut(under),
                    &[[scaled(r, alpha) as u8, scaled(g, alpha) as u8, scaled(b, alpha) as u8, alpha as u8]],
                );
            }
        }
    }
}

impl Film {
    /// Lo pone debajo de una imagen premultiplicada de filas de `width` píxeles: se ve por donde sea transparente.
    pub fn lay_under(&self, pixels: &mut [u8], width: usize) {
        let [x, y, w, h] = self.rect;
        let (from, own_width, own_height) =
            (self.frame.to_rgba(), self.frame.width as usize, self.frame.height as usize);
        if from.len() != own_width * own_height * 4 || from.is_empty() || w <= 0.0 || h <= 0.0 {
            return;
        }
        for (row, line) in pixels.chunks_exact_mut(width * 4).enumerate() {
            let v = (row as f64 + 0.5 - y) / h;
            if !(0.0..1.0).contains(&v) {
                continue;
            }
            let source = (v * own_height as f64) as usize * own_width;
            for (column, over) in line.as_chunks_mut::<4>().0.iter_mut().enumerate() {
                let u = (column as f64 + 0.5 - x) / w;
                if over[3] < 255 && (0.0..1.0).contains(&u) {
                    let at = (source + (u * own_width as f64) as usize) * 4;
                    lay_under(over, [from[at], from[at + 1], from[at + 2], from[at + 3]]);
                }
            }
        }
    }
}

impl PartialEq for Film {
    /// El mismo fotograma, y no solo uno igual.
    fn eq(&self, other: &Film) -> bool {
        Arc::ptr_eq(&self.frame, &other.frame) && self.rect == other.rect
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::Pane;

    fn plain(size: (usize, usize), color: [u8; 4]) -> Shown {
        let mut pane = Pane::default();
        let mut draft = pane.draft(size, |_| true).expect("hay memoria");
        draft.parts(64).1.into_iter().for_each(|part| part.pixels.fill(color));
        draft.finish(true)
    }

    #[test]
    fn cada_cosa_tapa_lo_que_tiene_debajo() {
        let (page, cover) = (plain((3, 3), [200, 200, 200, 255]), plain((4, 2), [64, 0, 0, 128]));
        let bar = Bar { rect: [1.0, 2.0, 1.0, 9.0], radius: 0.0, color: [0, 0, 255, 255] };
        let levels =
            [Level { shown: Some(&page), top: 1, bar: Some(bar) }, Level { shown: Some(&cover), top: 0, bar: None }];
        let drawn = Scene { empty: [10, 20, 30], films: &[], levels }.draw((4, 5));
        let at = |x: usize, y: usize| <[u8; 4]>::try_from(&drawn[(y * 4 + x) * 4..][..4]).expect("son cuatro");
        // El color del fondo bajo la interfaz, la página bajo ella, la página sola, la barra y el fondo.
        let expected =
            [[69, 10, 15, 255], [164, 100, 100, 255], [200, 200, 200, 255], [0, 0, 255, 255], [10, 20, 30, 255]];
        assert_eq!([at(0, 0), at(0, 1), at(0, 2), at(1, 2), at(3, 4)], expected);
    }

    #[test]
    fn las_esquinas_son_redondas() {
        let bar = Bar { rect: [0.0, 0.0, 8.0, 20.0], radius: 4.0, color: [0, 0, 0, 255] };
        let levels = [Level { bar: Some(bar), ..Level::default() }, Level::default()];
        let drawn = Scene { empty: [255; 3], films: &[], levels }.draw((8, 20));
        let at = |x: usize, y: usize| drawn[(y * 8 + x) * 4];
        assert!(at(0, 0) == 255 && at(4, 0) < 20 && at(0, 10) == 0 && at(7, 19) == 255 && (1..255).contains(&at(1, 1)));
    }
}
