//! Los errores que ve quien llama. Todos acaban siendo un `RangeError` o un `TypeError` de JavaScript.

use std::fmt;

/// Una opción o un valor que la norma rechaza. El texto es el que daría V8.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Error {
    kind: ErrorKind,
    message: String,
}

/// Con qué clase de excepción lo cuenta JavaScript.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ErrorKind {
    /// `RangeError`.
    Range,
    /// `TypeError`.
    Type,
}

impl Error {
    pub(crate) fn range(message: impl Into<String>) -> Error {
        Error { kind: ErrorKind::Range, message: message.into() }
    }

    pub(crate) fn type_error(message: impl Into<String>) -> Error {
        Error { kind: ErrorKind::Type, message: message.into() }
    }

    /// Qué excepción de JavaScript le corresponde.
    pub fn kind(&self) -> ErrorKind {
        self.kind
    }

    /// El mensaje, sin el nombre de la excepción.
    pub fn message(&self) -> &str {
        &self.message
    }
}

impl fmt::Display for Error {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.message)
    }
}

impl std::error::Error for Error {}
