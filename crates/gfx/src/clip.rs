//! Recortes con bordes suaves.

use std::sync::Arc;

use faro_base::Rect;

use crate::coverage::{Row, RowRef, Rows, Shape};
use crate::rect::area;

/// Zona fuera de la que no se dibuja. Se va estrechando: cada operación recorta lo que quedaba.
///
/// Es un valor: clonarlo cuesta lo que un contador, así que se puede guardar con el estado de un canvas y volver a poner
/// con [`Canvas::set_clip`](crate::Canvas::set_clip) sin rasterizar nada otra vez.
///
/// Un recorte suave guarda la cobertura de cada píxel de su borde, y los que quedan por debajo en una pila de estados
/// guardan también la suya. Para que una pila sin fondo no agote la memoria, al llegar a 134 millones de píxeles entre
/// todos los recortes que se han ido estrechando (64 del tamaño de una pantalla de 1920×1080), los siguientes solo
/// recortan al rectángulo que contiene la figura.
#[derive(Debug, Clone)]
pub struct Clip {
    bounds: Rect<i32>,
    /// Lo que se vería en la superficie entera y no solo en esta baldosa, algo por encima. Lo que se decide con él sale
    /// igual en todas.
    whole: Rect<i32>,
    /// La cobertura de cada fila de `bounds`, o `None` si el recorte es ese rectángulo de píxeles enteros.
    soft: Option<Arc<Rows>>,
    /// Píxeles de todos los recortes suaves que han llevado a este.
    spent: u64,
}

/// Lo que pueden sumar los píxeles de una pila de recortes suaves.
const MAX_SOFT: u64 = 1 << 27;

impl Clip {
    /// Un rectángulo de píxeles enteros.
    pub fn new(bounds: Rect<i32>) -> Clip {
        Clip::of_tile(bounds, bounds)
    }

    /// Un rectángulo en una baldosa de una superficie en la que se vería `whole`.
    pub(crate) fn of_tile(bounds: Rect<i32>, whole: Rect<i32>) -> Clip {
        let [bounds, whole] = [bounds, whole].map(|r| if r.is_empty() { Rect::default() } else { r });
        Clip { bounds, whole, soft: None, spent: 0 }
    }

    /// Rectángulo de píxeles que contiene todo lo que se ve.
    pub fn bounds(&self) -> Rect<i32> {
        self.bounds
    }

    /// Verdadero si no deja ver nada.
    pub fn is_empty(&self) -> bool {
        self.bounds.is_empty()
    }

    /// Rectángulo que contiene lo que se vería en la superficie entera.
    pub(crate) fn whole(&self) -> Rect<i32> {
        self.whole
    }

    /// Verdadero si es un rectángulo de píxeles enteros.
    pub(crate) fn is_rect(&self) -> bool {
        self.soft.is_none()
    }

    /// Recorta a un rectángulo de píxeles enteros.
    pub fn intersect_bounds(&mut self, r: Rect<i32>) {
        self.confine(r, r);
    }

    /// Recorta esta baldosa a un rectángulo y la superficie entera a otro.
    pub(crate) fn confine(&mut self, bounds: Rect<i32>, whole: Rect<i32>) {
        self.bounds = self.bounds.intersect(&bounds).unwrap_or_default();
        self.whole = self.whole.intersect(&whole).unwrap_or_default();
    }

    /// Lo que se ve de una fila de cobertura. Si hay que calcularlo, se guarda en `out`.
    pub(crate) fn visible<'r>(&self, y: i32, row: &'r Row, out: &'r mut Row) -> RowRef<'r> {
        match &self.soft {
            Some(rows) => {
                row.view().intersect(rows.get(y), out);
                out.view()
            }
            None => row.view(),
        }
    }

    /// Recorta al interior de una figura, que cabe en el rectángulo `extent`.
    pub(crate) fn intersect_shape(&mut self, shape: &mut dyn Shape, extent: Rect<i32>) {
        self.confine(extent, extent);
        if self.can_soften() {
            self.soften(shape, false);
        }
    }

    /// Recorta al exterior de una figura.
    pub(crate) fn subtract_shape(&mut self, shape: &mut dyn Shape) {
        if self.can_soften() {
            self.soften(shape, true);
        }
    }

    /// Apunta lo que va a ocupar otro recorte suave. Falso si ya no cabe.
    fn can_soften(&mut self) -> bool {
        let total = self.spent + area(&self.whole);
        let fits = self.spent == 0 || total <= MAX_SOFT;
        if fits {
            self.spent = total;
        }
        fits
    }

