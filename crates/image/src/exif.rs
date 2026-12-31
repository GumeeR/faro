//! La orientación de una foto: la cámara guarda la imagen como la ve el sensor y dice aparte cómo la sujetaban.

use faro_base::Image;

use crate::Area;
use crate::reader::Reader;

/// Una de las ocho formas de colocar la imagen, con la numeración de EXIF.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct Orientation(u8);

impl Orientation {
    pub const NORMAL: Orientation = Orientation(1);

    /// La busca en un bloque TIFF, que es lo que hay dentro de EXIF. Si algo no cuadra, la normal.
    pub fn read(tiff: &[u8]) -> Orientation {
        Self::find(tiff).unwrap_or(Orientation::NORMAL)
    }

    fn find(tiff: &[u8]) -> Option<Orientation> {
        const TAG: u16 = 0x0112;
        const SHORT: u16 = 3;
        let big_endian = match tiff.first_chunk::<4>()? {
            b"MM\0*" => true,
            b"II*\0" => false,
            _ => return None,
        };
        let u16_at = |r: &mut Reader| if big_endian { r.u16_be() } else { r.u16_le() }.ok();
        let mut r = Reader::at(tiff, 4);
        let offset = if big_endian { r.u32_be() } else { r.u32_le() }.ok()?;
        let mut r = Reader::at(tiff, offset as usize);
        for _ in 0..u16_at(&mut r)? {
            let (tag, kind) = (u16_at(&mut r)?, u16_at(&mut r)?);
            r.take(4).ok()?;
            let value = u16_at(&mut r)?;
            r.take(2).ok()?;
            if tag == TAG {
                return (kind == SHORT && (1..=8).contains(&value)).then_some(Orientation(value as u8));
            }
        }
        None
    }

    /// Verdadero si el ancho y el alto se intercambian.
    pub fn swaps_axes(self) -> bool {
        self.0 >= 5
    }

    /// Las medidas de la imagen ya colocada.
    pub fn size(self, width: u32, height: u32) -> (u32, u32) {
        if self.swaps_axes() { (height, width) } else { (width, height) }
    }

    /// Dónde queda un rectángulo de una imagen de estas medidas.
    pub fn area(self, area: Area, width: u32, height: u32) -> Area {
        let (right, below) = (width - area.x - area.width, height - area.y - area.height);
        let (x, y) = match self.0 {
            2 => (right, area.y),
            3 => (right, below),
            4 => (area.x, below),
            5 => (area.y, area.x),
            6 => (below, area.x),
            7 => (below, right),
            8 => (area.y, right),
            _ => (area.x, area.y),
        };
        let (width, height) = self.size(area.width, area.height);
        Area { x, y, width, height }
    }

    pub fn apply(self, image: Image) -> Image {
        if self == Orientation::NORMAL {
            return image;
        }
        let (w, h) = (image.width() as usize, image.height() as usize);
        let (width, height) = self.size(image.width(), image.height());
        let source = image.data().as_chunks::<4>().0;
        let mut out = Image::new(width, height);
        let target = out.data_mut().as_chunks_mut::<4>().0;
        // De dónde sale el píxel (0, 0) y cuánto se avanza en el original por cada columna y por cada fila.
        let (w, last_x, last_y) = (w as isize, w as isize - 1, (h as isize - 1) * w as isize);
        let (start, column, row) = match self.0 {
            2 => (last_x, -1, w),
            3 => (last_y + last_x, -1, -w),
            4 => (last_y, 1, -w),
            5 => (0, w, 1),
            6 => (last_y, -w, 1),
            7 => (last_y + last_x, -w, -1),
            8 => (last_x, w, -1),
            _ => (0, 1, w),
        };
        for (y, line) in target.chunks_exact_mut(width as usize).enumerate() {
            let mut at = start + row * y as isize;
            for pixel in line {
                *pixel = source[at as usize];
                at += column;
            }
        }
        out
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn las_ocho_orientaciones() {
        // Una imagen de 3×2 con los píxeles numerados. Lo esperado es la tabla de la norma EXIF: dónde quedan la primera fila y columna.
        let image = Image::from_rgba(3, 2, (0..6).flat_map(|i| [i, 0, 0, 255]).collect()).unwrap();
        let expected: [&[u8]; 8] = [
            &[0, 1, 2, 3, 4, 5],
            &[2, 1, 0, 5, 4, 3],
            &[5, 4, 3, 2, 1, 0],
            &[3, 4, 5, 0, 1, 2],
            &[0, 3, 1, 4, 2, 5],
            &[3, 0, 4, 1, 5, 2],
            &[5, 2, 4, 1, 3, 0],
            &[2, 5, 1, 4, 0, 3],
        ];
        for (i, expected) in expected.iter().enumerate() {
            let orientation = Orientation(i as u8 + 1);
            let out = orientation.apply(image.clone());
            assert_eq!((out.width(), out.height()), orientation.size(3, 2));
            let got: Vec<u8> = out.data().chunks(4).map(|p| p[0]).collect();
            assert_eq!(&got, expected, "orientación {}", i + 1);
            // El rectángulo de un solo píxel, el 2, tiene que caer donde está el 2.
            let area = orientation.area(Area { x: 2, y: 0, width: 1, height: 1 }, 3, 2);
            assert_eq!(out.pixel(area.x, area.y), Some([2, 0, 0, 255]), "orientación {}", i + 1);
        }
    }

    #[test]
    fn lectura_de_exif() {
        let big = b"MM\0*\0\0\0\x08\0\x02\x01\x00\0\x03\0\0\0\x01\0\x07\0\0\x01\x12\0\x03\0\0\0\x01\0\x06\0\0";
        assert_eq!(Orientation::read(big), Orientation(6));
        let little = b"II*\0\x08\0\0\0\x01\0\x12\x01\x03\0\x01\0\0\0\x08\0\0\0";
        assert_eq!(Orientation::read(little), Orientation(8));
        for n in 0..little.len() - 2 {
            assert_eq!(Orientation::read(&little[..n]), Orientation::NORMAL, "cortado en {n}");
        }
        assert_eq!(Orientation::read(b"II*\0\xff\xff\xff\xff"), Orientation::NORMAL);
    }
}
