//! Cobertura de una fila de píxeles: qué parte de cada uno tapa una figura.
//!
//! Es el idioma común del rasterizador, los recortes y las máscaras. Una fila es una lista de tramos: los interiores, que
//! suelen ser largos, llevan una sola cobertura y se pintan de un golpe; los bordes llevan un byte por píxel.

use std::ops::Range;

use crate::pixel::mul255;
use crate::scratch::{make_room, recycle};

/// Tramo de una fila, en coordenadas de la superficie. Lo que no está en ningún tramo tiene cobertura cero.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct Span {
    start: i32,
    end: i32,
    kind: Kind,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Kind {
    Solid(u8),
    /// Posición de la cobertura del primer píxel en los bytes de la fila.
    Bytes(u32),
}

/// Cobertura de un tramo.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Cover<'a> {
    /// La misma en todos los píxeles.
    Solid(u8),
    /// Una por píxel.
    Bytes(&'a [u8]),
}

impl<'a> Cover<'a> {
    /// La de `len` píxeles a partir del que está en la posición `at` del tramo.
    pub fn slice(self, at: usize, len: usize) -> Cover<'a> {
        match self {
            Cover::Solid(alpha) => Cover::Solid(alpha),
            Cover::Bytes(bytes) => Cover::Bytes(&bytes[at..at + len]),
        }
    }

    /// Multiplicada por una opacidad. `buffer` guarda el resultado cuando hay un valor por píxel.
    pub fn dim(self, alpha: u8, buffer: &'a mut Vec<u8>) -> Cover<'a> {
        match self {
            _ if alpha == 255 => self,
            Cover::Solid(cover) => Cover::Solid(mul255(cover, alpha)),
            Cover::Bytes(bytes) => {
                buffer.clear();
                buffer.extend(bytes.iter().map(|&v| mul255(v, alpha)));
                Cover::Bytes(buffer)
            }
        }
    }
}

/// Una fila que se está construyendo: tramos de izquierda a derecha y sin solaparse.
#[derive(Debug, Clone, Default)]
pub(crate) struct Row {
    spans: Vec<Span>,
    bytes: Vec<u8>,
}

/// Una fila para leer.
#[derive(Debug, Clone, Copy)]
pub(crate) struct RowRef<'a> {
    spans: &'a [Span],
    bytes: &'a [u8],
}

/// Un interior más corto que esto entre dos bordes se guarda como bytes: pintar un tramo de más cuesta más que esos
/// píxeles.
const SHORT: i32 = 8;

impl Row {
    /// Deja la fila vacía y conserva la memoria.
    pub fn clear(&mut self) {
        self.spans.clear();
        self.bytes.clear();
    }

    /// Vacía la fila y conserva su memoria, si no es demasiada.
    pub fn recycle(&mut self) {
        self.clear();
        recycle(&mut self.spans);
        recycle(&mut self.bytes);
    }

    /// La fila para leer.
    pub fn view(&self) -> RowRef<'_> {
        RowRef { spans: &self.spans, bytes: &self.bytes }
    }

    /// Añade un tramo de cobertura constante. Vacío o con cobertura cero no añade nada.
    pub fn push_solid(&mut self, start: i32, end: i32, alpha: u8) {
        if start >= end || alpha == 0 {
            return;
        }
        if end - start < SHORT && self.extends_bytes(start) {
            self.push_bytes(start, (end - start) as usize).fill(alpha);
        } else {
            self.spans.push(Span { start, end, kind: Kind::Solid(alpha) });
        }
    }

    /// Añade un tramo de `len` píxeles con una cobertura por cada uno, y la devuelve a cero para rellenarla.
    pub fn push_bytes(&mut self, start: i32, len: usize) -> &mut [u8] {
        let offset = self.bytes.len();
        self.bytes.resize(offset + len, 0);
        let end = start + len as i32;
        if self.extends_bytes(start) {
            self.spans.last_mut().expect("extends_bytes ha mirado el último").end = end;
        } else if len > 0 {
            self.spans.push(Span { start, end, kind: Kind::Bytes(offset as u32) });
        }
        &mut self.bytes[offset..]
    }

    /// Verdadero si el último tramo es de bytes y acaba en `start`: lo que se añada es su continuación.
    fn extends_bytes(&self, start: i32) -> bool {
        matches!(self.spans.last(), Some(Span { end, kind: Kind::Bytes(_), .. }) if *end == start)
    }
}

impl<'a> RowRef<'a> {
    /// Primera columna cubierta y la siguiente a la última.
    pub fn extent(self) -> Option<Range<i32>> {
        Some(self.spans.first()?.start..self.spans.last()?.end)
    }

    /// Los tramos: principio, final y cobertura.
    pub fn spans(self) -> impl Iterator<Item = (i32, i32, Cover<'a>)> {
        self.spans.iter().map(move |s| (s.start, s.end, self.cover(s, s.start, s.end)))
    }

