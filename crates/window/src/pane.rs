//! Un lienzo que el sistema enseña sin copiarlo.
//!
//! Quien dibuja escribe directamente en la memoria que lee la tarjeta gráfica. Va en franjas, y cuando cambia un trozo a las demás ni se las toca.
//! Mientras se ve una superficie se escribe en otra: si no, se vería a medio cambiar.

use std::ops::Range;
use std::sync::Arc;

use crate::platform::{Held, Surface};

/// Filas de cada franja. Con una pantalla normal o Retina miden un número entero de puntos, y no se ven las juntas.
pub(crate) const STRIP: usize = 128;

/// Un lienzo, en RGBA y con el color ya multiplicado por la opacidad. Se dibuja en él desde cualquier hilo, y lo que queda se le da a
/// [`Window::show`](crate::Window::show).
///
/// ```
/// use faro_window::Pane;
/// let mut pane = Pane::default();
/// // La primera vez hay que dibujarlo todo.
/// let mut draft = pane.draft((300, 200), |_| false).expect("hay memoria");
/// for part in draft.parts(64).1 {
///     part.pixels.fill([255, 0, 0, 255]);
/// }
/// let first = draft.finish(false);
/// // Después, solo las franjas en las que cambia algo. Lo que siga igual en ellas se copia.
/// let mut draft = pane.draft((300, 200), |rows| rows.contains(&150)).expect("hay memoria");
/// let (seen, parts) = draft.parts(64);
/// for part in parts {
///     for (y, row) in part.rows.clone().zip(part.pixels.chunks_mut(part.stride)) {
///         match (150..160).contains(&y) {
///             true => row.fill([0, 0, 255, 255]),
///             false => row[..300].copy_from_slice(seen.row(y).expect("tiene color")),
///         }
///     }
/// }
/// let second = draft.finish(false);
/// assert_eq!([149, 150, 160].map(|y| second.pixel(7, y)), [[255, 0, 0, 255], [0, 0, 255, 255], [255, 0, 0, 255]]);
/// assert_eq!(first.pixel(7, 150), [255, 0, 0, 255], "lo que se dio antes no cambia");
/// ```
#[derive(Debug, Default)]
pub struct Pane {
    size: (usize, usize),
    strips: Vec<Strip>,
    /// Ya se ha terminado algún dibujo de esas medidas.
    is_drawn: bool,
}

/// Una franja de un lienzo.
#[derive(Debug, Default)]
struct Strip {
    /// Lo último que se dio. `None` si era transparente del todo.
    last: Option<Arc<Surface>>,
    /// Las de antes, de la más antigua a la más reciente.
    spare: Vec<Arc<Surface>>,
}

impl Strip {
    /// Una superficie en la que se pueda escribir.
    fn blank(&mut self, (width, height): (usize, usize)) -> Option<Held> {
        /// La que se ve, la que se va a ver y la que se escribe.
        const MOST: usize = 3;
        let is_free = |surface: &Arc<Surface>| Arc::strong_count(surface) == 1 && !surface.is_in_use();
        let surface = match self.spare.iter().position(is_free) {
            Some(at) => self.spare.remove(at),
            None => {
                // Si aún se están viendo todas, aquí se olvida la más antigua, y la suelta quien la tenga cuando acabe con ella.
                if self.spare.len() + 1 >= MOST {
                    self.spare.remove(0);
                }
                Arc::new(Surface::new(width, height)?)
            }
        };
        Held::write(surface)
    }

    /// Pasa a ser lo último.
    fn put(&mut self, surface: Option<Arc<Surface>>) {
        self.spare.extend(std::mem::replace(&mut self.last, surface));
    }
}

impl Pane {
    /// Verdadero si ya tiene un dibujo de esas medidas, del que se puede aprovechar lo que no cambie.
    pub fn has(&self, size: (usize, usize)) -> bool {
        self.is_drawn && self.size == size
    }

