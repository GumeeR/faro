//! Lo que la página pide fuera, y cómo le llega la respuesta.
//!
//! La página no sabe si detrás hay una red de verdad, archivos o respuestas inventadas para una prueba: habla con un [`Network`].

use std::fmt;
use std::sync::Arc;
use std::sync::mpsc::Sender;

use faro_http::{CacheMode, Canceller, Credentials, ErrorKind, Event, Message, Mode, RedirectMode, SocketEvent};
use faro_url::Url;

/// Para qué se pide algo.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Purpose {
    /// Una hoja de estilos.
    Style,
    /// Una imagen.
    Image,
    /// Un archivo del que se copian dibujos con `<use>`.
    Sprite,
    /// Una fuente de `@font-face`.
    Font,
    /// Un guion.
    Script,
    /// Lo pide un guion, con `fetch` o con `XMLHttpRequest`.
    Fetch,
    /// El documento de un `<iframe>`.
    Frame,
    /// Las noticias de un `EventSource`.
    Stream,
    /// El guion de un `Worker`.
    Worker,
    /// Un vídeo o un sonido.
    Media,
}

/// Las condiciones que pone un guion a su petición.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct Policy {
    /// Qué se puede hacer con una respuesta de otro origen.
    pub mode: Mode,
    /// Si lleva cookies.
    pub credentials: Credentials,
    /// Qué hacer con una redirección.
    pub redirect: RedirectMode,
    /// Cómo se usa la caché.
    pub cache: CacheMode,
}

impl Default for Policy {
    fn default() -> Policy {
        let (redirect, cache) = (RedirectMode::Follow, CacheMode::Default);
        Policy { mode: Mode::Cors, credentials: Credentials::SameOrigin, redirect, cache }
    }
}

/// Una petición.
#[derive(Clone, PartialEq, Debug)]
pub struct Order {
    /// Qué se pide.
    pub url: Url,
    /// Para qué.
    pub purpose: Purpose,
    /// La página que lo pide.
    pub page: Url,
    /// La que se ve en la pestaña, si quien lo pide es uno de sus marcos.
    pub top: Option<Url>,
    /// Quien lo pide está aislado: aunque su dirección sea esa, para los permisos es como si no fuera de ningún sitio.
    pub is_opaque: bool,
    /// Método de HTTP.
    pub method: String,
    /// Cabeceras que añade la página.
    pub headers: Vec<(String, String)>,
    /// Lo que se manda.
    pub body: Option<Vec<u8>>,
    /// Lo que solo cuenta si la hace un guion.
    pub policy: Policy,
}

impl Order {
    /// Una petición corriente, sin nada que mandar.
    pub fn get(url: Url, purpose: Purpose, page: Url) -> Order {
        Order {
            url,
            purpose,
            page,
            top: None,
            is_opaque: false,
            method: "GET".to_owned(),
            headers: Vec::new(),
            body: None,
            policy: Policy::default(),
        }
    }
}

/// Lo que ha llegado.
#[derive(Clone, PartialEq, Debug)]
pub struct Answer {
    /// Dirección final, después de las redirecciones.
    pub url: Url,
    /// Código de estado de HTTP; 200 en lo que no viene de un servidor.
    pub status: u16,
    /// El texto que lo acompaña, si lo hay.
    pub status_text: String,
    /// Lo que puede ver de ella un guion, con los nombres de `Response.type`.
    pub kind: &'static str,
    /// Tipo MIME sin parámetros, en minúsculas.
    pub mime: Option<String>,
    /// El `charset` de `Content-Type`.
    pub charset: Option<String>,
    /// Las cabeceras de la respuesta, en minúsculas.
    pub headers: Vec<(String, String)>,
    /// Cuánto ocupa el contenido, si se sabe antes de tenerlo.
    pub length: Option<u64>,
    /// El contenido.
    pub body: Vec<u8>,
    /// No es lo que manda el servidor: ni se le ha pedido. Es lo que pone en su lugar quien decide qué sale ([`Gate`](faro_http::Gate)).
    pub is_substitute: bool,
}

