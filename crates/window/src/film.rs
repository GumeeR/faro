//! Los vídeos que el sistema pone en la ventana sin que pasen por la imagen de la aplicación.

use std::sync::Arc;

use faro_codec::Frame;

/// Un fotograma y su sitio.
#[derive(Clone, Debug)]
pub struct Film {
    /// La imagen, en la memoria del chip que la ha descodificado.
    pub frame: Arc<Frame>,
    /// Izquierda, arriba, anchura y altura, en píxeles de la ventana.
    pub rect: [f64; 4],
}

impl Film {
    /// Lo pone debajo de una imagen premultiplicada de filas de `width` píxeles: se ve por donde sea transparente.
    pub fn lay_under(&self, pixels: &mut [u8], width: usize) {
        let [x, y, w, h] = self.rect;
        let (from, own_width, own_height) =
            (self.frame.to_rgba(), self.frame.width as usize, self.frame.height as usize);
        if from.len() != own_width * own_height * 4 || from.is_empty() || w <= 0.0 || h <= 0.0 {
            return;
        }
        for (row, line) in pixels.chunks_exact_mut(width * 4).enumerate() {
            let v = (row as f64 + 0.5 - y) / h;
            if !(0.0..1.0).contains(&v) {
                continue;
            }
            let source = (v * own_height as f64) as usize * own_width;
            for (column, over) in line.as_chunks_mut::<4>().0.iter_mut().enumerate() {
                let u = (column as f64 + 0.5 - x) / w;
                if over[3] < 255 && (0.0..1.0).contains(&u) {
                    let at = (source + (u * own_width as f64) as usize) * 4;
                    let rest = 255 - u32::from(over[3]);
                    for (o, under) in over.iter_mut().zip(&from[at..at + 4]) {
                        *o = (u32::from(*o) + (u32::from(*under) * rest + 127) / 255).min(255) as u8;
                    }
                }
            }
        }
    }
}

impl PartialEq for Film {
    /// El mismo fotograma, y no solo uno igual.
    fn eq(&self, other: &Film) -> bool {
        Arc::ptr_eq(&self.frame, &other.frame) && self.rect == other.rect
    }
}
