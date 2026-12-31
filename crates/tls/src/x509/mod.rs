//! Certificados X.509: leerlos y decidir si demuestran que se habla con quien se quería.

mod constraints;
mod error;
mod extensions;
mod name;
mod roots;
mod server_name;
mod signature;
#[cfg(test)]
mod tests;
mod verify;

use std::fmt;
use std::net::IpAddr;
use std::ops::Range;

pub use error::CertificateError;
pub use name::Name;
pub use roots::RootStore;
pub use server_name::{DnsName, ServerName};
pub(crate) use signature::{PublicKey, SignatureAlgorithm};
pub(crate) use verify::verify_server;

use crate::der::{BadDer, Reader, tag};
use crate::time::UnixTime;
use extensions::{Extensions, GeneralName};

/// Un certificado leído. Que se haya podido leer no quiere decir que valga: eso lo decide la conexión.
#[derive(Clone)]
pub struct Certificate {
    der: Vec<u8>,
    /// Lo que cubre la firma, dentro de `der`.
    signed: Range<usize>,
    serial: Vec<u8>,
    issuer: Name,
    subject: Name,
    not_before: UnixTime,
    not_after: UnixTime,
    public_key: PublicKey,
    /// La clave tal como viene, para saber si dos certificados tienen la misma.
    key_info: Vec<u8>,
    alternative_names: Vec<GeneralName>,
    extensions: Extensions,
    signature_algorithm: SignatureAlgorithm,
    signature: Vec<u8>,
}

impl Certificate {
    /// Lee un certificado en DER.
    pub fn from_der(der: &[u8]) -> Result<Certificate, CertificateError> {
        Certificate::read(der).map_err(|BadDer| CertificateError::Malformed)
    }

    fn read(der: &[u8]) -> Result<Certificate, BadDer> {
        let mut outer = Reader::new(der);
        let mut fields = outer.sequence()?;
        outer.finish()?;
        let tbs = fields.element()?;
        let outer_algorithm = fields.element()?;
        let signature = fields.bit_string_bytes()?;
        fields.finish()?;
        if tbs.tag != tag::SEQUENCE || outer_algorithm.tag != tag::SEQUENCE {
            return Err(BadDer);
        }

        let mut body = Reader::new(tbs.content);
        // Versión 3 es un 2. Sin este campo es la 1, y sin extensiones no se puede saber para qué vale.
        let mut version = body.nested(tag::constructed(0))?;
        if version.small_unsigned()? != 2 {
            return Err(BadDer);
        }
        version.finish()?;
        // Hay autoridades que han emitido números de serie negativos. No se usa para decidir nada, así que se guarda tal cual.
        let serial = body.expect(tag::INTEGER)?.to_vec();
        let inner_algorithm = body.element()?;
        // El algoritmo va dentro de lo firmado y fuera: si no coinciden, alguien ha cambiado el de fuera.
        if inner_algorithm.raw != outer_algorithm.raw {
            return Err(BadDer);
        }
        let issuer = Name::read(body.sequence()?)?;
        let mut validity = body.sequence()?;
        let (not_before, not_after) = (read_time(&mut validity)?, read_time(&mut validity)?);
        validity.finish()?;
        let subject = Name::read(body.sequence()?)?;
        let key_info = body.element()?;
        if key_info.tag != tag::SEQUENCE || issuer.is_empty() {
            return Err(BadDer);
        }
        // `issuerUniqueID` y `subjectUniqueID`: nadie los usa, pero están permitidos.
        for n in [1, 2] {
            body.optional(tag::context(n))?;
        }
        let mut extensions = match body.optional(tag::constructed(3))? {
            None => Extensions::default(),
            Some(content) => {
                let mut wrapper = Reader::new(content);
                let extensions = Extensions::read(wrapper.sequence()?)?;
                wrapper.finish()?;
                extensions
            }
        };
        body.finish()?;

        let start = tbs.raw.as_ptr().addr() - der.as_ptr().addr();
        Ok(Certificate {
            der: der.to_vec(),
            signed: start..start + tbs.raw.len(),
            serial,
            issuer,
            subject,
            not_before,
            not_after,
            public_key: PublicKey::read(Reader::new(key_info.content))?,
            key_info: key_info.raw.to_vec(),
            alternative_names: std::mem::take(&mut extensions.alternative_names),
            extensions,
            signature_algorithm: SignatureAlgorithm::read(Reader::new(outer_algorithm.content))?,
            signature: signature.to_vec(),
        })
    }

