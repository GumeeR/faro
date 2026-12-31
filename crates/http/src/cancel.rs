//! Cancelar algo que está esperando en otro hilo.

use std::fmt;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, PoisonError};

type Wake = Arc<dyn Fn() + Send + Sync>;

/// Sirve para cancelar una petición desde cualquier hilo. Se puede clonar; todas las copias cancelan lo mismo.
#[derive(Clone, Default)]
pub struct Canceller(Arc<State>);

#[derive(Default)]
struct State {
    is_cancelled: AtomicBool,
    /// Cómo despertar al hilo que trabaja, si ahora mismo está esperando algo.
    wake: Mutex<Option<Wake>>,
}

impl Canceller {
    pub(crate) fn new() -> Canceller {
        Canceller::default()
    }

    /// Cancela. No espera a que se note, y hacerlo dos veces, o cuando ya ha terminado, no hace nada.
    pub fn cancel(&self) {
        self.0.is_cancelled.store(true, Ordering::SeqCst);
        // Se llama sin el cerrojo puesto: lo que despierta puede querer cambiar cómo se le despierta.
        let wake = self.0.wake.lock().unwrap_or_else(PoisonError::into_inner).clone();
        if let Some(wake) = wake {
            wake();
        }
    }

    /// Si se ha cancelado.
    pub fn is_cancelled(&self) -> bool {
        self.0.is_cancelled.load(Ordering::SeqCst)
    }

    /// Mientras viva lo que devuelve, cancelar llama a `wake`. Si ya estaba cancelado, la llama en el acto.
    pub(crate) fn watch(&self, wake: impl Fn() + Send + Sync + 'static) -> Watch<'_> {
        let wake: Wake = Arc::new(wake);
        *self.0.wake.lock().unwrap_or_else(PoisonError::into_inner) = Some(wake.clone());
        // Se mira después de apuntarse: si se cancela entre medias, alguno de los dos lados se entera.
        if self.is_cancelled() {
            wake();
        }
        Watch(self)
    }
}

impl fmt::Debug for Canceller {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Canceller").field("is_cancelled", &self.is_cancelled()).finish()
    }
}

/// Deja de avisar al soltarse.
pub(crate) struct Watch<'a>(&'a Canceller);

impl Drop for Watch<'_> {
    fn drop(&mut self) {
        *self.0.0.wake.lock().unwrap_or_else(PoisonError::into_inner) = None;
    }
}
