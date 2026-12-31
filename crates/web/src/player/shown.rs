//! La imagen de un vídeo que se está viendo.

use std::any::Any;
use std::fmt;
use std::sync::{Arc, OnceLock, Weak};

use faro_codec::Frame;
use faro_gfx::Surface;
use faro_paint::Film;

use super::{News, Shared};

/// Un fotograma. Sus píxeles se quedan donde los ha dejado el chip hasta que alguien los pide, y casi nunca hace falta: la imagen la suele poner en la
/// ventana el propio sistema.
pub(crate) struct Shown {
    frame: Arc<Frame>,
    bitmap: OnceLock<Option<Arc<Surface>>>,
    /// El vídeo del que es.
    owner: Weak<Shared>,
}

impl Shown {
    pub fn new(frame: Frame, owner: &Arc<Shared>) -> Shown {
        Shown { frame: Arc::new(frame), bitmap: OnceLock::new(), owner: Arc::downgrade(owner) }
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

/// Por dónde va saliendo la imagen de un vídeo.
///
/// Quien enseña la página puede coger de aquí cada imagen sin pasar por ella: así el vídeo sigue aunque un guion la tenga ocupada, y ella no tiene
/// que volver a pintarse sesenta veces por segundo.
#[derive(Clone)]
pub struct Screen(Arc<Shared>);

impl Screen {
    /// La de un vídeo de la lista de dibujo.
    pub fn of(film: &Arc<dyn Film>) -> Option<Screen> {
        let shown = film.clone().into_any().downcast::<Shown>().ok()?;
        shown.owner.upgrade().map(Screen)
    }

    /// La última imagen, en la memoria del chip que la ha descodificado.
    pub fn latest(&self) -> Option<Arc<Frame>> {
        self.0.lock().frame.as_ref().map(|shown| shown.frame.clone())
    }

    /// Llama a `watcher` con cada imagen nueva, desde el hilo del vídeo. Mientras alguien mire, la página solo se entera de las que le hacen falta.
    pub fn watch(&self, watcher: impl Fn() + Send + Sync + 'static) {
        self.0.lock().watcher = Some(Arc::new(watcher));
    }

    /// Deja de mirar. Las siguientes las pinta la página, empezando por la que haya ahora.
    pub fn unwatch(&self) {
        if self.0.lock().watcher.take().is_some() {
            self.0.tell(News::Frame);
        }
    }
}

impl PartialEq for Screen {
    /// Que sean del mismo vídeo.
    fn eq(&self, other: &Screen) -> bool {
        Arc::ptr_eq(&self.0, &other.0)
    }
}

impl fmt::Debug for Screen {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_tuple("Screen").field(&self.latest().map(|frame| (frame.width, frame.height))).finish()
    }
}
