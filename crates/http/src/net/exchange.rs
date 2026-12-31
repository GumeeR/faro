//! Una petición que ya tiene conexión, y la respuesta que va llegando por ella.

use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::{Duration, Instant};

use super::pool::Handle;
use crate::cancel::Canceller;
use crate::error::{Error, ErrorKind, Result};
use crate::headers::Headers;
use crate::queue::{Pop, Queue};
use crate::request::Priority;
use crate::response::Source;

/// Lo que se manda, ya con todas sus cabeceras.
#[derive(Debug, Clone)]
pub(crate) struct WireRequest {
    pub method: String,
    pub scheme: String,
    /// Servidor y puerto, como en `Host`.
    pub authority: String,
    /// Ruta y consulta.
    pub target: String,
    pub headers: Headers,
    pub body: Option<Arc<[u8]>>,
    pub priority: Priority,
}

impl WireRequest {
    /// Si repetirla da lo mismo que hacerla una vez (RFC 9110 §9.2.2).
    pub fn is_idempotent(&self) -> bool {
        matches!(self.method.as_str(), "GET" | "HEAD" | "OPTIONS" | "PUT" | "DELETE")
    }

    /// El cuerpo, si hay que anunciarlo: también uno vacío en los métodos que suelen llevarlo, o hay servidores que se quejan.
    pub fn announced_body(&self) -> Option<Arc<[u8]>> {
        let expects_body = matches!(self.method.as_str(), "POST" | "PUT" | "PATCH");
        self.body.clone().or_else(|| expects_body.then(|| Arc::from([])))
    }
}

/// Lo que va llegando.
#[derive(Debug)]
pub(crate) enum Reply {
    Head { status: u16, reason: String, headers: Headers, source: Source },
    Data(Vec<u8>),
    End,
    Failed(Error),
}

/// El lado de la conexión. Si se destruye sin haber terminado, el otro lado recibe un fallo: nadie se queda esperando para siempre.
pub(crate) struct Replier {
    queue: Arc<Queue<Reply>>,
    is_finished: bool,
    /// Se ha empezado a mandar la petición: ya no se sabe si el servidor la ha atendido.
    pub is_started: bool,
}

impl Replier {
    pub fn send(&mut self, reply: Reply) {
        if !self.is_finished {
            self.is_finished = matches!(reply, Reply::End | Reply::Failed(_));
            let weight = if let Reply::Data(data) = &reply { data.len() } else { 0 };
            self.queue.push(reply, weight);
        }
    }
}

impl Drop for Replier {
    fn drop(&mut self) {
        let error = Error::closed();
        self.send(Reply::Failed(if self.is_started { error } else { error.unprocessed() }));
    }
}

/// Una petición camino de su conexión.
pub(crate) struct Job {
    /// Distinto para cada una: sirve para referirse a ella después.
    pub id: u64,
    pub request: WireRequest,
    pub replier: Replier,
    /// Bytes de la petición que han salido. Los mira quien espera, para saber si la subida avanza.
    pub progress: Arc<AtomicU64>,
}

/// El lado de quien pide. Si se destruye antes del final, la petición se cancela.
pub(crate) struct Exchange {
    id: u64,
    queue: Arc<Queue<Reply>>,
    progress: Arc<AtomicU64>,
    connection: Option<Arc<Handle>>,
    is_finished: bool,
}

/// Prepara los dos lados. `connection` es quien se encargará de la petición, o nadie si la respuesta ya está en memoria.
pub(super) fn pair(request: WireRequest, connection: Option<Arc<Handle>>) -> (Job, Exchange) {
    static NEXT: AtomicU64 = AtomicU64::new(1);
    let id = NEXT.fetch_add(1, Ordering::Relaxed);
    let (queue, progress) = (Arc::new(Queue::new()), Arc::new(AtomicU64::new(0)));
    let replier = Replier { queue: queue.clone(), is_finished: false, is_started: false };
    let exchange = Exchange { id, queue, progress: progress.clone(), connection, is_finished: false };
    (Job { id, request, replier, progress }, exchange)
}

impl Exchange {
    /// Una respuesta que ya se tiene entera.
    pub fn canned(request: WireRequest, replies: impl IntoIterator<Item = Reply>) -> Exchange {
        let (mut job, exchange) = pair(request, None);
        job.replier.is_started = true;
        replies.into_iter().for_each(|reply| job.replier.send(reply));
        exchange
    }

    /// Lo siguiente que llegue. Falla si pasa `patience` sin que la petición avance ni en un sentido ni en otro.
    pub fn next(&mut self, patience: Duration, canceller: &Canceller) -> Result<Reply> {
        let queue = self.queue.clone();
        let _watch = canceller.watch(move || queue.interrupt());
        let mut sent = self.progress.load(Ordering::Relaxed);
        loop {
            match self.queue.pop(Some(Instant::now() + patience)) {
                Pop::Interrupted => return Err(Error::cancelled()),
                Pop::TimedOut => {
                    let now = self.progress.load(Ordering::Relaxed);
                    if now == sent {
                        return Err(Error::new(ErrorKind::Timeout, "el servidor ha dejado de contestar"));
                    }
                    sent = now;
                }
                Pop::Item(reply, weight) => {
                    if weight > 0
                        && let Some(connection) = &self.connection
                    {
                        connection.consumed(self.id, weight);
                    }
                    self.is_finished = matches!(reply, Reply::End | Reply::Failed(_));
                    return Ok(reply);
                }
            }
        }
    }
}

impl Drop for Exchange {
    fn drop(&mut self) {
        self.queue.close();
        if !self.is_finished
            && let Some(connection) = &self.connection
        {
            connection.cancel(self.id);
        }
    }
}
