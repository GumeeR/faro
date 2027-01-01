//! La memoria en la que se dibuja.

use std::fmt;
use std::sync::OnceLock;

use faro_base::{Color, Image, Point, Rect, Size};

use crate::pixel::{CLEAR, Pixel, premultiply, unpremultiply};
use crate::rect::FAR;

/// Píxeles RGBA de 8 bits por canal, sRGB, con el color **premultiplicado**: el formato en el que se compone sin dividir.
///
/// ```
/// use faro_base::Color;
/// use faro_gfx::Surface;
/// let mut surface = Surface::new(2, 1);
/// surface.fill(Color::rgba(1.0, 0.0, 0.0, 0.5));
/// assert_eq!(surface.pixel(0, 0), Some([128, 0, 0, 128]));
/// assert_eq!(surface.to_image().pixel(0, 0), Some([255, 0, 0, 128]));
/// ```
#[derive(Clone)]
pub struct Surface {
    width: u32,
    height: u32,
    pixels: Vec<Pixel>,
    /// Copias promediadas a la mitad, a la cuarta parte… hasta un píxel. Se calculan al pedirlas y se tiran en cuanto se
    /// puede haber cambiado algo.
    mipmaps: OnceLock<Vec<Surface>>,
}

impl Surface {
    /// Lo más que puede medir un lado. Con esto, las coordenadas de cualquier píxel y las de sus vecinos caben en `i32` y
    /// en la parte entera de los números de coma fija del muestreo.
    pub const MAX_SIDE: u32 = 1 << 20;
    /// Lo más que puede ocupar: 268 millones de píxeles, un gigabyte. Es también el tope de un `<canvas>` en Chromium.
    pub const MAX_PIXELS: usize = 1 << 28;

    /// Superficie transparente.
    ///
    /// # Panics
    ///
    /// Si pasa de [`MAX_SIDE`](Self::MAX_SIDE) o de [`MAX_PIXELS`](Self::MAX_PIXELS). Con medidas que elige una página,
    /// usa [`try_new`](Self::try_new).
    pub fn new(width: u32, height: u32) -> Surface {
        Surface::try_new(width, height).expect("superficie demasiado grande")
    }

    /// Superficie transparente, o `None` si es demasiado grande.
    pub fn try_new(width: u32, height: u32) -> Option<Surface> {
        let len = (width as usize).checked_mul(height as usize)?;
        let fits = width.max(height) <= Surface::MAX_SIDE && len <= Surface::MAX_PIXELS;
        fits.then(|| Surface { width, height, pixels: vec![CLEAR; len], mipmaps: OnceLock::new() })
    }

    /// Copia de una imagen decodificada.
    ///
    /// # Panics
    ///
    /// Como [`new`](Self::new).
    pub fn from_image(image: &Image) -> Surface {
        let mut out = Surface::new(image.width(), image.height());
        for (d, s) in out.pixels.iter_mut().zip(image.data().as_chunks::<4>().0) {
            *d = premultiply(*s);
        }
        out
    }

    /// Copia con el color sin premultiplicar.
    pub fn to_image(&self) -> Image {
        let data = self.pixels.iter().flat_map(|p| unpremultiply(*p)).collect();
        Image::from_rgba(self.width, self.height, data).expect("hay ancho por alto píxeles")
    }

    /// Ancho en píxeles.
    pub fn width(&self) -> u32 {
        self.width
    }

    /// Alto en píxeles.
    pub fn height(&self) -> u32 {
        self.height
    }

    /// La superficie entera como rectángulo.
    pub fn rect(&self) -> Rect<i32> {
        Rect::new(0, 0, self.width as i32, self.height as i32)
    }

    /// Todos los píxeles, por filas.
    pub fn pixels(&self) -> &[Pixel] {
        &self.pixels
    }

