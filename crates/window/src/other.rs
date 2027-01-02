//! Sistemas sin ventana nativa: todo compila y [`run`] dice que no puede.

use std::path::PathBuf;

use crate::{App, Cursor, Error, WindowOptions};

/// Ventana. En este sistema no llega a existir ninguna.
#[derive(Debug)]
pub struct Window(());

/// Despierta al hilo de la ventana.
#[derive(Debug, Clone)]
pub struct Waker(());

impl Waker {
    /// No hace nada.
    pub fn wake(&self) {}
}

/// El refresco de la pantalla. En este sistema no se sabe.
#[derive(Debug)]
pub struct Pulse(());

impl Pulse {
    /// No hace nada.
    pub fn run(&self, _is_wanted: bool) {}

    /// Nunca se ha avisado.
    pub fn last(&self) -> Option<(std::time::Duration, std::time::Instant)> {
        None
    }
}

#[allow(missing_docs)]
impl Window {
    pub fn pulse(&self, _beat: impl Fn() + Send + 'static) -> Option<Pulse> {
        None
    }
    pub fn size(&self) -> (f64, f64) {
        (0.0, 0.0)
    }
    pub fn scale(&self) -> f64 {
        1.0
    }
    pub fn pixel_size(&self) -> (usize, usize) {
        (0, 0)
    }
    pub fn show(&self, _scene: &crate::Scene<'_>) {}
    pub fn picture(&self) -> (Vec<u8>, usize, usize) {
        (Vec::new(), 0, 0)
    }
    pub fn photograph(&self) -> Option<(Vec<u8>, usize, usize)> {
        None
    }
    pub fn set_title(&self, _title: &str) {}
    pub fn set_cursor(&self, _cursor: Cursor) {}
    pub fn set_caret(&self, _x: f64, _y: f64, _height: f64) {}
    pub fn stop_composing(&self) {}
    pub fn start_drag(&self) {}
    pub fn toggle_zoom(&self) {}
    pub fn set_full_screen(&self, _is_full: bool) {}
    pub fn is_full_screen(&self) -> bool {
        false
    }
    pub fn close(&self) {}
    pub fn waker(&self) -> Waker {
        Waker(())
    }
}

/// Devuelve siempre [`Error::Unsupported`].
///
/// # Errors
///
/// Siempre.
pub fn run(_options: WindowOptions, _app: impl App + 'static) -> Result<(), Error> {
    Err(Error::Unsupported)
}

/// Aquí no hay marca que poner.
pub fn mark_as_downloaded(_path: &std::path::Path) {}

/// Sin portapapeles.
pub fn clipboard_text() -> Option<String> {
    None
}

/// Sin portapapeles.
pub fn set_clipboard_text(_text: &str) {}

/// Siempre claro.
pub fn system_is_dark() -> bool {
    false
}

/// El de la variable `LANG`, como `es-CO`.
pub fn system_language() -> String {
    let text = std::env::var("LANG").unwrap_or_default();
    let tag = text.split(['.', '@']).next().unwrap_or_default();
    if tag == "C" || tag == "POSIX" { String::new() } else { tag.replace('_', "-") }
}

/// No hace nada.
pub fn put_thread_first(_is_first: bool) {}

/// Nadie lo ha pedido.
pub fn system_reduces_motion() -> bool {
    false
}

/// Nadie ha dicho que no.
pub fn system_scrolls_gradually() -> bool {
    true
}

/// Sin diálogo.
pub fn pick_files(_multiple: bool) -> Vec<PathBuf> {
    Vec::new()
}

/// Sin diálogo.
pub fn pick_save_path(_name: &str) -> Option<PathBuf> {
    None
}

/// No se sabe.
pub fn is_short_of_memory() -> bool {
    false
}

/// No hace nada.
pub fn release_memory() {}

/// La memoria del programa: aquí, la del sistema.
pub use std::alloc::System as Memory;

/// Solo hace `work`.
pub fn with_own_memory<T>(work: impl FnOnce() -> T) -> T {
    work()
}

/// No hace nada.
pub fn mark_short_lived(_is_short: bool) -> bool {
    false
}

/// Aquí no se aparta nada.
pub fn short_lived_sheets() -> usize {
    0
}

/// Una superficie en memoria corriente.
#[derive(Debug)]
pub(crate) struct Surface {
    pixels: Vec<[u8; 4]>,
    size: (usize, usize),
}

impl Surface {
    pub fn new(width: usize, height: usize) -> Option<Surface> {
        Some(Surface { pixels: vec![[0; 4]; width * height], size: (width, height) })
    }
    pub fn is_in_use(&self) -> bool {
        false
    }
}

/// Una superficie con la que se está trabajando.
#[derive(Debug)]
pub(crate) struct Held(std::sync::Arc<Surface>);

impl Held {
    pub fn read(surface: &std::sync::Arc<Surface>) -> Option<Held> {
        Some(Held(surface.clone()))
    }
    pub fn write(mut surface: std::sync::Arc<Surface>) -> Option<Held> {
        std::sync::Arc::get_mut(&mut surface).is_some().then_some(Held(surface))
    }
    pub fn stride(&self) -> usize {
        self.0.size.0
    }
    pub fn pixels(&self) -> &[[u8; 4]] {
        &self.0.pixels
    }
    pub fn pixels_mut(&mut self) -> &mut [[u8; 4]] {
        std::sync::Arc::get_mut(&mut self.0).map_or(&mut [], |surface| &mut surface.pixels)
    }
    pub fn release(self) -> std::sync::Arc<Surface> {
        self.0
    }
}