    /// Empieza un dibujo de esas medidas. Pregunta de cada franja, por sus filas, si cambia algo en ella; si no tenía ninguno igual de grande,
    /// cambian todas.
    /// `None` si no hay memoria.
    pub fn draft(&mut self, size: (usize, usize), changes: impl Fn(Range<usize>) -> bool) -> Option<Draft<'_>> {
        let is_new = !self.has(size);
        if is_new {
            *self = Pane { size, ..Pane::default() };
            self.strips.resize_with(if size.0 == 0 { 0 } else { size.1.div_ceil(STRIP) }, Strip::default);
        }
        let mut draft = Draft { size, seen: Vec::new(), fresh: Vec::new(), pane: self };
        for (at, strip) in draft.pane.strips.iter_mut().enumerate() {
            let rows = at * STRIP..((at + 1) * STRIP).min(size.1);
            // También hacen falta las que no cambian: de ellas se puede copiar.
            draft.seen.push(strip.last.as_ref().and_then(Held::read));
            let size = (size.0, rows.len());
            draft.fresh.push(if is_new || changes(rows) { Some(strip.blank(size)?) } else { None });
        }
        Some(draft)
    }

    /// Suelta la memoria que no se está viendo. Vuelve a hacer falta en cuanto cambie algo.
    pub fn trim(&mut self) {
        self.strips.iter_mut().for_each(|strip| strip.spare.clear());
    }
}

/// Un dibujo a medio hacer. Si se deja sin terminar, se sigue viendo el de antes.
#[derive(Debug)]
pub struct Draft<'a> {
    pane: &'a mut Pane,
    size: (usize, usize),
    seen: Vec<Option<Held>>,
    /// Las franjas que cambian.
    fresh: Vec<Option<Held>>,
}

impl Draft<'_> {
    /// Lo que se está viendo, y los trozos en los que hay que escribir, de `rows` filas como mucho. Son las franjas que cambian, enteras, y no se
    /// sabe qué hay en ellas.
    pub fn parts(&mut self, rows: usize) -> (Seen<'_>, Vec<Part<'_>>) {
        let (width, rows) = (self.size.0, rows.max(1));
        let mut parts = Vec::new();
        for (at, held) in self.fresh.iter_mut().enumerate() {
            let Some(held) = held else { continue };
            let (stride, top) = (held.stride(), at * STRIP);
            for (i, pixels) in held.pixels_mut().chunks_mut(stride * rows).enumerate() {
                let start = top + i * rows;
                parts.push(Part { rows: start..start + pixels.len().div_ceil(stride), pixels, stride });
            }
        }
        (Seen { strips: &self.seen, width }, parts)
    }

    /// Lo da por terminado. Si `may_be_clear`, las franjas que sean transparentes del todo dejan de ocupar memoria.
    pub fn finish(self, may_be_clear: bool) -> Shown {
        let Draft { pane, size, seen, fresh } = self;
        drop(seen);
        for (strip, held) in pane.strips.iter_mut().zip(fresh) {
            let Some(held) = held else { continue };
            // Lo que sobra a la derecha de cada fila no es de nadie.
            let is_clear = may_be_clear && held.pixels().chunks(held.stride()).all(|row| is_clear(&row[..size.0]));
            let surface = held.release();
            strip.put(if is_clear { None } else { Some(surface) });
        }
        pane.is_drawn = true;
        Shown::new(size, pane.strips.iter().map(|strip| strip.last.clone()).collect())
    }
}

fn is_clear(row: &[[u8; 4]]) -> bool {
    row.iter().fold(0, |all, pixel| all | pixel[3]) == 0
}

/// Lo que se está viendo en un lienzo mientras se dibuja lo siguiente.
#[derive(Debug, Clone, Copy)]
pub struct Seen<'a> {
    strips: &'a [Option<Held>],
    width: usize,
}

impl<'a> Seen<'a> {
    /// Una fila. `None` si no hay nada en ella, porque es transparente o porque el lienzo medía otra cosa.
    pub fn row(&self, y: usize) -> Option<&'a [[u8; 4]]> {
        let held = self.strips.get(y / STRIP)?.as_ref()?;
        held.pixels().get(y % STRIP * held.stride()..)?.get(..self.width)
    }
}

