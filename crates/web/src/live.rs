//! Las conexiones que siguen abiertas: WebSocket y `EventSource`. Lo que llega por ellas espera aquí a que el documento lo recoja.
//!
//! El servidor manda cuando quiere y cuanto quiere. Si el documento no da abasto, el hilo de la conexión se queda esperando con lo siguiente en la mano,
//! deja de leer, y es el servidor el que tiene que parar.

use faro_base::hash::HashMap;
use std::cell::{Cell, RefCell};
use std::sync::Arc;

use faro_http::{Canceller, Error, ErrorKind, Event, Message, SocketEvent};

use crate::event_stream::{Dispatch, Reader};
use crate::mailbox::Mailbox;
use crate::network::{Network, Order, Socket};

/// Lo que puede esperar sin recoger. Un mensaje más grande entra igual, pero solo.
const MAX_WAITING: usize = 8 << 20;

/// Lo que puede haber por salir de un WebSocket. Quien lo llena sin esperar no va a parar, así que se corta (WebSockets §3.1, «full»).
const MAX_UNSENT: usize = 64 << 20;

/// Cuántos `EventSource` puede tener un documento. Cada uno ocupa un hilo.
const MAX_STREAMS: usize = 32;

/// Algo que ha pasado en una conexión.
pub(crate) enum News {
    Opened(String),
    Text(String),
    Bytes(Vec<u8>),
    Closed {
        code: u16,
        reason: String,
        was_clean: bool,
    },
    /// El `EventSource` ya está conectado, con esta dirección.
    Streaming(String),
    Event(Dispatch),
    /// Se ha cortado: si se puede, hay que volver a conectar dentro de esos milisegundos, si ha dicho cuántos.
    Lost {
        can_retry: bool,
        retry: Option<u64>,
        why: String,
    },
}

impl News {
    fn size(&self) -> usize {
        let inside = match self {
            News::Text(text) => text.len(),
            News::Bytes(bytes) => bytes.len(),
            News::Event(event) => event.data.len() + event.kind.len() + event.id.len(),
            _ => 0,
        };
        inside + 64
    }
}

/// Deja lo que ha pasado. Si no cabe, espera; salvo los avisos cortos, que son también los que puede dar el propio hilo del documento.
fn tell(mailbox: &Mailbox<(u32, News)>, id: u32, news: News) {
    match news {
        News::Text(_) | News::Bytes(_) | News::Event(_) => {
            let size = news.size();
            mailbox.post_patiently((id, news), size, MAX_WAITING, || false);
        }
        _ => mailbox.post((id, news)),
    }
}

/// Las conexiones de un documento.
pub(crate) struct Live {
    mailbox: Arc<Mailbox<(u32, News)>>,
    last: Cell<u32>,
    sockets: RefCell<HashMap<u32, Box<dyn Socket>>>,
    streams: RefCell<HashMap<u32, Canceller>>,
}

impl Live {
    pub fn new(wake: Arc<dyn Fn() + Send + Sync>) -> Live {
        let mailbox = Arc::new(Mailbox::new(wake));
        Live { mailbox, last: Cell::new(0), sockets: RefCell::default(), streams: RefCell::default() }
    }

    fn next_id(&self) -> u32 {
        self.last.set(self.last.get().wrapping_add(1));
        self.last.get()
    }

    /// Abre un WebSocket y devuelve su número.
    pub fn open_socket(&self, network: &dyn Network, order: Order, protocols: Vec<String>) -> u32 {
        let (id, mailbox) = (self.next_id(), self.mailbox.clone());
        let sink = Box::new(move |event| {
            let failed = |error: &Error| News::Lost { can_retry: false, retry: None, why: error.to_string() };
            tell(
                &mailbox,
                id,
                match event {
                    SocketEvent::Open { protocol } => News::Opened(protocol),
                    SocketEvent::Message(Message::Text(text)) => News::Text(text),
                    SocketEvent::Message(Message::Binary(bytes)) => News::Bytes(bytes),
                    SocketEvent::Closed { code, reason, was_clean } => News::Closed { code, reason, was_clean },
                    SocketEvent::Failed(error) => failed(&error),
                },
            );
        });
        match network.socket(order, protocols, sink) {
            Some(socket) => drop(self.sockets.borrow_mut().insert(id, socket)),
            None => self.refuse(id, "no hay conexión"),
        }
        id
    }

    fn refuse(&self, id: u32, why: &str) {
        tell(&self.mailbox, id, News::Lost { can_retry: false, retry: None, why: why.to_owned() });
    }

