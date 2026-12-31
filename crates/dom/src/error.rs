//! Errores con el nombre del `DOMException` que lanzaría un navegador.

use std::borrow::Cow;
use std::fmt;

/// Clase de error: la propiedad `name` del `DOMException`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum ErrorKind {
    /// Lo que se pide dejaría un árbol imposible.
    HierarchyRequest,
    /// El nodo de referencia no está donde debería.
    NotFound,
    /// Un nombre o un dato lleva un carácter prohibido.
    InvalidCharacter,
    /// El prefijo no corresponde al espacio de nombres.
    Namespace,
    /// Ese nodo no admite la operación.
    NotSupported,
    /// Una posición cae fuera del texto.
    IndexSize,
}

impl ErrorKind {
    /// Tal como lo ve JavaScript: `"HierarchyRequestError"`.
    pub fn name(self) -> &'static str {
        match self {
            ErrorKind::HierarchyRequest => "HierarchyRequestError",
            ErrorKind::NotFound => "NotFoundError",
            ErrorKind::InvalidCharacter => "InvalidCharacterError",
            ErrorKind::Namespace => "NamespaceError",
            ErrorKind::NotSupported => "NotSupportedError",
            ErrorKind::IndexSize => "IndexSizeError",
        }
    }
}

/// Por qué se ha rechazado una operación. El documento queda como estaba.
///
/// El mensaje está en inglés y con el texto de Chromium, sin el principio (`Failed to execute 'appendChild' on 'Node': `), que
/// solo conoce quien ha recibido la llamada de JavaScript.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DomError {
    /// Qué clase de error es.
    pub kind: ErrorKind,
    /// Explicación para `DOMException.message`.
    pub message: Cow<'static, str>,
}

impl DomError {
    pub(crate) fn new(kind: ErrorKind, message: impl Into<Cow<'static, str>>) -> DomError {
        DomError { kind, message: message.into() }
    }

    pub(crate) fn hierarchy(message: impl Into<Cow<'static, str>>) -> DomError {
        DomError::new(ErrorKind::HierarchyRequest, message)
    }

    pub(crate) fn not_found(message: &'static str) -> DomError {
        DomError::new(ErrorKind::NotFound, message)
    }

    pub(crate) fn invalid_character(message: impl Into<Cow<'static, str>>) -> DomError {
        DomError::new(ErrorKind::InvalidCharacter, message)
    }

    pub(crate) fn namespace(message: String) -> DomError {
        DomError::new(ErrorKind::Namespace, message)
    }

    pub(crate) fn not_supported(message: &'static str) -> DomError {
        DomError::new(ErrorKind::NotSupported, message)
    }

    pub(crate) fn index_size(offset: usize, length: usize) -> DomError {
        DomError::new(
            ErrorKind::IndexSize,
            format!("The offset {offset} is greater than the node's length ({length})."),
        )
    }

    /// El nodo ya no existe: su hueco se liberó.
    pub(crate) fn stale() -> DomError {
        DomError::not_found("The node no longer exists.")
    }
}

impl fmt::Display for DomError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}: {}", self.kind.name(), self.message)
    }
}

impl std::error::Error for DomError {}