    /// Todos los píxeles, para modificarlos. El color de cada uno no debe pasar de su alfa; si pasa, lo que se mezcle con él
    /// sale demasiado claro.
    pub fn pixels_mut(&mut self) -> &mut [Pixel] {
        self.mipmaps.take();
        &mut self.pixels
    }

    /// La imagen reducida a la mitad, a la cuarta parte y así hasta un píxel.
    pub(crate) fn mipmaps(&self) -> &[Surface] {
        self.mipmaps.get_or_init(|| std::iter::successors(self.halved(), Surface::halved).collect())
    }

    /// La mitad de ancha y de alta, o `None` si ya es de un píxel.
    fn halved(&self) -> Option<Surface> {
        if self.width.max(self.height) <= 1 {
            return None;
        }
        let mut out = Surface::new((self.width / 2).max(1), (self.height / 2).max(1));
        let (wide, high) = (Halving::new(self.width), Halving::new(self.height));
        for y in 0..out.height {
            let rows = high.at(y).map(|(y, weight)| (self.row(y), weight));
            for x in 0..out.width {
                let mut sum = [0u32; 4];
                for (row, wy) in rows {
                    for (x, wx) in wide.at(x) {
                        let p = row[x as usize];
                        (0..4).for_each(|c| sum[c] += u32::from(p[c]) * wx * wy);
                    }
                }
                out.pixels[(y * out.width + x) as usize] = sum.map(|v| ((v + 8) / 16) as u8);
            }
        }
        Some(out)
    }

    /// Todos los bytes, para enviarlos a la pantalla.
    pub fn bytes(&self) -> &[u8] {
        self.pixels.as_flattened()
    }

    /// Una fila.
    ///
    /// # Panics
    ///
    /// Si no existe.
    pub fn row(&self, y: u32) -> &[Pixel] {
        &self.pixels[y as usize * self.width as usize..][..self.width as usize]
    }

    /// Un píxel, o `None` fuera de la superficie.
    pub fn pixel(&self, x: u32, y: u32) -> Option<Pixel> {
        (x < self.width && y < self.height).then(|| self.row(y)[x as usize])
    }

    /// Pone todos los píxeles del mismo color, sin mezclar con lo que había.
    pub fn fill(&mut self, color: Color) {
        self.pixels_mut().fill(color.to_premultiplied8());
    }

    /// Verdadero si ningún píxel deja ver lo que hay debajo.
    pub fn is_opaque(&self) -> bool {
        self.pixels.iter().all(|p| p[3] == 255)
    }

    /// Lee una zona como `getImageData`: sin premultiplicar y con transparente donde se sale de la superficie. Devuelve
    /// `None` si la zona es demasiado grande para reservarla.
    pub fn read(&self, area: Rect<i32>) -> Option<Image> {
        let (width, height) = (area.width.max(0) as u32, area.height.max(0) as u32);
        if (width as usize).checked_mul(height as usize)? > Surface::MAX_PIXELS {
            return None;
        }
        let mut out = Image::new(width, height);
        if let Some(r) = visible(area, self.rect()) {
            for y in r.y..r.bottom() {
                let from = &self.row(y as u32)[r.x as usize..r.right() as usize];
                let at = ((y - area.y) as usize * width as usize + (r.x - area.x) as usize) * 4;
                let to = out.data_mut()[at..].as_chunks_mut::<4>().0;
                to.iter_mut().zip(from).for_each(|(d, s)| *d = unpremultiply(*s));
            }
        }
        Some(out)
    }

