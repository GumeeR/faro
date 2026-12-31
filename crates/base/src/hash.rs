//! Tablas con un resumen rápido.
//!
//! El de la biblioteca estándar está pensado para que nadie pueda elegir claves que choquen, y se nota: en una página con muchas variables de CSS era una décima
//! parte del trabajo. Este mezcla de ocho en ocho octetos con una multiplicación. Sigue teniendo una semilla distinta en cada ejecución, así que una web no
//! sabe de antemano qué claves chocan; y si lo averiguara, solo se frenaría a sí misma.

use std::hash::{BuildHasher, Hasher, RandomState};
use std::sync::OnceLock;

/// Una tabla con el resumen rápido. Se crea con `default()`.
pub type HashMap<K, V> = std::collections::HashMap<K, V, FastState>;
/// Un conjunto con el resumen rápido. Se crea con `default()`.
pub type HashSet<K> = std::collections::HashSet<K, FastState>;

const FIRST: u64 = 0x9e37_79b9_7f4a_7c15;
const SECOND: u64 = 0xd6e8_feb8_6659_fd93;

/// Multiplica y junta las dos mitades del resultado: cada bit de la entrada acaba influyendo en todos.
#[inline(always)]
fn mix(a: u64, b: u64) -> u64 {
    let wide = u128::from(a) * u128::from(b);
    (wide as u64) ^ ((wide >> 64) as u64)
}

/// Crea los resúmenes de una tabla.
#[derive(Clone, Copy, Debug)]
pub struct FastState(u64);

impl Default for FastState {
    #[inline]
    fn default() -> FastState {
        static SEED: OnceLock<u64> = OnceLock::new();
        FastState(*SEED.get_or_init(|| RandomState::new().hash_one(0u8)))
    }
}

impl BuildHasher for FastState {
    type Hasher = FastHasher;

    #[inline]
    fn build_hasher(&self) -> FastHasher {
        FastHasher(self.0)
    }
}

/// Un resumen a medias.
#[derive(Clone, Debug)]
pub struct FastHasher(u64);

impl Hasher for FastHasher {
    #[inline]
    fn write(&mut self, bytes: &[u8]) {
        let (chunks, rest) = bytes.as_chunks::<8>();
        for chunk in chunks {
            self.write_u64(u64::from_le_bytes(*chunk));
        }
        if !rest.is_empty() {
            let mut last = [0; 8];
            last[..rest.len()].copy_from_slice(rest);
            self.write_u64(u64::from_le_bytes(last));
        }
        // Así `"a"` y `"a\0"` no son lo mismo.
        self.0 = self.0.wrapping_add(bytes.len() as u64);
    }

    #[inline]
    fn write_u8(&mut self, value: u8) {
        self.write_u64(value.into());
    }

    #[inline]
    fn write_u16(&mut self, value: u16) {
        self.write_u64(value.into());
    }

    #[inline]
    fn write_u32(&mut self, value: u32) {
        self.write_u64(value.into());
    }

    #[inline]
    fn write_u64(&mut self, value: u64) {
        self.0 = mix(self.0 ^ value ^ SECOND, FIRST);
    }

    #[inline]
    fn write_usize(&mut self, value: usize) {
        self.write_u64(value as u64);
    }

    #[inline]
    fn finish(&self) -> u64 {
        mix(self.0 ^ FIRST, SECOND)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reparte_bien_claves_parecidas() {
        let state = FastState::default();
        let texts = (0..20_000).map(|i| state.hash_one(format!("--color-{i}")));
        let addresses = (0..20_000u64).map(|i| state.hash_one(0x1_0000_0000 + i * 64));
        for hashes in [texts.collect::<Vec<_>>(), addresses.collect()] {
            // Una tabla usa los bits de abajo para elegir el sitio y los siete de arriba para comparar.
            for shift in [0, 57] {
                let mut counts = [0u32; 128];
                hashes.iter().for_each(|hash| counts[(hash >> shift) as usize % 128] += 1);
                assert!(counts.iter().all(|count| (80..260).contains(count)), "{shift}: {counts:?}");
            }
            let different: HashSet<u64> = hashes.iter().copied().collect();
            assert_eq!(different.len(), hashes.len());
        }
    }

    #[test]
    fn distingue_el_final() {
        let state = FastState::default();
        let all = [&b""[..], b"\0", b"\0\0", b"12345678", b"12345678\0", b"1234567"];
        let different: HashSet<u64> = all.iter().map(|bytes| state.hash_one(bytes)).collect();
        assert_eq!(different.len(), all.len());
    }
}
