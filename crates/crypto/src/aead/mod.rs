//! Cifrado autenticado con datos asociados (AEAD): lo que protege cada registro de TLS.
//!
//! Cifrar y autenticar van juntos en una sola operación. Hacerlo por separado, y en el orden equivocado, es lo que hizo posibles los
//! ataques al relleno de los cifrados CBC de TLS 1.2; por eso aquí no hay ninguno.

pub(crate) mod aes;
mod chacha20;
mod gcm;
pub(crate) mod ghash;
mod poly1305;

use crate::CryptoError;

/// Bytes de la etiqueta que acompaña a cada mensaje. Es la misma en los tres algoritmos.
pub const TAG_LEN: usize = 16;

/// Bytes del número de un solo uso.
pub const NONCE_LEN: usize = 12;

/// Los cifrados que admite TLS 1.3 y los que se conservan de TLS 1.2.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum AeadAlgorithm {
    /// AES con clave de 128 bits en modo Galois/contador.
    Aes128Gcm,
    /// AES con clave de 256 bits en modo Galois/contador.
    Aes256Gcm,
    /// ChaCha20 con Poly1305 (RFC 8439).
    ChaCha20Poly1305,
}

impl AeadAlgorithm {
    /// Bytes de la clave.
    pub const fn key_len(self) -> usize {
        match self {
            AeadAlgorithm::Aes128Gcm => 16,
            AeadAlgorithm::Aes256Gcm | AeadAlgorithm::ChaCha20Poly1305 => 32,
        }
    }
}

/// Una clave lista para usar.
///
/// **Nunca** hay que cifrar dos mensajes con la misma clave y el mismo `nonce`: quien vea los dos obtiene el XOR de los textos y puede
/// falsificar etiquetas. TLS lo evita usando el número de registro.
///
/// ```
/// use faro_crypto::aead::{AeadAlgorithm, AeadKey};
///
/// let clave = AeadKey::new(AeadAlgorithm::ChaCha20Poly1305, &[7; 32])?;
/// let mut datos = *b"hola";
/// let etiqueta = clave.seal(&[0; 12], b"cabecera", &mut datos);
/// assert_ne!(&datos, b"hola");
///
/// clave.open(&[0; 12], b"cabecera", &mut datos, &etiqueta)?;
/// assert_eq!(&datos, b"hola");
/// assert!(clave.open(&[0; 12], b"otra", &mut datos, &etiqueta).is_err());
/// # Ok::<(), faro_crypto::CryptoError>(())
/// ```
pub struct AeadKey(Key);

enum Key {
    Gcm(Box<gcm::GcmKey>),
    ChaCha([u32; 8]),
}

impl AeadKey {
    /// Prepara la clave. Falla si no tiene [`AeadAlgorithm::key_len`] bytes.
    pub fn new(algorithm: AeadAlgorithm, key: &[u8]) -> Result<AeadKey, CryptoError> {
        if key.len() != algorithm.key_len() {
            return Err(CryptoError::BadKey);
        }
        Ok(AeadKey(match algorithm {
            AeadAlgorithm::Aes128Gcm | AeadAlgorithm::Aes256Gcm => Key::Gcm(Box::new(gcm::GcmKey::new(key))),
            AeadAlgorithm::ChaCha20Poly1305 => Key::ChaCha(chacha20::key_words(key)),
        }))
    }

    /// Cifra `data` en su sitio y devuelve la etiqueta. `aad` se autentica, pero no se cifra.
    ///
    /// # Panics
    ///
    /// Si `data` pasa de 64 GiB: el contador de bloques, de 32 bits, volvería a empezar.
    pub fn seal(&self, nonce: &[u8; NONCE_LEN], aad: &[u8], data: &mut [u8]) -> [u8; TAG_LEN] {
        assert!(fits(data), "un mensaje de más de 64 GiB repetiría el contador");
        match &self.0 {
            Key::Gcm(key) => key.seal(nonce, aad, data),
            Key::ChaCha(key) => {
                chacha20::apply(key, nonce, 1, data);
                chacha20::tag(key, nonce, aad, data)
            }
        }
    }

    /// Comprueba la etiqueta y, solo si es correcta, descifra `data` en su sitio. Si falla, `data` queda como estaba.
    pub fn open(
        &self,
        nonce: &[u8; NONCE_LEN],
        aad: &[u8],
        data: &mut [u8],
        tag: &[u8; TAG_LEN],
    ) -> Result<(), CryptoError> {
        if !fits(data) {
            return Err(CryptoError::BadTag);
        }
        match &self.0 {
            Key::Gcm(key) => key.open(nonce, aad, data, tag),
            Key::ChaCha(key) => {
                if !crate::ct::equal(&chacha20::tag(key, nonce, aad, data), tag) {
                    return Err(CryptoError::BadTag);
                }
                chacha20::apply(key, nonce, 1, data);
                Ok(())
            }
        }
    }
}

/// El bloque 0 se reserva para la etiqueta y en GCM el contador empieza en 2: quedan 2³² − 2 bloques de 16 bytes.
fn fits(data: &[u8]) -> bool {
    data.len() as u64 <= ((1 << 32) - 2) * 16
}

/// XOR de `keystream` sobre `data`; sobra lo que sobre de `keystream`.
fn xor(data: &mut [u8], keystream: &[u8]) {
    data.iter_mut().zip(keystream).for_each(|(d, k)| *d ^= k);
}
