//! Píxeles de una parte del plano.
//!
//! Los efectos no trabajan con superficies enteras, sino con la zona en la que hay algo dibujado y que influye en lo que se
//! va a ver. Una sombra de 20 píxeles en un lienzo de cuatro mil cuesta lo que ocupa la sombra.

use faro_base::Rect;

use crate::rect::shift;

/// Un rectángulo de píxeles de `C` canales con su sitio. Todo lo que queda fuera de él es transparente.
#[derive(Debug, Clone, Default)]
pub(crate) struct Zone<const C: usize> {
    rect: Rect<i32>,
    pixels: Vec<[u8; C]>,
}

impl<const C: usize> Zone<C> {
    /// Una zona transparente.
    pub fn new(rect: Rect<i32>) -> Zone<C> {
        let rect = if rect.is_empty() { Rect::default() } else { rect };
        Zone { rect, pixels: vec![[0; C]; rect.width as usize * rect.height as usize] }
    }

    /// Una zona con esos píxeles, por filas.
    pub fn from_pixels(rect: Rect<i32>, pixels: Vec<[u8; C]>) -> Zone<C> {
        assert_eq!(pixels.len(), rect.width as usize * rect.height as usize, "un píxel por casilla");
        Zone { rect, pixels }
    }

    /// El sitio que ocupa.
    pub fn rect(&self) -> Rect<i32> {
        self.rect
    }

    /// Todos los píxeles, por filas.
    pub fn pixels(&self) -> &[[u8; C]] {
        &self.pixels
    }

    /// Todos los píxeles, para modificarlos.
    pub fn pixels_mut(&mut self) -> &mut [[u8; C]] {
        &mut self.pixels
    }

    /// Los píxeles de una fila entre dos columnas, que han de estar en la zona.
    pub fn span_mut(&mut self, y: i32, start: i32, end: i32) -> &mut [[u8; C]] {
        let from = offset(&self.rect, self.rect.width as usize, start, y);
        &mut self.pixels[from..from + (end - start) as usize]
    }

    /// La parte que cae en un rectángulo, para leerla.
    pub fn part(&self, rect: Rect<i32>) -> ZoneRef<'_, C> {
        self.view().part(rect)
    }

    /// La zona entera, para leerla.
    pub fn view(&self) -> ZoneRef<'_, C> {
        ZoneRef { rect: self.rect, stride: self.rect.width as usize, pixels: &self.pixels }
    }

    /// La zona entera en otro sitio, o ninguna si se sale del mundo.
    pub fn translated(self, by: [i32; 2]) -> Zone<C> {
        let rect = shift(self.rect, by);
        if rect.is_empty() { Zone::default() } else { Zone { rect, ..self } }
    }

    /// Los mismos píxeles en otra zona. Lo que no cabe se pierde y lo que entra es transparente.
    pub fn moved_to(self, rect: Rect<i32>) -> Zone<C> {
        if rect == self.rect { self } else { self.view().copy_to(rect) }
    }
}

/// Parte de una zona, para leerla.
#[derive(Debug, Clone, Copy)]
pub(crate) struct ZoneRef<'a, const C: usize> {
    rect: Rect<i32>,
    stride: usize,
    /// Desde el píxel de la esquina de `rect`.
    pixels: &'a [[u8; C]],
}

impl<'a, const C: usize> ZoneRef<'a, C> {
    /// El sitio que ocupa.
    pub fn rect(&self) -> Rect<i32> {
        self.rect
    }

    /// Una fila, que ha de existir.
    pub fn row(&self, y: i32) -> &'a [[u8; C]] {
        &self.pixels[offset(&self.rect, self.stride, self.rect.x, y)..][..self.rect.width as usize]
    }

    /// La parte que cae en otro rectángulo.
    pub fn part(self, rect: Rect<i32>) -> ZoneRef<'a, C> {
        match self.rect.intersect(&rect) {
            Some(rect) => {
                ZoneRef { rect, pixels: &self.pixels[offset(&self.rect, self.stride, rect.x, rect.y)..], ..self }
            }
            None => ZoneRef { rect: Rect::default(), pixels: &[], ..self },
        }
    }

    /// Una zona nueva con estos píxeles, que se recorta a `rect` o se completa con transparente.
    pub fn copy_to(self, rect: Rect<i32>) -> Zone<C> {
        self.map_to(rect, |p| p)
    }

    /// Como [`copy_to`](Self::copy_to), cambiando cada píxel.
    pub fn map_to<const D: usize>(self, rect: Rect<i32>, change: impl Fn([u8; C]) -> [u8; D]) -> Zone<D> {
        let mut out = Zone::new(rect);
        let common = self.part(rect);
        let r = common.rect;
        for y in r.y..r.bottom() {
            let to = out.span_mut(y, r.x, r.right());
            to.iter_mut().zip(common.row(y)).for_each(|(o, &p)| *o = change(p));
        }
        out
    }
}

fn offset(rect: &Rect<i32>, stride: usize, x: i32, y: i32) -> usize {
    (y - rect.y) as usize * stride + (x - rect.x) as usize
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn mover_una_zona_conserva_lo_comun() {
        let zone = Zone::from_pixels(Rect::new(2, 3, 3, 2), [1, 2, 3, 4, 5, 6].map(|v| [v]).to_vec());
        assert_eq!(zone.view().row(4), [[4], [5], [6]]);
        let moved = zone.clone().moved_to(Rect::new(3, 2, 3, 2));
        assert_eq!(moved.pixels(), [[0], [0], [0], [2], [3], [0]]);
        assert_eq!(zone.part(Rect::new(4, 0, 9, 9)).rect(), Rect::new(4, 3, 1, 2));
        assert!(zone.part(Rect::new(9, 9, 1, 1)).rect().is_empty());
    }
}
