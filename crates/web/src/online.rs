//! La red de verdad: lo que pide una página, por HTTP y HTTPS.

use std::cell::RefCell;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};

use faro_http::{
    CacheMode, Canceller, Client, Credentials, Destination, Event, Initiator, Message, Mode, Request, Response,
    ResponseHead, SocketRequest, Source, Visibility, WebSocket,
};
use faro_url::{Origin, Url};

use crate::network::{Answer, Network, Order, Outcome, Purpose, Reply, Socket, SocketSink, StreamSink};

/// Una página conectada. Al soltarla se deja a medias lo que todavía estuviera llegando.
pub struct Online {
    client: Client,
    /// Lo que está llegando, y si ha terminado ya.
    running: RefCell<Vec<(Canceller, Arc<AtomicBool>)>>,
}

impl Online {
    /// Con un cliente que puede compartir con otras páginas: usan las mismas conexiones, cookies y caché.
    pub fn new(client: Client) -> Online {
        Online { client, running: RefCell::default() }
    }

    /// Consigue el documento de una dirección, y espera a tenerlo entero. `from` es la página que lleva a ella, si no la ha escrito la persona, y
    /// `post`, lo que manda un formulario y su tipo.
    pub fn open(client: &Client, url: Url, from: Option<&Url>, post: Option<(Vec<u8>, String)>) -> Outcome {
        Online::open_unless(&Canceller::default(), client, url, from, post, false)
    }

    /// Como [`open`](Self::open), pero se puede dejar a medias desde otro hilo. Si `is_back`, es una página en la que ya se estaba: vale lo que haya
    /// guardado en la caché, aunque sea viejo.
    pub fn open_unless(
        canceller: &Canceller,
        client: &Client,
        url: Url,
        from: Option<&Url>,
        post: Option<(Vec<u8>, String)>,
        is_back: bool,
    ) -> Outcome {
        let mut request =
            Request { initiator: from.map(Initiator::page), user_activated: true, ..Request::navigate(url) };
        if is_back {
            request.cache = CacheMode::ForceCache;
        }
        if let Some((body, kind)) = post {
            request.method = "POST".into();
            request.headers.set("content-type", &kind);
            request.body = Some(Arc::from(body));
        }
        let Response { head, body, .. } = client.load_unless(canceller, request)?;
        Ok(Answer { body, ..answer(&head, false) })
    }
}

impl Drop for Online {
    fn drop(&mut self) {
        self.running.get_mut().iter().for_each(|(canceller, _)| canceller.cancel());
    }
}

impl Network for Online {
    fn start(&self, order: Order, reply: Reply) {
        let is_script = order.purpose == Purpose::Fetch;
        let is_done = Arc::new(AtomicBool::new(false));
        let canceller = reply.canceller().clone();
        let (done, theirs) = (is_done.clone(), canceller.clone());
        let (mut reply, mut is_hidden) = (Some(reply), false);
        self.client.start_unless(&canceller, request(order), move |event| {
            done.store(matches!(event, Event::End | Event::Failed(_)), Ordering::Relaxed);
            match event {
                Event::Response(head) => {
                    is_hidden = is_script && matches!(head.visibility, Visibility::Opaque | Visibility::OpaqueRedirect);
                    if let Some(reply) = &mut reply {
                        reply.begin(answer(&head, is_script));
                    }
                }
                Event::Data(data) => {
                    // Lo que un guion no puede leer no se le da.
                    let data = if is_hidden { Vec::new() } else { data };
                    // El documento que lo ha pedido puede haberse ido ya.
                    if reply.as_mut().is_some_and(|reply| !reply.more(data)) {
                        theirs.cancel();
                    }
                }
                Event::End => {
                    if let Some(reply) = reply.take() {
                        reply.finish(Ok(()));
                    }
                }
                Event::Failed(error) => {
                    if let Some(reply) = reply.take() {
                        reply.finish(Err(error.into()));
                    }
                }
            }
        });
        let mut running = self.running.borrow_mut();
        running.retain(|(_, is_done)| !is_done.load(Ordering::Relaxed));
        running.push((canceller, is_done));
    }

    fn socket(&self, order: Order, protocols: Vec<String>, sink: SocketSink) -> Option<Box<dyn Socket>> {
        let initiator = Some(initiator(&order));
        let request = SocketRequest { url: order.url, protocols, initiator };
        Some(Box::new(self.client.websocket(request, sink)))
    }

    fn stream(&self, order: Order, sink: StreamSink) -> Option<Canceller> {
        Some(self.client.start(request(order), sink))
    }

