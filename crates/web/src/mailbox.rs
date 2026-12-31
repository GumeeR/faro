//! Un buzón entre hilos con sitio contado: quien recoge no sabe cuánto le van a mandar, y quien manda puede tener que esperar.

use std::collections::VecDeque;
use std::sync::{Arc, Condvar, Mutex, MutexGuard, PoisonError};
use std::time::{Duration, Instant};

/// Cada cuánto mira quien espera sitio si todavía tiene sentido esperar.
const PATIENCE: Duration = Duration::from_millis(20);

struct Waiting<T> {
    queue: VecDeque<(usize, T)>,
    bytes: usize,
    is_closed: bool,
    /// Ha pasado algo fuera del buzón que también hay que mirar.
    is_nudged: bool,
}

pub(crate) struct Mailbox<T> {
    waiting: Mutex<Waiting<T>>,
    changed: Condvar,
    /// Avisa a quien recoge, si no está esperando en [`wait`](Self::wait).
    wake: Arc<dyn Fn() + Send + Sync>,
}

impl<T> Mailbox<T> {
    pub fn new(wake: Arc<dyn Fn() + Send + Sync>) -> Mailbox<T> {
        let waiting = Waiting { queue: VecDeque::new(), bytes: 0, is_closed: false, is_nudged: false };
        Mailbox { waiting: Mutex::new(waiting), changed: Condvar::new(), wake }
    }

    fn lock(&self) -> MutexGuard<'_, Waiting<T>> {
        self.waiting.lock().unwrap_or_else(PoisonError::into_inner)
    }

    fn leave(&self, mut waiting: MutexGuard<'_, Waiting<T>>, item: T, size: usize) {
        if waiting.is_closed {
            return;
        }
        waiting.bytes += size;
        let was_empty = waiting.queue.is_empty();
        waiting.queue.push_back((size, item));
        drop(waiting);
        if was_empty {
            self.changed.notify_all();
            (self.wake)();
        }
    }

    /// Deja algo, quepa o no. Es para avisos cortos.
    pub fn post(&self, item: T) {
        self.leave(self.lock(), item, 0);
    }

    /// Deja algo de ese tamaño si con ello no se pasa de `limit`. Falso si no cabe.
    pub fn try_post(&self, item: T, size: usize, limit: usize) -> bool {
        let waiting = self.lock();
        let fits = waiting.bytes.saturating_add(size) <= limit;
        if fits {
            self.leave(waiting, item, size);
        }
        fits
    }

    /// Deja algo de ese tamaño, y si no cabe espera a que se recoja lo que hay. Lo que no cabe ni solo, entra solo. Deja de esperar, y lo tira, si se
    /// cierra el buzón o si `is_over`.
    pub fn post_patiently(&self, item: T, size: usize, limit: usize, is_over: impl Fn() -> bool) {
        let mut waiting = self.lock();
        while waiting.bytes > 0 && waiting.bytes.saturating_add(size) > limit && !waiting.is_closed {
            if is_over() {
                return;
            }
            waiting = self.changed.wait_timeout(waiting, PATIENCE).unwrap_or_else(PoisonError::into_inner).0;
        }
        self.leave(waiting, item, size);
    }

    /// Lo primero que haya.
    pub fn take(&self) -> Option<T> {
        let mut waiting = self.lock();
        let (size, item) = waiting.queue.pop_front()?;
        waiting.bytes -= size;
        drop(waiting);
        self.changed.notify_all();
        Some(item)
    }

    pub fn is_empty(&self) -> bool {
        self.lock().queue.is_empty()
    }

    /// Despierta a quien espere en [`wait`](Self::wait).
    pub fn nudge(&self) {
        self.lock().is_nudged = true;
        self.changed.notify_all();
    }

    /// Espera a que haya algo, a que alguien avise o a esa hora.
    pub fn wait(&self, until: Option<Instant>) {
        let mut waiting = self.lock();
        while waiting.queue.is_empty() && !waiting.is_nudged && !waiting.is_closed {
            waiting = match until {
                None => self.changed.wait(waiting).unwrap_or_else(PoisonError::into_inner),
                Some(until) => {
                    let left = until.saturating_duration_since(Instant::now());
                    if left.is_zero() {
                        break;
                    }
                    self.changed.wait_timeout(waiting, left).unwrap_or_else(PoisonError::into_inner).0
                }
            };
        }
        waiting.is_nudged = false;
    }

    /// Ya no lo va a recoger nadie.
    pub fn close(&self) {
        let queue = {
            let mut waiting = self.lock();
            waiting.is_closed = true;
            waiting.bytes = 0;
            std::mem::take(&mut waiting.queue)
        };
        self.changed.notify_all();
        // Fuera del cerrojo: soltar una petición sin contestar avisa a quien la hizo.
        drop(queue);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn espera_a_que_haya_sitio() {
        let mailbox = Arc::new(Mailbox::new(Arc::new(|| {})));
        assert!(mailbox.try_post(1, 60, 100) && !mailbox.try_post(2, 60, 100));
        let theirs = mailbox.clone();
        let thread = std::thread::spawn(move || {
            theirs.post_patiently(3, 500, 100, || false);
            theirs.post_patiently(4, 1, 100, || true);
            theirs.post_patiently(5, 1, 100, || false);
        });
        assert_eq!(mailbox.take(), Some(1));
        mailbox.wait(None);
        assert_eq!(mailbox.take(), Some(3), "lo que no cabe entra solo");
        mailbox.wait(None);
        let next = mailbox.take();
        assert!(next == Some(4) || next == Some(5));
        thread.join().expect("no falla");
        mailbox.close();
        mailbox.post(6);
        mailbox.wait(None);
        assert_eq!(mailbox.take(), None);
        let start = Instant::now();
        Mailbox::<u8>::new(Arc::new(|| {})).wait(Some(start + Duration::from_millis(5)));
        assert!(start.elapsed() >= Duration::from_millis(5));
    }
}
