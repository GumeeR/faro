//! Claves públicas y firmas: de los identificadores de X.509 a las funciones de `faro-crypto`.

use faro_crypto::hash::HashAlgorithm;
use faro_crypto::rsa::RsaPublicKey;
use faro_crypto::{CryptoError, NistCurve, NistPublicKey, ed25519};

use crate::der::{BadDer, Reader, oid_to_string, tag};

/// Lo que se exige a una clave RSA. Las autoridades tienen prohibido emitir menores desde 2014.
pub(crate) const MIN_RSA_BITS: usize = 2048;

/// Los identificadores, con su contenido en DER.
mod oid {
    pub(super) const RSA: &[u8] = &[0x2a, 0x86, 0x48, 0x86, 0xf7, 0x0d, 1, 1, 1];
    pub(super) const EC: &[u8] = &[0x2a, 0x86, 0x48, 0xce, 0x3d, 2, 1];
    pub(super) const P256: &[u8] = &[0x2a, 0x86, 0x48, 0xce, 0x3d, 3, 1, 7];
    pub(super) const P384: &[u8] = &[0x2b, 0x81, 4, 0, 34];
    pub(super) const ED25519: &[u8] = &[0x2b, 0x65, 112];
    /// `md2`, `md5` y `sha1` con RSA son 2, 4 y 5; `sha256`, `sha384` y `sha512`, 11, 12 y 13; PSS es 10.
    pub(super) const PKCS1: &[u8] = &[0x2a, 0x86, 0x48, 0x86, 0xf7, 0x0d, 1, 1];
    pub(super) const MGF1: &[u8] = &[0x2a, 0x86, 0x48, 0x86, 0xf7, 0x0d, 1, 1, 8];
    pub(super) const ECDSA_SHA1: &[u8] = &[0x2a, 0x86, 0x48, 0xce, 0x3d, 4, 1];
    pub(super) const ECDSA_SHA2: &[u8] = &[0x2a, 0x86, 0x48, 0xce, 0x3d, 4, 3];
    /// `sha256`, `sha384` y `sha512` son 1, 2 y 3.
    pub(super) const SHA2: &[u8] = &[0x60, 0x86, 0x48, 1, 0x65, 3, 4, 2];
}

/// Con qué está hecha una firma.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum SignatureAlgorithm {
    RsaPkcs1(HashAlgorithm),
    RsaPss {
        hash: HashAlgorithm,
        salt_len: usize,
    },
    Ecdsa(HashAlgorithm),
    Ed25519,
    /// MD5 o SHA-1: se pueden falsificar, y no se comprueban.
    Obsolete,
    /// Otro cualquiera, con su identificador.
    Unknown(String),
}

/// Parámetros ausentes o `NULL`: las dos formas se ven en las firmas con RSA.
fn absent_or_null(mut parameters: Reader) -> Result<(), BadDer> {
    if parameters.optional(tag::NULL)?.is_some_and(|content| !content.is_empty()) {
        return Err(BadDer);
    }
    parameters.finish()
}

fn sha2(algorithm: &mut Reader) -> Result<HashAlgorithm, BadDer> {
    let mut algorithm = algorithm.sequence()?;
    let oid = algorithm.expect(tag::OID)?;
    absent_or_null(algorithm)?;
    match oid.strip_prefix(oid::SHA2) {
        Some([1]) => Ok(HashAlgorithm::Sha256),
        Some([2]) => Ok(HashAlgorithm::Sha384),
        Some([3]) => Ok(HashAlgorithm::Sha512),
        _ => Err(BadDer),
    }
}

impl SignatureAlgorithm {
    /// Lee un `AlgorithmIdentifier` cuyo `SEQUENCE` ya está abierto.
    pub(crate) fn read(mut algorithm: Reader) -> Result<SignatureAlgorithm, BadDer> {
        let oid = algorithm.expect(tag::OID)?;
        if let Some([n]) = oid.strip_prefix(oid::PKCS1) {
            let hash = match n {
                2 | 4 | 5 => return Ok(SignatureAlgorithm::Obsolete),
                10 => return SignatureAlgorithm::read_pss(algorithm),
                11 => HashAlgorithm::Sha256,
                12 => HashAlgorithm::Sha384,
                13 => HashAlgorithm::Sha512,
                _ => return Ok(SignatureAlgorithm::Unknown(oid_to_string(oid))),
            };
            return absent_or_null(algorithm).map(|()| SignatureAlgorithm::RsaPkcs1(hash));
        }
        let known = match (oid.strip_prefix(oid::ECDSA_SHA2), oid) {
            (Some([2]), _) => SignatureAlgorithm::Ecdsa(HashAlgorithm::Sha256),
            (Some([3]), _) => SignatureAlgorithm::Ecdsa(HashAlgorithm::Sha384),
            (Some([4]), _) => SignatureAlgorithm::Ecdsa(HashAlgorithm::Sha512),
            (_, oid::ED25519) => SignatureAlgorithm::Ed25519,
            (_, oid::ECDSA_SHA1) => return Ok(SignatureAlgorithm::Obsolete),
            _ => return Ok(SignatureAlgorithm::Unknown(oid_to_string(oid))),
        };
        // Con ECDSA y Ed25519 no puede haber parámetros.
        algorithm.finish().map(|()| known)
    }

