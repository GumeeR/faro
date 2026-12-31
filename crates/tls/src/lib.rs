//! Cliente TLS 1.3 y 1.2 con validación de certificados X.509, escrito desde cero.
//!
//! # Esto no está auditado
//!
//! Es una implementación **didáctica**: sirve para entender qué pasa entre pulsar una dirección `https://` y recibir la página. Está
//! probada contra OpenSSL en todas sus combinaciones, pero nadie independiente la ha revisado. No es para iniciar sesión en ningún sitio
//! ni para mandar nada que importe. Lo que [`faro_crypto`] puede y no puede prometer se aplica también aquí.
//!
//! Eso no la hace permisiva: un certificado que no cumple **se rechaza siempre**, no hay ninguna opción para saltárselo, y ningún dato llega a
//! quien la usa antes de haber comprobado el certificado, la firma del servidor y su `Finished`.
//!
//! # Uso
//!
//! [`Stream`] envuelve un `TcpStream` y se usa como un archivo. Debajo está [`Client`], una máquina de estados sin red: recibe bytes y
//! devuelve bytes. [`Config`] y [`RootStore`] se crean una vez y se comparten.
//!
//! ```
//! use faro_tls::{CertificateError, Error, ServerName, UnixTime};
//!
//! // Los errores se pueden enseñar tal cual.
//! let error = Error::from(CertificateError::Expired {
//!     name: "ejemplo.es".to_owned(),
//!     at: UnixTime(1_700_000_000),
//!     authority: false,
//! });
//! assert_eq!(error.to_string(), "el certificado del sitio caducó el 14 de noviembre de 2023, 22:13 UTC");
//! # assert!(ServerName::parse("ejemplo.es").is_ok());
//! ```
//!
//! # Qué hay
//!
//! - **TLS 1.3** (RFC 8446): los tres cifrados habituales; X25519, P-256, P-384 y el híbrido poscuántico X25519MLKEM768; repetición del
//!   saludo; reanudación con pases de un solo uso; cambio de claves.
//! - **TLS 1.2** (RFC 5246): solo ECDHE con AES-GCM o ChaCha20-Poly1305, y secreto maestro extendido si el servidor lo admite.
//! - **ALPN y SNI**, y detección de intentos de rebajar la versión.
//! - **Certificados** (RFC 5280 y 6125): cadena con intermedios desordenados o de sobra, firmas RSA, ECDSA y Ed25519, fechas, permisos
//!   para firmar, usos, restricciones de nombres, comodines y direcciones IP. Lo crítico que no se entiende invalida el certificado.
//!
//! # Qué no hay
//!
//! - **No se comprueba si un certificado ha sido revocado**, ni con listas ni con OCSP. Tampoco la transparencia de certificados.
//! - No se descargan los intermedios que falten: un servidor que no los mande da [`CertificateError::IncompleteChain`].
//! - Las raíces de macOS son las de `/etc/ssl/cert.pem`. No se consulta el Llavero, así que lo que alguien haya añadido o quitado allí no
//!   cuenta.
//! - Las políticas de certificación no se evalúan: si una autoridad las exige con una extensión crítica, se rechaza.
//! - Las restricciones de nombres se aplican a dominios, direcciones IP y nombres de directorio. Un certificado con correos o URI bajo una
//!   autoridad que los restrinja se rechaza sin más.
//! - Sin datos anticipados (0-RTT), certificados de cliente (se contesta que no hay), renegociación, reanudación en TLS 1.2, compresión de
//!   certificados ni ECH: el nombre del sitio viaja a la vista.
//! - Claves P-521 y RSA de menos de 2048 bits o más de 8192; certificados con la clave marcada como solo para RSA-PSS.
//! - Solo es cliente: no hay servidor.

mod client;
mod codec;
mod config;
mod der;
mod error;
mod hello;
mod kx;
mod pem;
mod record;
#[cfg(test)]
mod rfc8448;
mod schedule;
mod scheme;
mod session;
mod stream;
mod suite;
mod time;
mod x509;

pub use client::{Client, ConnectionInfo, Event};
pub use config::Config;
pub use error::{Alert, Error};
pub use kx::Group;
pub use session::SessionStore;
pub use stream::Stream;
pub use suite::{CipherSuite, Version};
pub use time::UnixTime;
pub use x509::{Certificate, CertificateError, DnsName, Name, RootStore, ServerName};