    /// Escribe una imagen con su esquina en `at`, como `putImageData`: sustituye los píxeles sin mezclar, y no le afectan
    /// ni la transformación ni el recorte. Con `dirty`, solo copia esa zona de la imagen.
    pub fn write(&mut self, image: &Image, at: Point<i32>, dirty: Option<Rect<i32>>) {
        let whole = Rect::new(0, 0, image.width() as i32, image.height() as i32);
        let Some(part) = visible(dirty.unwrap_or(whole), whole) else { return };
        // En 64 bits: `at` puede estar en cualquier sitio.
        let place = |from: i32, len: i32, at: i32, side: u32| {
            let start = (i64::from(at) + i64::from(from)).max(0);
            let end = (i64::from(at) + i64::from(from) + i64::from(len)).min(i64::from(side));
            (start < end).then_some((start as usize, end as usize))
        };
        let Some((left, right)) = place(part.x, part.width, at.x, self.width) else { return };
        let Some((top, bottom)) = place(part.y, part.height, at.y, self.height) else { return };
        let width = self.width as usize;
        let pixels = self.pixels_mut();
        for y in top..bottom {
            let from = image.row((y as i64 - i64::from(at.y)) as u32).as_chunks::<4>().0;
            let from = &from[(left as i64 - i64::from(at.x)) as usize..];
            let to = &mut pixels[y * width..][left..right];
            to.iter_mut().zip(from).for_each(|(d, s)| *d = premultiply(*s));
        }
    }

    /// Copia otra superficie con su esquina en `at`, sin mezclar: para juntar baldosas.
    pub fn copy_from(&mut self, other: &Surface, at: Point<i32>) {
        let area = Rect::new(at.x, at.y, other.width as i32, other.height as i32);
        let Some(r) = visible(area, self.rect()) else { return };
        let width = self.width as usize;
        let pixels = self.pixels_mut();
        for y in r.y..r.bottom() {
            let from = &other.row((y - at.y) as u32)[(r.x - at.x) as usize..][..r.width as usize];
            pixels[y as usize * width + r.x as usize..][..from.len()].copy_from_slice(from);
        }
    }

    /// Baja `rows` filas lo que hay en una zona, o lo sube si es negativo. `area` es donde queda. Lo que haya entre medias no cambia.
    ///
    /// ```
    /// use faro_base::{Color, Rect};
    /// use faro_gfx::Surface;
    /// let mut surface = Surface::new(1, 5);
    /// surface.pixels_mut().iter_mut().zip(1..).for_each(|(p, y)| *p = [y; 4]);
    /// surface.slide(Rect::new(0, 2, 1, 2), 1);
    /// assert_eq!([0, 1, 2, 3, 4].map(|y| surface.row(y)[0][0]), [1, 2, 2, 3, 5]);
    /// ```
    ///
    /// # Panics
    ///
    /// Si la zona, o el sitio del que sale, no están dentro.
    pub fn slide(&mut self, area: Rect<i32>, rows: i32) {
        let source = area.translate(Point::new(0, -rows));
        assert!(self.rect().contains_rect(&area) && self.rect().contains_rect(&source), "se sale de la superficie");
        let (width, count, x) = (self.width as usize, area.width as usize, area.x as usize);
        let place = |y: i32| y as usize * width + x;
        let pixels = self.pixels_mut();
        if count == width {
            return pixels.copy_within(place(source.y)..place(source.bottom()), place(area.y));
        }
        let mut copy = |y: i32| pixels.copy_within(place(y - rows)..place(y - rows) + count, place(y));
        // Empezando por donde no se pisa lo que falta por copiar.
        if rows > 0 {
            (area.y..area.bottom()).rev().for_each(&mut copy)
        } else {
            (area.y..area.bottom()).for_each(&mut copy)
        }
    }

