use std::fmt;

/// Por qué no se puede leer un archivo.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Error {
    /// No es MP4 ni WebM.
    Unknown,
    /// Está roto, y en qué parte.
    Broken(&'static str),
    /// Está cifrado.
    Encrypted,
    /// Pide más de lo que se admite.
    TooLarge,
}

impl fmt::Display for Error {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Error::Unknown => f.write_str("no es un vídeo ni un audio que se conozca"),
            Error::Broken(what) => write!(f, "el archivo está roto: {what}"),
            Error::Encrypted => f.write_str("el contenido está cifrado"),
            Error::TooLarge => f.write_str("el archivo pide demasiada memoria"),
        }
    }
}

impl std::error::Error for Error {}
