//! Los cristales esmerilados: `backdrop-filter`.

use std::ops::Range;

use faro_base::hash::HashMap;

use faro_base::{Affine, Point, Rect, Size};
use faro_gfx::{Canvas, Filter, ImageOptions, Sampling, Surface};

use crate::list::{DisplayList, Draw, Shape, reach};
use crate::raster::shape_bounds;

/// Lo que se desenfoca en un dibujo, en veces la superficie entera. Miles de cristales uno encima de otro pararían la pestaña, y de los de debajo no
/// se distingue nada.
const MAX_AREA: f32 = 24.0;

/// Cuántos se preparan como mucho. Para cada uno hay que repasar lo que lleva delante en la lista.
const MAX_COUNT: usize = 400;

/// Píxeles que tiene que medir un desenfoque para que se note que se ha hecho. Los mayores se hacen en pequeño y se amplían.
const ENOUGH: f32 = 6.0;

/// Los de un dibujo, por la posición en la lista del grupo que los lleva.
#[derive(Default)]
pub(crate) struct Glasses(HashMap<usize, Glass>);

impl Glasses {
    pub fn insert(&mut self, index: usize, glass: Option<Glass>) {
        self.0.extend(glass.map(|glass| (index, glass)));
    }

    pub fn get(&self, index: usize) -> Option<&Glass> {
        self.0.get(&index)
    }
}

/// Lo que se ve a través de uno.
pub(crate) struct Glass {
    image: Surface,
    /// Dónde va su esquina, en píxeles.
    at: Point,
    /// Cuántos píxeles ocupa cada uno de los suyos.
    zoom: usize,
}

impl Glass {
    /// Filtra `under`, que es lo que hay detrás y va en `at`. Los filtros que miran alrededor no ven lo que hay fuera de la figura, sino su reflejo en el
    /// borde: si no, el color de lo de al lado se colaría dentro. `scale` es cuántos píxeles mide una unidad de los filtros.
    pub fn new(under: Surface, at: Point<i32>, filters: &[Filter], scale: f32) -> Option<Glass> {
        let zoom = zoom_for(filters, scale);
        let under = if zoom > 1 { shrunk(&under, zoom)? } else { under };
        let scale = scale / zoom as f32;
        let filters: Vec<Filter> = filters
            .iter()
            .map(|filter| match filter {
                Filter::Blur { x, y } => Filter::Blur { x: x * scale, y: y * scale },
                other => other.clone(),
            })
            .collect();
        let margin = filters.iter().fold(0.0, |sum, filter| match filter {
            Filter::Blur { x, y } => sum + 3.0 * x.max(*y) + 1.0,
            _ => sum,
        });
        let margin = margin.min(512.0) as i32;
        let mut image = mirrored(&under, margin)?;
        filters.iter().for_each(|filter| filter.apply(&mut image));
        let outside = (margin * zoom as i32) as f32;
        Some(Glass { image, at: Point::new(at.x as f32 - outside, at.y as f32 - outside), zoom })
    }

    /// Lo dibuja en su sitio. Quien llama ya ha recortado a la figura.
    pub fn draw(&self, canvas: &mut Canvas<'_>) {
        canvas.set_transform(Affine::IDENTITY);
        if self.zoom == 1 {
            return canvas.draw_surface(&self.image, self.at);
        }
        let source = self.image.rect().to_f32();
        let zoom = self.zoom as f32;
        let target = Rect::new(self.at.x, self.at.y, source.width * zoom, source.height * zoom);
        canvas.draw_image(&self.image, source, target, &ImageOptions { sampling: Sampling::Bilinear, strict: false });
    }
}

/// Cuánto se puede reducir lo que hay detrás sin que se note: un desenfoque grande no deja ningún detalle que perder.
fn zoom_for(filters: &[Filter], scale: f32) -> usize {
    let mut least = f32::INFINITY;
    for filter in filters {
        match filter {
            Filter::Blur { x, y } => least = least.min(x.min(*y) * scale),
            // Da lo mismo cambiar los colores antes de reducir que después.
            Filter::Color(_) => {}
            _ => return 1,
        }
    }
    if !least.is_finite() {
        return 1;
    }
    [32, 16, 8, 4, 2].into_iter().find(|zoom| least / *zoom as f32 >= ENOUGH).unwrap_or(1)
}

