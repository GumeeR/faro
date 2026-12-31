//! Imagen decodificada.

use std::fmt;

/// Píxeles RGBA de 8 bits por canal, sRGB y alfa **sin premultiplicar**, por filas y de arriba abajo.
#[derive(Clone, PartialEq, Eq)]
pub struct Image {
    width: u32,
    height: u32,
    data: Vec<u8>,
}

impl Image {
    /// Imagen transparente.
    ///
    /// # Panics
    ///
    /// Si los píxeles no caben en memoria direccionable. Quien decodifica comprueba antes las medidas.
    pub fn new(width: u32, height: u32) -> Image {
        let len = (width as usize).checked_mul(height as usize).and_then(|n| n.checked_mul(4));
        Image { width, height, data: vec![0; len.expect("imagen demasiado grande")] }
    }

    /// A partir de píxeles ya decodificados. `None` si la longitud no es `ancho · alto · 4`.
    pub fn from_rgba(width: u32, height: u32, data: Vec<u8>) -> Option<Image> {
        let len = (width as usize).checked_mul(height as usize)?.checked_mul(4)?;
        (data.len() == len).then_some(Image { width, height, data })
    }

    /// Ancho en píxeles.
    pub fn width(&self) -> u32 {
        self.width
    }

    /// Alto en píxeles.
    pub fn height(&self) -> u32 {
        self.height
    }

    /// Todos los píxeles.
    pub fn data(&self) -> &[u8] {
        &self.data
    }

    /// Todos los píxeles, para modificarlos.
    pub fn data_mut(&mut self) -> &mut [u8] {
        &mut self.data
    }

    /// Una fila.
    pub fn row(&self, y: u32) -> &[u8] {
        let stride = self.width as usize * 4;
        &self.data[y as usize * stride..][..stride]
    }

    /// Un píxel, o `None` fuera de la imagen.
    pub fn pixel(&self, x: u32, y: u32) -> Option<[u8; 4]> {
        if x >= self.width || y >= self.height {
            return None;
        }
        let i = (y as usize * self.width as usize + x as usize) * 4;
        self.data[i..i + 4].try_into().ok()
    }

    /// Cambia un píxel; fuera de la imagen no hace nada.
    pub fn set_pixel(&mut self, x: u32, y: u32, rgba: [u8; 4]) {
        if x < self.width && y < self.height {
            let i = (y as usize * self.width as usize + x as usize) * 4;
            self.data[i..i + 4].copy_from_slice(&rgba);
        }
    }

    /// Verdadero si ningún píxel deja ver lo que hay debajo.
    pub fn is_opaque(&self) -> bool {
        self.data.as_chunks::<4>().0.iter().all(|p| p[3] == 255)
    }
}

impl fmt::Debug for Image {
    /// Sin los píxeles, que inundarían cualquier mensaje de error.
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "Image({}×{})", self.width, self.height)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn acceso_a_pixeles() {
        let mut image = Image::new(3, 2);
        image.set_pixel(2, 1, [1, 2, 3, 4]);
        image.set_pixel(3, 0, [9; 4]);
        assert_eq!(image.pixel(2, 1), Some([1, 2, 3, 4]));
        assert_eq!(image.row(1)[8..], [1, 2, 3, 4]);
        assert_eq!(image.pixel(0, 2), None);
        assert_eq!(image.row(0), [0; 12]);
        assert!(Image::from_rgba(2, 2, vec![0; 15]).is_none());
        assert!(Image::from_rgba(u32::MAX, u32::MAX, vec![]).is_none());
    }
}