    /// La cobertura de la parte `start..end` de un tramo.
    fn cover(self, span: &Span, start: i32, end: i32) -> Cover<'a> {
        match span.kind {
            Kind::Solid(alpha) => Cover::Solid(alpha),
            Kind::Bytes(offset) => {
                let from = offset as usize + (start - span.start) as usize;
                Cover::Bytes(&self.bytes[from..from + (end - start) as usize])
            }
        }
    }

    /// Escribe en `out` la cobertura de cada píxel entre las columnas `left` y `right`.
    pub fn expand(self, left: i32, right: i32, out: &mut Vec<u8>) {
        out.clear();
        out.resize((right - left) as usize, 0);
        for (start, end, cover) in self.spans() {
            let (from, to) = (start.max(left), end.min(right));
            if from < to {
                let out = &mut out[(from - left) as usize..(to - left) as usize];
                match cover.slice((from - start) as usize, (to - from) as usize) {
                    Cover::Solid(alpha) => out.fill(alpha),
                    Cover::Bytes(bytes) => out.copy_from_slice(bytes),
                }
            }
        }
    }

    /// Escribe en `out` el producto de dos filas: la parte de `self` que deja ver `clip`.
    pub fn intersect(self, clip: RowRef<'_>, out: &mut Row) {
        out.clear();
        let (mut i, mut j) = (0, 0);
        while let (Some(a), Some(b)) = (self.spans.get(i), clip.spans.get(j)) {
            let (start, end) = (a.start.max(b.start), a.end.min(b.end));
            if start < end {
                match (self.cover(a, start, end), clip.cover(b, start, end)) {
                    (Cover::Solid(x), Cover::Solid(y)) => out.push_solid(start, end, mul255(x, y)),
                    (Cover::Solid(k), Cover::Bytes(bytes)) | (Cover::Bytes(bytes), Cover::Solid(k)) => {
                        let row = out.push_bytes(start, bytes.len());
                        row.iter_mut().zip(bytes).for_each(|(o, &v)| *o = mul255(v, k));
                    }
                    (Cover::Bytes(x), Cover::Bytes(y)) => {
                        let row = out.push_bytes(start, x.len());
                        row.iter_mut().zip(x.iter().zip(y)).for_each(|(o, (&x, &y))| *o = mul255(x, y));
                    }
                }
            }
            if a.end < b.end { i += 1 } else { j += 1 }
        }
    }

    /// Escribe en `out` lo que le falta a la fila para cubrir del todo `left..right`, que ha de contenerla.
    pub fn invert(self, left: i32, right: i32, out: &mut Row) {
        out.clear();
        let mut x = left;
        for (start, end, cover) in self.spans() {
            out.push_solid(x, start, 255);
            match cover {
                Cover::Solid(alpha) => out.push_solid(start, end, 255 - alpha),
                Cover::Bytes(bytes) => {
                    out.push_bytes(start, bytes.len()).iter_mut().zip(bytes).for_each(|(o, &v)| *o = 255 - v);
                }
            }
            x = end;
        }
        out.push_solid(x, right, 255);
    }
}

/// Filas guardadas una detrás de otra, para los recortes.
#[derive(Debug, Clone, Default)]
pub(crate) struct Rows {
    top: i32,
    /// Dónde acaban los tramos y los bytes de cada fila.
    ends: Vec<[usize; 2]>,
    spans: Vec<Span>,
    bytes: Vec<u8>,
}

impl Rows {
    /// Sin filas; la primera que se añada será la `top`.
    pub fn new(top: i32) -> Rows {
        Rows { top, ..Rows::default() }
    }

    /// Añade la fila siguiente.
    pub fn push(&mut self, row: RowRef<'_>) {
        make_room(&mut self.spans, row.spans.len());
        make_room(&mut self.bytes, row.bytes.len());
        self.spans.extend_from_slice(row.spans);
        self.bytes.extend_from_slice(row.bytes);
        self.ends.push([self.spans.len(), self.bytes.len()]);
    }

    /// Una fila. Las que no se han guardado están vacías.
    pub fn get(&self, y: i32) -> RowRef<'_> {
        let Some(&[spans, bytes]) = usize::try_from(y - self.top).ok().and_then(|i| self.ends.get(i)) else {
            return RowRef { spans: &[], bytes: &[] };
        };
        let [first_span, first_byte] = if y == self.top { [0, 0] } else { self.ends[(y - self.top) as usize - 1] };
        RowRef { spans: &self.spans[first_span..spans], bytes: &self.bytes[first_byte..bytes] }
    }
}

/// Figura que sabe decir su cobertura fila a fila.
pub(crate) trait Shape {
    /// Filas en las que puede cubrir algo.
    fn rows(&self) -> Range<i32>;

    /// Añade a `out` la cobertura de la fila `y` entre las columnas `left` y `right`. Las filas se piden en orden
    /// creciente, aunque se pueden saltar.
    fn row(&mut self, y: i32, left: i32, right: i32, out: &mut Row);
}

