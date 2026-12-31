//! El hilo de una conexión HTTP/2: reparte lo que llega entre todas las peticiones que la comparten.

use std::collections::BTreeMap;
use std::sync::atomic::Ordering;
use std::time::{Duration, Instant};

use super::exchange::{Job, Reply};
use super::link::{Link, Wake};
use super::pool::{Command, Slot};
use crate::error::ErrorKind;
use crate::h2::{Connection, Event, Head};
use crate::response::Source;

/// Bytes preparados para salir. Más no irían más rápido, y lo que ya está preparado no se puede adelantar.
const MAX_OUTGOING: usize = 64 * 1024;
/// Si el servidor no recoge las respuestas a sus tramas de control, no se le hace más caso hasta que lo haga.
const MAX_BACKLOG: usize = 1024 * 1024;
/// Tiempo en silencio tras el que se comprueba que la conexión sigue viva antes de fiarse de ella.
const SUSPICIOUS_SILENCE: Duration = Duration::from_secs(10);
/// Lo que se espera la respuesta a esa comprobación.
const PING_PATIENCE: Duration = Duration::from_secs(10);

/// Una petición que ya tiene su flujo.
struct Active {
    job: Job,
    has_head: bool,
}

pub(super) fn run(mut link: Link<Command>, slot: Slot) {
    let mut driver =
        Driver { connection: Connection::new(), active: BTreeMap::new(), waiting: Vec::new(), is_reused: false };
    let mut last_heard = Instant::now();
    let mut ping_until: Option<Instant> = None;
    let mut idle_since = Instant::now();
    loop {
        driver.start_waiting();
        if !driver.connection.accepts_requests() {
            slot.retire();
            // Las que no han llegado a salir se repiten por otra conexión: al destruirse avisan de que nadie las ha atendido.
            driver.waiting.clear();
        }
        let backlog = link.backlog();
        if backlog < MAX_OUTGOING {
            let output = driver.connection.take_output(MAX_OUTGOING - backlog);
            if !output.is_empty() {
                link.send(output);
            }
        }
        if driver.active.is_empty() && !driver.connection.accepts_requests() {
            link.flush(Duration::from_millis(200));
            return;
        }
        // Cuenta también lo que la conexión no ha entregado porque el enlace va lleno: ahí se acumulan las respuestas a los PING.
        link.set_paused(link.backlog() + driver.connection.pending_output() > MAX_BACKLOG);
        let is_idle = driver.active.is_empty() && driver.waiting.is_empty();
        let deadline = ping_until.or(is_idle.then(|| idle_since + slot.idle_timeout()));
        let wake = link.next(deadline);
        let is_command = matches!(wake, Wake::Command(_));
        match wake {
            Wake::Data(data) => {
                (last_heard, ping_until) = (Instant::now(), None);
                // Si falla, los flujos ya tienen su error y la conexión ha dejado de aceptar peticiones: la próxima vuelta la cierra.
                let _ = driver.connection.receive(&data);
            }
            Wake::Closed(_) => driver.connection.closed(),
            Wake::TimedOut if is_idle => return,
            Wake::TimedOut => driver.connection.closed(),
            Wake::Command(Command::Start(job)) => {
                if last_heard.elapsed() > SUSPICIOUS_SILENCE && ping_until.is_none() {
                    // El portátil ha podido dormir o cambiar de red: sin esto, la petición esperaría a una conexión muerta.
                    driver.connection.ping();
                    ping_until = Some(Instant::now() + PING_PATIENCE);
                }
                driver.waiting.push(*job);
            }
            Wake::Command(Command::Consumed(id, bytes)) => {
                if let Some(stream) = driver.stream_of(id) {
                    driver.connection.consumed(stream, bytes);
                }
            }
            Wake::Command(Command::Cancel(id)) => driver.cancel(id),
            Wake::Command(Command::Shutdown) => return,
            Wake::Flushed => {}
        }
        if !is_command {
            let sent = link.total_sent();
            driver.active.values().for_each(|active| active.job.progress.store(sent, Ordering::Relaxed));
        }
        driver.deliver();
        if !is_idle {
            idle_since = Instant::now();
        }
    }
}

struct Driver {
    connection: Connection,
    active: BTreeMap<u32, Active>,
    /// Las que esperan a que el servidor admita otro flujo.
    waiting: Vec<Job>,
    is_reused: bool,
}

impl Driver {
    fn start_waiting(&mut self) {
        while self.connection.can_open() && !self.waiting.is_empty() {
            // La más urgente y, entre iguales, la que lleva más tiempo.
            let next = (0..self.waiting.len())
                .max_by_key(|&i| (self.waiting[i].request.priority, usize::MAX - i))
                .unwrap_or(0);
            let mut job = self.waiting.remove(next);
            let request = &job.request;
            let head = Head {
                method: &request.method,
                scheme: &request.scheme,
                authority: &request.authority,
                path: &request.target,
                headers: &request.headers,
            };
            let stream = self.connection.open(&head, request.announced_body());
            job.replier.is_started = true;
            self.active.insert(stream, Active { job, has_head: false });
        }
    }

    fn stream_of(&self, job: u64) -> Option<u32> {
        self.active.iter().find(|(_, active)| active.job.id == job).map(|(&stream, _)| stream)
    }

    fn cancel(&mut self, job: u64) {
        self.waiting.retain(|waiting| waiting.id != job);
        if let Some(stream) = self.stream_of(job) {
            self.connection.cancel(stream);
            self.active.remove(&stream);
        }
    }

    /// Lleva los sucesos de la conexión a quien los espera.
    fn deliver(&mut self) {
        while let Some(event) = self.connection.next_event() {
            let (Event::Head { stream, .. }
            | Event::Data { stream, .. }
            | Event::End { stream }
            | Event::Failed { stream, .. }) = event;
            let Some(active) = self.active.get_mut(&stream) else { continue };
            let reply = match event {
                Event::Head { status, headers, .. } => {
                    active.has_head = true;
                    Reply::Head { status, reason: String::new(), headers, source: Source::Http2 }
                }
                Event::Data { data, .. } => Reply::Data(data),
                Event::End { .. } => Reply::End,
                Event::Failed { error, .. } => {
                    // Una conexión que llevaba rato abierta puede haberse roto sin que nadie avisara.
                    let can_repeat = self.is_reused
                        && !active.has_head
                        && error.kind() == ErrorKind::Closed
                        && active.job.request.is_idempotent();
                    Reply::Failed(if can_repeat { error.unprocessed() } else { error })
                }
            };
            let is_last = matches!(reply, Reply::End | Reply::Failed(_));
            active.job.replier.send(reply);
            if is_last {
                self.active.remove(&stream);
                self.is_reused = true;
            }
        }
    }
}
