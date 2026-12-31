//! Una petición, con los campos que le da el estándar Fetch: no solo qué se pide, sino quién, para qué y con qué permisos.

use std::sync::Arc;

use faro_url::{Origin, Url};

use crate::error::{Error, ErrorKind, Result};
use crate::fetch::referrer::ReferrerPolicy;
use crate::headers::Headers;
use crate::syntax;

/// Qué puede hacer la página con la respuesta de otro origen.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Mode {
    /// Cargar un documento: el resultado no es para el guion que lo pidió.
    #[default]
    Navigate,
    /// Solo el mismo origen. Con otro, falla.
    SameOrigin,
    /// Como `<img>` o `<script>` de siempre: se puede usar, pero un guion no la puede leer.
    NoCors,
    /// Como `fetch()`: se puede leer si el servidor lo permite con CORS.
    Cors,
}

/// Si la petición lleva cookies y si se guardan las de la respuesta.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Credentials {
    /// Nunca.
    Omit,
    /// Solo si el destino es del mismo origen que la página.
    SameOrigin,
    /// Siempre.
    #[default]
    Include,
}

/// Qué hacer con una redirección.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum RedirectMode {
    /// Seguirla.
    #[default]
    Follow,
    /// Fallar.
    Error,
    /// Entregarla como una respuesta opaca, sin seguirla.
    Manual,
}

/// Cómo se usa la caché, con los nombres de `fetch(url, { cache })`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum CacheMode {
    /// Lo guardado sirve mientras esté fresco; si no, se valida.
    #[default]
    Default,
    /// Ni se mira ni se guarda.
    NoStore,
    /// No se mira, pero se guarda. Es recargar sin caché.
    Reload,
    /// Se valida siempre. Es recargar.
    NoCache,
    /// Lo guardado sirve aunque haya caducado.
    ForceCache,
    /// Lo guardado o nada. Solo vale con [`Mode::SameOrigin`].
    OnlyIfCached,
}

/// Para qué se pide. Decide la cabecera `Accept`, la prioridad y `Sec-Fetch-Dest`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
#[non_exhaustive]
#[expect(missing_docs, reason = "son los nombres del estándar Fetch")]
pub enum Destination {
    /// Sin nada especial: `fetch()`, `XMLHttpRequest`, `navigator.sendBeacon`.
    #[default]
    Empty,
    Audio,
    Document,
    Embed,
    Font,
    Frame,
    Iframe,
    Image,
    Manifest,
    Object,
    Script,
    Style,
    Track,
    Video,
    Worker,
}

impl Destination {
    /// Como viaja en `Sec-Fetch-Dest`.
    pub fn as_str(self) -> &'static str {
        match self {
            Destination::Empty => "empty",
            Destination::Audio => "audio",
            Destination::Document => "document",
            Destination::Embed => "embed",
            Destination::Font => "font",
            Destination::Frame => "frame",
            Destination::Iframe => "iframe",
            Destination::Image => "image",
            Destination::Manifest => "manifest",
            Destination::Object => "object",
            Destination::Script => "script",
            Destination::Style => "style",
            Destination::Track => "track",
            Destination::Video => "video",
            Destination::Worker => "worker",
        }
    }

    /// Prioridad con la que se pide si no se dice otra: primero lo que bloquea el dibujo de la página.
    pub fn default_priority(self) -> Priority {
        match self {
            Destination::Document
            | Destination::Frame
            | Destination::Iframe
            | Destination::Style
            | Destination::Font => Priority::Highest,
            Destination::Script | Destination::Empty | Destination::Worker => Priority::High,
            Destination::Image | Destination::Embed | Destination::Object | Destination::Track => Priority::Low,
            Destination::Audio | Destination::Video | Destination::Manifest => Priority::Lowest,
        }
    }

    /// Imágenes, sonido y vídeo: lo que una página segura puede pedir por HTTP y se pasa a HTTPS sin más.
    pub(crate) fn is_upgradable_media(self) -> bool {
        matches!(self, Destination::Image | Destination::Audio | Destination::Video)
    }

    pub(crate) fn is_navigation(self) -> bool {
        matches!(
            self,
            Destination::Document | Destination::Frame | Destination::Iframe | Destination::Embed | Destination::Object
        )
    }
}

/// Orden en la cola cuando no hay conexiones para todos.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Default)]
#[expect(missing_docs, reason = "los nombres se explican solos")]
pub enum Priority {
    Lowest,
    Low,
    #[default]
    Medium,
    High,
    Highest,
}

/// La página que hace la petición.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Initiator {
    /// Su dirección: de ella salen `Referer` y si puede pedir archivos locales.
    pub url: Url,
    /// Su origen. No siempre es el de su dirección: un marco aislado tiene uno opaco.
    pub origin: Origin,
    /// Dirección del documento principal de la pestaña, si la página es un marco dentro de otra.
    pub top_level: Option<Url>,
}

impl Initiator {
    /// Un documento principal normal: el origen es el de su dirección.
    pub fn page(url: &Url) -> Initiator {
        Initiator { url: url.clone(), origin: url.origin(), top_level: None }
    }

    /// Dirección del documento principal de la pestaña.
    pub fn top_level(&self) -> &Url {
        self.top_level.as_ref().unwrap_or(&self.url)
    }
}

/// De dónde sale `Referer`.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub enum Referrer {
    /// De la dirección de la página.
    #[default]
    Client,
    /// No se manda.
    None,
    /// De esta dirección, que tiene que ser del origen de la página.
    Url(Url),
}

