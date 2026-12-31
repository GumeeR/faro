//! Construir una cadena desde el certificado del servidor hasta una autoridad de confianza (RFC 5280, 6).
//!
//! Los servidores mandan los intermedios desordenados, repetidos o de más, y puede haber varios caminos: con uno que valga basta. Se busca en
//! profundidad y se vuelve atrás cuando un camino falla. Como el servidor elige lo que manda, el trabajo tiene un tope.

use super::extensions::key_usage;
use super::server_name;
use super::signature::{MIN_RSA_BITS, PublicKey};
use super::{Certificate, CertificateError, RootStore, ServerName, SignatureAlgorithm, printable};
use crate::time::UnixTime;

/// Certificados en una cadena, del servidor a la raíz. Las de verdad no pasan de cinco.
const MAX_DEPTH: usize = 10;

/// Firmas que se comprueban como mucho. Sin tope, unos pocos certificados con el mismo nombre dan un número exponencial de caminos.
const MAX_SIGNATURES: usize = 64;

/// Bytes de nombres que se comparan con restricciones, entre todos los caminos. Un certificado con mil nombres bajo una autoridad con mil
/// restricciones, que ya sería raro, no llega a la mitad.
const MAX_NAME_WORK: usize = 100_000_000;

/// Comprueba que `presented`, con el del servidor primero, demuestra que se habla con `name`. Devuelve la cadena que lo prueba.
pub(crate) fn verify_server(
    presented: &[Certificate],
    roots: &RootStore,
    name: &ServerName,
    now: UnixTime,
) -> Result<Vec<Certificate>, CertificateError> {
    let (leaf, intermediates) = presented.split_first().ok_or(CertificateError::Malformed)?;
    check_key_and_extensions(leaf)?;
    let mut search = Search {
        roots,
        intermediates,
        now,
        signatures_left: MAX_SIGNATURES,
        name_work_left: MAX_NAME_WORK,
        failure: None,
    };
    let chain = search.run(leaf)?;
    // El orden decide qué se cuenta primero: que no se sepa de quién es importa más que el que haya caducado.
    check_name(leaf, name)?;
    check_dates(leaf, now, false)?;
    check_server_usage(leaf)?;
    Ok(chain)
}

struct Search<'a> {
    roots: &'a RootStore,
    intermediates: &'a [Certificate],
    now: UnixTime,
    signatures_left: usize,
    name_work_left: usize,
    /// El motivo más útil de los caminos que han fallado.
    failure: Option<CertificateError>,
}

impl<'a> Search<'a> {
    fn run(&mut self, leaf: &'a Certificate) -> Result<Vec<Certificate>, CertificateError> {
        // Si alguien ha puesto este mismo certificado entre los de confianza, responde por sí mismo.
        if self.roots.named(&leaf.subject).contains(leaf) {
            return Ok(vec![leaf.clone()]);
        }
        let mut path = vec![leaf];
        if self.extend(&mut path)? {
            return Ok(path.into_iter().cloned().collect());
        }
        Err(self.failure.take().unwrap_or_else(|| self.missing_issuer(leaf)))
    }

    /// Alarga el camino hasta una raíz. `Ok(false)` es que por aquí no se llega; `Err`, que no hay que seguir buscando.
    fn extend(&mut self, path: &mut Vec<&'a Certificate>) -> Result<bool, CertificateError> {
        let child = path[path.len() - 1];
        let (roots, intermediates) = (self.roots, self.intermediates);
        for root in roots.named(&child.issuer) {
            if self.accept(path, root)? {
                path.push(root);
                return Ok(true);
            }
        }
        if path.len() >= MAX_DEPTH {
            return Ok(false);
        }
        for issuer in intermediates.iter().filter(|c| c.subject == child.issuer) {
            // Repetir una clave que ya está en el camino solo daría vueltas.
            if path.iter().any(|c| c.key_info == issuer.key_info && c.subject == issuer.subject) {
                continue;
            }
            if self.accept(path, issuer)? {
                path.push(issuer);
                if self.extend(path)? {
                    return Ok(true);
                }
                path.pop();
            }
        }
        Ok(false)
    }

    /// ¿Puede `issuer` responder por el último certificado del camino? Si no, guarda el motivo.
    fn accept(&mut self, path: &[&Certificate], issuer: &Certificate) -> Result<bool, CertificateError> {
        let child = path[path.len() - 1];
        // Dos claves de la misma autoridad se distinguen por su identificador. Si no cuadra, es otra: no es un fallo.
        if let (Some(wanted), Some(actual)) = (&child.extensions.authority_key_id, &issuer.extensions.subject_key_id)
            && wanted != actual
        {
            return Ok(false);
        }
        self.signatures_left = self.signatures_left.checked_sub(1).ok_or(CertificateError::TooComplex)?;
        let result = check_signature(child, issuer)
            .and_then(|()| check_authority(path, issuer, self.now, &mut self.name_work_left));
        if let Err(error) = result {
            // Lo que no se ha llegado a mirar no se puede dar por bueno por otro camino.
            if error == CertificateError::TooComplex {
                return Err(error);
            }
            self.failure.get_or_insert(error);
            return Ok(false);
        }
        Ok(true)
    }

