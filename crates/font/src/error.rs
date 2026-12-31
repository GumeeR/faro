//! Por qué no se ha podido abrir una fuente.

use std::fmt;

use crate::Tag;

/// Motivo por el que un archivo no sirve como fuente.
///
/// Solo falla lo que impide usar la fuente entera. Una tabla secundaria estropeada se ignora, como hacen los
/// navegadores: una fuente con el `kern` roto se ve sin kerning, pero se ve.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Error {
    /// No se ha podido leer el archivo.
    Io(std::io::ErrorKind),
    /// Los primeros bytes no son los de ninguna fuente conocida.
    NotAFont,
    /// Es una fuente, pero en un formato que esta versión no lee.
    Unsupported(&'static str),
    /// Es un WOFF o un WOFF2 que no se puede desenvolver, y por qué.
    Packed(&'static str),
    /// Falta una tabla sin la que no se puede hacer nada.
    MissingTable(Tag),
    /// Una tabla imprescindible está cortada o se contradice.
    BadTable(Tag),
    /// La colección no tiene tantas fuentes.
    NoSuchFace(u32),
}

impl fmt::Display for Error {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Error::Io(kind) => write!(f, "no se puede leer el archivo: {kind}"),
            Error::NotAFont => f.write_str("no es un archivo de fuentes"),
            Error::Unsupported(what) => write!(f, "formato de fuente no admitido: {what}"),
            Error::Packed(why) => write!(f, "no se puede descomprimir la fuente: {why}"),
            Error::MissingTable(tag) => write!(f, "a la fuente le falta la tabla `{tag}`"),
            Error::BadTable(tag) => write!(f, "la tabla `{tag}` está estropeada"),
            Error::NoSuchFace(index) => write!(f, "la colección no tiene la fuente número {index}"),
        }
    }
}

impl std::error::Error for Error {}

impl From<std::io::Error> for Error {
    fn from(e: std::io::Error) -> Error {
        Error::Io(e.kind())
    }
}
