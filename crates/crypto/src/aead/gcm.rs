//! AES en modo Galois/contador (NIST SP 800-38D).

use super::aes::{Aes, PARALLEL};
use super::ghash::GhashKey;
use super::xor;
use crate::CryptoError;

/// El contador ocupa los 4 últimos bytes del bloque. El valor 1 es el de la etiqueta; los datos empiezan en el 2.
const TAG_COUNTER: u32 = 1;

pub(super) struct GcmKey {
    aes: Aes,
    ghash: GhashKey,
}

impl GcmKey {
    pub(super) fn new(key: &[u8]) -> GcmKey {
        let aes = Aes::new(key);
        let h = to_bytes(aes.encrypt_words(&[[0; 4]; PARALLEL])[0]);
        GcmKey { aes, ghash: GhashKey::new(u128::from_be_bytes(h)) }
    }

    pub(super) fn seal(&self, nonce: &[u8; 12], aad: &[u8], data: &mut [u8]) -> [u8; 16] {
        let mask = self.apply(nonce, data);
        self.tag(mask, aad, data)
    }

    pub(super) fn open(
        &self,
        nonce: &[u8; 12],
        aad: &[u8],
        data: &mut [u8],
        tag: &[u8; 16],
    ) -> Result<(), CryptoError> {
        let mask = self.apply(nonce, &mut []);
        if !crate::ct::equal(&self.tag(mask, aad, data), tag) {
            return Err(CryptoError::BadTag);
        }
        self.apply(nonce, data);
        Ok(())
    }

    fn tag(&self, mask: [u8; 16], aad: &[u8], ciphertext: &[u8]) -> [u8; 16] {
        let mut ghash = self.ghash.start();
        ghash.update(aad);
        ghash.update(ciphertext);
        (ghash.finish(aad.len(), ciphertext.len()) ^ u128::from_be_bytes(mask)).to_be_bytes()
    }

    /// Cifra o descifra `data`, que es lo mismo, y devuelve el bloque que enmascara la etiqueta.
    fn apply(&self, nonce: &[u8; 12], data: &mut [u8]) -> [u8; 16] {
        let word = |i: usize| u32::from_le_bytes([nonce[i], nonce[i + 1], nonce[i + 2], nonce[i + 3]]);
        let nonce = [word(0), word(4), word(8)];
        let mut counter = TAG_COUNTER;
        let mut next = || {
            let blocks =
                std::array::from_fn(|i| [nonce[0], nonce[1], nonce[2], counter.wrapping_add(i as u32).swap_bytes()]);
            counter = counter.wrapping_add(PARALLEL as u32);
            let mut keystream = [0; 16 * PARALLEL];
            for (out, block) in keystream.as_chunks_mut().0.iter_mut().zip(self.aes.encrypt_words(&blocks)) {
                *out = to_bytes(block);
            }
            keystream
        };
        // El primer bloque de la primera tanda es el de la etiqueta; los demás ya cifran datos.
        let first = next();
        let (mask, rest) = first.split_first_chunk().expect("una tanda tiene varios bloques");
        let (head, tail) = data.split_at_mut(data.len().min(rest.len()));
        xor(head, rest);
        for chunk in tail.chunks_mut(16 * PARALLEL) {
            xor(chunk, &next());
        }
        *mask
    }
}

fn to_bytes(block: [u32; 4]) -> [u8; 16] {
    let mut out = [0; 16];
    out.as_chunks_mut().0.iter_mut().zip(block).for_each(|(out, word)| *out = word.to_le_bytes());
    out
}

#[cfg(test)]
mod tests {
    use crate::aead::{AeadAlgorithm, AeadKey};
    use crate::testing::hex;

    /// Casos 3, 4 y 16 de «The Galois/Counter Mode of Operation» (McGrew y Viega), que NIST adoptó.
    #[test]
    fn vectores_de_gcm() {
        let plaintext = hex("d9313225f88406e5a55909c5aff5269a86a7a9531534f7da2e4c303d8a318a72\
                             1c3c0c95956809532fcf0e2449a6b525b16aedf5aa0de657ba637b391aafd255");
        let aad = hex("feedfacedeadbeeffeedfacedeadbeefabaddad2");
        let nonce = hex("cafebabefacedbaddecaf888").try_into().unwrap();
        let key = "feffe9928665731c6d6a8f9467308308";
        for (algorithm, key, len, aad, ciphertext, tag) in [
            (
                AeadAlgorithm::Aes128Gcm,
                key.to_owned(),
                64,
                &[][..],
                "42831ec2217774244b7221b784d0d49ce3aa212f2c02a4e035c17e2329aca12e\
                 21d514b25466931c7d8f6a5aac84aa051ba30b396a0aac973d58e091473f5985",
                "4d5c2af327cd64a62cf35abd2ba6fab4",
            ),
            (
                AeadAlgorithm::Aes128Gcm,
                key.to_owned(),
                60,
                &aad,
                "42831ec2217774244b7221b784d0d49ce3aa212f2c02a4e035c17e2329aca12e\
                 21d514b25466931c7d8f6a5aac84aa051ba30b396a0aac973d58e091",
                "5bc94fbc3221a5db94fae95ae7121a47",
            ),
            (
                AeadAlgorithm::Aes256Gcm,
                key.repeat(2),
                60,
                &aad,
                "522dc1f099567d07f47f37a32a84427d643a8cdcbfe5c0c97598a2bd2555d1aa\
                 8cb08e48590dbb3da7b08b1056828838c5f61e6393ba7a0abcc9f662",
                "76fc6ece0f4e1768cddf8853bb2d551b",
            ),
        ] {
            let key = AeadKey::new(algorithm, &hex(&key)).unwrap();
            let mut data = plaintext[..len].to_vec();
            assert_eq!(key.seal(&nonce, aad, &mut data)[..], hex(tag));
            assert_eq!(data, hex(ciphertext));
            key.open(&nonce, aad, &mut data, &hex(tag).try_into().unwrap()).unwrap();
            assert_eq!(data, plaintext[..len]);
        }
    }
}
