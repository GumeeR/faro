//! Máscaras de 8 bits: figuras ya rasterizadas que se dibujan muchas veces, como las letras.

use std::fmt;
use std::ops::Range;

use faro_base::{Affine, FillRule, Path, Point, Rect};

use crate::coverage::{Row, Shape};
use crate::raster::{self, Trace, View};
use crate::rect::{enclosing, shift};
use crate::scratch::{Loan, Scratch};
use crate::vector::Matrix;

/// Cobertura de una figura, un byte por píxel, con su posición respecto a un origen.
///
/// Para una letra, el origen es el punto de la línea base donde empieza. Como la figura se rasteriza en una posición
/// concreta, cada fracción de píxel necesita su propia máscara; con cuatro por eje ya no se aprecia el salto.
#[derive(Clone, PartialEq, Eq)]
pub struct Mask {
    rect: Rect<i32>,
    data: Vec<u8>,
}

impl Mask {
    /// El lado más largo que puede tener una máscara. Una letra mayor se dibuja como trazado.
    pub const MAX_SIDE: i32 = 4096;

    /// Máscara con la cobertura dada, por filas. `None` si no hay un byte por píxel de `rect`.
    pub fn new(rect: Rect<i32>, data: Vec<u8>) -> Option<Mask> {
        let len = usize::try_from(rect.width).ok()?.checked_mul(usize::try_from(rect.height).ok()?)?;
        (data.len() == len).then_some(Mask { rect, data })
    }

    /// Rasteriza un trazado transformado. Un trazado vacío, con `NaN` o que mide más de [`MAX_SIDE`](Self::MAX_SIDE) da una
    /// máscara vacía.
    pub fn from_path(path: &Path, rule: FillRule, m: &Affine) -> Mask {
        let empty = Mask { rect: Rect::default(), data: Vec::new() };
        let m = Matrix::from(m);
        let Some(bounds) = path.bounds() else { return empty };
        let edges = m.apply_rect(&bounds);
        let rect = enclosing(edges);
        let fits = rect.width.max(rect.height) <= Mask::MAX_SIDE && edges.iter().all(|v| v.is_finite());
        if !fits || rect.is_empty() {
            return empty;
        }
        let (mut scratch, view) = (Loan::new(), View::new(&rect, 1.0));
        let Scratch { scanner, row, bytes: line, .. } = &mut *scratch;
        let mut shape = Trace::new(scanner, raster::fill(path, &m, &view), rule, rect, &view);
        let width = rect.width as usize;
        let mut data = vec![0; width * rect.height as usize];
        for y in shape.rows() {
            row.clear();
            shape.row(y, rect.x, rect.right(), row);
            row.view().expand(rect.x, rect.right(), line);
            data[(y - rect.y) as usize * width..][..width].copy_from_slice(line);
        }
        Mask { rect, data }
    }

    /// Dónde cae la máscara respecto a su origen.
    pub fn rect(&self) -> Rect<i32> {
        self.rect
    }

    /// La cobertura, por filas.
    pub fn data(&self) -> &[u8] {
        &self.data
    }
}

impl fmt::Debug for Mask {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "Mask({:?})", self.rect)
    }
}

/// Una máscara puesta en un sitio de la superficie.
pub(crate) struct PlacedMask<'a> {
    pub mask: &'a Mask,
    pub at: Point<i32>,
}

impl PlacedMask<'_> {
    /// La zona de la superficie que ocupa.
    pub fn area(&self) -> Rect<i32> {
        shift(self.mask.rect, [self.at.x, self.at.y])
    }

    /// La cobertura de una fila de la superficie entre dos columnas que la máscara contiene.
    pub fn line(&self, y: i32, left: i32, right: i32) -> &[u8] {
        let r = self.mask.rect;
        let start = (y - self.at.y - r.y) as usize * r.width as usize + (left - self.at.x - r.x) as usize;
        &self.mask.data[start..start + (right - left) as usize]
    }
}

impl Shape for PlacedMask<'_> {
    fn rows(&self) -> Range<i32> {
        let area = self.area();
        area.y..area.bottom()
    }

    fn row(&mut self, y: i32, left: i32, right: i32, out: &mut Row) {
        let area = self.area();
        let (start, end) = (area.x.max(left), area.right().min(right));
        if start < end {
            let line = self.line(y, start, end);
            out.push_bytes(start, line.len()).copy_from_slice(line);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn la_fraccion_de_pixel_cambia_la_mascara() {
        let square = Path::rect(Rect::new(0.0, -2.0, 2.0, 2.0));
        let at = |x: f32, y: f32| Mask::from_path(&square, FillRule::NonZero, &Affine::translate(x, y));
        let whole = at(5.0, 0.0);
        assert_eq!((whole.rect(), whole.data()), (Rect::new(5, -2, 2, 2), &[255; 4][..]));
        let shifted = at(0.25, 0.5);
        assert_eq!(shifted.rect(), Rect::new(0, -2, 3, 3));
        assert_eq!(shifted.data(), [96, 128, 32, 191, 255, 64, 96, 128, 32]);
    }

    #[test]
    fn lo_que_no_se_puede_rasterizar_da_una_mascara_vacia() {
        let side = Mask::MAX_SIDE as f32;
        let empty = |path: &Path, m: Affine| {
            let mask = Mask::from_path(path, FillRule::NonZero, &m);
            assert_eq!((mask.rect(), mask.data().len()), (Rect::default(), 0), "{path:?}");
        };
        empty(&Path::new(), Affine::IDENTITY);
        empty(&Path::rect(Rect::new(0.0, 0.0, side + 1.0, 1.0)), Affine::IDENTITY);
        empty(&Path::rect(Rect::new(0.0, 0.0, 1.0, 1.0)), Affine::scale(1e9, 1e9));
        empty(&Path::rect(Rect::new(f32::NAN, 0.0, 1.0, 1.0)), Affine::IDENTITY);
        empty(&Path::rect(Rect::new(0.0, 0.0, 1.0, 1.0)), Affine::scale(0.0, 1.0));
        let widest = Mask::from_path(&Path::rect(Rect::new(0.0, 0.0, side, 1.0)), FillRule::NonZero, &Affine::IDENTITY);
        assert_eq!(widest.rect().width, Mask::MAX_SIDE);
    }

    #[test]
    fn hace_falta_un_byte_por_pixel() {
        assert!(Mask::new(Rect::new(0, 0, 3, 2), vec![0; 6]).is_some());
        assert!(Mask::new(Rect::new(0, 0, 3, 2), vec![0; 5]).is_none());
        assert!(Mask::new(Rect::new(0, 0, -3, -2), vec![0; 6]).is_none());
        assert!(Mask::new(Rect::new(0, 0, i32::MAX, i32::MAX), Vec::new()).is_none());
    }
}