impl Answer {
    /// Un contenido que no viene de un servidor.
    pub fn local(url: Url, mime: Option<&str>, body: Vec<u8>) -> Answer {
        let mime = mime.map(str::to_owned);
        let (status_text, kind, length) = ("OK".to_owned(), "basic", Some(body.len() as u64));
        let (charset, headers, is_substitute) = (None, Vec::new(), false);
        Answer { url, status: 200, status_text, kind, mime, charset, headers, length, body, is_substitute }
    }

    /// El servidor ha dado lo que se le pedía.
    pub fn is_ok(&self) -> bool {
        (200..300).contains(&self.status)
    }
}

/// Por qué no se ha podido conseguir algo.
#[derive(Clone, PartialEq, Eq, Debug)]
pub struct Failure {
    /// Un texto para una persona.
    pub text: String,
    /// La red no tiene la culpa: quien decide qué sale ([`Gate`](faro_http::Gate)) no ha dejado pedirlo.
    pub is_stopped: bool,
}

impl fmt::Display for Failure {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.text)
    }
}

impl From<String> for Failure {
    fn from(text: String) -> Failure {
        Failure { text, is_stopped: false }
    }
}

impl From<&str> for Failure {
    fn from(text: &str) -> Failure {
        text.to_owned().into()
    }
}

impl From<faro_http::Error> for Failure {
    fn from(error: faro_http::Error) -> Failure {
        Failure { text: error.to_string(), is_stopped: error.kind() == ErrorKind::Filtered }
    }
}

/// El resultado de una petición.
pub type Outcome = Result<Answer, Failure>;

/// Lo que llega de una respuesta: ella entera o, a quien quiere cada trozo en cuanto lo hay, por partes.
#[derive(PartialEq, Debug)]
pub(crate) enum Arrival {
    /// Entera, o por qué no ha podido ser.
    Whole(Outcome),
    /// El principio, con lo que ya haya de su contenido.
    Begun(Answer),
    /// Más contenido.
    More(Vec<u8>),
    /// No hay más. Lleva el motivo si es que se ha cortado.
    Over(Result<(), Failure>),
}

impl Arrival {
    /// Detrás no viene nada.
    pub fn is_last(&self) -> bool {
        matches!(self, Arrival::Whole(_) | Arrival::Over(_))
    }

    /// Añade lo que ha llegado a continuación, para contarlo de una vez. Lo devuelve si hay que contarlo aparte.
    pub fn join(&mut self, next: Arrival) -> Option<Arrival> {
        match (&mut *self, next) {
            (Arrival::Begun(Answer { body, .. }) | Arrival::More(body), Arrival::More(bytes)) => {
                body.extend_from_slice(&bytes);
                None
            }
            (Arrival::Begun(_), Arrival::Over(Ok(()))) => {
                if let Arrival::Begun(answer) = std::mem::replace(self, Arrival::Over(Ok(()))) {
                    *self = Arrival::Whole(Ok(answer));
                }
                None
            }
            (_, next) => Some(next),
        }
    }
}

/// Quien sabe conseguir cosas. Puede contestar antes de volver o mucho después y desde otro hilo.
pub trait Network {
    /// Empieza una petición. La respuesta va por `reply`; si se pierde sin usarse, cuenta como un fallo.
    fn start(&self, order: Order, reply: Reply);

    /// Abre un WebSocket. `None` si no sabe.
    fn socket(&self, _order: Order, _protocols: Vec<String>, _sink: SocketSink) -> Option<Box<dyn Socket>> {
        None
    }

    /// Empieza una petición de la que interesa cada trozo en cuanto llega. `None` si no sabe.
    fn stream(&self, _order: Order, _sink: StreamSink) -> Option<Canceller> {
        None
    }

    /// Otra igual, para usarla desde otro hilo: la de un `Worker`. Sin ella, lo que pida se pide desde el hilo de la página.
    fn share(&self) -> Option<Box<dyn Network + Send>> {
        None
    }

    /// A los de esa pestaña hay que decirles que la persona no quiere que se vendan ni se compartan sus datos.
    fn wants_privacy(&self, _top: &Url) -> bool {
        false
    }