    /// La superficie entera como una sola [`Tile`].
    pub fn as_tile(&mut self) -> Tile<'_> {
        let (rect, stride) = (self.rect(), self.width as usize);
        Tile { pixels: self.pixels_mut(), stride, rect, whole: rect }
    }

    /// La superficie como una baldosa de otra mayor: `at` es el sitio de su esquina y `whole` las medidas de la mayor. Lo
    /// que se salga de ella no se dibuja.
    ///
    /// ```
    /// use faro_base::{Color, Point, Rect, Size};
    /// use faro_gfx::{Canvas, Surface};
    /// // La esquina inferior derecha de un dibujo de 200×200.
    /// let mut tile = Surface::new(100, 100);
    /// let mut canvas = Canvas::on(tile.as_tile_of(Point::new(100, 100), Size::new(200, 200)));
    /// canvas.fill_rect(Rect::new(150.0, 150.0, 10.0, 10.0), Color::BLACK);
    /// assert_eq!(tile.pixel(55, 55), Some([0, 0, 0, 255]));
    /// ```
    pub fn as_tile_of(&mut self, at: Point<i32>, whole: Size<i32>) -> Tile<'_> {
        let rect = Rect::new(at.x.clamp(-FAR, FAR), at.y.clamp(-FAR, FAR), self.width as i32, self.height as i32);
        let whole = Rect::new(0, 0, whole.width.clamp(0, FAR - 1), whole.height.clamp(0, FAR - 1));
        let stride = self.width as usize;
        Tile { pixels: self.pixels_mut(), stride, rect, whole }
    }

    /// La superficie partida en franjas de `rows` filas, que se pueden dibujar a la vez en hilos distintos.
    ///
    /// ```
    /// use faro_base::{Color, Rect};
    /// use faro_gfx::{Canvas, Surface};
    /// let mut surface = Surface::new(300, 200);
    /// std::thread::scope(|threads| {
    ///     for tile in surface.bands(64) {
    ///         threads.spawn(|| Canvas::on(tile).fill_rect(Rect::new(0.0, 60.0, 300.0, 10.0), Color::BLACK));
    ///     }
    /// });
    /// assert_eq!(surface.pixel(5, 65), Some([0, 0, 0, 255]));
    /// ```
    pub fn bands(&mut self, rows: u32) -> impl Iterator<Item = Tile<'_>> {
        let (whole, rows) = (self.rect(), rows.max(1) as usize);
        let width = self.width as usize;
        self.pixels_mut().chunks_mut((width * rows).max(1)).enumerate().map(move |(i, pixels)| {
            let rect = Rect::new(0, (i * rows) as i32, whole.width, (pixels.len() / width) as i32);
            Tile { pixels, stride: width, rect, whole }
        })
    }
}

/// Parte común de dos zonas, sin desbordarse aunque la primera esté en los confines de `i32`.
fn visible(area: Rect<i32>, limits: Rect<i32>) -> Option<Rect<i32>> {
    let (left, top) = (area.x.max(limits.x), area.y.max(limits.y));
    let right = area.x.saturating_add(area.width).min(limits.right());
    let bottom = area.y.saturating_add(area.height).min(limits.bottom());
    (left < right && top < bottom).then(|| Rect::from_edges(left, top, right, bottom))
}

/// Qué píxeles se promedian al reducir un lado a la mitad, y con qué peso (en total, 4).
struct Halving {
    side: u32,
}

impl Halving {
    fn new(side: u32) -> Halving {
        Halving { side }
    }

    fn at(&self, i: u32) -> [(u32, u32); 3] {
        match self.side {
            1 => [(0, 4), (0, 0), (0, 0)],
            side if side % 2 == 0 => [(2 * i, 2), (2 * i + 1, 2), (0, 0)],
            // Con un lado impar sobra un píxel: cada salida mira tres y los vecinos comparten el de en medio.
            _ => [(2 * i, 1), (2 * i + 1, 2), (2 * i + 2, 1)],
        }
    }
}

impl PartialEq for Surface {
    /// Iguales si lo son sus medidas y sus píxeles.
    fn eq(&self, other: &Surface) -> bool {
        (self.width, self.height) == (other.width, other.height) && self.pixels == other.pixels
    }
}

impl Eq for Surface {}

impl fmt::Debug for Surface {
    /// Sin los píxeles, que inundarían cualquier mensaje de error.
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "Surface({}×{})", self.width, self.height)
    }
}

