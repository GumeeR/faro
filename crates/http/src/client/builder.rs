//! Lo que se puede cambiar de un cliente, incluida la red entera.

use std::sync::{Arc, Mutex};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use faro_url::Url;

use super::{Client, Inner};
use crate::cache::Cache;
use crate::cookie::CookieJar;
use crate::fetch::outgoing::Identity;
use crate::headers::Headers;
use crate::net::{Connector, Pool, PoolConfig, TcpConnector, Tls, TlsProvider};
use crate::scheme::BlobStore;
use crate::workers::Workers;

/// Con esto se presenta Faro. Los sitios miran si se parece a lo que mandan los navegadores antes de contestar, y por eso lleva los nombres de
/// siempre; el propio va al final. No cuenta nada del equipo ni de la persona.
const USER_AGENT: &str = concat!(
    "Mozilla/5.0 (Macintosh; Intel Mac OS X 10_15_7) AppleWebKit/537.36 (KHTML, like Gecko) Safari/537.36 Faro/",
    env!("CARGO_PKG_VERSION")
);

pub(super) type Clock = Arc<dyn Fn() -> i64 + Send + Sync>;
pub(super) type Server = Arc<dyn Fn(&Sighting) -> Served + Send + Sync>;

/// Una petición tal como la vería un servidor: con sus cookies y todas sus cabeceras.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Sighting {
    /// Método.
    pub method: String,
    /// Dirección completa.
    pub url: Url,
    /// Cabeceras.
    pub headers: Headers,
    /// Cuerpo. Vacío si no lleva.
    pub body: Vec<u8>,
}

/// Lo que contesta un servidor de mentira.
///
/// ```
/// use faro_http::Served;
///
/// let page = Served::ok("text/html", "<h1>Hola</h1>").with("Set-Cookie", "visto=1");
/// let missing = Served::status(404);
/// # let _ = (page, missing);
/// ```
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Served {
    /// Estado.
    pub status: u16,
    /// Cabeceras.
    pub headers: Headers,
    /// Cuerpo.
    pub body: Vec<u8>,
}

impl Served {
    /// Un 200 con este contenido.
    pub fn ok(content_type: &str, body: impl Into<Vec<u8>>) -> Served {
        Served { status: 200, headers: Headers::from([("Content-Type", content_type)]), body: body.into() }
    }

    /// Una respuesta vacía con este estado.
    pub fn status(status: u16) -> Served {
        Served { status, headers: Headers::new(), body: Vec::new() }
    }

    /// Añade una cabecera.
    #[must_use]
    pub fn with(mut self, name: &str, value: &str) -> Served {
        self.headers.append(name, value);
        self
    }
}

/// Prepara un [`Client`].
///
/// En las pruebas de otras crates se puede sustituir la red por una función. Todo lo demás (cookies, caché, redirecciones, CORS) funciona
/// igual:
///
/// ```
/// use faro_http::{Client, Request, Served};
/// use faro_url::Url;
///
/// let client = Client::builder()
///     .server(|request| match request.url.path().as_str() {
///         "/" => Served::status(302).with("Location", "/inicio").with("Set-Cookie", "a=1"),
///         "/inicio" => Served::ok("text/plain", request.headers.get("cookie").unwrap_or("ninguna")),
///         _ => Served::status(404),
///     })
///     .build();
/// let page = client.load(Request::navigate(Url::parse("https://ejemplo.es/")?))?;
/// assert_eq!((page.head.url.href().as_str(), page.text().as_str()), ("https://ejemplo.es/inicio", "a=1"));
/// # Ok::<(), Box<dyn std::error::Error>>(())
/// ```
pub struct ClientBuilder {
    identity: Identity,
    connector: Arc<dyn Connector>,
    tls: Arc<dyn TlsProvider>,
    server: Option<Server>,
    clock: Clock,
    cache_size: usize,
    connect_timeout: Duration,
    patience: Duration,
    keep_alive: Duration,
    max_per_host: usize,
    max_body: u64,
    max_message: usize,
    files_read_files: bool,
}

impl Default for ClientBuilder {
    fn default() -> ClientBuilder {
        ClientBuilder::new()
    }
}

