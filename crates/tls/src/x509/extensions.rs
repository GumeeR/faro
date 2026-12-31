//! Las extensiones de X.509 que deciden para qué vale un certificado (RFC 5280, 4.2).

use super::constraints::NameConstraints;
use super::name::Name;
use crate::der::{BadDer, Reader, oid_to_string, tag};

/// Bits de `keyUsage`.
pub(crate) mod key_usage {
    pub(crate) const DIGITAL_SIGNATURE: u16 = 1;
    pub(crate) const KEY_CERT_SIGN: u16 = 1 << 5;
}

/// `id-ce`, 2.5.29: de ahí cuelgan casi todas.
const CERTIFICATE_EXTENSION: &[u8] = &[0x55, 0x1d];
/// `serverAuth`, 1.3.6.1.5.5.7.3.1.
const SERVER_AUTH: &[u8] = &[0x2b, 6, 1, 5, 5, 7, 3, 1];
/// `anyExtendedKeyUsage`, 2.5.29.37.0.
const ANY_USAGE: &[u8] = &[0x55, 0x1d, 37, 0];

/// Uno de los nombres de `subjectAltName`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum GeneralName {
    Dns(String),
    Ip(Vec<u8>),
    Directory(Name),
    /// Correos, URI y demás: su etiqueta.
    Other(u8),
}

impl GeneralName {
    /// Lo que cuesta compararlo con otro, en bytes.
    pub(crate) fn weight(&self) -> usize {
        match self {
            GeneralName::Dns(name) => name.len() + 1,
            GeneralName::Ip(bytes) => bytes.len(),
            GeneralName::Directory(name) => name.weight(),
            GeneralName::Other(_) => 1,
        }
    }

    /// En las restricciones de nombres, las direcciones llevan detrás la máscara y miden el doble.
    pub(crate) fn read(kind: u8, content: &[u8], with_mask: bool) -> Result<GeneralName, BadDer> {
        const DNS: u8 = tag::context(2);
        const DIRECTORY: u8 = tag::constructed(4);
        const IP: u8 = tag::context(7);
        Ok(match kind {
            DNS if content.is_ascii() => GeneralName::Dns(content.iter().map(|b| char::from(*b)).collect()),
            IP if matches!((content.len(), with_mask), (4 | 16, false) | (8 | 32, true)) => {
                GeneralName::Ip(content.to_vec())
            }
            DIRECTORY => {
                let mut outer = Reader::new(content);
                let name = Name::read(outer.sequence()?)?;
                outer.finish()?;
                GeneralName::Directory(name)
            }
            DNS | IP => return Err(BadDer),
            other => GeneralName::Other(other),
        })
    }
}

/// `basicConstraints`: si puede firmar otros certificados y cuántas autoridades puede haber por debajo.
#[derive(Debug, Clone, Copy)]
pub(crate) struct BasicConstraints {
    pub(crate) ca: bool,
    pub(crate) path_len: Option<u32>,
}

#[derive(Debug, Clone, Default)]
pub(crate) struct Extensions {
    pub(crate) basic_constraints: Option<BasicConstraints>,
    /// `None` si no la lleva: entonces no limita nada.
    pub(crate) key_usage: Option<u16>,
    /// ¿Permite `extendedKeyUsage` autenticar servidores? `None` si no la lleva.
    pub(crate) server_auth: Option<bool>,
    pub(crate) alternative_names: Vec<GeneralName>,
    pub(crate) name_constraints: Option<NameConstraints>,
    pub(crate) subject_key_id: Option<Vec<u8>>,
    pub(crate) authority_key_id: Option<Vec<u8>>,
    /// La primera extensión crítica que no se entiende. Con ella, el certificado no vale: quien lo emitió dice que ignorarla es un error.
    pub(crate) unknown_critical: Option<String>,
}

impl Extensions {
    /// Lee la lista, cuyo `SEQUENCE` ya está abierto.
    pub(crate) fn read(mut list: Reader) -> Result<Extensions, BadDer> {
        let mut out = Extensions::default();
        let mut seen: Vec<&[u8]> = Vec::new();
        // La RFC no permite una lista vacía.
        if list.is_empty() {
            return Err(BadDer);
        }
        while !list.is_empty() {
            let mut extension = list.sequence()?;
            let oid = extension.expect(tag::OID)?;
            let critical = extension.optional_boolean()?;
            let value = extension.expect(tag::OCTET_STRING)?;
            extension.finish()?;
            // Repetir una extensión permite que cada programa haga caso a una distinta.
            if seen.contains(&oid) || seen.len() == 64 {
                return Err(BadDer);
            }
            seen.push(oid);
            if !out.read_one(oid, value)? && critical && out.unknown_critical.is_none() {
                out.unknown_critical = Some(oid_to_string(oid));
            }
        }
        Ok(out)
    }

    /// Devuelve `false` si no la conoce.
    fn read_one(&mut self, oid: &[u8], value: &[u8]) -> Result<bool, BadDer> {
        let Some([number]) = oid.strip_prefix(CERTIFICATE_EXTENSION) else { return Ok(false) };
        let mut outer = Reader::new(value);
        match number {
            14 => self.subject_key_id = Some(outer.expect(tag::OCTET_STRING)?.to_vec()),
            15 => self.key_usage = Some(outer.named_bits()?),
            17 => {
                let mut names = outer.sequence()?;
                if names.is_empty() {
                    return Err(BadDer);
                }
                while !names.is_empty() {
                    let name = names.element()?;
                    self.alternative_names.push(GeneralName::read(name.tag, name.content, false)?);
                }
            }
            19 => {
                let mut fields = outer.sequence()?;
                let ca = fields.optional_boolean()?;
                let path_len = if fields.is_empty() { None } else { Some(fields.small_unsigned()?) };
                fields.finish()?;
                if path_len.is_some() && !ca {
                    return Err(BadDer);
                }
                self.basic_constraints = Some(BasicConstraints { ca, path_len });
            }
            30 => {
                self.name_constraints = Some(NameConstraints::read(value)?);
                return Ok(true);
            }
            // `certificatePolicies` solo informa mientras nadie exija una política concreta. Las que sí exigen (`policyConstraints`,
            // `inhibitAnyPolicy`) no se conocen, y si son críticas invalidan el certificado.
            32 => return Ok(true),
            35 => {
                let mut fields = outer.sequence()?;
                // Detrás pueden ir el emisor y el número de serie, que solo ayudan a buscar.
                self.authority_key_id = fields.optional(tag::context(0))?.map(<[u8]>::to_vec);
            }
            37 => {
                let mut usages = outer.sequence()?;
                if usages.is_empty() {
                    return Err(BadDer);
                }
                let mut server = false;
                while !usages.is_empty() {
                    server |= matches!(usages.expect(tag::OID)?, SERVER_AUTH | ANY_USAGE);
                }
                self.server_auth = Some(server);
            }
            _ => return Ok(false),
        }
        outer.finish().map(|()| true)
    }
}