    /// Las cookies que puede leer una página, como en `document.cookie`.
    fn cookies(&self, _page: &Url) -> String {
        String::new()
    }

    /// Guarda una cookie, como al escribir en `document.cookie`.
    fn set_cookie(&self, _page: &Url, _text: &str) {}

    /// Las cookies que puede leer un documento. `top` es la página de la pestaña, si él está en un marco.
    fn frame_cookies(&self, page: &Url, _top: Option<&Url>) -> String {
        self.cookies(page)
    }

    /// Guarda la cookie que escribe un documento que puede estar en un marco.
    fn set_frame_cookie(&self, page: &Url, _top: Option<&Url>, text: &str) {
        self.set_cookie(page, text);
    }
}

/// Un WebSocket, visto desde la página. Al soltarlo se corta.
pub trait Socket {
    /// Manda un mensaje. No espera a que salga.
    fn send(&self, message: Message);

    /// Se despide. El código y el motivo ya están comprobados.
    fn close(&self, code: Option<u16>, reason: &str);

    /// Los octetos que aún no han salido.
    fn buffered_amount(&self) -> usize;
}

/// A quién se cuenta lo que va pasando en un WebSocket.
pub type SocketSink = Box<dyn FnMut(SocketEvent) + Send>;

/// A quién se da una respuesta según llega.
pub type StreamSink = Box<dyn FnMut(Event) + Send>;

/// Por dónde se contesta a una petición: de una vez, con [`send`](Self::send), o según llega, con [`begin`](Self::begin), [`more`](Self::more) y
/// [`finish`](Self::finish). A quien la quiere entera no se le da nada hasta el final.
pub struct Reply {
    id: u64,
    sender: Option<Sender<(u64, Arrival)>>,
    wake: Arc<dyn Fn() + Send + Sync>,
    watch: Option<Box<dyn FnOnce(&Outcome) + Send>>,
    canceller: Canceller,
    /// Quien espera quiere cada trozo en cuanto llega.
    is_eager: bool,
    /// Ya tiene el principio.
    is_begun: bool,
    /// Lo que ha llegado. Si nadie lo quiere entero, sin el contenido.
    so_far: Option<Answer>,
}

impl Reply {
    pub(crate) fn new(id: u64, sender: Sender<(u64, Arrival)>, wake: Arc<dyn Fn() + Send + Sync>) -> Reply {
        let (sender, canceller) = (Some(sender), Canceller::default());
        Reply { id, sender, wake, watch: None, canceller, is_eager: false, is_begun: false, so_far: None }
    }

    /// La misma, para quien quiere cada trozo en cuanto llega.
    pub(crate) fn eager(mut self) -> Reply {
        self.is_eager = true;
        self
    }

    /// Se cancela si la página ya no quiere la respuesta. Quien contesta puede dejar de traerla.
    pub fn canceller(&self) -> &Canceller {
        &self.canceller
    }

    /// La misma, enseñando antes el resultado a otro. Sirve para grabar lo que recibe una página.
    pub fn watched(mut self, watch: impl FnOnce(&Outcome) + Send + 'static) -> Reply {
        self.watch = Some(Box::new(watch));
        self
    }

    /// Entrega el resultado y avisa a la página.
    pub fn send(mut self, outcome: Outcome) {
        self.end(outcome);
    }

    /// Entrega el principio de una respuesta, con lo que ya haya de su contenido.
    pub fn begin(&mut self, answer: Answer) {
        if self.is_eager {
            self.is_begun = true;
            self.post(Arrival::Begun(answer.clone()));
        }
        self.so_far = Some(answer);
    }

    /// Entrega otro trozo del contenido. Falso si ya no queda nadie que lo quiera.
    pub fn more(&mut self, bytes: Vec<u8>) -> bool {
        let is_kept = !self.is_eager || self.watch.is_some();
        if let Some(answer) = self.so_far.as_mut().filter(|_| is_kept) {
            answer.body.extend_from_slice(&bytes);
        }
        !self.is_eager || self.post(Arrival::More(bytes))
    }