/// Una petición.
///
/// ```
/// use faro_http::{Destination, Initiator, Request};
/// use faro_url::Url;
///
/// let page = Url::parse("https://ejemplo.es/blog/")?;
/// let by_hand = Request::navigate(page.clone());
/// let image = Request::subresource(page.join("faro.png")?, Destination::Image, &Initiator::page(&page));
/// let mut api = Request::fetch(page.join("/api")?, &Initiator::page(&page));
/// api.method = "POST".into();
/// api.headers.append("Content-Type", "application/json");
/// api.body = Some(b"{}".as_slice().into());
/// # Ok::<(), faro_url::ParseError>(())
/// ```
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Request {
    /// Qué se pide.
    pub url: Url,
    /// `GET`, `POST`…
    pub method: String,
    /// Cabeceras que pone quien pide. Las que faltan (`Accept`, `User-Agent`, `Cookie`…) se añaden solas.
    pub headers: Headers,
    /// Cuerpo.
    pub body: Option<Arc<[u8]>>,
    /// Qué se puede hacer con una respuesta de otro origen.
    pub mode: Mode,
    /// Cookies.
    pub credentials: Credentials,
    /// Redirecciones.
    pub redirect: RedirectMode,
    /// Caché.
    pub cache: CacheMode,
    /// Para qué es.
    pub destination: Destination,
    /// Turno en la cola.
    pub priority: Priority,
    /// Quién la hace. `None` si es la persona: escribió la dirección, la abrió desde los favoritos…
    pub initiator: Option<Initiator>,
    /// De dónde sale `Referer`.
    pub referrer: Referrer,
    /// Cuánto se cuenta en `Referer`.
    pub referrer_policy: ReferrerPolicy,
    /// La navegación viene de un clic o de una tecla, no de un guion.
    pub user_activated: bool,
    /// Un `EventSource`: puede pasarse horas sin decir nada, y su `Last-Event-ID` no necesita permiso (HTML §9.2.3).
    pub is_event_stream: bool,
}

impl Request {
    /// Abrir una dirección como si la hubiera escrito la persona. Para seguir un enlace, pon además `initiator`.
    pub fn navigate(url: Url) -> Request {
        Request {
            url,
            method: "GET".into(),
            headers: Headers::new(),
            body: None,
            mode: Mode::Navigate,
            credentials: Credentials::Include,
            redirect: RedirectMode::Follow,
            cache: CacheMode::Default,
            destination: Destination::Document,
            priority: Priority::Highest,
            initiator: None,
            referrer: Referrer::Client,
            referrer_policy: ReferrerPolicy::default(),
            user_activated: true,
            is_event_stream: false,
        }
    }

    /// Algo que carga una página sin que un guion lo lea: imágenes, hojas de estilo, guiones clásicos.
    pub fn subresource(url: Url, destination: Destination, initiator: &Initiator) -> Request {
        Request {
            mode: Mode::NoCors,
            destination,
            priority: destination.default_priority(),
            initiator: Some(initiator.clone()),
            user_activated: false,
            is_event_stream: false,
            ..Request::navigate(url)
        }
    }

    /// `fetch(url)` con sus opciones por defecto.
    pub fn fetch(url: Url, initiator: &Initiator) -> Request {
        Request {
            mode: Mode::Cors,
            credentials: Credentials::SameOrigin,
            ..Request::subresource(url, Destination::Empty, initiator)
        }
    }

    /// Comprueba lo que no podría viajar o sería peligroso que viajara.
    pub(crate) fn validate(&self) -> Result<()> {
        let invalid = |what: String| Err(Error::new(ErrorKind::InvalidRequest, what));
        if !syntax::is_token(&self.method) {
            return invalid(format!("«{}» no es un método de HTTP", self.method.escape_debug()));
        }
        if ["CONNECT", "TRACE", "TRACK"].iter().any(|m| self.method.eq_ignore_ascii_case(m)) {
            return invalid(format!("una página no puede usar el método {}", self.method));
        }
        if self.body.is_some() && matches!(self.method.as_str(), "GET" | "HEAD") {
            return invalid(format!("una petición {} no puede llevar cuerpo", self.method));
        }
        for (name, value) in self.headers.iter() {
            if !Headers::is_valid_name(name) {
                return invalid(format!("«{}» no es un nombre de cabecera", name.escape_debug()));
            }
            if !Headers::is_valid_value(value) {
                return invalid(format!("la cabecera {name} tiene un valor que no se puede mandar"));
            }
            // Las que gobiernan la conexión las pone la crate: con otras, el servidor entendería dos peticiones donde hay una.
            if [
                "host",
                "connection",
                "content-length",
                "transfer-encoding",
                "keep-alive",
                "te",
                "trailer",
                "upgrade",
                "expect",
            ]
            .iter()
            .any(|n| name.eq_ignore_ascii_case(n))
            {
                return invalid(format!("la cabecera {name} la pone el navegador"));
            }
        }
        if self.cache == CacheMode::OnlyIfCached && self.mode != Mode::SameOrigin {
            return invalid("«only-if-cached» solo vale para el mismo origen".into());
        }
        Ok(())
    }

    /// GET, HEAD y los que no cambian nada: se pueden mandar entre sitios con las cookies `Lax`.
    pub(crate) fn is_safe_method(&self) -> bool {
        matches!(self.method.as_str(), "GET" | "HEAD" | "OPTIONS")
    }
}
