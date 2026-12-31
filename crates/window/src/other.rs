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

#[allow(missing_docs)]
impl Window {
    pub fn size(&self) -> (f64, f64) {
        (0.0, 0.0)
    }
    pub fn scale(&self) -> f64 {
        1.0
    }
    pub fn pixel_size(&self) -> (usize, usize) {
        (0, 0)
    }
    pub fn present(
        &self,
        _size: (usize, usize),
        _rows: std::ops::Range<usize>,
        _films: &[crate::Film],
        _paint: &mut crate::Painter<'_, '_>,
    ) {
    }
    pub fn picture(&self) -> Option<(Vec<u8>, usize, usize)> {
        None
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

/// Nadie lo ha pedido.
pub fn system_reduces_motion() -> bool {
    false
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
