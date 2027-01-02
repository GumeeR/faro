//! El cliente: lo que comparten todas las peticiones (conexiones, cookies, caché…) y las formas de hacer una.

mod builder;
mod load;
mod socket;

use std::fmt;
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::time::{Duration, Instant};

pub use builder::{ClientBuilder, Served, Sighting};
pub use socket::{SocketEvent, SocketRequest, WebSocket};

use crate::cache::Cache;
use crate::cancel::Canceller;
use crate::cookie::CookieJar;
use crate::error::{Error, ErrorKind, Result};
use crate::fetch::cors::PreflightCache;
use crate::fetch::outgoing::Identity;
use crate::fetch::security::Hsts;
use crate::gate::{Gate, Tally, Verdict};
use crate::headers::Headers;
use crate::net::Pool;
use crate::queue::{Pop, Queue};
use crate::request::Request;
use crate::response::{Event, Response};
use crate::scheme::BlobStore;
use crate::workers::Workers;

/// Cuerpo que puede esperar en un [`Fetch`] a que alguien lo recoja. Con más, se deja de leer del servidor.
const MAX_WAITING: usize = 1 << 20;

/// Un cliente. Se clona sin coste y se usa desde varios hilos: todas las copias comparten conexiones, cookies y caché.
///
/// ```no_run
/// use faro_http::{Client, Request};
/// use faro_url::Url;
///
/// let client = Client::new();
/// let page = client.load(Request::navigate(Url::parse("http://ejemplo.es/")?))?;
/// println!("{} {}", page.head.status, page.text());
/// # Ok::<(), Box<dyn std::error::Error>>(())
/// ```
#[derive(Clone)]
pub struct Client {
    inner: Arc<Inner>,
    /// Quien quiere saber cuánto no ha salido, si alguien quiere.
    tally: Option<Tally>,
}

pub(crate) struct Inner {
    identity: Identity,
    pool: Arc<Pool>,
    /// Contesta en lugar de la red, si se ha pedido.
    server: Option<builder::Server>,
    /// Decide qué no llega a salir, si hay quien decida.
    gate: Option<Arc<dyn Gate>>,
    cookies: CookieJar,
    cache: Mutex<Cache>,
    hsts: Mutex<Hsts>,
    preflights: Mutex<PreflightCache>,
    blobs: BlobStore,
    workers: Workers,
    clock: builder::Clock,
    /// Lo que se espera a un servidor que no da señales de vida.
    patience: Duration,
    max_body: u64,
    max_message: usize,
    files_read_files: bool,
}

fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    // Ninguno de estos cerrojos se suelta con las cosas a medias.
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}

impl Default for Client {
    fn default() -> Client {
        Client::new()
    }
}

impl fmt::Debug for Client {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Client").field("cache_size", &self.cache_size()).finish_non_exhaustive()
    }
}

impl Client {
    /// Uno con los valores normales de un navegador.
    pub fn new() -> Client {
        ClientBuilder::new().build()
    }

    /// Para cambiar algo antes de crearlo.
    pub fn builder() -> ClientBuilder {
        ClientBuilder::new()
    }

    /// El mismo cliente, pero lo que se pida con esta copia y no salga se apunta en `tally`. Sirve para contar por páginas.
    #[must_use]
    pub fn counting(&self, tally: Tally) -> Client {
        Client { inner: self.inner.clone(), tally: Some(tally) }
    }

    /// Empieza una petición y vuelve enseguida. Los sucesos se recogen del [`Fetch`]; si se suelta antes del final, se cancela.
    pub fn fetch(&self, request: Request) -> Fetch {
        let queue = Arc::new(Queue::new());
        let mut sink = Delivery { queue: queue.clone(), is_finished: false };
        let canceller = self.start(request, move |event| sink.deliver(event));
        Fetch { queue, canceller, is_finished: false }
    }

    /// Empieza una petición y vuelve enseguida. Llama a `sink` con cada suceso, desde otro hilo y de uno en uno; mientras no vuelva, no se
    /// recibe más del servidor. Lo que no deja pasar el [`Gate`] se contesta antes de volver y desde este mismo hilo.
    ///
    /// Es la forma más cómoda de llevar muchas peticiones a un solo canal: `move |event| drop(channel.send((id, event)))`. Después de
    /// cancelar, el último suceso es un [`Failed`](Event::Failed) de clase [`Cancelled`](crate::ErrorKind::Cancelled).
    pub fn start(&self, request: Request, sink: impl FnMut(Event) + Send + 'static) -> Canceller {
        let canceller = Canceller::new();
        self.start_unless(&canceller, request, sink);
        canceller
    }