    fn soften(&mut self, shape: &mut dyn Shape, outside: bool) {
        let limits = self.bounds;
        let touched = shape.rows();
        let mut kept = Rows::new(limits.y);
        let (mut left, mut right, mut bottom) = (i32::MAX, i32::MIN, limits.y);
        let (mut row, mut inverse, mut product) = (Row::default(), Row::default(), Row::default());
        for y in limits.y..limits.bottom() {
            row.clear();
            if touched.contains(&y) {
                shape.row(y, limits.x, limits.right(), &mut row);
            }
            if outside {
                row.view().invert(limits.x, limits.right(), &mut inverse);
                std::mem::swap(&mut row, &mut inverse);
            }
            let visible = self.visible(y, &row, &mut product);
            if let Some(extent) = visible.extent() {
                (left, right) = (left.min(extent.start), right.max(extent.end));
                bottom = y + 1;
            }
            kept.push(visible);
        }
        self.bounds = if left < right {
            Rect::from_edges(left, limits.y, right, bottom).intersect(&limits).unwrap_or_default()
        } else {
            Rect::default()
        };
        self.soft = Some(Arc::new(kept));
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::coverage::RectShape;

    const SCREEN: Rect<i32> = Rect::new(0, 0, 1920, 1080);

    /// Recorta a un rectángulo con los bordes a media columna.
    fn half(clip: &mut Clip, left: f64, right: f64) {
        let mut shape = RectShape::new([left + 0.5, 0.0, right - 0.5, 9.0]);
        clip.intersect_shape(&mut shape, Rect::from_edges(left as i32, 0, right as i32, 9));
    }

    #[test]
    fn recortar_dos_veces_multiplica_los_bordes() {
        let mut clip = Clip::new(SCREEN);
        half(&mut clip, 10.0, 20.0);
        assert_eq!(clip.bounds(), Rect::new(10, 0, 10, 9));
        half(&mut clip, 10.0, 15.0);
        let (mut row, mut out) = (Row::default(), Row::default());
        row.push_solid(0, 100, 255);
        let spans: Vec<_> = clip.visible(3, &row, &mut out).spans().map(|(a, b, _)| (a, b)).collect();
        assert_eq!((spans[0].0, spans[spans.len() - 1].1), (10, 15));
        let mut bytes = Vec::new();
        out.view().expand(9, 16, &mut bytes);
        assert_eq!(bytes, [0, 64, 255, 255, 255, 128, 0]);
    }

    #[test]
    fn el_exterior_es_lo_que_falta() {
        let mut clip = Clip::new(Rect::new(0, 0, 10, 4));
        clip.subtract_shape(&mut RectShape::new([2.0, 1.0, 10.0, 4.0]));
        assert_eq!(clip.bounds(), Rect::new(0, 0, 10, 4));
        clip.subtract_shape(&mut RectShape::new([0.0, 1.0, 10.0, 4.0]));
        assert_eq!(clip.bounds(), Rect::new(0, 0, 10, 1));
        clip.subtract_shape(&mut RectShape::new([0.0, 0.0, 10.0, 4.0]));
        assert!(clip.is_empty());
    }

    #[test]
    fn una_pila_de_recortes_suaves_tiene_tope() {
        let mut clip = Clip::new(SCREEN);
        let mut stack = Vec::new();
        for i in 0..500 {
            let everything = RectShape::new([0.5, 0.5, 1919.5 - f64::from(i) / 1000.0, 1079.5]);
            clip.intersect_shape(&mut everything.clone(), SCREEN);
            stack.push(clip.clone());
        }
        let mut distinct: Vec<_> = stack.iter().filter_map(|c| c.soft.as_ref().map(Arc::as_ptr)).collect();
        distinct.dedup();
        assert_eq!(distinct.len(), 64, "los que caben en 134 millones de píxeles");
        clip.intersect_shape(&mut RectShape::new([5.0, 5.0, 9.5, 9.0]), Rect::new(5, 5, 5, 4));
        assert_eq!(clip.bounds(), Rect::new(5, 5, 5, 4), "los demás recortan al rectángulo");
    }

    #[test]
    fn el_primer_recorte_siempre_cabe() {
        let huge = Rect::new(0, 0, 1 << 20, 1 << 20);
        let mut clip = Clip::of_tile(Rect::new(0, 0, 10, 10), huge);
        half(&mut clip, 2.0, 5.0);
        assert!(!clip.is_rect());
    }
}
