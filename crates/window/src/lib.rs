//! Una ventana nativa de macOS, sin bindings ajenos: solo el runtime de Objective-C.
//!
//! La ventana no sabe dibujar. Entrega sucesos (ratón, teclado, menús, cambios de tamaño) y muestra los píxeles que se le
//! den. Con `faro-codec`, son **las únicas crates de Faro con `unsafe`**, y casi todo está en `macos/objc.rs`.
//!
//! ```no_run
//! use faro_window::{App, Event, Scene, Window, WindowOptions, run};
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
//!         window.show(&Scene { empty: [200; 3], ..Scene::default() });
//!         None // hasta el próximo suceso no hay nada que hacer
//!     }
//! }
//! run(WindowOptions::default(), Gris).unwrap();
//! ```
//!
//! AppKit solo funciona en el hilo principal, y [`run`] no vuelve hasta que se cierra la ventana. El trabajo pesado va en
//! otros hilos, que avisan con un [`Waker`]. En otros sistemas la crate compila, pero [`run`] devuelve un error.

mod event;
mod full;
mod keys;
mod pane;
mod scene;

#[cfg(target_os = "macos")]
#[path = "macos/mod.rs"]
mod platform;
#[cfg(not(target_os = "macos"))]
#[path = "other.rs"]
mod platform;

pub use event::{
    App, Cursor, Error, Event, Key, KeyEvent, Menu, MenuItem, Modifiers, MouseButton, Swipe, WindowOptions,
};
pub use pane::{Draft, Pane, Part, Seen, Shown};
pub use platform::{
    Memory, Pulse, Waker, Window, clipboard_text, is_short_of_memory, mark_as_downloaded, mark_short_lived, pick_files,
    pick_save_path, put_thread_first, release_memory, run, set_clipboard_text, short_lived_sheets, system_is_dark,
    system_language, system_reduces_motion, system_scrolls_gradually, with_own_memory,
};
pub use scene::{Bar, Film, Level, Scene};
