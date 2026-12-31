//! El hilo de un WebSocket: el apretón de manos y, después, mensajes en los dos sentidos hasta que alguien se despida.

use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::time::{Duration, Instant};

use super::link::{Link, Wake};
use crate::error::{Error, ErrorKind, Result};
use crate::h1::{self, ResponseParser};
use crate::headers::Headers;
use crate::random;
use crate::websocket::{Connection, Event, Message};

/// Lo que se espera a que el servidor conteste a la despedida.
const GOODBYE_PATIENCE: Duration = Duration::from_secs(10);

/// Lo que se pide a un WebSocket desde fuera.
pub(crate) enum Order {
    Send(Message),
    Close(Option<u16>, String),
    /// Cortar sin despedirse.
    Abort,
}

/// Cómo ha terminado.
#[derive(Debug)]
pub(crate) enum End {
    /// Los dos se han despedido.
    Clean {
        code: u16,
        reason: String,
    },
    /// La conexión se ha cortado sin más.
    Cut,
    Failed(Error),
}

/// Manda la petición y devuelve la respuesta. Lo que llegue detrás de ella son ya tramas, y se devuelve también.
pub(crate) fn upgrade(
    link: &mut Link<Order>,
    target: &str,
    authority: &str,
    headers: &Headers,
    patience: Duration,
) -> Result<(u16, Headers, Vec<u8>)> {
    let mut wire = Vec::new();
    h1::write_request(&mut wire, "GET", target, authority, headers, None);
    link.send(wire);
    let (mut parser, mut events) = (ResponseParser::for_upgrade(), Vec::new());
    let deadline = Instant::now() + patience;
    loop {
        let (used, data) = match link.next(Some(deadline)) {
            Wake::Data(data) => (parser.push(&data, &mut events)?, data),
            Wake::Flushed => continue,
            Wake::Command(_) => return Err(Error::cancelled()),
            Wake::Closed(error) => return Err(error.unwrap_or_else(Error::closed)),
            Wake::TimedOut => return Err(Error::new(ErrorKind::Timeout, "el servidor no contesta al WebSocket")),
        };
        let head = events.drain(..).find_map(|event| match event {
            h1::Event::Head { status, headers, .. } => Some((status, headers)),
            h1::Event::Body(_) | h1::Event::End => None,
        });
        if let Some((status, headers)) = head {
            return Ok((status, headers, data[used..].to_vec()));
        }
    }
}

/// Mueve mensajes hasta el final. `buffered` son los bytes de mensajes que aún no han salido.
pub(crate) fn run(
    link: &mut Link<Order>,
    early: &[u8],
    max_message: usize,
    buffered: &Arc<AtomicUsize>,
    mut on_message: impl FnMut(Message),
) -> End {
    let mut connection = Connection::new(max_message, Box::new(masks()));
    let (mut goodbye_until, mut unsent) = (None, 0usize);
    connection.receive(early);
    loop {
        while let Some(event) = connection.next_event() {
            let end = match event {
                Event::Message(message) => {
                    on_message(message);
                    continue;
                }
                Event::Closed { code, reason } => End::Clean { code, reason },
                Event::Failed(error) => End::Failed(error),
            };
            link.send(connection.take_output());
            link.flush(Duration::from_secs(1));
            return end;
        }
        let output = connection.take_output();
        if !output.is_empty() {
            link.send(output);
        }
        match link.next(goodbye_until) {
            Wake::Data(data) => connection.receive(&data),
            Wake::Flushed => {
                buffered.fetch_sub(std::mem::take(&mut unsent), Ordering::Relaxed);
            }
            Wake::Closed(_) | Wake::TimedOut | Wake::Command(Order::Abort) => return End::Cut,
            Wake::Command(Order::Send(message)) => {
                unsent += size(&message);
                connection.send(&message);
            }
            Wake::Command(Order::Close(code, reason)) => {
                connection.close(code, &reason);
                goodbye_until.get_or_insert_with(|| Instant::now() + GOODBYE_PATIENCE);
            }
        }
    }
}

/// Lo que ocupa un mensaje, como lo cuenta `bufferedAmount`.
pub(crate) fn size(message: &Message) -> usize {
    match message {
        Message::Text(text) => text.len(),
        Message::Binary(data) => data.len(),
    }
}

/// Máscaras imprevisibles. Se piden al sistema de muchas en muchas.
fn masks() -> impl FnMut() -> [u8; 4] + Send {
    let mut pool = [0u8; 1024];
    let mut at = pool.len();
    move || {
        if at == pool.len() {
            random::fill(&mut pool);
            at = 0;
        }
        at += 4;
        [pool[at - 4], pool[at - 3], pool[at - 2], pool[at - 1]]
    }
}
