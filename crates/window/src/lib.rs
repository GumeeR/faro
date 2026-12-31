//! Una ventana nativa de macOS, sin bindings ajenos: solo el runtime de Objective-C.
//!
//! La ventana no sabe dibujar. Entrega sucesos (ratón, teclado, menús, cambios de tamaño) y muestra los píxeles que se le
//! den. Con `faro-codec`, son **las únicas crates de Faro con `unsafe`**, y casi todo está en `macos/objc.rs`.
//!
//! ```no_run
//! use faro_window::{App, Event, Window, WindowOptions, run};
//! use std::time::Instant;
//!
//! struct Gris;
//! impl App for Gris {
//!     fn event(&mut self, window: &Window, event: Event) {
//!         if event == Event::CloseRequested {
//!             window.close();
//!         }
//!     }
//!     fn idle(&mut self, window: &Window) -> Option<Instant> {
//!         let (w, h) = window.pixel_size();
//!         let row = vec![[200, 200, 200, 255]; w];
//!         window.present((w, h), 0..h, &[], &mut |_, _| Some(&row));
//!         None // hasta el próximo suceso no hay nada que hacer
//!     }
//! }
//! run(WindowOptions::default(), Gris).unwrap();
//! ```
//!
//! AppKit solo funciona en el hilo principal, y [`run`] no vuelve hasta que se cierra la ventana. El trabajo pesado va en
//! otros hilos, que avisan con un [`Waker`]. En otros sistemas la crate compila, pero [`run`] devuelve un error.

mod event;
mod film;
mod keys;

#[cfg(target_os = "macos")]
#[path = "macos/mod.rs"]
mod platform;
#[cfg(not(target_os = "macos"))]
#[path = "other.rs"]
mod platform;

/// Da una fila de una imagen, que se cuenta desde arriba. La escribe en el sitio que se le deja o, si ya está hecha en otro, dice dónde.
pub type Painter<'f, 'a> = dyn FnMut(usize, &mut [[u8; 4]]) -> Option<&'a [[u8; 4]]> + 'f;

pub use event::{App, Cursor, Error, Event, Key, KeyEvent, Menu, MenuItem, Modifiers, MouseButton, WindowOptions};
pub use film::Film;
pub use platform::{
    Memory, Waker, Window, clipboard_text, is_short_of_memory, mark_as_downloaded, pick_files, pick_save_path,
    release_memory, run, set_clipboard_text, system_is_dark, system_reduces_motion, with_own_memory,
};
