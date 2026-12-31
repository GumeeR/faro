//! URL según el [estándar de WHATWG](https://url.spec.whatwg.org/), el que siguen los navegadores.
//!
//! No es lo mismo que la RFC 3986: aquí casi cualquier cosa que alguien pueda escribir en un `href` tiene un significado
//! exacto. Se quitan los tabuladores, `\` vale por `/`, `http:/a` es `http://a/` y `http://0x7f.1` es `http://127.0.0.1/`.
//!
//! ```
//! use faro_url::Url;
//!
//! let base = Url::parse("https://es.wikipedia.org/wiki/Faro?uso=1#Historia")?;
//! assert_eq!(base.join("../w/index.php")?.href(), "https://es.wikipedia.org/w/index.php");
//! assert_eq!(base.join("//EJEMPLO.com:443/ñ")?.href(), "https://ejemplo.com/%C3%B1");
//! assert_eq!(Url::parse("https://ñandú.es/")?.host_str(), "xn--and-6ma2c.es");
//! # Ok::<(), faro_url::ParseError>(())
//! ```

mod display;
pub mod form;
mod host;
mod parser;
pub mod percent;
mod punycode;

use std::fmt;
use std::str::FromStr;
use std::sync::atomic::{AtomicU64, Ordering};

pub use display::domain_to_unicode;
pub use host::Host;
pub use parser::ParseError;

/// Dirección analizada y normalizada.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct Url {
    scheme: String,
    username: String,
    password: String,
    host: Option<Host>,
    port: Option<u16>,
    path: Path,
    query: Option<String>,
    fragment: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
enum Path {
    /// El de `mailto:ana@ejemplo.es` o `data:,hola`: no se divide ni admite direcciones relativas.
    Opaque(String),
    /// Los trozos entre barras.
    Segments(Vec<String>),
}

/// Puerto por defecto de los esquemas especiales: los que siempre tienen servidor y en los que `\` equivale a `/`.
fn default_port(scheme: &str) -> Option<u16> {
    match scheme {
        "http" | "ws" => Some(80),
        "https" | "wss" => Some(443),
        "ftp" => Some(21),
        _ => None,
    }
}

fn is_special(scheme: &str) -> bool {
    scheme == "file" || default_port(scheme).is_some()
}

impl Url {
    /// Analiza una dirección absoluta.
    ///
    /// # Errors
    ///
    /// Si no tiene esquema o si el servidor o el puerto son imposibles.
    pub fn parse(input: &str) -> Result<Url, ParseError> {
        parser::parse(input, None)
    }

    /// Analiza una dirección que puede ser relativa a esta.
    ///
    /// # Errors
    ///
    /// Como [`parse`](Self::parse), y además si es relativa y esta no admite relativas (`data:`, `mailto:`).
    pub fn join(&self, input: &str) -> Result<Url, ParseError> {
        parser::parse(input, Some(self))
    }

    /// La dirección entera.
    pub fn href(&self) -> String {
        self.to_string()
    }

    /// Esquema en minúsculas, sin los dos puntos.
    pub fn scheme(&self) -> &str {
        &self.scheme
    }

    /// Usuario, con sus escapes.
    pub fn username(&self) -> &str {
        &self.username
    }

    /// Contraseña, con sus escapes.
    pub fn password(&self) -> &str {
        &self.password
    }

    /// Servidor.
    pub fn host(&self) -> Option<&Host> {
        self.host.as_ref()
    }

    /// Servidor como texto, sin el puerto. Vacío si no tiene.
    pub fn host_str(&self) -> String {
        self.host.as_ref().map(Host::to_string).unwrap_or_default()
    }

    /// Puerto escrito, si no es el de su esquema.
    pub fn port(&self) -> Option<u16> {
        self.port
    }

    /// Puerto al que hay que conectarse.
    pub fn port_or_default(&self) -> Option<u16> {
        self.port.or_else(|| default_port(&self.scheme))
    }

    /// Ruta, con su barra inicial si es jerárquica.
    pub fn path(&self) -> String {
        match &self.path {
            Path::Opaque(path) => path.clone(),
            Path::Segments(segments) => segments.iter().flat_map(|s| ["/", s]).collect(),
        }
    }

    /// Trozos de la ruta entre barras. Vacío si la ruta es opaca.
    pub fn path_segments(&self) -> &[String] {
        match &self.path {
            Path::Opaque(_) => &[],
            Path::Segments(segments) => segments,
        }
    }

    /// Verdadero en `mailto:` o `data:`, que no admiten direcciones relativas.
    pub fn has_opaque_path(&self) -> bool {
        matches!(self.path, Path::Opaque(_))
    }

    /// Consulta, sin el `?`.
    pub fn query(&self) -> Option<&str> {
        self.query.as_deref()
    }

    /// Fragmento, sin el `#`.
    pub fn fragment(&self) -> Option<&str> {
        self.fragment.as_deref()
    }

    /// Lo que se manda al servidor: ruta y consulta.
    pub fn request_target(&self) -> String {
        let mut target = self.path();
        if let Some(query) = &self.query {
            target.push('?');
            target.push_str(query);
        }
        target
    }

    /// La misma dirección sin fragmento, que es la que identifica el recurso.
    pub fn without_fragment(&self) -> Url {
        Url { fragment: None, ..self.clone() }
    }

