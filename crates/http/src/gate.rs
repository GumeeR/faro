//! Quien decide si lo que pide una página llega a salir. La red no sabe por qué: solo pregunta, antes de ponerlo en la cola y otra vez en cada
//! redirección, y obedece.

use std::fmt;
use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};

use crate::error::ErrorKind;
use crate::request::Request;
use crate::response::{Event, Source};

/// Qué se hace con una petición.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Verdict {
    /// Sigue su camino.
    Pass,
    /// No sale. Quien la hizo recibe un fallo de clase [`Filtered`](ErrorKind::Filtered).
    Stop,
    /// No sale, y se contesta con este guion como si lo hubiera mandado el servidor.
    Answer(&'static str),
}

/// Quien contesta a eso. Se le pregunta desde el hilo que hace la petición, así que no puede entretenerse.
pub trait Gate: Send + Sync {
    /// Qué se hace con esta petición. En una redirección, `request.url` es la dirección a la que lleva.
    fn judge(&self, request: &Request) -> Verdict;

    /// Si con ella hay que decir que la persona no quiere que se vendan ni se compartan sus datos (`Sec-GPC`).
    fn wants_privacy(&self, _request: &Request) -> bool {
        false
    }
}

/// Lleva la cuenta de lo que no ha salido. Las copias cuentan juntas.
#[derive(Clone, Default)]
pub struct Tally(Arc<AtomicUsize>);

impl Tally {
    /// Cuántas van.
    pub fn count(&self) -> usize {
        self.0.load(Ordering::Relaxed)
    }

    pub(crate) fn add(&self) {
        self.0.fetch_add(1, Ordering::Relaxed);
    }

    /// Mira si un suceso dice que la petición no ha salido.
    pub(crate) fn note(&self, event: &Event) {
        let is_stopped = match event {
            Event::Failed(error) => error.kind() == ErrorKind::Filtered,
            Event::Response(head) => head.source == Source::Substitute,
            Event::Data(_) | Event::End => false,
        };
        if is_stopped {
            self.add();
        }
    }
}

impl fmt::Debug for Tally {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_tuple("Tally").field(&self.count()).finish()
    }
}
