//! Primitivas criptográficas para TLS y para `crypto.subtle`, escritas desde cero.
//!
//! # Esto no está auditado
//!
//! Es una implementación **didáctica**. Está contrastada con los vectores de las RFC y del NIST y con miles de casos de OpenSSL, pero
//! nadie independiente la ha revisado. Sirve para estudiar cómo funciona cada pieza y para navegar por páginas públicas. No es para
//! proteger nada que importe.
//!
//! # Qué hay
//!
//! | Módulo | Contenido |
//! |---|---|
//! | [`hash`] | SHA-256, SHA-384 y SHA-512; SHA-1 solo para lo antiguo |
//! | [`kdf`] | HMAC, HKDF, PBKDF2 y la PRF de TLS 1.2 |
//! | [`aead`] | AES-128 y AES-256 en GCM, y ChaCha20-Poly1305 |
//! | [`cipher`] | AES en CBC, CTR, GCM con cualquier tamaño, y el envoltorio de claves |
//! | [`x25519`] | Intercambio de claves X25519 |
//! | [`nist`] | ECDH y ECDSA en P-256 y P-384 |
//! | [`ed25519`] | Firmas Ed25519 |
//! | [`rsa`] | Claves RSA, firmas PKCS#1 v1.5 y PSS, y cifrado OAEP |
//! | [`pkcs`] | Las claves en DER: SPKI y PKCS#8 |
//! | [`mlkem`] | ML-KEM-768, la mitad poscuántica del intercambio híbrido |
//!
//! ```
//! use faro_crypto::hash::HashAlgorithm;
//!
//! let resumen = HashAlgorithm::Sha256.digest(b"abc");
//! assert_eq!(resumen[..4], [0xba, 0x78, 0x16, 0xbf]);
//! ```
//!
//! # Tiempo constante: hasta dónde llega
//!
//! Lo que tarda una operación, o qué línea de la caché toca, puede revelar una clave. El código que maneja secretos no tiene ramas ni
//! índices que dependan de ellos: AES es un circuito sobre bits, no una tabla; las multiplicaciones en las curvas leen la tabla entera; las
//! decisiones se toman con máscaras. No se cuida el tiempo donde no hay nada secreto: comprobar firmas y leer claves públicas.
//!
//! Tres cosas quedan fuera del alcance de un programa en Rust sin `unsafe` ni ensamblador:
//!
//! - **El compilador no promete nada.** Puede convertir una máscara en un salto si cree que es más rápido. `std::hint::black_box` se
//!   lo pone difícil y hoy funciona, pero no es una garantía del lenguaje.
//! - **El procesador tampoco.** Se supone que sumar, multiplicar y desplazar tarda siempre igual. En los de 64 bits actuales es así.
//! - **Las claves no se borran de la memoria.** Rust copia los valores al moverlos y puede eliminar una escritura que nadie lee. Las
//!   efímeras viven lo que dura la conexión, y después su memoria se reutiliza sin limpiarla.
//!
//! # Qué no hay
//!
//! RC4, 3DES y MD5; el cifrado RSA de PKCS#1 v1.5; P-521, X448, Ed448 y las curvas Brainpool; los puntos comprimidos de las curvas de NIST;
//! instrucciones de AES del procesador, que exigirían `unsafe`. RSA se calcula en tiempo constante, pero no se *ciega* (multiplicar por un número al
//! azar antes de elevar), que protegería además de quien mida el consumo.

pub mod aead;
mod bignum;
pub mod cipher;
mod ct;
mod curve;
mod error;
pub mod hash;
pub mod kdf;
pub mod mlkem;
mod modulus;
pub mod pkcs;
mod random;
pub mod rsa;

pub use ct::equal as constant_time_eq;
pub use curve::{ed25519, nist, x25519};
pub use error::CryptoError;
pub use nist::{NistCurve, NistPrivateKey, NistPublicKey};
pub use random::{Random, SystemRandom};

#[cfg(test)]
mod testing {
    pub(crate) fn hex(text: &str) -> Vec<u8> {
        assert!(text.len().is_multiple_of(2), "faltan cifras: {text}");
        (0..text.len()).step_by(2).map(|i| u8::from_str_radix(&text[i..i + 2], 16).unwrap()).collect()
    }

    pub(crate) fn array<const N: usize>(text: &str) -> [u8; N] {
        hex(text).try_into().unwrap()
    }
}
