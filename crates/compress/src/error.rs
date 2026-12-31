use std::fmt;

/// Por qué no se puede descomprimir un flujo.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Error {
    /// Los datos se acaban antes que el flujo. Lo que se descomprimió hasta ahí es correcto.
    Truncated,
    /// La salida pasa del máximo que puso quien llama.
    TooLarge {
        /// Ese máximo, en bytes.
        limit: u64,
    },
    /// La cabecera no es del formato pedido, o usa algo que no se admite.
    Header(&'static str),
    /// Un bloque comprimido incumple la norma.
    Data(&'static str),
    /// Hay algo más detrás del final del flujo. Solo lo mira [`Decoder::single`](crate::Decoder::single).
    Trailing,
    /// Los datos se descomprimieron enteros, pero no son los que había al comprimir.
    Checksum {
        /// La suma que guarda el flujo.
        stored: u32,
        /// La de lo que se ha descomprimido.
        computed: u32,
    },
}

impl fmt::Display for Error {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Error::Truncated => f.write_str("los datos comprimidos están incompletos"),
            Error::TooLarge { limit } => write!(f, "la salida pasa del límite de {limit} bytes"),
            Error::Header(what) => write!(f, "cabecera no válida: {what}"),
            Error::Data(what) => write!(f, "datos comprimidos no válidos: {what}"),
            Error::Trailing => f.write_str("hay datos detrás del final"),
            Error::Checksum { stored, computed } => {
                write!(f, "la suma de comprobación no coincide: guardada {stored:08x}, calculada {computed:08x}")
            }
        }
    }
}

impl std::error::Error for Error {}