    /// Los parámetros de RSASSA-PSS (RFC 4055, 3.1). El resumen por defecto es SHA-1, así que los dos primeros tienen que estar.
    fn read_pss(mut algorithm: Reader) -> Result<SignatureAlgorithm, BadDer> {
        let mut parameters = algorithm.sequence()?;
        algorithm.finish()?;
        if parameters.is_empty() {
            return Ok(SignatureAlgorithm::Obsolete);
        }
        let mut hash_field = parameters.nested(tag::constructed(0))?;
        let hash = sha2(&mut hash_field)?;
        hash_field.finish()?;

        let mut mask_field = parameters.nested(tag::constructed(1))?;
        let mut mask = mask_field.sequence()?;
        mask_field.finish()?;
        if mask.expect(tag::OID)? != oid::MGF1 || sha2(&mut mask)? != hash {
            return Err(BadDer);
        }
        mask.finish()?;

        // En DER, los valores por defecto se omiten: aquí, una sal de 20 bytes y el final de siempre.
        let mut salt_len = 20;
        if let Some(salt) = parameters.optional(tag::constructed(2))? {
            let mut salt = Reader::new(salt);
            salt_len = salt.small_unsigned()? as usize;
            salt.finish()?;
        }
        if let Some(trailer) = parameters.optional(tag::constructed(3))? {
            let mut trailer = Reader::new(trailer);
            if trailer.small_unsigned()? != 1 {
                return Err(BadDer);
            }
            trailer.finish()?;
        }
        parameters.finish()?;
        Ok(SignatureAlgorithm::RsaPss { hash, salt_len })
    }
}

/// La clave pública de un certificado.
#[derive(Clone)]
pub(crate) enum PublicKey {
    Rsa(RsaPublicKey),
    Nist(NistCurve, NistPublicKey),
    Ed25519([u8; 32]),
    /// Un tipo que no se admite, con su identificador.
    Unsupported(String),
}

impl PublicKey {
    /// Lee un `SubjectPublicKeyInfo` cuyo `SEQUENCE` ya está abierto.
    pub(crate) fn read(mut info: Reader) -> Result<PublicKey, BadDer> {
        let mut algorithm = info.sequence()?;
        let oid = algorithm.expect(tag::OID)?;
        let key = info.bit_string_bytes()?;
        info.finish()?;
        match oid {
            oid::RSA => {
                absent_or_null(algorithm)?;
                let mut outer = Reader::new(key);
                let mut numbers = outer.sequence()?;
                outer.finish()?;
                let (modulus, exponent) = (numbers.unsigned()?, numbers.unsigned()?);
                numbers.finish()?;
                RsaPublicKey::new(modulus, exponent).map(PublicKey::Rsa).map_err(|_| BadDer)
            }
            oid::EC => {
                let curve = match algorithm.expect(tag::OID)? {
                    oid::P256 => NistCurve::P256,
                    oid::P384 => NistCurve::P384,
                    other => return Ok(PublicKey::Unsupported(oid_to_string(other))),
                };
                algorithm.finish()?;
                NistPublicKey::from_bytes(curve, key).map(|key| PublicKey::Nist(curve, key)).map_err(|_| BadDer)
            }
            oid::ED25519 => {
                algorithm.finish()?;
                key.try_into().map(PublicKey::Ed25519).map_err(|_| BadDer)
            }
            _ => Ok(PublicKey::Unsupported(oid_to_string(oid))),
        }
    }

    /// Comprueba la firma de un mensaje. Falla también si el algoritmo no corresponde al tipo de clave.
    pub(crate) fn verify(
        &self,
        algorithm: &SignatureAlgorithm,
        message: &[u8],
        signature: &[u8],
    ) -> Result<(), CryptoError> {
        match (self, algorithm) {
            (PublicKey::Rsa(key), SignatureAlgorithm::RsaPkcs1(hash)) => {
                key.verify_pkcs1(*hash, &hash.digest(message), signature)
            }
            (PublicKey::Rsa(key), SignatureAlgorithm::RsaPss { hash, salt_len }) => {
                key.verify_pss(*hash, *salt_len, &hash.digest(message), signature)
            }
            (PublicKey::Nist(_, key), SignatureAlgorithm::Ecdsa(hash)) => {
                let (r, s) = ecdsa_values(signature).map_err(|_| CryptoError::BadSignature)?;
                key.verify(&hash.digest(message), r, s)
            }
            (PublicKey::Ed25519(key), SignatureAlgorithm::Ed25519) => {
                let signature = signature.try_into().map_err(|_| CryptoError::BadSignature)?;
                ed25519::verify(key, message, signature)
            }
            _ => Err(CryptoError::BadSignature),
        }
    }
}

/// `r` y `s`, que van en un `SEQUENCE` de dos enteros.
fn ecdsa_values(signature: &[u8]) -> Result<(&[u8], &[u8]), BadDer> {
    let mut outer = Reader::new(signature);
    let mut pair = outer.sequence()?;
    outer.finish()?;
    let (r, s) = (pair.unsigned()?, pair.unsigned()?);
    pair.finish()?;
    Ok((r, s))
}