    /// Manda un mensaje. Falso si ya hay demasiado por salir: el WebSocket se corta.
    pub fn send(&self, id: u32, message: Message) -> bool {
        let size = match &message {
            Message::Text(text) => text.len(),
            Message::Binary(bytes) => bytes.len(),
        };
        let sockets = self.sockets.borrow();
        let Some(socket) = sockets.get(&id) else { return true };
        let has_room = socket.buffered_amount().saturating_add(size) <= MAX_UNSENT;
        if has_room {
            socket.send(message);
        }
        has_room
    }

    pub fn close_socket(&self, id: u32, code: Option<u16>, reason: &str) {
        if let Some(socket) = self.sockets.borrow().get(&id) {
            socket.close(code, reason);
        }
    }

    pub fn buffered_amount(&self, id: u32) -> usize {
        self.sockets.borrow().get(&id).map_or(0, |socket| socket.buffered_amount())
    }

    /// Conecta un `EventSource` y devuelve su número. `last` es el identificador del último suceso que recibió.
    pub fn open_stream(&self, network: &dyn Network, order: Order, last: String) -> u32 {
        let id = self.next_id();
        if self.streams.borrow().len() >= MAX_STREAMS {
            self.refuse(id, "hay demasiadas conexiones de esta clase");
            return id;
        }
        let mailbox = self.mailbox.clone();
        let (mut reader, mut is_over) = (Reader::new(last), false);
        let sink = Box::new(move |event| {
            if is_over {
                return;
            }
            let mut lose = |can_retry: bool, retry: Option<u64>, why: String| {
                is_over = true;
                tell(&mailbox, id, News::Lost { can_retry, retry, why });
            };
            match event {
                Event::Response(head) => {
                    let mime = head.content_type();
                    let essence = mime.as_ref().map_or("", |mime| mime.essence());
                    if head.status != 200 {
                        lose(false, None, format!("el servidor contesta con un {}", head.status));
                    } else if essence != "text/event-stream" {
                        let why = format!(
                            "EventSource's response has a MIME type (\"{essence}\") that is not \"text/event-stream\". Aborting the connection."
                        );
                        lose(false, None, why);
                    } else {
                        tell(&mailbox, id, News::Streaming(head.url.origin().to_string()));
                    }
                }
                Event::Data(bytes) => {
                    let mut out = Vec::new();
                    let is_fine = reader.push(&bytes, &mut out);
                    out.into_iter().for_each(|event| tell(&mailbox, id, News::Event(event)));
                    if !is_fine {
                        lose(false, None, "un suceso es demasiado grande".to_owned());
                    }
                }
                Event::End => lose(true, reader.retry, String::new()),
                Event::Failed(error) => {
                    // Lo que está prohibido lo seguirá estando la próxima vez.
                    use ErrorKind::{Blocked, Cors, Filtered, InvalidRequest, Redirect, UnsupportedScheme};
                    let is_final = matches!(
                        error.kind(),
                        Blocked | Cors | Filtered | InvalidRequest | Redirect | UnsupportedScheme
                    );
                    lose(!is_final, reader.retry, error.to_string());
                }
            }
        });
        match network.stream(order, sink) {
            Some(canceller) => drop(self.streams.borrow_mut().insert(id, canceller)),
            None => self.refuse(id, "no hay conexión"),
        }
        id
    }

    /// Corta una conexión o, si ya ha terminado, la olvida.
    pub fn forget(&self, id: u32) {
        let socket = self.sockets.borrow_mut().remove(&id);
        drop(socket);
        if let Some(canceller) = self.streams.borrow_mut().remove(&id) {
            canceller.cancel();
        }
    }

    pub fn forget_all(&self) {
        let sockets = self.sockets.take();
        drop(sockets);
        self.streams.take().values().for_each(Canceller::cancel);
    }

    pub fn has_news(&self) -> bool {
        !self.mailbox.is_empty()
    }

    /// Lo siguiente que haya llegado, de una conexión que siga interesando.
    pub fn next(&self) -> Option<(u32, News)> {
        loop {
            let (id, news) = self.mailbox.take()?;
            let is_known = self.sockets.borrow().contains_key(&id) || self.streams.borrow().contains_key(&id);
            // La que no se ha podido ni empezar no está en ninguna lista, y aun así hay que contarlo.
            if is_known || matches!(news, News::Lost { .. }) {
                return Some((id, news));
            }
        }
    }
}

impl Drop for Live {
    fn drop(&mut self) {
        self.forget_all();
        self.mailbox.close();
    }
}