    /// Dice que ya no hay más, porque se ha acabado o por ese motivo.
    pub fn finish(mut self, result: Result<(), Failure>) {
        let answer = self.so_far.take().ok_or_else(|| ABANDONED.into());
        self.end(result.and(answer));
    }

    fn end(&mut self, outcome: Outcome) {
        if let Some(watch) = self.watch.take() {
            watch(&outcome);
        }
        self.post(if self.is_begun { Arrival::Over(outcome.map(drop)) } else { Arrival::Whole(outcome) });
        self.sender = None;
    }

    /// Falso si no hay nadie esperando.
    fn post(&self, arrival: Arrival) -> bool {
        let is_heard = self.sender.as_ref().is_some_and(|sender| sender.send((self.id, arrival)).is_ok());
        if is_heard {
            (self.wake)();
        }
        is_heard
    }
}

/// Por qué falla una respuesta que nadie ha llegado a dar.
const ABANDONED: &str = "la petición se ha abandonado";

impl Drop for Reply {
    fn drop(&mut self) {
        if self.sender.is_some() {
            self.end(Err(ABANDONED.into()));
        }
    }
}

/// Sin conexión: solo `file:` y `data:`. Contesta en el momento.
#[derive(Clone, Copy, Debug, Default)]
pub struct Offline;

impl Network for Offline {
    fn start(&self, order: Order, reply: Reply) {
        reply.send(read_local(&order.url));
    }
}

/// Lee una dirección que no necesita conexión.
pub fn read_local(url: &Url) -> Outcome {
    match url.scheme() {
        "file" => {
            let path = url.to_file_path().ok_or("la dirección no es la de un archivo")?;
            let body = std::fs::read(&path).map_err(|error| format!("no se puede leer {path}: {error}"))?;
            Ok(Answer::local(url.clone(), mime_for(&path), body))
        }
        "data" => read_data(url).ok_or_else(|| "la dirección data: está mal escrita".into()),
        scheme => Err(format!("no hay conexión para abrir direcciones {scheme}:").into()),
    }
}

/// El contenido de una dirección `data:` (RFC 2397, como lo lee el estándar Fetch).
fn read_data(url: &Url) -> Option<Answer> {
    let href = url.without_fragment().href();
    let (head, data) = href.strip_prefix("data:")?.split_once(',')?;
    let head = head.trim();
    let (mime, is_base64) = match head.rsplit_once(';') {
        Some((mime, last)) if last.trim().eq_ignore_ascii_case("base64") => (mime, true),
        _ => (head, false),
    };
    let bytes = faro_url::percent::decode(data.as_bytes());
    let body = if is_base64 { crate::base64::decode(&bytes)? } else { bytes };
    let mut parts = mime.split(';').map(str::trim);
    let kind =
        parts.next().filter(|m| m.contains('/')).map_or_else(|| "text/plain".to_owned(), str::to_ascii_lowercase);
    let charset = parts.find_map(|p| p.split_once('=').filter(|(k, _)| k.eq_ignore_ascii_case("charset")));
    let mut answer = Answer::local(url.clone(), Some(&kind), body);
    answer.charset = charset.map(|(_, v)| v.trim_matches('"').to_owned());
    Some(answer)
}