/// Una zona rectangular de una superficie, lista para dibujar en ella con [`Canvas::on`](crate::Canvas::on).
///
/// Las coordenadas son siempre las de la superficie entera: el mismo dibujo, repetido en todas las baldosas, da
/// exactamente los mismos píxeles que hecho de una vez.
#[derive(Debug)]
pub struct Tile<'a> {
    /// Desde el de su esquina.
    pub(crate) pixels: &'a mut [Pixel],
    /// Cuántos píxeles hay de una fila a la siguiente.
    pub(crate) stride: usize,
    /// La zona que ocupa.
    pub(crate) rect: Rect<i32>,
    /// La superficie de la que forma parte.
    pub(crate) whole: Rect<i32>,
}

impl<'a> Tile<'a> {
    /// Una baldosa sobre memoria que no es de una [`Surface`]. `rect` es la zona que ocupa del dibujo entero, que mide `whole`, y `stride`, los
    /// píxeles que hay de una fila a la siguiente.
    ///
    /// ```
    /// use faro_base::{Color, Rect, Size};
    /// use faro_gfx::{Canvas, Tile};
    /// // Las filas 100 y 101 de un dibujo de 3×200, con un píxel de sobra al final de cada una.
    /// let mut pixels = [[0; 4]; 8];
    /// let tile = Tile::over(&mut pixels, 4, Rect::new(0, 100, 3, 2), Size::new(3, 200));
    /// Canvas::on(tile).fill_rect(Rect::new(0.0, 101.0, 9.0, 50.0), Color::BLACK);
    /// assert_eq!(pixels.map(|p| p[3]), [0, 0, 0, 0, 255, 255, 255, 0]);
    /// ```
    ///
    /// # Panics
    ///
    /// Si las filas no caben.
    pub fn over(pixels: &'a mut [Pixel], stride: usize, rect: Rect<i32>, whole: Size<i32>) -> Tile<'a> {
        let (width, height) = (rect.width.max(0) as usize, rect.height.max(0) as usize);
        let needed =
            if width == 0 || height == 0 { 0 } else { stride.saturating_mul(height - 1).saturating_add(width) };
        assert!(width <= stride && needed <= pixels.len(), "las filas no caben");
        let rect = Rect::new(rect.x.clamp(-FAR, FAR), rect.y.clamp(-FAR, FAR), width as i32, height as i32);
        let whole = Rect::new(0, 0, whole.width.clamp(0, FAR - 1), whole.height.clamp(0, FAR - 1));
        Tile { pixels, stride, rect, whole }
    }
}

impl Tile<'_> {
    /// La zona de la superficie que ocupa.
    pub fn rect(&self) -> Rect<i32> {
        self.rect
    }

