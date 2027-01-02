//! Por qué ha fallado una petición, dicho para una persona.

use std::fmt;

/// Clase de fallo. Sirve para decidir qué hacer; lo que hay que enseñar es el texto del [`Error`].
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
#[non_exhaustive]
pub enum ErrorKind {
    /// La petición está mal construida: un método, una cabecera o una dirección imposibles.
    InvalidRequest,
    /// Faro no sabe abrir direcciones de este esquema.
    UnsupportedScheme,
    /// Una regla de seguridad lo impide: puerto reservado, contenido mixto, una página de internet que pide un archivo local…
    Blocked,
    /// No ha salido porque no lo ha dejado pasar el [`Gate`](crate::Gate).
    Filtered,
    /// CORS no permite que esta página lea la respuesta.
    Cors,
    /// No existe un servidor con ese nombre.
    Dns,
    /// El servidor no acepta la conexión.
    Connect,
    /// No se ha podido establecer un canal seguro.
    Tls,
    /// El servidor ha dejado de contestar.
    Timeout,
    /// La conexión se ha cortado antes de tiempo.
    Closed,
    /// La respuesta no cumple el protocolo.
    Protocol,
    /// La respuesta pasa de un límite.
    TooLarge,
    /// El cuerpo no se puede descomprimir.
    Decode,
    /// Las redirecciones no acaban, o llevan a donde no se puede ir.
    Redirect,
    /// No existe el archivo o el `blob:`.
    NotFound,
    /// El archivo existe, pero no se puede leer.
    File,
    /// Se pidió solo lo guardado en la caché y no está.
    NotCached,
    /// Quien hizo la petición la ha cancelado.
    Cancelled,
}

/// Fallo de una petición. Su `Display` es una frase que se puede enseñar tal cual.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Error {
    kind: ErrorKind,
    message: String,
    /// El servidor no llegó a procesar la petición, así que se puede repetir sin miedo, sea cual sea su método.
    unprocessed: bool,
}

/// Resultado de esta crate.
pub type Result<T, E = Error> = std::result::Result<T, E>;

impl Error {
    /// Un fallo con su explicación. Útil para quien implemente [`Connector`](crate::Connector) o [`TlsProvider`](crate::TlsProvider).
    pub fn new(kind: ErrorKind, message: impl Into<String>) -> Error {
        Error { kind, message: message.into(), unprocessed: false }
    }

    pub(crate) fn unprocessed(mut self) -> Error {
        self.unprocessed = true;
        self
    }

    pub(crate) fn is_unprocessed(&self) -> bool {
        self.unprocessed
    }

    pub(crate) fn protocol(message: impl Into<String>) -> Error {
        Error::new(ErrorKind::Protocol, message)
    }

    pub(crate) fn cancelled() -> Error {
        Error::new(ErrorKind::Cancelled, "la petición se ha cancelado")
    }

    pub(crate) fn filtered() -> Error {
        Error::new(ErrorKind::Filtered, "el bloqueador de anuncios no ha dejado que salga")
    }

    pub(crate) fn closed() -> Error {
        Error::new(ErrorKind::Closed, "el servidor ha cerrado la conexión antes de terminar")
    }

    /// Clase de fallo.
    pub fn kind(&self) -> ErrorKind {
        self.kind
    }
}

impl fmt::Display for Error {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.message)
    }
}

impl std::error::Error for Error {}
