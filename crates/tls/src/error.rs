use std::fmt;

use crate::x509::CertificateError;

/// Por qué ha fallado una conexión. El texto está pensado para enseñárselo a quien navega.
#[derive(Debug, Clone, PartialEq, Eq)]
#[non_exhaustive]
pub enum Error {
    /// El certificado no demuestra que se está hablando con quien se quería.
    Certificate(CertificateError),
    /// El servidor ha cortado, y este es el motivo que da.
    AlertReceived(Alert),
    /// El servidor ha hecho algo que la norma no permite, o alguien ha tocado los datos por el camino.
    Protocol {
        /// Lo que se le ha contestado.
        alert: Alert,
        /// Qué ha pasado.
        detail: &'static str,
    },
    /// Lo que contesta no es TLS: suele ser un servidor de HTTP sin cifrar en ese puerto.
    NotTls,
    /// La conexión se ha cortado sin la despedida de TLS: puede faltar el final de los datos.
    Truncated,
    /// Se ha intentado enviar antes de acabar el saludo o después de cerrar.
    NotConnected,
    /// El nombre del servidor no es un dominio ni una dirección IP.
    InvalidServerName,
    /// El sistema no da números al azar. Sin ellos no hay claves.
    RandomUnavailable,
}

impl Error {
    pub(crate) fn protocol(alert: Alert, detail: &'static str) -> Error {
        Error::Protocol { alert, detail }
    }

    /// La alerta con la que se avisa al servidor, si procede.
    pub(crate) fn alert(&self) -> Option<Alert> {
        match self {
            Error::Certificate(error) => Some(error.alert()),
            Error::Protocol { alert, .. } => Some(*alert),
            Error::RandomUnavailable => Some(Alert::INTERNAL_ERROR),
            // A quien ya ha cortado, o no habla TLS, no hay nada que decirle.
            Error::AlertReceived(_)
            | Error::NotTls
            | Error::Truncated
            | Error::NotConnected
            | Error::InvalidServerName => None,
        }
    }
}

impl fmt::Display for Error {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Error::Certificate(error) => error.fmt(f),
            Error::AlertReceived(alert) => write!(f, "el servidor ha cortado la conexión segura: {alert}"),
            Error::Protocol { detail, .. } => write!(f, "la conexión segura ha fallado: {detail}"),
            Error::NotTls => f.write_str("el servidor no contesta con una conexión segura (¿es una dirección http?)"),
            Error::Truncated => f.write_str("la conexión se ha cortado antes de terminar"),
            Error::NotConnected => f.write_str("la conexión segura no está abierta"),
            Error::InvalidServerName => f.write_str("el nombre del servidor no es válido"),
            Error::RandomUnavailable => f.write_str("el sistema no puede generar claves"),
        }
    }
}

impl std::error::Error for Error {
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        match self {
            Error::Certificate(error) => Some(error),
            _ => None,
        }
    }
}

impl From<CertificateError> for Error {
    fn from(error: CertificateError) -> Error {
        Error::Certificate(error)
    }
}

/// El código con el que una parte le dice a la otra por qué corta (RFC 8446, 6).
#[derive(Clone, Copy, PartialEq, Eq, Hash)]
pub struct Alert(pub u8);

macro_rules! alerts {
    ($($name:ident = $code:literal, $text:literal;)*) => {
        #[allow(missing_docs)]
        impl Alert {
            $(pub const $name: Alert = Alert($code);)*
        }

        impl fmt::Display for Alert {
            fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
                match self.0 {
                    $($code => f.write_str($text),)*
                    code => write!(f, "alerta {code}"),
                }
            }
        }

        impl fmt::Debug for Alert {
            fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
                match self.0 {
                    $($code => f.write_str(stringify!($name)),)*
                    code => write!(f, "Alert({code})"),
                }
            }
        }
    };
}

alerts! {
    CLOSE_NOTIFY = 0, "fin de la conexión";
    UNEXPECTED_MESSAGE = 10, "ha recibido un mensaje fuera de lugar";
    BAD_RECORD_MAC = 20, "ha recibido datos alterados";
    RECORD_OVERFLOW = 22, "ha recibido un registro demasiado grande";
    HANDSHAKE_FAILURE = 40, "no hay ningún cifrado que admitan las dos partes";
    BAD_CERTIFICATE = 42, "el certificado está mal";
    UNSUPPORTED_CERTIFICATE = 43, "el certificado es de un tipo que no admite";
    CERTIFICATE_REVOKED = 44, "el certificado está revocado";
    CERTIFICATE_EXPIRED = 45, "el certificado ha caducado";
    CERTIFICATE_UNKNOWN = 46, "no acepta el certificado";
    ILLEGAL_PARAMETER = 47, "ha recibido un valor no permitido";
    UNKNOWN_CA = 48, "no reconoce a quien emite el certificado";
    ACCESS_DENIED = 49, "acceso denegado";
    DECODE_ERROR = 50, "no entiende un mensaje";
    DECRYPT_ERROR = 51, "una firma o una comprobación no cuadra";
    PROTOCOL_VERSION = 70, "no admite TLS 1.2 ni 1.3";
    INSUFFICIENT_SECURITY = 71, "exige un cifrado más fuerte";
    INTERNAL_ERROR = 80, "error interno";
    INAPPROPRIATE_FALLBACK = 86, "la versión es peor de lo que podría ser";
    USER_CANCELED = 90, "cancelado";
    NO_RENEGOTIATION = 100, "no se puede volver a negociar";
    MISSING_EXTENSION = 109, "falta una extensión obligatoria";
    UNSUPPORTED_EXTENSION = 110, "ha recibido una extensión que no había pedido";
    UNRECOGNIZED_NAME = 112, "no conoce ese nombre de servidor";
    UNKNOWN_PSK_IDENTITY = 115, "no reconoce la sesión anterior";
    CERTIFICATE_REQUIRED = 116, "exige que el navegador presente un certificado";
    NO_APPLICATION_PROTOCOL = 120, "no admite el protocolo pedido";
}
