//! La red de Faro: de una petición a una respuesta, con todo lo que un navegador hace por el camino.
//!
//! ```no_run
//! use faro_http::{Client, Destination, Event, Initiator, Request};
//! use faro_url::Url;
//!
//! let client = Client::new();
//! // Lo más corto: pedir y esperar.
//! let address = Url::parse("https://ejemplo.es/")?;
//! let page = client.load(Request::navigate(address))?;
//! println!("{} {}", page.head.status, page.text());
//!
//! // Lo que hace una pestaña: pedir, seguir a lo suyo e ir recogiendo.
//! let here = Initiator::page(&page.head.url);
//! let style = Request::subresource(page.head.url.join("faro.css")?, Destination::Style, &here);
//! for event in client.fetch(style) {
//!     match event {
//!         Event::Response(head) => println!("{}", head.status),
//!         Event::Data(chunk) => println!("{} bytes", chunk.len()),
//!         Event::End => println!("ya está"),
//!         Event::Failed(error) => println!("no se ha podido: {error}"),
//!     }
//! }
//! # Ok::<(), Box<dyn std::error::Error>>(())
//! ```
//!
//! # Las piezas
//!
//! - [`Client`] se comparte entre hilos. [`fetch`](Client::fetch) devuelve un iterador cancelable de sucesos; [`start`](Client::start) los
//!   lleva a una función, que es lo cómodo para juntar muchas peticiones en un canal; [`load`](Client::load) espera a tenerlo todo.
//! - [`Request`] dice qué se pide y **quién** lo pide ([`Initiator`]), para qué ([`Destination`]) y con qué permisos ([`Mode`],
//!   [`Credentials`]). De ahí salen las cookies, `Referer`, `Sec-Fetch-*`, la prioridad y lo que se bloquea. Hay que rellenarlo bien: sin
//!   `initiator`, la petición es de la persona y puede hasta leer archivos.
//! - [`ResponseHead::visible_to_script`] es lo que puede ver un guion. Los sucesos lo traen todo, porque el navegador sí lo necesita: quien
//!   haga `fetch()` tiene que mirar [`Visibility`] y no enseñar el cuerpo de una respuesta opaca.
//! - [`CookieJar`] tiene lo que necesita `document.cookie`, [`BlobStore`] las direcciones `blob:` y [`WebSocket`] lo suyo.
//! - [`cors`] son reglas puras, sin red.
//! - [`Gate`] decide qué no llega a salir. Sin ninguno, sale todo.
//!
//! Por dentro, HTTP/1.1, HTTP/2 y WebSocket son máquinas de estados que reciben y devuelven bytes, sin sockets ni relojes. `net` les pone
//! dos hilos por conexión, y `client` ordena el recorrido: seguridad, permisos, caché, red y redirecciones.
//!
//! # Probar sin red
//!
//! [`ClientBuilder::server`] cambia la red entera por una función que recibe la petición y devuelve la respuesta; cookies, caché,
//! redirecciones y CORS siguen funcionando igual, y con [`ClientBuilder::clock`] se controla el tiempo. Para probar los bytes,
//! [`ClientBuilder::connector`] y [`ClientBuilder::tls`] ponen otra cosa debajo.
//!
//! # Límites
//!
//! Nada crece sin tope por culpa de un servidor: cabeceras, trozos, flujos, tramas de control, cookies, caché y mensajes tienen un máximo, y
//! si nadie recoge los datos se deja de leer. Lo comprimido se corta a los 256 MB ([`ClientBuilder::max_body`]), igual que lo que se pide con
//! `load`. Sin comprimir y a trozos no hay límite: se puede bajar un archivo de cualquier tamaño.
//!
//! # Lo que no hace
//!
//! - **HTTP/3**, servidores intermedios (proxy) ni autenticación: con un 401 se entrega la respuesta tal cual. Un usuario y una contraseña
//!   escritos en la dirección sí se mandan.
//! - **Guardar nada en disco**: cookies, caché y HSTS se pierden al cerrar. Tampoco hay lista previa de HSTS.
//! - `zstd` (no se anuncia), compresión de mensajes en WebSocket, ni WebSocket sobre HTTP/2.
//! - Subir un cuerpo a trozos ni contar cuánto ha subido: el cuerpo se da entero.
//! - Contar las respuestas 1xx, incluidas las pistas del 103: se leen y se tiran. Los remolques, igual.
//! - Cortar trozos de lo que hay en la caché, en `file:` o en `blob:` para atender un `Range`: a la red se le pide tal cual, y en lo local se
//!   ignora. Un `HEAD` siempre va a la red. No hay `stale-while-revalidate`.
//! - Cookies con `Partitioned`: se guardan como si no lo dijera.
//! - Lo que depende de qué se hace con la respuesta (CSP, `integrity`, `nosniff`, adivinar el tipo) es de quien la usa. Tampoco se cortan las
//!   respuestas opacas sospechosas (ORB).
//! - Un cuerpo sin longitud que se acaba porque se cierra la conexión se da por completo aunque TLS no se haya despedido, como en los demás
//!   navegadores: hay demasiados servidores que no lo hacen.
//! - La lista de sufijos públicos es la que lleva dentro; no se actualiza sola.

mod cache;
mod cancel;
mod client;
mod cookie;
pub mod date;
mod decode;
mod error;
mod fetch;
mod gate;
mod h1;
mod h2;
mod headers;
mod mime;
mod net;
mod queue;
mod random;
mod request;
mod response;
mod scheme;
mod syntax;
mod websocket;
mod workers;

pub use cancel::Canceller;
pub use client::{Client, ClientBuilder, Fetch, Served, Sighting, SocketEvent, SocketRequest, WebSocket};
pub use cookie::{Cookie, CookieJar, SameSite, public_suffix, registrable_domain};
pub use error::{Error, ErrorKind, Result};
pub use fetch::cors;
pub use fetch::name::user_agent;
pub use fetch::referrer::ReferrerPolicy;
pub use fetch::site::{is_same_site, is_trustworthy};
pub use gate::{Gate, Tally, Verdict};
pub use headers::Headers;
pub use mime::Mime;
pub use net::{Connector, Duplex, Tls, TlsProvider, TlsSession};
pub use request::{CacheMode, Credentials, Destination, Initiator, Mode, Priority, RedirectMode, Referrer, Request};
pub use response::{Event, Response, ResponseHead, Source, Visibility};
pub use scheme::BlobStore;
pub use websocket::Message;
