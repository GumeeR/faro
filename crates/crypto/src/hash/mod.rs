//! Funciones de resumen: SHA-1, SHA-2 y, para ML-KEM, SHA-3.
//!
//! SHA-1 y SHA-2 comparten el molde (Merkle–Damgård): el mensaje se corta en bloques, cada bloque se mezcla con un estado y al final se
//! añade un relleno con la longitud. Lo único que cambia es la mezcla. Por eso hay un solo [`Hasher`], que además se elige en tiempo de
//! ejecución: TLS negocia el resumen con el servidor.

mod sha1;
mod sha2;
pub(crate) mod sha3;

use std::fmt;
use std::ops::Deref;

/// Qué función de resumen se usa.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum HashAlgorithm {
    /// SHA-1. **Rota**: se conocen mensajes distintos con el mismo resumen. Solo está para reconocer lo antiguo y para usos que no
    /// dependen de su seguridad, como el saludo de WebSocket.
    Sha1,
    /// SHA-256.
    Sha256,
    /// SHA-384: SHA-512 con otro comienzo y recortado.
    Sha384,
    /// SHA-512.
    Sha512,
}

impl HashAlgorithm {
    /// Bytes del resumen.
    pub const fn output_len(self) -> usize {
        match self {
            HashAlgorithm::Sha1 => 20,
            HashAlgorithm::Sha256 => 32,
            HashAlgorithm::Sha384 => 48,
            HashAlgorithm::Sha512 => 64,
        }
    }

    /// Bytes de cada bloque. HMAC lo necesita.
    pub const fn block_len(self) -> usize {
        match self {
            HashAlgorithm::Sha1 | HashAlgorithm::Sha256 => 64,
            HashAlgorithm::Sha384 | HashAlgorithm::Sha512 => 128,
        }
    }

    /// El resumen de unos datos que ya están enteros.
    pub fn digest(self, data: &[u8]) -> Digest {
        let mut hasher = Hasher::new(self);
        hasher.update(data);
        hasher.finish()
    }
}

/// Un resumen. Se usa como un `&[u8]` de la longitud que toque.
///
/// La comparación con `==` tarda siempre lo mismo.
#[derive(Clone, Copy)]
pub struct Digest {
    bytes: [u8; 64],
    len: usize,
}

impl Digest {
    /// Todo ceros: el punto de partida de varias derivaciones de TLS.
    pub fn zero(algorithm: HashAlgorithm) -> Digest {
        Digest { bytes: [0; 64], len: algorithm.output_len() }
    }

    /// Un secreto derivado que mide lo mismo que un resumen, para guardarlo y compararlo como tal.
    ///
    /// # Panics
    ///
    /// Si pasa de 64 bytes, que es lo que mide el mayor.
    pub fn from_bytes(value: &[u8]) -> Digest {
        let mut bytes = [0; 64];
        bytes[..value.len()].copy_from_slice(value);
        Digest { bytes, len: value.len() }
    }
}

impl Deref for Digest {
    type Target = [u8];

    fn deref(&self) -> &[u8] {
        &self.bytes[..self.len]
    }
}

impl PartialEq for Digest {
    fn eq(&self, other: &Digest) -> bool {
        crate::ct::equal(self, other)
    }
}

impl Eq for Digest {}

impl fmt::Debug for Digest {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        // Muchos resúmenes son claves: que no acaben en un registro por descuido.
        write!(f, "Digest({} bytes)", self.len)
    }
}

#[derive(Clone)]
enum State {
    Sha1([u32; 5]),
    Small([u32; 8]),
    Large([u64; 8]),
}

/// Calcula un resumen a trozos. Clonarlo permite conocer el resumen parcial y seguir añadiendo, como pide la transcripción de TLS.
///
/// ```
/// use faro_crypto::hash::{HashAlgorithm, Hasher};
///
/// let mut resumen = Hasher::new(HashAlgorithm::Sha256);
/// resumen.update(b"ho");
/// resumen.update(b"la");
/// assert!(resumen.finish() == HashAlgorithm::Sha256.digest(b"hola"));
/// ```
#[derive(Clone)]
pub struct Hasher {
    algorithm: HashAlgorithm,
    state: State,
    /// Lo que aún no completa un bloque.
    pending: [u8; 128],
    pending_len: usize,
    total: u64,
}

impl Hasher {
    /// Un resumen sin datos.
    pub fn new(algorithm: HashAlgorithm) -> Hasher {
        let state = match algorithm {
            HashAlgorithm::Sha1 => State::Sha1(sha1::INITIAL),
            HashAlgorithm::Sha256 => State::Small(sha2::initial_256()),
            HashAlgorithm::Sha384 => State::Large(sha2::INITIAL_384),
            HashAlgorithm::Sha512 => State::Large(sha2::INITIAL_512),
        };
        Hasher { algorithm, state, pending: [0; 128], pending_len: 0, total: 0 }
    }

    /// La función elegida.
    pub fn algorithm(&self) -> HashAlgorithm {
        self.algorithm
    }