/// Rectángulo de lados paralelos a los ejes, con bordes en cualquier fracción de píxel.
#[derive(Debug, Clone, Copy)]
pub(crate) struct RectShape {
    left: f64,
    top: f64,
    right: f64,
    bottom: f64,
}

impl RectShape {
    /// El rectángulo de bordes `[izquierda, arriba, derecha, abajo]`.
    pub fn new([left, top, right, bottom]: [f64; 4]) -> RectShape {
        RectShape { left, top, right, bottom }
    }
}

/// Qué parte del píxel `i` queda entre `from` y `to`.
fn overlap(i: i32, from: f64, to: f64) -> f64 {
    (to.min(f64::from(i) + 1.0) - from.max(f64::from(i))).clamp(0.0, 1.0)
}

impl Shape for RectShape {
    fn rows(&self) -> Range<i32> {
        crate::vector::floor_i32(self.top)..crate::vector::ceil_i32(self.bottom)
    }

    fn row(&mut self, y: i32, left: i32, right: i32, out: &mut Row) {
        let height = overlap(y, self.top, self.bottom);
        let alpha = |width: f64| (width * height * 255.0 + 0.5) as u8;
        let (first, last) = (crate::vector::floor_i32(self.left), crate::vector::floor_i32(self.right));
        let mut push = |start: i32, end: i32, width: f64| {
            out.push_solid(start.max(left), end.min(right), alpha(width));
        };
        push(first, first.saturating_add(1), overlap(first, self.left, self.right));
        if last > first {
            push(first.saturating_add(1), last, 1.0);
            push(last, last.saturating_add(1), overlap(last, self.left, self.right));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn dense(row: RowRef<'_>, len: i32) -> Vec<u8> {
        let mut out = Vec::new();
        row.expand(0, len, &mut out);
        out
    }

    fn random_row(rng: &mut faro_base::Rng, len: i32) -> Row {
        let (mut row, mut x) = (Row::default(), 0);
        while x < len {
            let end = (x + 1 + rng.below(14) as i32).min(len);
            match rng.below(3) {
                0 => row.push_solid(x, end, rng.u64() as u8),
                1 => row.push_bytes(x, (end - x) as usize).iter_mut().for_each(|v| *v = rng.u64() as u8),
                _ => {}
            }
            x = end;
        }
        row
    }

    #[test]
    fn el_producto_y_el_inverso_son_los_de_cada_pixel() {
        faro_base::rng::check("filas", 500, |rng| {
            let (a, b) = (random_row(rng, 90), random_row(rng, 90));
            let mut out = Row::default();
            a.view().intersect(b.view(), &mut out);
            let (x, y) = (dense(a.view(), 90), dense(b.view(), 90));
            let expected: Vec<u8> = x.iter().zip(&y).map(|(&x, &y)| mul255(x, y)).collect();
            assert_eq!(dense(out.view(), 90), expected);
            a.view().invert(0, 90, &mut out);
            assert_eq!(dense(out.view(), 90), x.iter().map(|v| 255 - v).collect::<Vec<u8>>());
        });
    }

    #[test]
    fn las_filas_guardadas_se_leen_igual() {
        faro_base::rng::check("filas guardadas", 50, |rng| {
            let rows: Vec<Row> = (0..20).map(|_| random_row(rng, 60)).collect();
            let mut store = Rows::new(-5);
            rows.iter().for_each(|r| store.push(r.view()));
            for (i, row) in rows.iter().enumerate() {
                assert_eq!(dense(store.get(i as i32 - 5), 60), dense(row.view(), 60));
            }
            assert!([-6, 15].iter().all(|&y| store.get(y).extent().is_none()));
        });
    }

    #[test]
    fn los_bordes_pegados_forman_un_solo_tramo() {
        let mut row = Row::default();
        row.push_bytes(3, 2).fill(100);
        row.push_solid(5, 8, 255);
        row.push_bytes(8, 1).fill(7);
        row.push_solid(9, 100, 255);
        assert_eq!(row.view().spans().count(), 2);
        assert_eq!(row.view().extent(), Some(3..100));
        assert_eq!(dense(row.view(), 100)[..10], [0, 0, 0, 100, 100, 255, 255, 255, 7, 255]);
    }

    #[test]
    fn un_rectangulo_reparte_su_area() {
        let mut shape = RectShape::new([1.25, 0.5, 4.5, 2.0]);
        assert_eq!(shape.rows(), 0..2);
        let mut row = Row::default();
        shape.row(0, 0, 10, &mut row);
        assert_eq!(dense(row.view(), 6), [0, 96, 128, 128, 64, 0]);
        row.clear();
        shape.row(1, 2, 10, &mut row);
        assert_eq!(dense(row.view(), 6), [0, 0, 255, 255, 128, 0]);
        let mut thin = RectShape::new([2.25, 0.0, 2.5, 1.0]);
        row.clear();
        thin.row(0, 0, 10, &mut row);
        assert_eq!(dense(row.view(), 4), [0, 0, 64, 0]);
    }
}
