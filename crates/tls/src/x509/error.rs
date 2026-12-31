use std::fmt;

use crate::error::Alert;
use crate::time::UnixTime;

/// Por qué un certificado no vale. Los textos se enseñan a quien navega.
#[derive(Debug, Clone, PartialEq, Eq)]
#[non_exhaustive]
pub enum CertificateError {
    /// No se puede leer.
    Malformed,
    /// Ha caducado.
    Expired {
        /// De quién es.
        name: String,
        /// Cuándo dejó de valer.
        at: UnixTime,
        /// Si no es el del servidor, sino el de una autoridad de la cadena.
        authority: bool,
    },
    /// Aún no ha entrado en vigor. Muchas veces, lo que está mal es el reloj.
    NotYetValid {
        /// De quién es.
        name: String,
        /// Desde cuándo valdrá.
        from: UnixTime,
        /// Si no es el del servidor, sino el de una autoridad de la cadena.
        authority: bool,
    },
    /// Es de otro sitio.
    WrongName {
        /// Con quién se quería hablar.
        expected: String,
        /// Para quién vale.
        valid_for: Vec<String>,
    },
    /// Se ha firmado a sí mismo y nadie responde por él.
    SelfSigned,
    /// La cadena acaba en una autoridad que no está entre las de confianza.
    UnknownRoot {
        /// Su nombre.
        name: String,
    },
    /// Falta el certificado de quien firma. Casi siempre es un servidor mal configurado.
    IncompleteChain {
        /// Quién falta.
        issuer: String,
    },
    /// La firma no corresponde: el certificado está alterado o es falso.
    BadSignature {
        /// De quién es el certificado.
        name: String,
    },
    /// Está firmado con SHA-1 o MD5, que ya se saben falsificar.
    ObsoleteSignature {
        /// De quién es el certificado.
        name: String,
    },
    /// Está firmado con un algoritmo que Faro no conoce.
    UnsupportedSignature {
        /// Su identificador.
        algorithm: String,
    },
    /// La clave RSA es demasiado corta.
    WeakKey {
        /// Los bits que tiene.
        bits: usize,
    },
    /// La clave es de un tipo que Faro no conoce.
    UnsupportedKey {
        /// Su identificador.
        algorithm: String,
    },
    /// Lo firma un certificado que no tiene permiso para firmar otros.
    NotAnAuthority {
        /// De quién es ese certificado.
        name: String,
    },
    /// Hay más autoridades intermedias de las permitidas.
    ChainTooLong,
    /// Es para otra cosa: firmar correos, programas…
    NotForServers {
        /// De quién es.
        name: String,
    },
    /// Quien lo firma no puede emitir certificados para ese nombre.
    NameNotAllowed {
        /// La autoridad.
        authority: String,
    },
    /// Lleva una condición obligatoria que Faro no entiende.
    UnknownCriticalExtension {
        /// Su identificador.
        oid: String,
    },
    /// La cadena es tan enrevesada que no se sigue intentando.
    TooComplex,
}

impl CertificateError {
    pub(crate) fn alert(&self) -> Alert {
        match self {
            CertificateError::Expired { .. } | CertificateError::NotYetValid { .. } => Alert::CERTIFICATE_EXPIRED,
            CertificateError::SelfSigned
            | CertificateError::UnknownRoot { .. }
            | CertificateError::IncompleteChain { .. } => Alert::UNKNOWN_CA,
            CertificateError::UnsupportedKey { .. }
            | CertificateError::UnsupportedSignature { .. }
            | CertificateError::UnknownCriticalExtension { .. } => Alert::UNSUPPORTED_CERTIFICATE,
            CertificateError::TooComplex => Alert::CERTIFICATE_UNKNOWN,
            _ => Alert::BAD_CERTIFICATE,
        }
    }
}

impl fmt::Display for CertificateError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let whose = |name: &str, authority: bool| match authority {
            true => format!("el certificado de la autoridad «{name}»"),
            false => "el certificado del sitio".to_owned(),
        };
        match self {
            CertificateError::Malformed => f.write_str("el certificado del sitio no se puede leer"),
            CertificateError::Expired { name, at, authority } => {
                write!(f, "{} caducó el {at}", whose(name, *authority))
            }
            CertificateError::NotYetValid { name, from, authority } => {
                let whose = whose(name, *authority);
                write!(f, "{whose} no vale hasta el {from}; comprueba que el reloj del equipo está en hora")
            }
            CertificateError::WrongName { expected, valid_for } => {
                write!(f, "el certificado no es de «{expected}»")?;
                match &valid_for[..] {
                    [] => f.write_str(": no dice para qué sitio es"),
                    [only] => write!(f, ", sino de «{only}»"),
                    [first, rest @ ..] if rest.len() > 3 => {
                        write!(f, ", sino de «{first}» y otros {} nombres", rest.len())
                    }
                    [rest @ .., last] => write!(f, ", sino de «{}» y «{last}»", rest.join("», «")),
                }
            }
            CertificateError::SelfSigned => {
                f.write_str("el certificado lo ha firmado el propio sitio y nadie responde de que sea auténtico")
            }
            CertificateError::UnknownRoot { name } => {
                write!(f, "el certificado depende de «{name}», que no está entre las autoridades de confianza")
            }
            CertificateError::IncompleteChain { issuer } => {
                write!(f, "el sitio no presenta el certificado de «{issuer}», que es quien responde por él")
            }
            CertificateError::BadSignature { name } => {
                write!(f, "la firma del certificado de «{name}» es falsa o está alterada")
            }
            CertificateError::ObsoleteSignature { name } => {
                write!(f, "el certificado de «{name}» está firmado con un método antiguo que se puede falsificar")
            }
            CertificateError::UnsupportedSignature { algorithm } => {
                write!(f, "el certificado está firmado con un método que Faro no conoce ({algorithm})")
            }
            CertificateError::WeakKey { bits } => {
                write!(f, "la clave del certificado es demasiado débil ({bits} bits)")
            }
            CertificateError::UnsupportedKey { algorithm } => {
                write!(f, "el certificado usa un tipo de clave que Faro no conoce ({algorithm})")
            }
            CertificateError::NotAnAuthority { name } => {
                write!(f, "el certificado lo firma «{name}», que no tiene permiso para emitir certificados")
            }
            CertificateError::ChainTooLong => {
                f.write_str("hay más intermediarios de los permitidos entre el certificado y su autoridad")
            }
            CertificateError::NotForServers { name } => {
                write!(f, "el certificado de «{name}» no sirve para identificar sitios web")
            }
            CertificateError::NameNotAllowed { authority } => {
                write!(f, "«{authority}» no tiene permiso para emitir certificados de este sitio")
            }
            CertificateError::UnknownCriticalExtension { oid } => {
                write!(f, "el certificado tiene una condición obligatoria que Faro no entiende ({oid})")
            }
            CertificateError::TooComplex => f.write_str("la cadena de certificados es demasiado complicada"),
        }
    }
}

impl std::error::Error for CertificateError {}