/// La imagen reducida: cada píxel es la media de un cuadrado de `zoom` por `zoom`.
fn shrunk(image: &Surface, zoom: usize) -> Option<Surface> {
    let (width, height) = (image.width() as usize, image.height() as usize);
    let columns = width.div_ceil(zoom).max(1);
    let mut out = Surface::try_new(columns as u32, height.div_ceil(zoom).max(1) as u32)?;
    let mut sums = vec![[0u32; 4]; columns];
    for (i, line) in out.pixels_mut().chunks_exact_mut(columns).enumerate() {
        sums.fill([0; 4]);
        let rows = i * zoom..((i + 1) * zoom).min(height);
        let count = rows.len() as u32;
        for y in rows {
            for (sum, square) in sums.iter_mut().zip(image.row(y as u32).chunks(zoom)) {
                for pixel in square {
                    (0..4).for_each(|c| sum[c] += u32::from(pixel[c]));
                }
            }
        }
        for (x, (pixel, sum)) in line.iter_mut().zip(&sums).enumerate() {
            let all = (count * zoom.min(width - x * zoom) as u32).max(1);
            *pixel = sum.map(|channel| ((channel + all / 2) / all) as u8);
        }
    }
    Some(out)
}

/// Los grupos que tienen un cristal que se ve, en orden, con sus filtros y su figura. Si hay demasiados se quedan los últimos, que son los que se ven
/// encima.
///
/// Solo de los que están entre dos elementos, los dos sin contar, y no detrás de alguna de las lentes de `lenses`: esos son cosa de ellas. `zoom` pasa las
/// coordenadas en las que están los límites a los píxeles.
pub(crate) fn visible<'a>(
    list: &'a DisplayList,
    range: Range<usize>,
    lenses: &[(usize, usize)],
    whole: Size<i32>,
    zoom: &Affine,
) -> Vec<(usize, &'a [Filter], &'a Shape)> {
    let screen = Rect::new(0.0, 0.0, whole.width as f32, whole.height as f32);
    let mut left = MAX_AREA * screen.width * screen.height;
    let mut out = Vec::new();
    let start = range.start;
    for (i, item) in list.items[range].iter().enumerate().rev() {
        let i = start + i;
        let Draw::Begin(group) = &item.draw else { continue };
        let Some((filters, shape)) = &group.backdrop else { continue };
        if lenses.iter().any(|(from, to)| *from < i && i < *to) {
            continue;
        }
        let to_device = zoom.then_inner(&list.space(item.space));
        let Some(seen) = shape_bounds(shape).and_then(|r| to_device.apply_rect(&r).intersect(&screen)) else {
            continue;
        };
        // Uno de un píxel que desenfoca mucho mira igual todo lo que tiene alrededor.
        let margin = 2.0 * reach(filters, &to_device).min(512.0);
        left -= (seen.width + margin) * (seen.height + margin);
        if left < 0.0 || out.len() >= MAX_COUNT {
            break;
        }
        out.push((i, &**filters, shape));
    }
    out.reverse();
    out
}

/// La misma imagen con un marco en el que se refleja.
fn mirrored(image: &Surface, margin: i32) -> Option<Surface> {
    let (width, height) = (image.width() as i32, image.height() as i32);
    let mut out = Surface::try_new((width + 2 * margin) as u32, (height + 2 * margin) as u32)?;
    // El reflejo del reflejo es la imagen otra vez: se repite cada dos anchos.
    let reflect = |v: i32, size: i32| {
        let v = v.rem_euclid(2 * size);
        (if v < size { v } else { 2 * size - 1 - v }) as usize
    };
    let columns: Vec<usize> = (-margin..width + margin).map(|x| reflect(x, width)).collect();
    let stride = columns.len();
    for (y, line) in out.pixels_mut().chunks_exact_mut(stride).enumerate() {
        let from = image.row(reflect(y as i32 - margin, height) as u32);
        line.iter_mut().zip(&columns).for_each(|(to, x)| *to = from[*x]);
    }
    Some(out)
}

#[cfg(test)]
mod tests {
    use faro_base::Color;

    use super::*;

    #[test]
    fn el_reflejo_da_la_vuelta_en_los_bordes() {
        let mut image = Surface::new(3, 1);
        for (x, color) in [0x100000, 0x200000, 0x300000].into_iter().enumerate() {
            Canvas::new(&mut image).fill_rect(Rect::new(x as f32, 0.0, 1.0, 1.0), Color::from_hex(color));
        }
        let wide = mirrored(&image, 4).unwrap();
        let reds: Vec<u8> = wide.row(4).iter().map(|p| p[0] >> 4).collect();
        assert_eq!(reds, [3, 3, 2, 1, 1, 2, 3, 3, 2, 1, 1]);
    }
}
