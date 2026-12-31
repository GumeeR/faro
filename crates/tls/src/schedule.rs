//! La cadena de claves de TLS 1.3 (RFC 8446, 7.1).
//!
//! De cada secreto salen los siguientes y de estos las claves, siempre en un sentido. Cada derivación incluye el resumen de todo lo
//! hablado hasta entonces: si alguien ha cambiado un byte, las dos partes acaban con claves distintas.

use faro_crypto::aead::NONCE_LEN;
use faro_crypto::hash::{Digest, HashAlgorithm};
use faro_crypto::kdf::{Hmac, hkdf_expand, hkdf_extract};

use crate::record::RecordCipher;
use crate::suite::CipherSuite;

/// `HKDF-Expand-Label`.
fn expand_label(hash: HashAlgorithm, secret: &[u8], label: &str, context: &[u8], out: &mut [u8]) {
    let info: [&[u8]; 5] = [
        &(out.len() as u16).to_be_bytes(),
        &[(6 + label.len()) as u8],
        b"tls13 ",
        label.as_bytes(),
        &[&[context.len() as u8], context].concat(),
    ];
    hkdf_expand(hash, secret, &info, out).expect("nunca se piden más de 48 bytes");
}

/// Un secreto con la longitud del resumen.
pub(crate) fn expand_secret(hash: HashAlgorithm, secret: &[u8], label: &str, context: &[u8]) -> Digest {
    let mut out = vec![0; hash.output_len()];
    expand_label(hash, secret, label, context, &mut out);
    Digest::from_bytes(&out)
}

/// El punto de la cadena en el que se está.
pub(crate) struct Schedule {
    hash: HashAlgorithm,
    secret: Digest,
}

impl Schedule {
    /// Empieza con la clave de una sesión anterior o, si no la hay, con ceros.
    pub(crate) fn new(hash: HashAlgorithm, psk: Option<&[u8]>) -> Schedule {
        let zero = Digest::zero(hash);
        Schedule { hash, secret: hkdf_extract(hash, &zero, psk.unwrap_or(&zero)) }
    }

    /// Un secreto con nombre, atado a lo hablado hasta ahora.
    pub(crate) fn derive(&self, label: &str, transcript: &[u8]) -> Digest {
        expand_secret(self.hash, &self.secret, label, transcript)
    }

    /// Baja un peldaño mezclando otro secreto; el último no tiene ninguno que añadir.
    pub(crate) fn advance(&mut self, input: Option<&[u8]>) {
        let salt = self.derive("derived", &self.hash.digest(b""));
        self.secret = hkdf_extract(self.hash, &salt, input.unwrap_or(&Digest::zero(self.hash)));
    }
}

/// Las claves de un sentido a partir de su secreto.
pub(crate) fn traffic_cipher(suite: CipherSuite, secret: &[u8]) -> RecordCipher {
    let mut key = vec![0; suite.aead().key_len()];
    let mut iv = [0; NONCE_LEN];
    expand_label(suite.hash(), secret, "key", b"", &mut key);
    expand_label(suite.hash(), secret, "iv", b"", &mut iv);
    RecordCipher::new(suite, &key, &iv)
}

/// Lo que va en un `Finished`: demuestra que se tiene el secreto y se ha visto la misma conversación.
pub(crate) fn finished_mac(hash: HashAlgorithm, secret: &[u8], transcript: &[u8]) -> Digest {
    let key = expand_secret(hash, secret, "finished", b"");
    Hmac::mac(hash, &key, &[transcript])
}

/// El secreto que sigue a este cuando se cambia de clave a mitad de conversación.
pub(crate) fn next_traffic_secret(hash: HashAlgorithm, secret: &[u8]) -> Digest {
    expand_secret(hash, secret, "traffic upd", b"")
}
