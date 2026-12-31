use std::fmt;

/// Por qué no se puede decodificar una imagen.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Error {
    /// El contenido no es de ningún formato conocido.
    UnknownFormat,
    /// Los datos se acaban antes de que se pueda decodificar nada.
    Truncated,
    /// La imagen, o la suma de los fotogramas de una animación, tiene más píxeles de los permitidos.
    TooLarge {
        /// Ancho que declara el archivo.
        width: u32,
        /// Alto que declara el archivo.
        height: u32,
    },
    /// El archivo incumple su formato.
    Invalid(&'static str),
    /// El archivo es correcto, pero usa una variante que no se admite.
    Unsupported(&'static str),
}

impl fmt::Display for Error {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Error::UnknownFormat => f.write_str("no es un formato de imagen conocido"),
            Error::Truncated => f.write_str("la imagen está incompleta y no se puede enseñar nada de ella"),
            Error::TooLarge { width, height } => write!(f, "imagen demasiado grande: {width}×{height}"),
            Error::Invalid(what) => write!(f, "imagen no válida: {what}"),
            Error::Unsupported(what) => write!(f, "imagen no admitida: {what}"),
        }
    }
}

impl std::error::Error for Error {}