/// Unas filas seguidas en las que se puede escribir.
#[derive(Debug)]
pub struct Part<'a> {
    /// Cuáles son.
    pub rows: Range<usize>,
    /// Sus puntos, desde el primero de la primera.
    pub pixels: &'a mut [[u8; 4]],
    /// Cuántos hay de una fila a la siguiente. Los que sobran al final de cada una no se ven.
    pub stride: usize,
}

/// Un dibujo terminado. Copiarlo no copia los puntos.
#[derive(Debug, Clone)]
pub struct Shown {
    size: (usize, usize),
    strips: Vec<Option<Arc<Surface>>>,
}

impl Shown {
    pub(crate) fn new(size: (usize, usize), strips: Vec<Option<Arc<Surface>>>) -> Shown {
        Shown { size, strips }
    }

    /// Sus franjas, de arriba abajo. Las que no tienen nada son transparentes.
    pub(crate) fn strips(&self) -> &[Option<Arc<Surface>>] {
        &self.strips
    }

    /// Su anchura y su altura.
    pub fn size(&self) -> (usize, usize) {
        self.size
    }

    /// Cuántas filas están en franjas que no son las mismas que en otro dibujo.
    pub fn rows_unlike(&self, old: Option<&Shown>) -> usize {
        let old = old.filter(|old| old.size == self.size);
        let is_same = |at: usize, strip: &Option<Arc<Surface>>| {
            old.is_some_and(|old| old.strips[at].as_ref().map(Arc::as_ptr) == strip.as_ref().map(Arc::as_ptr))
        };
        let other = self.strips.iter().enumerate().filter(|(at, strip)| !is_same(*at, strip));
        other.map(|(at, _)| STRIP.min(self.size.1 - at * STRIP)).sum()
    }

    /// Un punto. Transparente fuera de él.
    pub fn pixel(&self, x: usize, y: usize) -> [u8; 4] {
        let strip =
            self.strips.get(y / STRIP).and_then(|strip| Held::read(strip.as_ref()?)).filter(|_| x < self.size.0);
        strip.and_then(|held| held.pixels().get(y % STRIP * held.stride() + x).copied()).unwrap_or_default()
    }

    /// No hay nada dibujado: es transparente de arriba abajo.
    pub fn is_clear(&self) -> bool {
        let width = self.size.0;
        self.strips.iter().flatten().all(|strip| {
            let held = Held::read(strip);
            held.is_some_and(|held| {
                held.pixels().chunks(held.stride()).all(|row| row[..width].iter().all(|pixel| pixel[3] == 0))
            })
        })
    }