    fn share(&self) -> Option<Box<dyn Network + Send>> {
        Some(Box::new(Online::new(self.client.clone())))
    }

    fn wants_privacy(&self, top: &Url) -> bool {
        self.client.wants_privacy(&Request::fetch(top.clone(), &Initiator::page(top)))
    }

    fn cookies(&self, page: &Url) -> String {
        self.client.cookies().document_cookie(page, page, self.client.now())
    }

    fn set_cookie(&self, page: &Url, text: &str) {
        self.client.cookies().set_document_cookie(page, page, text, self.client.now());
    }

    fn frame_cookies(&self, page: &Url, top: Option<&Url>) -> String {
        self.client.cookies().document_cookie(page, top.unwrap_or(page), self.client.now())
    }

    fn set_frame_cookie(&self, page: &Url, top: Option<&Url>, text: &str) {
        self.client.cookies().set_document_cookie(page, top.unwrap_or(page), text, self.client.now());
    }
}

impl Socket for WebSocket {
    fn send(&self, message: Message) {
        WebSocket::send(self, message);
    }

    fn close(&self, code: Option<u16>, reason: &str) {
        // Solo falla con un código o un motivo que la página ya ha rechazado.
        drop(WebSocket::close(self, code, reason));
    }

    fn buffered_amount(&self) -> usize {
        WebSocket::buffered_amount(self)
    }
}

/// En nombre de quién se pide.
fn initiator(order: &Order) -> Initiator {
    let mut from = Initiator { top_level: order.top.clone(), ..Initiator::page(&order.page) };
    if order.is_opaque {
        from.origin = Origin::opaque();
    }
    from
}

/// Una petición de la página, como la entiende el cliente.
fn request(order: Order) -> Request {
    let from = initiator(&order);
    let destination = match order.purpose {
        Purpose::Style => Destination::Style,
        Purpose::Image | Purpose::Sprite => Destination::Image,
        Purpose::Font => Destination::Font,
        Purpose::Script => Destination::Script,
        Purpose::Fetch | Purpose::Stream => Destination::Empty,
        Purpose::Frame => Destination::Iframe,
        Purpose::Worker => Destination::Worker,
        Purpose::Media => Destination::Video,
    };
    let mut request = if matches!(order.purpose, Purpose::Fetch | Purpose::Stream) {
        let policy = order.policy;
        Request {
            mode: policy.mode,
            credentials: policy.credentials,
            redirect: policy.redirect,
            cache: policy.cache,
            is_event_stream: order.purpose == Purpose::Stream,
            ..Request::fetch(order.url, &from)
        }
    } else if order.purpose == Purpose::Frame {
        Request { initiator: Some(from), destination, user_activated: false, ..Request::navigate(order.url) }
    } else {
        Request::subresource(order.url, destination, &from)
    };
    if matches!(order.purpose, Purpose::Worker | Purpose::Sprite) {
        (request.mode, request.credentials) = (Mode::SameOrigin, Credentials::SameOrigin);
    }
    if order.purpose == Purpose::Font {
        // Las fuentes siempre se piden con permiso (CSS Fonts 4 §4.8.2).
        (request.mode, request.credentials) = (Mode::Cors, Credentials::SameOrigin);
    }
    request.method = order.method;
    for (name, value) in &order.headers {
        request.headers.append(name, value);
    }
    request.body = order.body.map(Arc::from);
    request
}

/// El principio de lo que ha llegado, como lo quiere la página. Un guion solo ve lo que le deje el servidor.
fn answer(head: &ResponseHead, is_script: bool) -> Answer {
    let kind = match head.visibility {
        Visibility::Basic => "basic",
        Visibility::Cors => "cors",
        Visibility::Opaque => "opaque",
        Visibility::OpaqueRedirect => "opaqueredirect",
    };
    // La longitud que se declara es la de lo que viaja, que si va comprimido no es la del contenido.
    let is_packed = head.headers.get("content-encoding").is_some();
    let seen = if is_script { head.visible_to_script() } else { head.clone() };
    let mime = seen.content_type();
    Answer {
        url: seen.url.clone(),
        status: seen.status,
        status_text: seen.status_text.clone(),
        kind,
        mime: mime.as_ref().map(|m| m.essence().to_owned()),
        charset: mime.as_ref().and_then(|m| m.parameter("charset")).map(str::to_owned),
        headers: seen.headers.iter().map(|(name, value)| (name.to_ascii_lowercase(), value.to_owned())).collect(),
        length: head.content_length().filter(|_| !is_packed),
        body: Vec::new(),
        is_substitute: head.source == Source::Substitute,
    }
}