    /// Añade datos.
    pub fn update(&mut self, mut data: &[u8]) {
        self.total = self.total.wrapping_add(data.len() as u64);
        let block = self.algorithm.block_len();
        if self.pending_len > 0 {
            let take = data.len().min(block - self.pending_len);
            self.pending[self.pending_len..self.pending_len + take].copy_from_slice(&data[..take]);
            self.pending_len += take;
            data = &data[take..];
            if self.pending_len < block {
                return;
            }
            let full = self.pending;
            self.compress(&full[..block]);
        }
        let whole = data.len() - data.len() % block;
        self.compress(&data[..whole]);
        self.pending_len = data.len() - whole;
        self.pending[..self.pending_len].copy_from_slice(&data[whole..]);
    }

    /// Añade el relleno y devuelve el resumen.
    pub fn finish(mut self) -> Digest {
        let block = self.algorithm.block_len();
        // Los bloques de 128 bytes llevan la longitud en 16; los de 64, en 8.
        let length_len = block / 8;
        let bits = u128::from(self.total) * 8;
        let mut tail = [0; 256];
        tail[..self.pending_len].copy_from_slice(&self.pending[..self.pending_len]);
        tail[self.pending_len] = 0x80;
        let end = if self.pending_len + 1 + length_len <= block { block } else { 2 * block };
        tail[end - length_len..end].copy_from_slice(&bits.to_be_bytes()[16 - length_len..]);
        self.compress(&tail[..end]);

        let mut bytes = [0; 64];
        match &self.state {
            State::Sha1(words) => write_words(&mut bytes, words.iter().map(|w| w.to_be_bytes())),
            State::Small(words) => write_words(&mut bytes, words.iter().map(|w| w.to_be_bytes())),
            State::Large(words) => write_words(&mut bytes, words.iter().map(|w| w.to_be_bytes())),
        }
        let len = self.algorithm.output_len();
        bytes[len..].fill(0);
        Digest { bytes, len }
    }

    fn compress(&mut self, blocks: &[u8]) {
        match &mut self.state {
            State::Sha1(state) => blocks.as_chunks().0.iter().for_each(|b| sha1::compress(state, b)),
            State::Small(state) => blocks.as_chunks().0.iter().for_each(|b| sha2::compress_256(state, b)),
            State::Large(state) => blocks.as_chunks().0.iter().for_each(|b| sha2::compress_512(state, b)),
        }
    }
}

fn write_words<const N: usize>(out: &mut [u8; 64], words: impl Iterator<Item = [u8; N]>) {
    for (chunk, word) in out.as_chunks_mut().0.iter_mut().zip(words) {
        *chunk = word;
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::testing::hex;

    #[test]
    fn vectores_de_fips_180() {
        let two_blocks = b"abcdbcdecdefdefgefghfghighijhijkijkljklmklmnlmnomnopnopq";
        for (algorithm, input, expected) in [
            (HashAlgorithm::Sha1, &b"abc"[..], "a9993e364706816aba3e25717850c26c9cd0d89d"),
            (HashAlgorithm::Sha1, two_blocks, "84983e441c3bd26ebaae4aa1f95129e5e54670f1"),
            (HashAlgorithm::Sha256, b"abc", "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad"),
            (HashAlgorithm::Sha256, b"", "e3b0c44298fc1c149afbf4c8996fb92427ae41e4649b934ca495991b7852b855"),
            (HashAlgorithm::Sha256, two_blocks, "248d6a61d20638b8e5c026930c3e6039a33ce45964ff2167f6ecedd419db06c1"),
            (
                HashAlgorithm::Sha384,
                b"abc",
                "cb00753f45a35e8bb5a03d699ac65007272c32ab0eded1631a8b605a43ff5bed8086072ba1e7cc2358baeca134c825a7",
            ),
            (
                HashAlgorithm::Sha512,
                b"abc",
                "ddaf35a193617abacc417349ae20413112e6fa4e89a97ea20a9eeee64b55d39a\
                 2192992a274fc1a836ba3c23a3feebbd454d4423643ce80e2a9ac94fa54ca49f",
            ),
        ] {
            assert_eq!(algorithm.digest(input)[..], hex(expected), "{algorithm:?} de {input:?}");
        }
    }

    #[test]
    fn un_millon_de_aes() {
        let mut hasher = Hasher::new(HashAlgorithm::Sha256);
        for _ in 0..1000 {
            hasher.update(&[b'a'; 1000]);
        }
        assert_eq!(hasher.finish()[..], hex("cdc76e5c9914fb9281a1c7e284d73e67f1809a48a497200e046d39ccc7112cd0"));
    }

    #[test]
    fn partir_los_datos_no_cambia_el_resumen() {
        faro_base::rng::check("resumen a trozos", 300, |rng| {
            let n = rng.below(600);
            let data = rng.bytes(n);
            for algorithm in [HashAlgorithm::Sha1, HashAlgorithm::Sha256, HashAlgorithm::Sha384, HashAlgorithm::Sha512]
            {
                let mut hasher = Hasher::new(algorithm);
                let mut rest = &data[..];
                while !rest.is_empty() {
                    let (head, tail) = rest.split_at(rng.below(rest.len()) + 1);
                    hasher.update(head);
                    rest = tail;
                }
                assert!(hasher.finish() == algorithm.digest(&data), "{algorithm:?}, {n} bytes");
            }
        });
    }
}
