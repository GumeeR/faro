//! Azar que nadie de fuera puede adivinar, para las máscaras y las claves de WebSocket.

use std::collections::hash_map::RandomState;
use std::fs::File;
use std::hash::BuildHasher;
use std::io::Read;

/// Llena `out`. Si el sistema no tiene `/dev/urandom`, recurre a las claves con las que la biblioteca estándar protege sus tablas, que salen
/// del mismo sitio.
pub(crate) fn fill(out: &mut [u8]) {
    if File::open("/dev/urandom").and_then(|mut source| source.read_exact(out)).is_ok() {
        return;
    }
    for (i, chunk) in out.chunks_mut(8).enumerate() {
        let bytes = RandomState::new().hash_one(i).to_ne_bytes();
        chunk.copy_from_slice(&bytes[..chunk.len()]);
    }
}
