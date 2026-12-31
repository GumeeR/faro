//! Una cola entre dos hilos que sabe cuánto pesa lo que lleva dentro, para que quien produce no llene la memoria de quien consume.

use std::collections::VecDeque;
use std::sync::{Condvar, Mutex, MutexGuard, PoisonError};
use std::time::Instant;

#[derive(Debug)]
pub(crate) struct Queue<T> {
    state: Mutex<State<T>>,
    changed: Condvar,
}

#[derive(Debug)]
struct State<T> {
    items: VecDeque<(T, usize)>,
    weight: usize,
    /// Quien consume ya no quiere más.
    is_closed: bool,
    is_interrupted: bool,
}

/// Lo que ha pasado al esperar.
#[derive(Debug, PartialEq, Eq)]
pub(crate) enum Pop<T> {
    Item(T, usize),
    TimedOut,
    Interrupted,
}

impl<T> Queue<T> {
    pub fn new() -> Queue<T> {
        let state = State { items: VecDeque::new(), weight: 0, is_closed: false, is_interrupted: false };
        Queue { state: Mutex::new(state), changed: Condvar::new() }
    }

    fn lock(&self) -> MutexGuard<'_, State<T>> {
        self.state.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// Añade sin esperar. Falso si ya no hay nadie al otro lado.
    pub fn push(&self, item: T, weight: usize) -> bool {
        self.push_when(item, weight, usize::MAX)
    }

    /// Añade cuando lo que hay dentro pesa menos de `limit`. Falso si ya no hay nadie al otro lado.
    pub fn push_when(&self, item: T, weight: usize, limit: usize) -> bool {
        let mut state = self.lock();
        while state.weight >= limit && !state.is_closed {
            state = self.changed.wait(state).unwrap_or_else(PoisonError::into_inner);
        }
        if !state.is_closed {
            state.weight += weight;
            state.items.push_back((item, weight));
            self.changed.notify_all();
        }
        !state.is_closed
    }

    /// Saca lo primero, esperando si hace falta hasta `deadline`.
    pub fn pop(&self, deadline: Option<Instant>) -> Pop<T> {
        let mut state = self.lock();
        loop {
            if state.is_interrupted {
                return Pop::Interrupted;
            }
            if let Some((item, weight)) = state.items.pop_front() {
                state.weight -= weight;
                self.changed.notify_all();
                return Pop::Item(item, weight);
            }
            state = match deadline {
                None => self.changed.wait(state).unwrap_or_else(PoisonError::into_inner),
                Some(deadline) => {
                    let left = deadline.saturating_duration_since(Instant::now());
                    if left.is_zero() {
                        return Pop::TimedOut;
                    }
                    self.changed.wait_timeout(state, left).unwrap_or_else(PoisonError::into_inner).0
                }
            };
        }
    }

    /// Despierta a quien espera y hace que no vuelva a esperar.
    pub fn interrupt(&self) {
        self.lock().is_interrupted = true;
        self.changed.notify_all();
    }

    /// Quien consume se va: se tira lo que hubiera y no se admite nada más.
    pub fn close(&self) {
        let mut state = self.lock();
        state.is_closed = true;
        state.items.clear();
        state.weight = 0;
        self.changed.notify_all();
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::Arc;
    use std::time::Duration;

    #[test]
    fn el_que_produce_espera_a_que_haya_sitio() {
        let queue = Arc::new(Queue::new());
        let producer = std::thread::spawn({
            let queue = queue.clone();
            move || (0..100).take_while(|&i| queue.push_when(i, 10, 25)).count()
        });
        for expected in 0..50 {
            assert_eq!(queue.pop(None), Pop::Item(expected, 10));
            assert!(queue.lock().weight <= 30);
        }
        queue.close();
        assert!(producer.join().unwrap() < 100);
        assert!(!queue.push(1, 1));
    }

    #[test]
    fn plazo_e_interrupcion() {
        let queue: Queue<u8> = Queue::new();
        assert_eq!(queue.pop(Some(Instant::now() + Duration::from_millis(5))), Pop::TimedOut);
        queue.push(1, 0);
        queue.interrupt();
        assert_eq!(queue.pop(None), Pop::Interrupted);
    }
}
