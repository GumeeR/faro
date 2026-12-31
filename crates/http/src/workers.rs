//! Los hilos que llevan las peticiones. Cada una necesita uno mientras dura, porque se pasa la vida esperando; los que sobran se van solos.

use std::collections::BTreeMap;
use std::sync::{Arc, Condvar, Mutex, PoisonError};
use std::thread;
use std::time::Duration;

use crate::request::Priority;

/// Peticiones a la vez. Las demás esperan su turno.
const MAX_THREADS: usize = 128;
/// Lo que espera un hilo sin trabajo antes de irse.
const PATIENCE: Duration = Duration::from_secs(5);

type Task = Box<dyn FnOnce() + Send>;

#[derive(Default)]
pub(crate) struct Workers(Arc<Shared>);

#[derive(Default)]
struct Shared {
    state: Mutex<State>,
    changed: Condvar,
}

#[derive(Default)]
struct State {
    /// Por prioridad (primero la mayor) y orden de llegada.
    tasks: BTreeMap<(std::cmp::Reverse<Priority>, u64), Task>,
    arrivals: u64,
    threads: usize,
    idle: usize,
}

impl Workers {
    /// Ejecuta algo en otro hilo en cuanto se pueda.
    pub fn run(&self, priority: Priority, task: impl FnOnce() + Send + 'static) {
        let mut state = self.0.state.lock().unwrap_or_else(PoisonError::into_inner);
        state.arrivals += 1;
        let key = (std::cmp::Reverse(priority), state.arrivals);
        state.tasks.insert(key, Box::new(task));
        if state.idle >= state.tasks.len() || state.threads >= MAX_THREADS {
            self.0.changed.notify_one();
            return;
        }
        state.threads += 1;
        drop(state);
        let shared = self.0.clone();
        let started =
            thread::Builder::new().name("faro-petición".into()).stack_size(512 * 1024).spawn(move || work(&shared));
        if started.is_err() {
            // El equipo no da para más hilos: la tarea espera a que quede libre alguno de los que hay. Si no hay ninguno, no hay a quién
            // esperar, y al destruirla quien la pidió se entera.
            let mut state = self.0.state.lock().unwrap_or_else(PoisonError::into_inner);
            state.threads -= 1;
            let orphan = if state.threads == 0 { state.tasks.remove(&key) } else { None };
            drop(state);
            drop(orphan);
        }
    }
}

fn work(shared: &Shared) {
    let mut state = shared.state.lock().unwrap_or_else(PoisonError::into_inner);
    loop {
        if let Some((_, task)) = state.tasks.pop_first() {
            drop(state);
            task();
            state = shared.state.lock().unwrap_or_else(PoisonError::into_inner);
            continue;
        }
        state.idle += 1;
        let (next, wait) = shared.changed.wait_timeout(state, PATIENCE).unwrap_or_else(PoisonError::into_inner);
        state = next;
        state.idle -= 1;
        if wait.timed_out() && state.tasks.is_empty() {
            state.threads -= 1;
            return;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::mpsc;

    #[test]
    fn muchas_tareas_a_la_vez_y_por_prioridad() {
        let workers = Workers::default();
        let (sender, receiver) = mpsc::channel();
        let gate = Arc::new((Mutex::new(false), Condvar::new()));
        for _ in 0..MAX_THREADS {
            let gate = gate.clone();
            workers.run(Priority::Medium, move || {
                let open = gate.0.lock().unwrap();
                drop(gate.1.wait_while(open, |open| !*open).unwrap());
            });
        }
        for priority in [Priority::Low, Priority::Highest, Priority::Low, Priority::High] {
            let sender = sender.clone();
            workers.run(priority, move || sender.send(priority).unwrap());
        }
        assert_eq!(workers.0.state.lock().unwrap().threads, MAX_THREADS);
        assert!(receiver.try_recv().is_err());
        *gate.0.lock().unwrap() = true;
        gate.1.notify_all();
        let mut order: Vec<Priority> =
            (0..4).map(|_| receiver.recv_timeout(Duration::from_secs(10)).unwrap()).collect();
        order.sort_unstable();
        assert_eq!(order, [Priority::Low, Priority::Low, Priority::High, Priority::Highest]);
    }
}
