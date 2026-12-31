//! Cómo se rellena un mensaje hasta el tamaño del módulo: lo que hace seguro a RSA.

use crate::ct;
use crate::hash::{HashAlgorithm, Hasher};

/// MGF1: suma a `data` una secuencia que sale de `seed`.
pub(super) fn mask(algorithm: HashAlgorithm, seed: &[u8], data: &mut [u8]) {
    for (i, chunk) in data.chunks_mut(algorithm.output_len()).enumerate() {
        let mut hasher = Hasher::new(algorithm);
        hasher.update(seed);
        hasher.update(&(i as u32).to_be_bytes());
        chunk.iter_mut().zip(&*hasher.finish()).for_each(|(d, m)| *d ^= m);
    }
}

/// EMSA-PKCS1-v1_5: `00 01 FF … FF 00 ‖ DigestInfo`. `None` si no cabe con los 8 bytes de relleno que se piden como mínimo.
pub(super) fn pkcs1(algorithm: HashAlgorithm, digest: &[u8], len: usize) -> Option<Vec<u8>> {
    // `DigestInfo`: el identificador del resumen en DER, con su parámetro nulo, y delante la longitud que tendrá todo.
    let prefix: &[u8] = match algorithm {
        HashAlgorithm::Sha1 => &[0x30, 0x21, 0x30, 9, 6, 5, 0x2b, 0x0e, 3, 2, 0x1a, 5, 0, 4, 20],
        HashAlgorithm::Sha256 => &[0x30, 0x31, 0x30, 13, 6, 9, 0x60, 0x86, 0x48, 1, 0x65, 3, 4, 2, 1, 5, 0, 4, 32],
        HashAlgorithm::Sha384 => &[0x30, 0x41, 0x30, 13, 6, 9, 0x60, 0x86, 0x48, 1, 0x65, 3, 4, 2, 2, 5, 0, 4, 48],
        HashAlgorithm::Sha512 => &[0x30, 0x51, 0x30, 13, 6, 9, 0x60, 0x86, 0x48, 1, 0x65, 3, 4, 2, 3, 5, 0, 4, 64],
    };
    let tail_len = 1 + prefix.len() + digest.len();
    if digest.len() != algorithm.output_len() || len < tail_len + 10 {
        return None;
    }
    let mut out = vec![0xff; len - tail_len];
    out[..2].copy_from_slice(&[0, 1]);
    out.push(0);
    out.extend_from_slice(prefix);
    out.extend_from_slice(digest);
    Some(out)
}

/// EMSA-PSS con esa sal, para un módulo de `bits` bits. `None` si no cabe.
pub(super) fn pss(algorithm: HashAlgorithm, digest: &[u8], salt: &[u8], bits: usize) -> Option<Vec<u8>> {
    let hash_len = algorithm.output_len();
    // El bloque tiene un bit menos que el módulo.
    let em_bits = bits - 1;
    let len = em_bits.div_ceil(8);
    let db_len = len.checked_sub(hash_len + 1)?;
    if digest.len() != hash_len || db_len < salt.len() + 1 {
        return None;
    }
    let mut hasher = Hasher::new(algorithm);
    hasher.update(&[0; 8]);
    hasher.update(digest);
    hasher.update(salt);
    let hash = hasher.finish();
    let mut out = vec![0; db_len];
    out[db_len - salt.len() - 1] = 1;
    out[db_len - salt.len()..].copy_from_slice(salt);
    mask(algorithm, &hash, &mut out);
    out[0] &= 0xff >> (8 * len - em_bits);
    out.extend_from_slice(&hash);
    out.push(0xbc);
    Some(out)
}

/// EME-OAEP: `00 ‖ semilla ‖ resumen de la etiqueta ‖ 00 … 00 01 ‖ mensaje`, con todo enmascarado menos el primer byte. `None` si no cabe.
pub(super) fn oaep(algorithm: HashAlgorithm, label: &[u8], message: &[u8], seed: &[u8], len: usize) -> Option<Vec<u8>> {
    let hash_len = algorithm.output_len();
    if message.len() > len.checked_sub(2 * hash_len + 2)? {
        return None;
    }
    let mut out = vec![0; len];
    let (seed_part, db) = out[1..].split_at_mut(hash_len);
    seed_part.copy_from_slice(seed);
    db[..hash_len].copy_from_slice(&algorithm.digest(label));
    let at = db.len() - message.len();
    db[at - 1] = 1;
    db[at..].copy_from_slice(message);
    mask(algorithm, seed, db);
    mask(algorithm, db, seed_part);
    Some(out)
}

/// Deshace [`oaep`]. `None` si algo no cuadra, sin que se note qué: distinguir el primer byte de lo demás basta para leer el mensaje (Manger, 2001).
pub(super) fn open_oaep(algorithm: HashAlgorithm, label: &[u8], block: &[u8]) -> Option<Vec<u8>> {
    let hash_len = algorithm.output_len();
    if block.len() < 2 * hash_len + 2 {
        return None;
    }
    let (mut seed, mut db) = (block[1..=hash_len].to_vec(), block[1 + hash_len..].to_vec());
    mask(algorithm, &db, &mut seed);
    mask(algorithm, &seed, &mut db);
    let mut good = ct::mask_eq(u64::from(block[0]), 0);
    for (a, b) in db.iter().zip(&*algorithm.digest(label)) {
        good &= ct::mask_eq(u64::from(*a), u64::from(*b));
    }
    // El primer byte que no es cero tiene que ser el 1 que separa. Se recorren todos.
    let (mut is_searching, mut at) = (u64::MAX, 0);
    for (i, b) in db.iter().enumerate().skip(hash_len) {
        let is_one = ct::mask_eq(u64::from(*b), 1);
        let is_zero = ct::mask_eq(u64::from(*b), 0);
        at |= is_searching & is_one & i as u64;
        good &= !is_searching | is_one | is_zero;
        is_searching &= is_zero;
    }
    good &= !is_searching;
    (std::hint::black_box(good) != 0).then(|| db.split_off(at as usize + 1))
}
