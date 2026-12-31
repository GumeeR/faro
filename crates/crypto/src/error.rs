use std::fmt;

/// Por qué ha fallado una operación.
///
/// A propósito, no distingue motivos dentro de una misma operación: decirle a un atacante si lo que falló fue el relleno, la longitud
/// o la etiqueta es justo lo que ha permitido romper protocolos enteros.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CryptoError {
    /// La firma no corresponde al mensaje y a la clave.
    BadSignature,
    /// La etiqueta de autenticación no cuadra: el mensaje está alterado o la clave es otra.
    BadTag,
    /// La clave no es válida: longitud incorrecta, punto fuera de la curva, módulo par…
    BadKey,
    /// Se pide más material del que la función puede derivar.
    OutputTooLong,
}

impl fmt::Display for CryptoError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            CryptoError::BadSignature => "la firma no es válida",
            CryptoError::BadTag => "los datos cifrados están alterados",
            CryptoError::BadKey => "la clave no es válida",
            CryptoError::OutputTooLong => "se pide más material de clave del que se puede derivar",
        })
    }
}

impl std::error::Error for CryptoError {}