    /// Como [`start`](Self::start), con algo que ya se tiene para cancelarla: puede hacer falta antes de haber empezado.
    pub fn start_unless(&self, canceller: &Canceller, request: Request, sink: impl FnMut(Event) + Send + 'static) {
        let mut sink = Guarded { sink, tally: self.tally.clone(), is_finished: false };
        if let Some(events) = load::turn_away(&self.inner, &request) {
            for event in events {
                sink.send(event);
            }
            return;
        }
        let (inner, theirs, priority) = (self.inner.clone(), canceller.clone(), request.priority);
        self.inner.workers.run(priority, move || load::run(&inner, request, &theirs, &mut |event| sink.send(event)));
    }

    /// Hace una petición y espera a tener la respuesta entera.
    ///
    /// # Errors
    ///
    /// Si no llega entera o el cuerpo pasa de [`max_body`](ClientBuilder::max_body). Que el servidor conteste con un 404 no es un error.
    pub fn load(&self, request: Request) -> Result<Response> {
        self.load_unless(&Canceller::new(), request)
    }

    /// Como [`load`](Self::load), pero se puede cancelar desde otro hilo.
    ///
    /// # Errors
    ///
    /// Los de [`load`](Self::load), y uno de clase [`Cancelled`](crate::ErrorKind::Cancelled) si se cancela.
    pub fn load_unless(&self, canceller: &Canceller, request: Request) -> Result<Response> {
        let (mut head, mut body, mut failure) = (None, Vec::new(), None);
        let mut take = |event: Event| {
            if let Some(tally) = &self.tally {
                tally.note(&event);
            }
            match event {
                Event::Response(h) => head = Some(*h),
                // Sin tope, un servidor podría llenar la memoria. Quien quiera algo enorme lo recoge a trozos con `fetch`.
                Event::Data(data) if (body.len() + data.len()) as u64 > self.inner.max_body => {
                    failure = Some(Error::new(ErrorKind::TooLarge, "la respuesta es demasiado grande"));
                    return false;
                }
                Event::Data(data) => body.extend_from_slice(&data),
                Event::End => {}
                Event::Failed(error) => {
                    failure.get_or_insert(error);
                }
            }
            true
        };
        match load::turn_away(&self.inner, &request) {
            Some(events) => {
                for event in events {
                    take(event);
                }
            }
            None => load::run(&self.inner, request, canceller, &mut take),
        }
        match (head, failure) {
            (Some(head), None) => Ok(Response { head, body }),
            (_, failure) => Err(failure.unwrap_or_else(Error::closed)),
        }
    }

    /// Abre un WebSocket y vuelve enseguida. Llama a `sink` con cada suceso, desde otro hilo y de uno en uno.
    pub fn websocket(&self, request: SocketRequest, sink: impl FnMut(SocketEvent) + Send + 'static) -> WebSocket {
        socket::open(&self.inner, request, self.tally.as_ref(), Box::new(sink))
    }

    /// Si con esta petición se diría que la persona no quiere que se vendan ni se compartan sus datos: ver [`Gate::wants_privacy`].
    pub fn wants_privacy(&self, request: &Request) -> bool {
        self.inner.gate.as_ref().is_some_and(|gate| gate.wants_privacy(request))
    }

    /// Las cookies.
    pub fn cookies(&self) -> &CookieJar {
        &self.inner.cookies
    }

    /// Las direcciones `blob:`.
    pub fn blobs(&self) -> &BlobStore {
        &self.inner.blobs
    }

    /// La hora que usa el cliente, en segundos desde 1970. Es la que hay que dar a [`cookies`](Self::cookies).
    pub fn now(&self) -> i64 {
        self.inner.now()
    }

    /// Bytes que ocupa la caché.
    pub fn cache_size(&self) -> usize {
        lock(&self.inner.cache).size()
    }

    /// Vacía la caché. Las cookies se quedan.
    pub fn clear_cache(&self) {
        lock(&self.inner.cache).clear();
    }
}

impl Inner {
    fn now(&self) -> i64 {
        (self.clock)()
    }