    /// Lo que cae en otra zona, como una baldosa más pequeña. `None` si no cae nada.
    ///
    /// ```
    /// use faro_base::{Color, Rect};
    /// use faro_gfx::{Canvas, Surface};
    /// let mut surface = Surface::new(30, 30);
    /// surface.fill(Color::WHITE);
    /// let mut whole = surface.as_tile();
    /// let mut part = whole.part(Rect::new(10, 10, 5, 90)).unwrap();
    /// part.clear();
    /// Canvas::on(part).fill_rect(Rect::new(0.0, 0.0, 30.0, 20.0), Color::BLACK);
    /// let [white, black] = [Some([255; 4]), Some([0, 0, 0, 255])];
    /// assert_eq!([surface.pixel(9, 10), surface.pixel(10, 10), surface.pixel(14, 25)], [white, black, Some([0; 4])]);
    /// ```
    pub fn part(&mut self, area: Rect<i32>) -> Option<Tile<'_>> {
        let rect = visible(area, self.rect)?;
        let from = (rect.y - self.rect.y) as usize * self.stride + (rect.x - self.rect.x) as usize;
        Some(Tile { pixels: &mut self.pixels[from..], stride: self.stride, rect, whole: self.whole })
    }

    /// La deja transparente.
    pub fn clear(&mut self) {
        self.rows().for_each(|row| row.fill(CLEAR));
    }

    /// Copia en ella otra superficie, esquina con esquina, sin mezclar.
    pub fn copy_from(&mut self, other: &Surface) {
        let width = self.rect.width.min(other.width as i32) as usize;
        for (y, row) in self.rows().enumerate().take(other.height as usize) {
            row[..width].copy_from_slice(&other.row(y as u32)[..width]);
        }
    }

    fn rows(&mut self) -> impl Iterator<Item = &mut [Pixel]> {
        let (width, height) = (self.rect.width as usize, self.rect.height as usize);
        self.pixels.chunks_mut(self.stride.max(1)).take(height).map(move |row| &mut row[..width])
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use faro_base::Rng;

    fn noise(width: u32, height: u32) -> Image {
        let mut rng = Rng::new(u64::from(width * 1000 + height));
        let data = (0..width * height * 4).map(|_| rng.below(256) as u8).collect();
        Image::from_rgba(width, height, data).expect("hay ancho por alto píxeles")
    }

    /// Lo que se lee con `getImageData` después de escribirlo: el color pierde precisión donde hay poco alfa.
    fn round_trip(image: &Image) -> Image {
        Surface::from_image(image).to_image()
    }

    #[test]
    fn leer_y_escribir_en_cualquier_sitio() {
        let (image, side) = (noise(9, 7), 20);
        let written = round_trip(&image);
        for at in [(3, 4), (-4, -2), (15, 17), (-9, 0), (20, 20), (i32::MIN, i32::MAX), (i32::MAX, i32::MIN)] {
            let mut surface = Surface::new(side, side);
            surface.fill(Color::WHITE);
            surface.write(&image, Point::new(at.0, at.1), None);
            for y in 0..side as i32 {
                for x in 0..side as i32 {
                    let (u, v) = (i64::from(x) - i64::from(at.0), i64::from(y) - i64::from(at.1));
                    let inside = (0..9).contains(&u) && (0..7).contains(&v);
                    let expected = if inside { written.pixel(u as u32, v as u32) } else { Some([255; 4]) };
                    let got = surface.read(Rect::new(x, y, 1, 1)).and_then(|p| p.pixel(0, 0));
                    assert_eq!(got, expected, "{x},{y} con la imagen en {at:?}");
                }
            }
        }
    }

    #[test]
    fn una_baldosa_sobre_memoria_de_otro_no_se_sale() {
        let far = [i32::MIN, -1000, -3, 0, 2, 7, 1000, i32::MAX];
        let mut rng = Rng::new(7);
        for _ in 0..4000 {
            let mut any = || far[rng.below(far.len())];
            let (rect, whole) = (Rect::new(any(), any(), any(), any()), Size::new(any(), any()));
            let (stride, area) = (any().max(0) as usize, Rect::new(any(), any(), any(), any()));
            // Los cuatro del final no son de la baldosa. Si las filas no caben, lo dice al crearla.
            let mut pixels = [[7; 4]; 24];
            let _ = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
                let mut tile = Tile::over(&mut pixels[..20], stride, rect, whole);
                if let Some(part) = tile.part(area) {
                    crate::Canvas::on(part).fill_rect(Rect::new(-1e9, -1e9, 2e9, 2e9), Color::BLACK);
                }
                tile.clear();
            }));
            assert_eq!(pixels[20..], [[7; 4]; 4], "{rect:?} {whole:?} {stride}");
        }
        // Con las filas más largas que la baldosa, lo que sobra de cada una tampoco es suyo.
        let mut pixels = [[7; 4]; 14];
        Tile::over(&mut pixels, 5, Rect::new(0, 4, 3, 3), Size::new(3, 9)).clear();
        assert!(pixels.iter().enumerate().all(|(at, pixel)| (*pixel == [0; 4]) == (at % 5 < 3 && at < 13)));
    }

    #[test]
    fn solo_se_escribe_la_zona_pedida() {
        let image = noise(8, 8);
        let mut surface = Surface::new(10, 10);
        surface.write(&image, Point::new(1, 1), Some(Rect::new(6, -5, 40, 9)));
        let touched: Vec<_> = (0..100).filter(|i| surface.pixels()[*i as usize] != CLEAR).collect();
        assert!(touched.iter().all(|i| (7..9).contains(&(i % 10)) && (1..5).contains(&(i / 10))), "{touched:?}");
        surface.write(&image, Point::new(0, 0), Some(Rect::new(9, 0, 5, 5)));
    }

    #[test]
    fn leer_fuera_da_transparente() {
        let mut surface = Surface::new(4, 4);
        surface.fill(Color::rgba(0.0, 0.0, 1.0, 0.5));
        let read = surface.read(Rect::new(-1, 2, 3, 4)).expect("cabe");
        assert_eq!((read.width(), read.height()), (3, 4));
        assert_eq!(
            (read.pixel(0, 0), read.pixel(1, 1), read.pixel(1, 2)),
            (Some([0; 4]), Some([0, 0, 255, 128]), Some([0; 4]))
        );
        assert!(surface.read(Rect::new(0, 0, i32::MAX, i32::MAX)).is_none(), "demasiado grande");
        let far = surface.read(Rect::new(i32::MAX - 1, i32::MAX - 1, 2, 2)).expect("cabe");
        assert!(far.data().iter().all(|v| *v == 0));
    }

    #[test]
    fn las_reducciones_conservan_el_color_medio() {
        // Con lados impares, cada reducción reparte el píxel que sobra entre sus vecinos.
        let mut surface = Surface::new(37, 21);
        surface.fill(Color::rgba(0.2, 0.6, 1.0, 0.7));
        let color = surface.pixels()[0];
        let sizes: Vec<_> = surface.mipmaps().iter().map(|level| (level.width(), level.height())).collect();
        assert_eq!(sizes, [(18, 10), (9, 5), (4, 2), (2, 1), (1, 1)]);
        assert!(surface.mipmaps().iter().all(|level| level.pixels().iter().all(|p| *p == color)));
        // Al cambiar la superficie se calculan otra vez.
        surface.fill(Color::BLACK);
        assert_eq!(surface.mipmaps()[4].pixels(), [[0, 0, 0, 255]]);
    }

    #[test]
    fn las_medidas_tienen_tope() {
        assert!(Surface::try_new(Surface::MAX_SIDE + 1, 1).is_none());
        assert!(Surface::try_new(1 << 15, 1 << 14).is_none());
        assert!(Surface::try_new(u32::MAX, u32::MAX).is_none());
        assert_eq!(Surface::new(Surface::MAX_SIDE, 0).pixels().len(), 0);
    }

    #[test]
    fn juntar_baldosas_reconstruye_la_superficie() {
        let whole = Surface::from_image(&noise(11, 8));
        let mut joined = Surface::new(11, 8);
        for (x, y) in [(0, 0), (6, 0), (0, 5), (6, 5)] {
            let mut tile = Surface::new(6, 5);
            tile.copy_from(&whole, Point::new(-x, -y));
            joined.copy_from(&tile, Point::new(x, y));
        }
        assert_eq!(joined, whole);
    }

    #[test]
    fn las_franjas_cubren_la_superficie_sin_solaparse() {
        let mut surface = Surface::new(5, 10);
        let rows: Vec<_> = surface.bands(4).map(|tile| (tile.rect.y, tile.rect.height, tile.pixels.len())).collect();
        assert_eq!(rows, [(0, 4, 20), (4, 4, 20), (8, 2, 10)]);
        assert_eq!(Surface::new(0, 10).bands(4).count(), 0);
        assert_eq!(Surface::new(10, 0).bands(0).count(), 0);
    }
}
