//! El lienzo de una animación: cada fotograma cambia un rectángulo de lo que dejó el anterior.

use faro_base::Image;

use crate::Area;

/// Qué pasa con el rectángulo de un fotograma cuando se acaba su tiempo.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Dispose {
    Keep,
    /// Vuelve a ser transparente.
    Clear,
    /// Vuelve a lo que había antes de dibujar el fotograma.
    Restore,
}

/// Cómo se combinan los píxeles de un fotograma con los que hay.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Blend {
    /// Los sustituyen, también donde son transparentes.
    Replace,
    /// Se ponen encima según su opacidad.
    Over,
}

#[derive(Debug)]
pub(crate) struct Canvas {
    pub image: Image,
    /// Lo que hay que hacer antes de dibujar el fotograma siguiente.
    pending: Option<(Area, Dispose)>,
    /// Lo que tapó el último fotograma, si hay que devolverlo.
    saved: Option<Image>,
}

impl Canvas {
    pub fn new(width: u32, height: u32) -> Canvas {
        Canvas { image: Image::new(width, height), pending: None, saved: None }
    }

    /// Deja el lienzo como debe estar cuando empieza el fotograma siguiente, que ocupará `area`.
    pub fn begin(&mut self, area: Area, dispose: Dispose) {
        match self.pending.take() {
            Some((old, Dispose::Clear)) => self.clear(old),
            Some((old, Dispose::Restore)) => {
                if let Some(saved) = self.saved.take() {
                    self.copy(old, &saved, |src, dst| dst.copy_from_slice(src));
                }
            }
            _ => {}
        }
        if dispose == Dispose::Restore {
            self.saved = Some(self.extract(area));
        }
        self.pending = Some((area, dispose));
    }

    /// Dibuja un fotograma en su sitio. Lo que se salga del lienzo se pierde.
    pub fn draw(&mut self, area: Area, frame: &Image, blend: Blend) {
        match blend {
            Blend::Replace => self.copy(area, frame, |src, dst| dst.copy_from_slice(src)),
            Blend::Over => self.copy(area, frame, |src, dst| {
                for (s, d) in src.as_chunks::<4>().0.iter().zip(dst.as_chunks_mut::<4>().0) {
                    *d = over(*s, *d);
                }
            }),
        }
    }

    fn clear(&mut self, area: Area) {
        let (width, clipped) = (self.image.width() as usize, self.clip(area));
        for y in clipped.y..clipped.y + clipped.height {
            let start = (y as usize * width + clipped.x as usize) * 4;
            self.image.data_mut()[start..][..clipped.width as usize * 4].fill(0);
        }
    }

    /// La parte de `area` que cae dentro del lienzo.
    pub fn clip(&self, area: Area) -> Area {
        let (x, y) = (area.x.min(self.image.width()), area.y.min(self.image.height()));
        Area { x, y, width: area.width.min(self.image.width() - x), height: area.height.min(self.image.height() - y) }
    }

    /// Una copia de un rectángulo del lienzo, ya recortado.
    fn extract(&self, area: Area) -> Image {
        let area = self.clip(area);
        let mut out = Image::new(area.width, area.height);
        let stride = area.width as usize * 4;
        if stride > 0 {
            for (y, row) in out.data_mut().chunks_exact_mut(stride).enumerate() {
                row.copy_from_slice(&self.image.row(area.y + y as u32)[area.x as usize * 4..][..stride]);
            }
        }
        out
    }

    /// Recorre las filas de `source` que caen dentro del lienzo, colocada en la esquina de `area`.
    fn copy(&mut self, area: Area, source: &Image, each: impl Fn(&[u8], &mut [u8])) {
        let width = self.image.width() as usize;
        let clipped = self.clip(area);
        let columns = clipped.width.min(source.width()) as usize * 4;
        for y in 0..clipped.height.min(source.height()) {
            let start = ((clipped.y + y) as usize * width + clipped.x as usize) * 4;
            each(&source.row(y)[..columns], &mut self.image.data_mut()[start..][..columns]);
        }
    }
}

/// Un píxel sobre otro, los dos sin premultiplicar.
fn over(s: [u8; 4], d: [u8; 4]) -> [u8; 4] {
    match (s[3], d[3]) {
        (255, _) | (_, 0) => s,
        (0, _) => d,
        (sa, da) => {
            // Con opacidades de 0 a 255, lo que queda del fondo es `da · (255 - sa) / 255`. Todo va multiplicado por 255.
            let (sa, da) = (u32::from(sa) * 255, u32::from(da) * (255 - u32::from(sa)));
            let total = sa + da;
            let mix = |s: u8, d: u8| ((u32::from(s) * sa + u32::from(d) * da + total / 2) / total) as u8;
            [mix(s[0], d[0]), mix(s[1], d[1]), mix(s[2], d[2]), ((total + 127) / 255) as u8]
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const RED: [u8; 4] = [255, 0, 0, 255];
    const BLUE: [u8; 4] = [0, 0, 255, 255];

    fn square(size: u32, color: [u8; 4]) -> Image {
        Image::from_rgba(size, size, color.repeat((size * size) as usize)).unwrap()
    }

    #[test]
    fn cada_forma_de_retirar_un_fotograma() {
        let area = |x, y, size| Area { x, y, width: size, height: size };
        for (dispose, expected) in [(Dispose::Keep, BLUE), (Dispose::Clear, [0; 4]), (Dispose::Restore, RED)] {
            let mut canvas = Canvas::new(4, 4);
            canvas.begin(area(0, 0, 4), Dispose::Keep);
            canvas.draw(area(0, 0, 4), &square(4, RED), Blend::Replace);
            // Se sale por la esquina.
            canvas.begin(area(2, 2, 5), dispose);
            canvas.draw(area(2, 2, 5), &square(5, BLUE), Blend::Over);
            assert_eq!(canvas.image.pixel(3, 3), Some(BLUE));
            canvas.begin(area(0, 0, 1), Dispose::Keep);
            assert_eq!(canvas.image.pixel(3, 3), Some(expected), "{dispose:?}");
            assert_eq!(canvas.image.pixel(1, 1), Some(RED));
        }
    }

    #[test]
    fn mezcla() {
        assert_eq!(over([10, 20, 30, 0], RED), RED);
        assert_eq!(over([10, 20, 30, 128], [0; 4]), [10, 20, 30, 128]);
        assert_eq!(over([0, 0, 255, 128], RED), [127, 0, 128, 255]);
        assert_eq!(over([0, 0, 255, 128], [255, 0, 0, 128]), [85, 0, 170, 192]);
    }
}
