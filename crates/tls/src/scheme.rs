//! Las firmas del saludo: cómo demuestra el servidor que tiene la clave del certificado (RFC 8446, 4.2.3).

use faro_crypto::NistCurve;
use faro_crypto::hash::HashAlgorithm;

use crate::error::{Alert, Error};
use crate::suite::Version;
use crate::x509::{PublicKey, SignatureAlgorithm};

const ECDSA_P256_SHA256: u16 = 0x0403;
const ECDSA_P384_SHA384: u16 = 0x0503;
const ED25519: u16 = 0x0807;
const RSA_PSS_SHA256: u16 = 0x0804;
const RSA_PSS_SHA384: u16 = 0x0805;
const RSA_PSS_SHA512: u16 = 0x0806;
const RSA_PKCS1_SHA256: u16 = 0x0401;
const RSA_PKCS1_SHA384: u16 = 0x0501;
const RSA_PKCS1_SHA512: u16 = 0x0601;

/// Los que se admiten, por orden de preferencia. Ninguno usa SHA-1.
pub(crate) const OFFERED: [u16; 9] = [
    ECDSA_P256_SHA256,
    RSA_PSS_SHA256,
    RSA_PKCS1_SHA256,
    ECDSA_P384_SHA384,
    RSA_PSS_SHA384,
    RSA_PKCS1_SHA384,
    ED25519,
    RSA_PSS_SHA512,
    RSA_PKCS1_SHA512,
];

/// Qué hay que comprobar, o `None` si el método no se ha ofrecido o no vale en esa versión con esa clave.
fn algorithm(scheme: u16, version: Version, key: &PublicKey) -> Option<SignatureAlgorithm> {
    // Aquí la sal mide lo mismo que el resumen.
    let pss = |hash: HashAlgorithm| SignatureAlgorithm::RsaPss { hash, salt_len: hash.output_len() };
    // TLS 1.3 ata cada método de ECDSA a una curva; en 1.2, el nombre solo dice el resumen.
    let on_curve = |wanted: NistCurve| match key {
        PublicKey::Nist(curve, _) => version == Version::Tls12 || *curve == wanted,
        _ => false,
    };
    // PKCS#1 v1.5 se ofrece porque los certificados lo usan, pero en el saludo de TLS 1.3 está prohibido.
    let pkcs1 = |hash| (version == Version::Tls12).then_some(SignatureAlgorithm::RsaPkcs1(hash));
    match scheme {
        ECDSA_P256_SHA256 if on_curve(NistCurve::P256) => Some(SignatureAlgorithm::Ecdsa(HashAlgorithm::Sha256)),
        ECDSA_P384_SHA384 if on_curve(NistCurve::P384) => Some(SignatureAlgorithm::Ecdsa(HashAlgorithm::Sha384)),
        ED25519 => Some(SignatureAlgorithm::Ed25519),
        RSA_PSS_SHA256 => Some(pss(HashAlgorithm::Sha256)),
        RSA_PSS_SHA384 => Some(pss(HashAlgorithm::Sha384)),
        RSA_PSS_SHA512 => Some(pss(HashAlgorithm::Sha512)),
        RSA_PKCS1_SHA256 => pkcs1(HashAlgorithm::Sha256),
        RSA_PKCS1_SHA384 => pkcs1(HashAlgorithm::Sha384),
        RSA_PKCS1_SHA512 => pkcs1(HashAlgorithm::Sha512),
        _ => None,
    }
}

/// Comprueba la firma del servidor sobre `message`.
pub(crate) fn verify(
    scheme: u16,
    version: Version,
    key: &PublicKey,
    message: &[u8],
    signature: &[u8],
) -> Result<(), Error> {
    let algorithm = algorithm(scheme, version, key)
        .ok_or(Error::protocol(Alert::ILLEGAL_PARAMETER, "el servidor firma con un método que no se le ha ofrecido"))?;
    key.verify(&algorithm, message, signature).map_err(|_| {
        Error::protocol(Alert::DECRYPT_ERROR, "el servidor no demuestra que el certificado que presenta sea suyo")
    })
}
