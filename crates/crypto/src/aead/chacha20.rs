//! ChaCha20 y su unión con Poly1305 (RFC 8439).
//!
//! Solo usa sumas, XOR y giros, así que tarda lo mismo con cualquier clave sin esfuerzo alguno. Por eso los móviles sin instrucciones
//! de AES lo prefieren.

use super::poly1305::Poly1305;
use super::xor;

/// Bloques de 64 bytes que se generan a la vez. Con 8, el compilador llena los registros vectoriales sin derramarlos en la pila.
const PARALLEL: usize = 8;

/// Una palabra del estado en cada uno de los bloques.
type Wide = [u32; PARALLEL];

pub(super) fn key_words(key: &[u8]) -> [u32; 8] {
    std::array::from_fn(|i| u32::from_le_bytes([key[4 * i], key[4 * i + 1], key[4 * i + 2], key[4 * i + 3]]))
}

#[inline(always)]
fn add(a: Wide, b: Wide) -> Wide {
    std::array::from_fn(|i| a[i].wrapping_add(b[i]))
}

#[inline(always)]
fn xor_rotate(a: Wide, b: Wide, n: u32) -> Wide {
    std::array::from_fn(|i| (a[i] ^ b[i]).rotate_left(n))
}

#[inline(always)]
fn quarter_round(state: &mut [Wide; 16], a: usize, b: usize, c: usize, d: usize) {
    state[a] = add(state[a], state[b]);
    state[d] = xor_rotate(state[d], state[a], 16);
    state[c] = add(state[c], state[d]);
    state[b] = xor_rotate(state[b], state[c], 12);
    state[a] = add(state[a], state[b]);
    state[d] = xor_rotate(state[d], state[a], 8);
    state[c] = add(state[c], state[d]);
    state[b] = xor_rotate(state[b], state[c], 7);
}

/// [`PARALLEL`] bloques seguidos de la secuencia, desde el que dice `counter`.
fn keystream(key: &[u32; 8], nonce: &[u8; 12], counter: u32) -> [u8; 64 * PARALLEL] {
    let mut initial = [[0; PARALLEL]; 16];
    // «expand 32-byte k»: evita que un estado con mucha simetría la conserve.
    for (word, bytes) in initial.iter_mut().zip(b"expand 32-byte k".as_chunks().0) {
        *word = [u32::from_le_bytes(*bytes); PARALLEL];
    }
    for (word, key) in initial[4..12].iter_mut().zip(key) {
        *word = [*key; PARALLEL];
    }
    initial[12] = std::array::from_fn(|i| counter.wrapping_add(i as u32));
    for (word, bytes) in initial[13..].iter_mut().zip(nonce.as_chunks().0) {
        *word = [u32::from_le_bytes(*bytes); PARALLEL];
    }

    let mut state = initial;
    for _ in 0..10 {
        for i in 0..4 {
            quarter_round(&mut state, i, 4 + i, 8 + i, 12 + i);
        }
        for i in 0..4 {
            quarter_round(&mut state, i, 4 + (i + 1) % 4, 8 + (i + 2) % 4, 12 + (i + 3) % 4);
        }
    }

    let mut out = [0; 64 * PARALLEL];
    for (word, (state, initial)) in state.iter().zip(&initial).enumerate() {
        let sum = add(*state, *initial);
        for (block, sum) in out.as_chunks_mut::<64>().0.iter_mut().zip(sum) {
            block[4 * word..4 * word + 4].copy_from_slice(&sum.to_le_bytes());
        }
    }
    out
}

/// Cifra o descifra, que es lo mismo, empezando por el bloque `counter`.
pub(super) fn apply(key: &[u32; 8], nonce: &[u8; 12], counter: u32, data: &mut [u8]) {
    for (i, chunk) in data.chunks_mut(64 * PARALLEL).enumerate() {
        xor(chunk, &keystream(key, nonce, counter.wrapping_add((i * PARALLEL) as u32)));
    }
}

/// La etiqueta: Poly1305 con una clave nueva para cada `nonce`, sacada del bloque 0.
pub(super) fn tag(key: &[u32; 8], nonce: &[u8; 12], aad: &[u8], ciphertext: &[u8]) -> [u8; 16] {
    let block = keystream(key, nonce, 0);
    let one_time = block.first_chunk().expect("un bloque tiene más de 32 bytes");
    let mut mac = Poly1305::new(one_time);
    mac.update_padded(aad);
    mac.update_padded(ciphertext);
    let mut lengths = [0; 16];
    lengths[..8].copy_from_slice(&(aad.len() as u64).to_le_bytes());
    lengths[8..].copy_from_slice(&(ciphertext.len() as u64).to_le_bytes());
    mac.update_padded(&lengths);
    mac.finish()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::aead::{AeadAlgorithm, AeadKey};
    use crate::testing::hex;

    #[test]
    fn bloque_de_la_rfc_8439() {
        let key: Vec<u8> = (0..32).collect();
        let nonce = hex("000000090000004a00000000").try_into().unwrap();
        assert_eq!(
            keystream(&key_words(&key), &nonce, 1)[..64],
            hex("10f1e7e4d13b5915500fdd1fa32071c4c7d1f4c733c068030422aa9ac3d46c4e\
                 d2826446079faa0914c2d705d98b02a2b5129cd1de164eb9cbd083e8a2503c4e")
        );
    }

    #[test]
    fn mensaje_autenticado_de_la_rfc_8439() {
        let key: Vec<u8> = (0x80..0xa0).collect();
        let key = AeadKey::new(AeadAlgorithm::ChaCha20Poly1305, &key).unwrap();
        let nonce = hex("070000004041424344454647").try_into().unwrap();
        let aad = hex("50515253c0c1c2c3c4c5c6c7");
        let text = b"Ladies and Gentlemen of the class of '99: If I could offer you only one tip for the future, \
                     sunscreen would be it.";
        let mut data = text.to_vec();
        let tag = key.seal(&nonce, &aad, &mut data);
        assert_eq!(data[..16], hex("d31a8d34648e60db7b86afbc53ef7ec2"));
        assert_eq!(tag[..], hex("1ae10b594f09e26a7e902ecbd0600691"));
        key.open(&nonce, &aad, &mut data, &tag).unwrap();
        assert_eq!(data, text);
    }
}