    fn judge(&self, request: &Request) -> Verdict {
        self.gate.as_ref().map_or(Verdict::Pass, |gate| gate.judge(request))
    }

    /// Dice lo que no quiere la persona que se haga con sus datos (Global Privacy Control §3.2).
    fn add_wishes(&self, request: &Request, headers: &mut Headers) {
        if self.gate.as_ref().is_some_and(|gate| gate.wants_privacy(request)) {
            headers.set("Sec-GPC", "1");
        }
    }
}

/// Asegura que quien escucha recibe siempre un último suceso, aunque la petición se quede sin hilo o el suyo falle.
struct Guarded<S: FnMut(Event)> {
    sink: S,
    tally: Option<Tally>,
    is_finished: bool,
}

impl<S: FnMut(Event)> Guarded<S> {
    fn send(&mut self, event: Event) -> bool {
        self.is_finished |= event.is_last();
        if let Some(tally) = &self.tally {
            tally.note(&event);
        }
        (self.sink)(event);
        true
    }
}

impl<S: FnMut(Event)> Drop for Guarded<S> {
    fn drop(&mut self) {
        if !self.is_finished && !std::thread::panicking() {
            self.send(Event::Failed(Error::new(
                ErrorKind::Closed,
                "no quedan recursos en el equipo para otra petición",
            )));
        }
    }
}

struct Delivery {
    queue: Arc<Queue<Event>>,
    is_finished: bool,
}

impl Delivery {
    fn deliver(&mut self, event: Event) {
        self.is_finished |= event.is_last();
        let weight = if let Event::Data(data) = &event { data.len() } else { 0 };
        self.queue.push_when(event, weight, MAX_WAITING);
    }
}

impl Drop for Delivery {
    fn drop(&mut self) {
        // Solo pasa si el hilo ha entrado en pánico: que nadie se quede esperando.
        if !self.is_finished {
            self.queue.push(Event::Failed(Error::closed()), 0);
        }
    }
}

/// Una petición en marcha. Si se suelta antes de que termine, se cancela.
///
/// Es un iterador de sucesos que espera a cada uno:
///
/// ```
/// use faro_http::{Client, Event, Request};
/// use faro_url::Url;
///
/// let mut body = Vec::new();
/// for event in Client::new().fetch(Request::navigate(Url::parse("data:,hola")?)) {
///     match event {
///         Event::Response(head) => assert_eq!(head.status, 200),
///         Event::Data(data) => body.extend(data),
///         Event::End => assert_eq!(body, b"hola"),
///         Event::Failed(error) => panic!("{error}"),
///     }
/// }
/// # Ok::<(), faro_url::ParseError>(())
/// ```
#[derive(Debug)]
pub struct Fetch {
    queue: Arc<Queue<Event>>,
    canceller: Canceller,
    is_finished: bool,
}

impl Fetch {
    /// Espera al siguiente suceso. `None` si ya se ha entregado el último.
    pub fn recv(&mut self) -> Option<Event> {
        self.recv_until(None)
    }

    /// El siguiente suceso, si llega antes de que pase `timeout`. Con cero, solo si ya está.
    pub fn recv_timeout(&mut self, timeout: Duration) -> Option<Event> {
        self.recv_until(Some(Instant::now() + timeout))
    }

    fn recv_until(&mut self, deadline: Option<Instant>) -> Option<Event> {
        if self.is_finished {
            return None;
        }
        match self.queue.pop(deadline) {
            Pop::Item(event, _) => {
                self.is_finished = event.is_last();
                Some(event)
            }
            Pop::TimedOut | Pop::Interrupted => None,
        }
    }

    /// Si ya se ha entregado el último suceso.
    pub fn is_finished(&self) -> bool {
        self.is_finished
    }

    /// Para cancelarla desde otro sitio.
    pub fn canceller(&self) -> Canceller {
        self.canceller.clone()
    }

    /// La cancela. El último suceso será un fallo de clase [`Cancelled`](crate::ErrorKind::Cancelled), salvo que ya hubiera terminado.
    pub fn cancel(&self) {
        self.canceller.cancel();
    }
}

impl Iterator for Fetch {
    type Item = Event;

    fn next(&mut self) -> Option<Event> {
        self.recv()
    }
}

impl Drop for Fetch {
    fn drop(&mut self) {
        if !self.is_finished {
            self.queue.close();
            self.canceller.cancel();
        }
    }
}
