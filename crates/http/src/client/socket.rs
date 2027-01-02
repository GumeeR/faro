//! WebSocket con la misma forma que una petición: se abre, vuelve enseguida y va dando sucesos.

use std::fmt;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use std::thread;

use faro_url::Url;

use super::{Inner, Sighting, lock};
use crate::cancel::Canceller;
use crate::error::{Error, ErrorKind, Result};
use crate::fetch::outgoing::Trip;
use crate::fetch::{cors, security, site};
use crate::gate::{Tally, Verdict};
use crate::net::websocket::{self as driver, End, Order};
use crate::net::{Endpoint, LinkCommander};
use crate::random;
use crate::request::{Destination, Initiator, Mode, Request};
use crate::websocket::{Handshake, Message, is_valid_close_code};

/// Cierre que no se ha acordado: la conexión se cortó. Nunca viaja.
const ABNORMAL: u16 = 1006;
/// WebSockets abiertos a la vez en todo el programa, como en Chromium.
const MAX_SOCKETS: usize = 255;

/// Un WebSocket por abrir.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SocketRequest {
    /// Dirección `ws:` o `wss:`. También valen `http:` y `https:`.
    pub url: Url,
    /// Subprotocolos que se ofrecen, del preferido al menos.
    pub protocols: Vec<String>,
    /// La página que lo abre.
    pub initiator: Option<Initiator>,
}

/// Lo que va pasando con un WebSocket. [`Closed`](Self::Closed) y [`Failed`](Self::Failed) son siempre el último.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum SocketEvent {
    /// Ya se puede hablar.
    Open {
        /// Subprotocolo elegido. Vacío si no hay.
        protocol: String,
    },
    /// Ha llegado un mensaje.
    Message(Message),
    /// Se ha cerrado.
    Closed {
        /// Código. 1005 si el servidor no dio ninguno y 1006 si la conexión se cortó.
        code: u16,
        /// Motivo.
        reason: String,
        /// Si los dos lados se despidieron.
        was_clean: bool,
    },
    /// No se ha podido abrir, o el servidor ha incumplido el protocolo. Para un guion es un `error` y un cierre con código 1006.
    Failed(Error),
}

type Sink = Box<dyn FnMut(SocketEvent) + Send>;

/// A quién dar las órdenes.
enum Line {
    /// Todavía no hay conexión: esperan aquí.
    Waiting(Vec<Order>),
    Connected(LinkCommander<Order>),
    Over,
}

struct Shared {
    line: Mutex<Line>,
    buffered: Arc<AtomicUsize>,
}

/// Un WebSocket. Si se suelta, se corta.
pub struct WebSocket {
    shared: Arc<Shared>,
    canceller: Canceller,
}

impl fmt::Debug for WebSocket {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("WebSocket").field("buffered_amount", &self.buffered_amount()).finish_non_exhaustive()
    }
}

impl WebSocket {
    /// Manda un mensaje. No espera. Después de cerrar no hace nada.
    pub fn send(&self, message: Message) {
        self.shared.buffered.fetch_add(driver::size(&message), Ordering::Relaxed);
        self.shared.order(Order::Send(message));
    }

    /// Se despide. El último suceso llega cuando el servidor contesta, o si no lo hace en diez segundos.
    ///
    /// # Errors
    ///
    /// Si el código no es 1000 ni está entre 3000 y 4999, o si el motivo pasa de 123 bytes: son los que admite JavaScript.
    pub fn close(&self, code: Option<u16>, reason: &str) -> Result<()> {
        let is_allowed = code.is_none_or(|code| code == 1000 || code >= 3000 && is_valid_close_code(code));
        if !is_allowed || reason.len() > 123 {
            return Err(Error::new(
                ErrorKind::InvalidRequest,
                "ese código o ese motivo no sirven para cerrar un WebSocket",
            ));
        }
        // Un motivo no puede ir sin código delante.
        let code = code.or((!reason.is_empty()).then_some(1000));
        self.shared.order(Order::Close(code, reason.to_owned()));
        Ok(())
    }

    /// Bytes de mensajes que aún no han salido.
    pub fn buffered_amount(&self) -> usize {
        self.shared.buffered.load(Ordering::Relaxed)
    }
}

impl Drop for WebSocket {
    fn drop(&mut self) {
        self.canceller.cancel();
        self.shared.order(Order::Abort);
    }
}

impl Shared {
    fn order(&self, order: Order) {
        match &mut *lock(&self.line) {
            Line::Waiting(orders) => orders.push(order),
            Line::Connected(commander) => commander.send(order),
            Line::Over => {}
        }
    }
}

impl SocketRequest {
    /// La petición con la que empieza.
    fn first(&self, url: Url) -> Request {
        Request {
            initiator: self.initiator.clone(),
            destination: Destination::Empty,
            mode: Mode::NoCors,
            ..Request::navigate(url)
        }
    }
}