    /// Los bytes originales.
    pub fn der(&self) -> &[u8] {
        &self.der
    }

    /// A quién identifica. En los de servidores suele estar casi vacío: lo que cuenta son [`Certificate::dns_names`].
    pub fn subject(&self) -> &Name {
        &self.subject
    }

    /// Quién lo firma.
    pub fn issuer(&self) -> &Name {
        &self.issuer
    }

    /// Desde cuándo vale.
    pub fn not_before(&self) -> UnixTime {
        self.not_before
    }

    /// Hasta cuándo vale, incluido ese segundo.
    pub fn not_after(&self) -> UnixTime {
        self.not_after
    }

    /// El número de serie, primero el byte alto.
    pub fn serial(&self) -> &[u8] {
        &self.serial
    }

    /// Los dominios para los que vale, con comodines.
    pub fn dns_names(&self) -> impl Iterator<Item = &str> {
        self.alternative_names.iter().filter_map(|name| match name {
            GeneralName::Dns(name) => Some(name.as_str()),
            _ => None,
        })
    }

    /// Las direcciones IP para las que vale.
    pub fn ip_addresses(&self) -> impl Iterator<Item = IpAddr> {
        self.alternative_names.iter().filter_map(|name| match name {
            GeneralName::Ip(bytes) => match bytes.len() {
                4 => <[u8; 4]>::try_from(&bytes[..]).ok().map(IpAddr::from),
                _ => <[u8; 16]>::try_from(&bytes[..]).ok().map(IpAddr::from),
            },
            _ => None,
        })
    }

    pub(crate) fn public_key(&self) -> &PublicKey {
        &self.public_key
    }

    /// Cómo llamarlo en un mensaje.
    fn label(&self) -> String {
        match self.subject.common_name().or_else(|| self.dns_names().next()) {
            Some(name) => printable(name),
            None => "sin nombre".to_owned(),
        }
    }

    /// Cómo llamar a quien lo firma.
    fn issuer_label(&self) -> String {
        printable(self.issuer.common_name().unwrap_or(&self.issuer.to_string()))
    }

    /// ¿Se ha firmado a sí mismo, según su nombre?
    fn is_self_issued(&self) -> bool {
        self.issuer == self.subject
    }
}

impl fmt::Debug for Certificate {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Certificate")
            .field("subject", &format_args!("{}", self.subject))
            .field("issuer", &format_args!("{}", self.issuer))
            .field("not_after", &format_args!("{}", self.not_after))
            .field("dns_names", &self.dns_names().collect::<Vec<_>>())
            .finish_non_exhaustive()
    }
}

impl PartialEq for Certificate {
    fn eq(&self, other: &Certificate) -> bool {
        self.der == other.der
    }
}

impl Eq for Certificate {}

/// Un nombre ajeno que va a salir en un mensaje. Lo escribe quien hizo el certificado, que puede ser un atacante: sin caracteres de control
/// ni cambios de sentido que descoloquen el texto, y sin que ocupe toda la pantalla.
fn printable(name: &str) -> String {
    let invisible = |c: char| {
        c.is_control() || matches!(c, '\u{200b}'..='\u{200f}' | '\u{2028}'..='\u{202e}' | '\u{2060}'..='\u{206f}')
    };
    name.chars().take(100).map(|c| if invisible(c) { '?' } else { c }).collect()
}

/// `UTCTime` (dos cifras de año) o `GeneralizedTime` (cuatro), siempre en UTC y con segundos.
fn read_time(reader: &mut Reader) -> Result<UnixTime, BadDer> {
    let element = reader.element()?;
    let digits = element.content.strip_suffix(b"Z").ok_or(BadDer)?;
    let year_len = match (element.tag, digits.len()) {
        (tag::UTC_TIME, 12) => 2,
        (tag::GENERALIZED_TIME, 14) => 4,
        _ => return Err(BadDer),
    };
    if !digits.iter().all(u8::is_ascii_digit) {
        return Err(BadDer);
    }
    let number = |digits: &[u8]| digits.iter().fold(0, |acc, d| acc * 10 + i64::from(d - b'0'));
    let (year, rest) = digits.split_at(year_len);
    let year = match (year_len, number(year)) {
        (2, year @ 0..50) => 2000 + year,
        (2, year) => 1900 + year,
        (_, year) => year,
    };
    let field = |i: usize| number(&rest[2 * i..2 * i + 2]);
    UnixTime::from_civil(year, field(0), field(1), field(2), field(3), field(4)).ok_or(BadDer)
}
