//! La imagen de un vídeo que se está viendo.

use std::any::Any;
use std::sync::{Arc, OnceLock};

use faro_codec::Frame;
use faro_gfx::Surface;
use faro_paint::Film;

/// Un fotograma. Sus píxeles se quedan donde los ha dejado el chip hasta que alguien los pide, y casi nunca hace falta: la imagen la suele poner en la
/// ventana el propio sistema.
pub(crate) struct Shown {
    frame: Arc<Frame>,
    bitmap: OnceLock<Option<Arc<Surface>>>,
}

impl Shown {
    pub fn new(frame: Frame) -> Shown {
        Shown { frame: Arc::new(frame), bitmap: OnceLock::new() }
    }

    fn convert(&self) -> Option<Arc<Surface>> {
        let mut surface = Surface::try_new(self.frame.width, self.frame.height)?;
        let mut pixels = Vec::new();
        self.frame.write_rgba(&mut pixels);
        let out = surface.pixels_mut().as_flattened_mut();
        if pixels.len() != out.len() {
            return None;
        }
        // Es opaca: con el color multiplicado por la opacidad queda igual.
        out.copy_from_slice(&pixels);
        Some(Arc::new(surface))
    }
}

impl Film for Shown {
    fn size(&self) -> (u32, u32) {
        (self.frame.width, self.frame.height)
    }

    fn bitmap(&self) -> Option<Arc<Surface>> {
        self.bitmap.get_or_init(|| self.convert()).clone()
    }

    fn can_float(&self) -> bool {
        !self.frame.layer_contents().is_null()
    }

    fn into_any(self: Arc<Self>) -> Arc<dyn Any + Send + Sync> {
        self
    }
}

/// El fotograma del chip que hay detrás de un vídeo de la lista de dibujo.
pub fn film_frame(film: &Arc<dyn Film>) -> Option<Arc<Frame>> {
    film.clone().into_any().downcast::<Shown>().ok().map(|shown| shown.frame.clone())
}