pub(super) fn open(inner: &Arc<Inner>, request: SocketRequest, tally: Option<&Tally>, mut sink: Sink) -> WebSocket {
    static OPEN: AtomicUsize = AtomicUsize::new(0);
    if inner.gate.is_some() && inner.judge(&request.first(request.url.clone())) != Verdict::Pass {
        tally.into_iter().for_each(Tally::add);
        sink(SocketEvent::Failed(Error::filtered()));
        let shared = Arc::new(Shared { line: Mutex::new(Line::Over), buffered: Arc::default() });
        return WebSocket { shared, canceller: Canceller::new() };
    }
    let shared = Arc::new(Shared { line: Mutex::new(Line::Waiting(Vec::new())), buffered: Arc::default() });
    let canceller = Canceller::new();
    let socket = WebSocket { shared: shared.clone(), canceller: canceller.clone() };
    let inner = inner.clone();
    let sink = Arc::new(Mutex::new(sink));
    let refuse = |sink: &Arc<Mutex<Sink>>| {
        let error = Error::new(ErrorKind::Connect, "hay demasiados WebSockets abiertos");
        (lock(sink))(SocketEvent::Failed(error));
    };
    if OPEN.fetch_add(1, Ordering::SeqCst) >= MAX_SOCKETS {
        OPEN.fetch_sub(1, Ordering::SeqCst);
        refuse(&sink);
        return socket;
    }
    let theirs = sink.clone();
    let started = thread::Builder::new().name("faro-websocket".into()).stack_size(512 * 1024).spawn(move || {
        let mut emit = |event| (lock(&theirs))(event);
        let last = converse(&inner, &request, &shared, &canceller, &mut emit).unwrap_or_else(SocketEvent::Failed);
        *lock(&shared.line) = Line::Over;
        OPEN.fetch_sub(1, Ordering::SeqCst);
        emit(last);
    });
    if started.is_err() {
        OPEN.fetch_sub(1, Ordering::SeqCst);
        refuse(&sink);
    }
    socket
}

/// Todo lo que pasa entre que se pide y que se cierra. Devuelve el último suceso.
fn converse(
    inner: &Inner,
    request: &SocketRequest,
    shared: &Shared,
    canceller: &Canceller,
    emit: &mut dyn FnMut(SocketEvent),
) -> Result<SocketEvent> {
    let mut url = request.url.clone();
    match url.scheme() {
        "http" => url.set_protocol("ws"),
        "https" => url.set_protocol("wss"),
        "ws" | "wss" => {}
        other => {
            return Err(Error::new(
                ErrorKind::InvalidRequest,
                format!("un WebSocket no puede usar direcciones «{other}:»"),
            ));
        }
    }
    if lock(&inner.hsts).applies_to(&url, inner.now()) {
        url = security::secured(&url);
    }
    security::check_port(&url)?;
    let is_secure = url.scheme() == "wss";
    let is_from_secure_page = request.initiator.as_ref().is_some_and(security::is_from_secure_page);
    let is_mixed = is_from_secure_page && !site::is_trustworthy(&url);
    if is_mixed {
        return Err(Error::new(ErrorKind::Blocked, "la página es segura y quiere abrir un WebSocket sin cifrar"));
    }
    let mut nonce = [0; 16];
    random::fill(&mut nonce);
    let handshake = Handshake::new(nonce, &request.protocols)?;

    let page_request = request.first(url.clone());
    page_request.validate()?;
    let trip = Trip::new(page_request);
    let (sends, receives) = trip.cookie_contexts();
    let mut headers =
        trip.headers(&inner.identity, trip.origin().is_some(), &inner.cookies.for_request(&url, sends, inner.now()));
    headers.retain(|name, _| {
        !cors::is_forbidden_request_header(name, "") || matches!(name, "Origin" | "Cookie" | "User-Agent")
    });
    for name in ["Accept", "Priority"] {
        headers.remove(name);
    }
    headers.set("Pragma", "no-cache");
    headers.set("Cache-Control", "no-cache");
    inner.add_wishes(&trip.request, &mut headers);
    handshake.add_headers(&mut headers);

    let host = url
        .host()
        .ok_or_else(|| Error::new(ErrorKind::InvalidRequest, "la dirección no dice a qué servidor hay que ir"))?;
    let authority = url.port().map_or(host.to_string(), |port| format!("{host}:{port}"));
    if let Some(server) = &inner.server {
        // Sin red no hay conversación, pero el servidor de mentira puede ver que se ha intentado y con qué cabeceras.
        let sighting = Sighting { method: "GET".into(), url: url.without_fragment(), headers, body: Vec::new() };
        let status = server(&sighting).status;
        return Err(Error::protocol(format!("el servidor no acepta el WebSocket: contesta con un {status}")));
    }
    let endpoint = Endpoint { is_secure, host: host.clone(), port: url.port_or_default().unwrap_or(80) };
    let mut link = inner.pool.open(&endpoint, &["http/1.1"], canceller, || Order::Abort)?;
    let commander = link.commander();
    let watch = canceller.watch(move || commander.send(Order::Abort));
    let (status, answer, early) =
        driver::upgrade(&mut link, &url.request_target(), &authority, &headers, inner.patience)?;
    drop(watch);
    for cookie in answer.get_all("set-cookie") {
        inner.cookies.receive(cookie, &url, receives, inner.now());
    }
    lock(&inner.hsts).receive(&url, &answer, inner.now());
    let protocol = handshake.check(status, &answer)?;
    emit(SocketEvent::Open { protocol });
    {
        let mut line = lock(&shared.line);
        if let Line::Waiting(orders) = &mut *line {
            orders.drain(..).for_each(|order| link.commander().send(order));
        }
        *line = Line::Connected(link.commander());
    }
    let end = driver::run(&mut link, &early, inner.max_message, &shared.buffered, |message| {
        emit(SocketEvent::Message(message))
    });
    Ok(match end {
        End::Clean { code, reason } => SocketEvent::Closed { code, reason, was_clean: true },
        End::Cut => SocketEvent::Closed { code: ABNORMAL, reason: String::new(), was_clean: false },
        End::Failed(error) => SocketEvent::Failed(error),
    })
}