/// El tipo de un archivo, por su extensión.
pub fn mime_for(path: &str) -> Option<&'static str> {
    let extension = path.rsplit_once('.')?.1.to_ascii_lowercase();
    Some(match extension.as_str() {
        "html" | "htm" => "text/html",
        "xhtml" => "application/xhtml+xml",
        "css" => "text/css",
        "js" | "mjs" => "text/javascript",
        "json" => "application/json",
        "txt" | "md" => "text/plain",
        "svg" => "image/svg+xml",
        "png" => "image/png",
        "jpg" | "jpeg" => "image/jpeg",
        "gif" => "image/gif",
        "webp" => "image/webp",
        "ico" => "image/x-icon",
        "woff" => "font/woff",
        "woff2" => "font/woff2",
        "ttf" => "font/ttf",
        "otf" => "font/otf",
        "mp4" | "m4v" => "video/mp4",
        "webm" => "video/webm",
        "m4a" => "audio/mp4",
        _ => return None,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn data(url: &str) -> Option<(String, String)> {
        let answer = read_data(&Url::parse(url).expect("es una dirección"))?;
        Some((answer.mime.unwrap_or_default(), String::from_utf8_lossy(&answer.body).into_owned()))
    }

    #[test]
    fn direcciones_data() {
        let pair = |a: &str, b: &str| Some((a.to_owned(), b.to_owned()));
        assert_eq!(data("data:,hola%20t%C3%BA"), pair("text/plain", "hola tú"));
        assert_eq!(data("data:text/css;charset=utf-8,p{}"), pair("text/css", "p{}"));
        assert_eq!(data("data:image/svg+xml;base64,PHN2Zz4="), pair("image/svg+xml", "<svg>"));
        assert_eq!(data("data:text/html;base64,PGI%2B"), pair("text/html", "<b>"));
        assert_eq!(data("data:sin-coma"), None);
    }

    /// Lo que recibe quien espera una respuesta que se contesta así.
    fn received(is_eager: bool, answer: impl FnOnce(Reply)) -> Vec<Arrival> {
        let (sender, receiver) = std::sync::mpsc::channel();
        let reply = Reply::new(7, sender, Arc::new(|| {}));
        answer(if is_eager { reply.eager() } else { reply });
        receiver.into_iter().map(|(id, arrival)| (assert_eq!(id, 7), arrival).1).collect()
    }

    fn some(body: &str) -> Answer {
        let url = Url::parse("https://a.test/").expect("es una dirección");
        Answer { length: None, ..Answer::local(url, None, body.as_bytes().to_vec()) }
    }

    #[test]
    fn una_respuesta_perdida_es_un_fallo() {
        for is_eager in [false, true] {
            assert!(matches!(&received(is_eager, drop)[..], [Arrival::Whole(Err(_))]));
        }
        let lost = |mut reply: Reply| reply.begin(some("a"));
        assert!(matches!(&received(false, lost)[..], [Arrival::Whole(Err(_))]));
        assert!(matches!(&received(true, lost)[..], [Arrival::Begun(_), Arrival::Over(Err(_))]));
    }

    #[test]
    fn a_trozos_o_entera() {
        let tell = |mut reply: Reply| {
            reply.begin(some("a"));
            assert!(reply.more(b"b".to_vec()) && reply.more(b"c".to_vec()));
            reply.finish(Ok(()));
        };
        assert_eq!(received(false, tell), [Arrival::Whole(Ok(some("abc")))]);
        let more = |text: &str| Arrival::More(text.as_bytes().to_vec());
        assert_eq!(received(true, tell), [Arrival::Begun(some("a")), more("b"), more("c"), Arrival::Over(Ok(()))]);
        // Quien mira la quiere entera, aunque el otro la reciba a trozos.
        for is_eager in [false, true] {
            let (sender, seen) = std::sync::mpsc::channel();
            let watch = move |outcome: &Outcome| sender.send(outcome.clone()).expect("alguien mira");
            received(is_eager, |reply| tell(reply.watched(watch)));
            assert_eq!(seen.recv().expect("lo ha visto"), Ok(some("abc")));
        }
    }

    #[test]
    fn lo_seguido_se_cuenta_de_una_vez() {
        let more = |text: &str| Arrival::More(text.as_bytes().to_vec());
        let mut first = Arrival::Begun(some("a"));
        assert_eq!(first.join(more("b")), None);
        assert_eq!(first, Arrival::Begun(some("ab")));
        // Si se corta, hay que contar antes lo que sí llegó.
        assert_eq!(first.join(Arrival::Over(Err("x".into()))), Some(Arrival::Over(Err("x".into()))));
        assert_eq!(first.join(Arrival::Over(Ok(()))), None);
        assert_eq!(first, Arrival::Whole(Ok(some("ab"))));
        let mut second = more("a");
        assert_eq!(second.join(more("b")), None);
        assert_eq!(second.join(Arrival::Over(Ok(()))), Some(Arrival::Over(Ok(()))));
        assert_eq!(second, more("ab"));
    }
}