    /// Ningún camino llega a una raíz y ninguno ha fallado por otra cosa: falta alguien. Dice quién.
    fn missing_issuer(&self, leaf: &Certificate) -> CertificateError {
        let mut top = leaf;
        for _ in 0..MAX_DEPTH {
            if top.is_self_issued() {
                break;
            }
            let Some(next) = self.intermediates.iter().find(|c| c.subject == top.issuer) else { break };
            top = next;
        }
        match (top.is_self_issued(), std::ptr::eq(top, leaf)) {
            (true, true) => CertificateError::SelfSigned,
            (true, false) => CertificateError::UnknownRoot { name: top.issuer_label() },
            (false, _) => CertificateError::IncompleteChain { issuer: top.issuer_label() },
        }
    }
}

fn check_signature(child: &Certificate, issuer: &Certificate) -> Result<(), CertificateError> {
    let name = || child.label();
    match &child.signature_algorithm {
        SignatureAlgorithm::Obsolete => return Err(CertificateError::ObsoleteSignature { name: name() }),
        SignatureAlgorithm::Unknown(oid) => {
            return Err(CertificateError::UnsupportedSignature { algorithm: oid.clone() });
        }
        _ => {}
    }
    issuer
        .public_key
        .verify(&child.signature_algorithm, &child.der[child.signed.clone()], &child.signature)
        .map_err(|_| CertificateError::BadSignature { name: name() })
}

/// Lo que se exige a quien firma el último certificado de `path`.
fn check_authority(
    path: &[&Certificate],
    issuer: &Certificate,
    now: UnixTime,
    name_work_left: &mut usize,
) -> Result<(), CertificateError> {
    check_key_and_extensions(issuer)?;
    let extensions = &issuer.extensions;
    let is_ca = extensions.basic_constraints.is_some_and(|c| c.ca);
    let may_sign = extensions.key_usage.is_none_or(|usage| usage & key_usage::KEY_CERT_SIGN != 0);
    if !is_ca || !may_sign {
        return Err(CertificateError::NotAnAuthority { name: issuer.label() });
    }
    // No cuentan ni el del servidor ni los que una autoridad emite a su propio nombre para cambiar de clave.
    let below = path[1..].iter().filter(|c| !c.is_self_issued()).count();
    if extensions.basic_constraints.and_then(|c| c.path_len).is_some_and(|max| below > max as usize) {
        return Err(CertificateError::ChainTooLong);
    }
    // La RFC no dice qué significa `extendedKeyUsage` en una autoridad. Los navegadores lo leen como un límite para lo que emite.
    if extensions.server_auth == Some(false) {
        return Err(CertificateError::NotForServers { name: issuer.label() });
    }
    if let Some(constraints) = &extensions.name_constraints {
        let bound = path.iter().enumerate().filter(|(i, c)| *i == 0 || !c.is_self_issued());
        for (_, certificate) in bound {
            if !constraints.allow(certificate, name_work_left).ok_or(CertificateError::TooComplex)? {
                return Err(CertificateError::NameNotAllowed { authority: issuer.label() });
            }
        }
    }
    check_dates(issuer, now, true)
}

fn check_key_and_extensions(certificate: &Certificate) -> Result<(), CertificateError> {
    if let Some(oid) = &certificate.extensions.unknown_critical {
        return Err(CertificateError::UnknownCriticalExtension { oid: oid.clone() });
    }
    match &certificate.public_key {
        PublicKey::Rsa(key) if key.bits() < MIN_RSA_BITS => Err(CertificateError::WeakKey { bits: key.bits() }),
        PublicKey::Unsupported(oid) => Err(CertificateError::UnsupportedKey { algorithm: oid.clone() }),
        _ => Ok(()),
    }
}

fn check_dates(certificate: &Certificate, now: UnixTime, authority: bool) -> Result<(), CertificateError> {
    let name = certificate.label();
    if now > certificate.not_after {
        return Err(CertificateError::Expired { name, at: certificate.not_after, authority });
    }
    if now < certificate.not_before {
        return Err(CertificateError::NotYetValid { name, from: certificate.not_before, authority });
    }
    Ok(())
}

/// Solo cuentan los nombres alternativos. El nombre común del sujeto es texto libre, y los navegadores dejaron de mirarlo en 2017.
fn check_name(leaf: &Certificate, name: &ServerName) -> Result<(), CertificateError> {
    let matches = match name {
        ServerName::Dns(name) => leaf.dns_names().any(|pattern| server_name::matches(pattern, name)),
        ServerName::Ip(ip) => leaf.ip_addresses().any(|address| address == *ip),
    };
    if matches {
        return Ok(());
    }
    let valid_for = leaf.dns_names().map(printable).chain(leaf.ip_addresses().map(|ip| ip.to_string())).collect();
    Err(CertificateError::WrongName { expected: name.to_string(), valid_for })
}

fn check_server_usage(leaf: &Certificate) -> Result<(), CertificateError> {
    let may_sign = leaf.extensions.key_usage.is_none_or(|usage| usage & key_usage::DIGITAL_SIGNATURE != 0);
    if !may_sign || leaf.extensions.server_auth == Some(false) {
        return Err(CertificateError::NotForServers { name: leaf.label() });
    }
    Ok(())
}