impl ClientBuilder {
    /// Con los valores normales de un navegador.
    pub fn new() -> ClientBuilder {
        let system_clock = || {
            SystemTime::now()
                .duration_since(UNIX_EPOCH)
                .map_or(0, |time| i64::try_from(time.as_secs()).unwrap_or(i64::MAX))
        };
        ClientBuilder {
            identity: Identity { user_agent: USER_AGENT.into(), languages: "es-ES,es;q=0.9,en;q=0.8".into() },
            connector: Arc::new(TcpConnector),
            tls: Arc::new(Tls::system()),
            server: None,
            clock: Arc::new(system_clock),
            cache_size: 64 << 20,
            connect_timeout: Duration::from_secs(30),
            patience: Duration::from_secs(60),
            keep_alive: Duration::from_secs(60),
            max_per_host: 6,
            max_body: 256 << 20,
            max_message: 64 << 20,
            files_read_files: false,
        }
    }

    /// `User-Agent`, que es también `navigator.userAgent`.
    #[must_use]
    pub fn user_agent(mut self, text: &str) -> ClientBuilder {
        self.identity.user_agent = text.into();
        self
    }

    /// `Accept-Language`.
    #[must_use]
    pub fn languages(mut self, text: &str) -> ClientBuilder {
        self.identity.languages = text.into();
        self
    }

    /// Quien abre las conexiones, si no es TCP.
    #[must_use]
    pub fn connector(mut self, connector: impl Connector + 'static) -> ClientBuilder {
        self.connector = Arc::new(connector);
        self
    }

    /// Quien cifra las conexiones, si no es [`Tls::system`].
    #[must_use]
    pub fn tls(mut self, provider: impl TlsProvider + 'static) -> ClientBuilder {
        self.tls = Arc::new(provider);
        self
    }

    /// Una función que contesta a todo lo que iría a la red.
    #[must_use]
    pub fn server(mut self, server: impl Fn(&Sighting) -> Served + Send + Sync + 'static) -> ClientBuilder {
        self.server = Some(Arc::new(server));
        self
    }

    /// El reloj de la caché, las cookies y HSTS, en segundos desde 1970. Los plazos de la red van con el del sistema.
    #[must_use]
    pub fn clock(mut self, clock: impl Fn() -> i64 + Send + Sync + 'static) -> ClientBuilder {
        self.clock = Arc::new(clock);
        self
    }

    /// Bytes que puede ocupar la caché. Con cero no hay.
    #[must_use]
    pub fn cache_size(mut self, bytes: usize) -> ClientBuilder {
        self.cache_size = bytes;
        self
    }

    /// Lo que se espera a que un servidor acepte la conexión, contando el cifrado.
    #[must_use]
    pub fn connect_timeout(mut self, timeout: Duration) -> ClientBuilder {
        self.connect_timeout = timeout;
        self
    }

    /// Lo que se espera a un servidor que no manda ni recibe nada.
    #[must_use]
    pub fn patience(mut self, patience: Duration) -> ClientBuilder {
        self.patience = patience;
        self
    }

    /// Lo que se guarda una conexión que nadie usa.
    #[must_use]
    pub fn keep_alive(mut self, time: Duration) -> ClientBuilder {
        self.keep_alive = time;
        self
    }

    /// Lo más que puede medir una respuesta comprimida al descomprimirla, y cualquiera que se pida entera con [`Client::load`].
    #[must_use]
    pub fn max_body(mut self, bytes: u64) -> ClientBuilder {
        self.max_body = bytes;
        self
    }

    /// Lo más que puede medir un mensaje de WebSocket recibido.
    #[must_use]
    pub fn max_message(mut self, bytes: usize) -> ClientBuilder {
        self.max_message = bytes;
        self
    }

    /// Deja que un guion de una página `file:` lea otros archivos, como `--allow-file-access-from-files` en Chromium. Sirve para probar
    /// páginas; para navegar es peligroso: un archivo descargado podría leer los demás.
    #[must_use]
    pub fn files_read_files(mut self, is_allowed: bool) -> ClientBuilder {
        self.files_read_files = is_allowed;
        self
    }

    /// Crea el cliente.
    pub fn build(self) -> Client {
        let config = PoolConfig {
            connector: self.connector,
            tls: self.tls,
            connect_timeout: self.connect_timeout,
            keep_alive: self.keep_alive,
            max_per_host: self.max_per_host,
        };
        Client(Arc::new(Inner {
            identity: self.identity,
            pool: Pool::new(config),
            server: self.server,
            cookies: CookieJar::new(),
            cache: Mutex::new(Cache::new(self.cache_size)),
            hsts: Mutex::default(),
            preflights: Mutex::default(),
            blobs: BlobStore::default(),
            workers: Workers::default(),
            clock: self.clock,
            patience: self.patience,
            max_body: self.max_body,
            max_message: self.max_message,
            files_read_files: self.files_read_files,
        }))
    }
}