    /// Todos los puntos, por filas. Los copia, así que es solo para comprobar.
    pub fn pixels(&self) -> Vec<[u8; 4]> {
        let mut out = vec![[0; 4]; self.size.0 * self.size.1];
        let strips = out.chunks_mut((self.size.0 * STRIP).max(1)).zip(&self.strips);
        for (to, held) in strips.filter_map(|(to, strip)| Some((to, Held::read(strip.as_ref()?)?))) {
            for (to, from) in to.chunks_mut(self.size.0).zip(held.pixels().chunks(held.stride())) {
                to.copy_from_slice(&from[..to.len()]);
            }
        }
        out
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Pone de un color esas filas y deja las demás como estaban.
    fn paint(pane: &mut Pane, size: (usize, usize), rows: Range<usize>, color: [u8; 4]) -> Shown {
        let is_touched = |own: Range<usize>| rows.start < own.end && own.start < rows.end;
        let mut draft = pane.draft(size, is_touched).expect("hay memoria");
        let (seen, parts) = draft.parts(50);
        for part in parts {
            for (y, row) in part.rows.clone().zip(part.pixels.chunks_mut(part.stride)) {
                match seen.row(y).filter(|_| !rows.contains(&y)) {
                    Some(old) => row[..size.0].copy_from_slice(old),
                    None => row[..size.0].fill(if rows.contains(&y) { color } else { [0; 4] }),
                }
            }
        }
        draft.finish(true)
    }

    #[test]
    fn cada_dibujo_parte_del_anterior() {
        let (mut pane, size) = (Pane::default(), (101, 300));
        let mut expected = vec![[0; 4]; size.0 * size.1];
        let mut old: Vec<(Shown, Vec<[u8; 4]>)> = Vec::new();
        for step in 0..40u8 {
            let (start, len) = (usize::from(step) * 67 % 300, usize::from(step) * 13 % 90 + 1);
            let rows = start..(start + len).min(300);
            let color = if step % 5 == 4 { [0; 4] } else { [step, 1, 2, 255] };
            let shown = paint(&mut pane, size, rows.clone(), color);
            expected[rows.start * size.0..rows.end * size.0].fill(color);
            assert!(shown.pixels() == expected, "paso {step}");
            old.push((shown, expected.clone()));
            // Mientras alguien tenga un dibujo, no se escribe en él.
            assert!(old.iter().all(|(shown, pixels)| shown.pixels() == *pixels), "paso {step}");
            if old.len() > 3 {
                old.remove(0);
            }
        }
    }

    #[test]
    fn lo_transparente_no_ocupa_nada() {
        let (mut pane, size) = (Pane::default(), (40, 400));
        let shown = paint(&mut pane, size, 130..140, [9; 4]);
        assert_eq!(shown.strips.iter().map(Option::is_some).collect::<Vec<_>>(), [false, true, false, false]);
        assert_eq!(
            [shown.pixel(39, 139), shown.pixel(39, 140), shown.pixel(40, 139), shown.pixel(0, 900)],
            [[9; 4], [0; 4], [0; 4], [0; 4]]
        );
        let shown = paint(&mut pane, size, 100..150, [0; 4]);
        assert!(shown.strips.iter().all(Option::is_none) && shown.pixels().iter().all(|pixel| *pixel == [0; 4]));
        pane.trim();
        assert!(pane.strips.iter().all(|strip| strip.last.is_none() && strip.spare.is_empty()));
    }

    #[test]
    fn no_guarda_mas_de_las_que_hacen_falta() {
        let (mut pane, size) = (Pane::default(), (64, 128));
        for step in 0..20 {
            paint(&mut pane, size, 0..128, [step, 0, 0, 255]);
            assert!(pane.strips[0].spare.len() < 3);
        }
        // Quien no suelta lo que se le da obliga a tener más.
        let held: Vec<_> = (0..6).map(|step| paint(&mut pane, size, 0..128, [step, 0, 0, 255])).collect();
        assert!(held.iter().enumerate().all(|(step, shown)| shown.pixel(0, 0) == [step as u8, 0, 0, 255]));
        drop(held);
        pane.trim();
        assert!(pane.strips[0].spare.is_empty() && pane.strips[0].last.is_some());
    }

    #[test]
    fn se_sabe_cuanto_ha_cambiado() {
        let (mut pane, size) = (Pane::default(), (20, 300));
        let first = paint(&mut pane, size, 0..300, [1, 2, 3, 255]);
        assert_eq!([first.rows_unlike(None), first.rows_unlike(Some(&first))], [300, 0]);
        let second = paint(&mut pane, size, 290..291, [9, 9, 9, 255]);
        assert_eq!(second.rows_unlike(Some(&first)), 300 - 2 * STRIP, "solo la última franja, que es más corta");
        let other = paint(&mut Pane::default(), (20, 200), 0..0, [0; 4]);
        assert_eq!(other.rows_unlike(Some(&second)), 200, "medía otra cosa");
    }

    #[test]
    fn dejarlo_a_medias_no_cambia_nada() {
        let (mut pane, size) = (Pane::default(), (10, 200));
        let first = paint(&mut pane, size, 0..200, [1, 2, 3, 255]);
        let mut draft = pane.draft(size, |_| true).expect("hay memoria");
        draft.parts(9).1.into_iter().for_each(|part| part.pixels.fill([7; 4]));
        drop(draft);
        assert!(paint(&mut pane, size, 0..0, [0; 4]).pixels() == first.pixels());
        for size in [(0, 50), (50, 0)] {
            assert!(pane.draft(size, |_| true).expect("no hace falta memoria").finish(true).pixels().is_empty());
        }
    }
}