    /// Verdadero si solo se diferencian en el fragmento: ir de una a otra es desplazarse, no cargar.
    pub fn eq_ignoring_fragment(&self, other: &Url) -> bool {
        self.scheme == other.scheme
            && self.host == other.host
            && self.port == other.port
            && self.path == other.path
            && self.query == other.query
            && self.username == other.username
            && self.password == other.password
    }

    /// Origen: lo que decide qué puede leer una página de otra.
    pub fn origin(&self) -> Origin {
        match (self.scheme.as_str(), &self.host) {
            ("http" | "https" | "ws" | "wss" | "ftp", Some(host)) => {
                Origin::Tuple(self.scheme.clone(), host.clone(), self.port_or_default().unwrap_or(0))
            }
            ("blob", _) => match Url::parse(&self.path()) {
                Ok(inner) if matches!(inner.scheme.as_str(), "http" | "https") => inner.origin(),
                _ => Origin::opaque(),
            },
            _ => Origin::opaque(),
        }
    }

    /// Ruta del sistema de archivos de una dirección `file:` local, con los escapes deshechos.
    pub fn to_file_path(&self) -> Option<String> {
        let local = matches!(&self.host, None | Some(Host::Empty));
        (self.scheme == "file" && local)
            .then(|| String::from_utf8(percent::decode(self.path().as_bytes())).ok())
            .flatten()
            .filter(|path| !path.contains('\0'))
    }

    /// Dirección `file:` de una ruta absoluta.
    pub fn from_file_path(path: &str) -> Option<Url> {
        let encoded = percent::encode(path, |c| percent::is_path(c) || matches!(c, '%' | '\\'));
        path.starts_with('/').then(|| Url::parse(&format!("file://{encoded}")).ok()).flatten()
    }

    fn cannot_have_credentials_or_port(&self) -> bool {
        matches!(&self.host, None | Some(Host::Empty)) || self.scheme == "file"
    }

    /// Cambia el esquema, como `url.protocol = …`. No hace nada si el cambio no es válido.
    pub fn set_protocol(&mut self, value: &str) {
        parser::set_scheme(self, value);
    }

    /// Cambia el usuario.
    pub fn set_username(&mut self, value: &str) {
        if !self.cannot_have_credentials_or_port() {
            self.username = percent::encode(value, percent::is_userinfo);
        }
    }

    /// Cambia la contraseña.
    pub fn set_password(&mut self, value: &str) {
        if !self.cannot_have_credentials_or_port() {
            self.password = percent::encode(value, percent::is_userinfo);
        }
    }

    /// Cambia el servidor y, si lo trae, el puerto.
    pub fn set_host(&mut self, value: &str) {
        parser::set_host(self, value, true);
    }

    /// Cambia el servidor pero no el puerto.
    pub fn set_hostname(&mut self, value: &str) {
        parser::set_host(self, value, false);
    }

    /// Cambia el puerto; vacío lo quita.
    pub fn set_port(&mut self, value: &str) {
        parser::set_port(self, value);
    }

    /// Cambia la ruta.
    pub fn set_pathname(&mut self, value: &str) {
        parser::set_path(self, value);
    }

    /// Cambia la consulta, con o sin `?`; vacía la quita.
    pub fn set_search(&mut self, value: &str) {
        parser::set_query(self, value);
    }

    /// Cambia el fragmento, con o sin `#`; vacío lo quita.
    pub fn set_hash(&mut self, value: &str) {
        parser::set_fragment(self, value);
    }
}

impl fmt::Display for Url {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}:", self.scheme)?;
        if let Some(host) = &self.host {
            f.write_str("//")?;
            if !self.username.is_empty() || !self.password.is_empty() {
                f.write_str(&self.username)?;
                if !self.password.is_empty() {
                    write!(f, ":{}", self.password)?;
                }
                f.write_str("@")?;
            }
            write!(f, "{host}")?;
            if let Some(port) = self.port {
                write!(f, ":{port}")?;
            }
        } else if self.path_segments().len() > 1 && self.path_segments()[0].is_empty() {
            // Sin esto, `web+a:/.//b` se leería de vuelta con `b` como servidor.
            f.write_str("/.")?;
        }
        f.write_str(&self.path())?;
        if let Some(query) = &self.query {
            write!(f, "?{query}")?;
        }
        if let Some(fragment) = &self.fragment {
            write!(f, "#{fragment}")?;
        }
        Ok(())
    }
}

impl FromStr for Url {
    type Err = ParseError;
    fn from_str(s: &str) -> Result<Url, ParseError> {
        Url::parse(s)
    }
}

/// Origen de un documento.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub enum Origin {
    /// Único: solo es igual a sus propias copias. Lo tienen `data:`, `file:` y los marcos aislados.
    Opaque(u64),
    /// Esquema, servidor y puerto.
    Tuple(String, Host, u16),
}

impl Origin {
    /// Un origen distinto de todos los demás.
    pub fn opaque() -> Origin {
        static NEXT: AtomicU64 = AtomicU64::new(0);
        Origin::Opaque(NEXT.fetch_add(1, Ordering::Relaxed))
    }
}

impl fmt::Display for Origin {
    /// Como lo enseña JavaScript: los opacos son `null`.
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Origin::Opaque(_) => f.write_str("null"),
            Origin::Tuple(scheme, host, port) if default_port(scheme) == Some(*port) => write!(f, "{scheme}://{host}"),
            Origin::Tuple(scheme, host, port) => write!(f, "{scheme}://{host}:{port}"),
        }
    }
}
