//! Avisar a quien reparte la memoria de que algo va a durar poco.
//!
//! Si lo que muere enseguida se reserva mezclado con lo que se queda, deja agujeros que ya no se pueden devolver. Quien sabe cuánto va a durar lo que
//! hace lo dice aquí, y el programa une al arrancar este aviso con su asignador ([`connect`]). Si no lo une, no pasa nada.
//!
//! ```
//! use faro_base::lifespan::{long_lived, short_lived};
//!
//! let mut names = Vec::new();
//! let count = short_lived(|| {
//!     let words: Vec<String> = "uno dos uno".split(' ').map(str::to_owned).collect();
//!     // Lo que sale de aquí y se queda.
//!     names = long_lived(|| vec![words[0].clone()]);
//!     words.len()
//! });
//! assert_eq!((count, names[0].as_str()), (3, "uno"));
//! ```

use std::sync::OnceLock;

/// Cambia en este hilo si lo que se reserve va a durar poco, y dice cómo estaba.
type Mark = fn(bool) -> bool;

static MARK: OnceLock<Mark> = OnceLock::new();

/// Une los avisos con el asignador. Solo cuenta la primera vez.
pub fn connect(mark: fn(bool) -> bool) {
    let _ = MARK.set(mark);
}

/// Casi todo lo que reserve `work` en este hilo se va a soltar pronto. Lo poco que se quede sujeta una hoja entera: hay que copiarlo fuera o envolverlo en
/// [`long_lived`].
pub fn short_lived<T>(work: impl FnOnce() -> T) -> T {
    marked(true, work)
}

/// Dentro de [`short_lived`], lo que reserve `work` se queda.
pub fn long_lived<T>(work: impl FnOnce() -> T) -> T {
    marked(false, work)
}

fn marked<T>(is_short: bool, work: impl FnOnce() -> T) -> T {
    /// Deja el aviso como estaba aunque falle lo de dentro.
    struct Restore(Mark, bool);
    impl Drop for Restore {
        fn drop(&mut self) {
            (self.0)(self.1);
        }
    }
    let _restore = MARK.get().map(|mark| Restore(*mark, mark(is_short)));
    work()
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::cell::Cell;

    thread_local! {
        static NOW: Cell<bool> = const { Cell::new(false) };
    }

    #[test]
    fn el_aviso_vuelve_a_como_estaba_aunque_se_anide_o_falle() {
        connect(|is_short| NOW.replace(is_short));
        let seen = short_lived(|| {
            let before = NOW.get();
            let inside = long_lived(|| (NOW.get(), short_lived(|| NOW.get()), NOW.get()));
            (before, inside, NOW.get())
        });
        assert_eq!(seen, (true, (false, true, false), true));
        assert!(!NOW.get());
        let failed = std::panic::catch_unwind(|| short_lived(|| panic!("a propósito")));
        assert!(failed.is_err() && !NOW.get());
    }
}
