//! AES en los modos que piden las páginas (`crypto.subtle`): GCM con números de un solo uso y etiquetas de cualquier tamaño, CBC, CTR y el envoltorio
//! de claves de la RFC 3394. Los de TLS están en [`aead`](crate::aead).

use crate::CryptoError;
use crate::aead::aes::{Aes, PARALLEL};
use crate::aead::ghash::GhashKey;
use crate::ct;

const BLOCK: usize = 16;

/// Una clave de AES de 128, 192 o 256 bits.
///
/// ```
/// use faro_crypto::cipher::AesKey;
///
/// let key = AesKey::new(&[7; 32])?;
/// let packed = key.gcm_seal(b"un solo uso", b"a la vista", b"secreto", 16);
/// assert_eq!(packed.len(), 7 + 16);
/// assert_eq!(key.gcm_open(b"un solo uso", b"a la vista", &packed, 16)?, b"secreto");
/// # Ok::<(), faro_crypto::CryptoError>(())
/// ```
pub struct AesKey(Aes);

fn to_words(block: &[u8; BLOCK]) -> [u32; 4] {
    std::array::from_fn(|i| u32::from_le_bytes([block[4 * i], block[4 * i + 1], block[4 * i + 2], block[4 * i + 3]]))
}

fn to_bytes(words: [u32; 4]) -> [u8; BLOCK] {
    let mut out = [0; BLOCK];
    out.as_chunks_mut().0.iter_mut().zip(words).for_each(|(out, word)| *out = word.to_le_bytes());
    out
}

fn xor_words(a: [u32; 4], b: [u32; 4]) -> [u32; 4] {
    std::array::from_fn(|i| a[i] ^ b[i])
}

impl AesKey {
    /// `key` mide 16, 24 o 32 bytes.
    pub fn new(key: &[u8]) -> Result<AesKey, CryptoError> {
        if matches!(key.len(), 16 | 24 | 32) { Ok(AesKey(Aes::new(key))) } else { Err(CryptoError::BadKey) }
    }

    /// Suma a los datos la secuencia que sale de cifrar un contador tras otro. `next` da el contador del bloque que se le pida.
    fn stream(&self, data: &mut [u8], next: impl Fn(u128) -> u128) {
        for (i, chunk) in data.chunks_mut(BLOCK * PARALLEL).enumerate() {
            let blocks = std::array::from_fn(|k| to_words(&next((i * PARALLEL + k) as u128).to_be_bytes()));
            for (piece, block) in chunk.chunks_mut(BLOCK).zip(self.0.encrypt_words(&blocks)) {
                piece.iter_mut().zip(to_bytes(block)).for_each(|(d, k)| *d ^= k);
            }
        }
    }

    /// CTR: cifrar y descifrar es lo mismo. Solo cuentan los `length` bits bajos del contador, de 1 a 128, que dan la vuelta sin tocar los demás.
    ///
    /// Falla si hay más bloques que contadores distintos: repetir uno deja ver los datos.
    pub fn ctr(&self, counter: &[u8; BLOCK], length: u32, data: &[u8]) -> Result<Vec<u8>, CryptoError> {
        if !(1..=128).contains(&length) || (length < 64 && data.len().div_ceil(BLOCK) as u64 > 1 << length) {
            return Err(CryptoError::OutputTooLong);
        }
        let start = u128::from_be_bytes(*counter);
        let low = u128::MAX >> (128 - length);
        let mut out = data.to_vec();
        self.stream(&mut out, |i| (start & !low) | (start.wrapping_add(i) & low));
        Ok(out)
    }

    /// CBC con el relleno de PKCS#7.
    pub fn cbc_encrypt(&self, iv: &[u8; BLOCK], data: &[u8]) -> Vec<u8> {
        let pad = BLOCK - data.len() % BLOCK;
        let mut out = Vec::with_capacity(data.len() + pad);
        out.extend_from_slice(data);
        out.resize(data.len() + pad, pad as u8);
        let mut previous = to_words(iv);
        for block in out.as_chunks_mut().0 {
            previous = self.0.encrypt_block(xor_words(to_words(block), previous));
            *block = to_bytes(previous);
        }
        out
    }

    /// Deshace [`cbc_encrypt`](Self::cbc_encrypt).
    ///
    /// CBC no protege de cambios: quien pueda mandar datos y ver si fallan acaba leyéndolos. Aquí al menos no se tarda distinto según qué falle.
    pub fn cbc_decrypt(&self, iv: &[u8; BLOCK], data: &[u8]) -> Result<Vec<u8>, CryptoError> {
        let (blocks, rest) = data.as_chunks::<BLOCK>();
        if blocks.is_empty() || !rest.is_empty() {
            return Err(CryptoError::BadTag);
        }
        let mut out = Vec::with_capacity(data.len());
        let mut previous = to_words(iv);
        for group in blocks.chunks(PARALLEL) {
            let mut words = [[0; 4]; PARALLEL];
            words.iter_mut().zip(group).for_each(|(w, b)| *w = to_words(b));
            for (plain, block) in self.0.decrypt_words(&words).into_iter().zip(&words).take(group.len()) {
                out.extend_from_slice(&to_bytes(xor_words(plain, previous)));
                previous = *block;
            }
        }
        // El relleno: `n` veces el valor `n`, de 1 a 16. Se miran siempre los 16 últimos.
        let pad = u64::from(out[out.len() - 1]);
        let mut bad = ct::mask_eq(pad, 0) | ct::mask(17_u64.wrapping_add(!pad) >> 63);
        for (i, b) in out.iter().rev().take(BLOCK).enumerate() {
            let is_padding = ct::mask((i as u64).wrapping_sub(pad) >> 63);
            bad |= is_padding & !ct::mask_eq(u64::from(*b), pad);
        }
        if std::hint::black_box(bad) != 0 {
            return Err(CryptoError::BadTag);
        }
        out.truncate(out.len() - pad as usize);
        Ok(out)
    }

    /// La clave de GHASH y el primer contador, que es el de la etiqueta.
    fn gcm_start(&self, iv: &[u8]) -> (GhashKey, u128) {
        let ghash = GhashKey::new(u128::from_be_bytes(to_bytes(self.0.encrypt_block([0; 4]))));
        let first = if iv.len() == 12 {
            let mut block = [0; BLOCK];
            block[..12].copy_from_slice(iv);
            block[15] = 1;
            u128::from_be_bytes(block)
        } else {
            let mut hash = ghash.start();
            hash.update(iv);
            hash.finish(0, iv.len())
        };
        (ghash, first)
    }

    fn gcm_apply(&self, first: u128, data: &mut [u8]) {
        let low = u128::from(u32::MAX);
        self.stream(data, |i| (first & !low) | (first.wrapping_add(i + 1) & low));
    }

    fn gcm_tag(&self, ghash: &GhashKey, first: u128, aad: &[u8], ciphertext: &[u8]) -> [u8; BLOCK] {
        let mut hash = ghash.start();
        hash.update(aad);
        hash.update(ciphertext);
        let mask = u128::from_be_bytes(to_bytes(self.0.encrypt_block(to_words(&first.to_be_bytes()))));
        (hash.finish(aad.len(), ciphertext.len()) ^ mask).to_be_bytes()
    }

    /// GCM: los datos cifrados y detrás los primeros `tag_len` bytes de la etiqueta. `iv` no puede repetirse nunca con la misma clave.
    pub fn gcm_seal(&self, iv: &[u8], aad: &[u8], data: &[u8], tag_len: usize) -> Vec<u8> {
        let (ghash, first) = self.gcm_start(iv);
        let mut out = Vec::with_capacity(data.len() + BLOCK);
        out.extend_from_slice(data);
        self.gcm_apply(first, &mut out);
        let tag = self.gcm_tag(&ghash, first, aad, &out);
        out.extend_from_slice(&tag[..tag_len.min(BLOCK)]);
        out
    }

    /// Comprueba y descifra lo de [`gcm_seal`](Self::gcm_seal).
    pub fn gcm_open(&self, iv: &[u8], aad: &[u8], data: &[u8], tag_len: usize) -> Result<Vec<u8>, CryptoError> {
        let tag_len = tag_len.min(BLOCK);
        let at = data.len().checked_sub(tag_len).ok_or(CryptoError::BadTag)?;
        let (ciphertext, tag) = data.split_at(at);
        let (ghash, first) = self.gcm_start(iv);
        if !ct::equal(&self.gcm_tag(&ghash, first, aad, ciphertext)[..tag_len], tag) {
            return Err(CryptoError::BadTag);
        }
        let mut out = ciphertext.to_vec();
        self.gcm_apply(first, &mut out);
        Ok(out)
    }

    /// Envuelve una clave (RFC 3394). Mide un múltiplo de 8 bytes, y al menos 16.
    pub fn wrap(&self, data: &[u8]) -> Result<Vec<u8>, CryptoError> {
        let (halves, rest) = data.as_chunks::<8>();
        if halves.len() < 2 || !rest.is_empty() {
            return Err(CryptoError::BadKey);
        }
        let mut halves: Vec<u64> = halves.iter().map(|h| u64::from_be_bytes(*h)).collect();
        let mut check = WRAP_CHECK;
        for turn in 0..6 {
            for i in 0..halves.len() {
                let block = u128::from(check) << 64 | u128::from(halves[i]);
                let block = u128::from_be_bytes(to_bytes(self.0.encrypt_block(to_words(&block.to_be_bytes()))));
                check = (block >> 64) as u64 ^ (turn * halves.len() + i + 1) as u64;
                halves[i] = block as u64;
            }
        }
        Ok(std::iter::once(check).chain(halves).flat_map(u64::to_be_bytes).collect())
    }

    /// Deshace [`wrap`](Self::wrap), y falla si no salió de esta misma clave.
    pub fn unwrap(&self, data: &[u8]) -> Result<Vec<u8>, CryptoError> {
        let (halves, rest) = data.as_chunks::<8>();
        if halves.len() < 3 || !rest.is_empty() {
            return Err(CryptoError::BadTag);
        }
        let mut check = u64::from_be_bytes(halves[0]);
        let mut halves: Vec<u64> = halves[1..].iter().map(|h| u64::from_be_bytes(*h)).collect();
        for turn in (0..6).rev() {
            for i in (0..halves.len()).rev() {
                let block = u128::from(check ^ (turn * halves.len() + i + 1) as u64) << 64 | u128::from(halves[i]);
                let block = self.0.decrypt_words(&[to_words(&block.to_be_bytes()); PARALLEL])[0];
                let block = u128::from_be_bytes(to_bytes(block));
                check = (block >> 64) as u64;
                halves[i] = block as u64;
            }
        }
        if !ct::equal(&check.to_be_bytes(), &WRAP_CHECK.to_be_bytes()) {
            return Err(CryptoError::BadTag);
        }
        Ok(halves.into_iter().flat_map(u64::to_be_bytes).collect())
    }
}

/// Lo que tiene que aparecer al desenvolver.
const WRAP_CHECK: u64 = 0xa6a6_a6a6_a6a6_a6a6;

#[cfg(test)]
mod tests {
    use super::*;
    use crate::testing::{array, hex};

    const PLAIN: &str = "6bc1bee22e409f96e93d7e117393172aae2d8a571e03ac9c9eb76fac45af8e51\
                         30c81c46a35ce411e5fbc1191a0a52eff69f2445df4f9b17ad2b417be66c3710";
    const KEYS: [&str; 3] = [
        "2b7e151628aed2a6abf7158809cf4f3c",
        "8e73b0f7da0e6452c810f32b809079e562f8ead2522c6b7b",
        "603deb1015ca71be2b73aef0857d77811f352c073b6108d72d9810a30914dff4",
    ];

    /// NIST SP 800-38A, F.2 y F.5.
    #[test]
    fn vectores_de_cbc_y_ctr() {
        let cbc = [
            "7649abac8119b246cee98e9b12e9197d5086cb9b507219ee95db113a917678b2\
             73bed6b8e3c1743b7116e69e222295163ff1caa1681fac09120eca307586e1a7",
            "4f021db243bc633d7178183a9fa071e8b4d9ada9ad7dedf4e5e738763f69145a\
             571b242012fb7ae07fa9baac3df102e008b0e27988598881d920a9e64f5615cd",
            "f58c4c04d6e5f1ba779eabfb5f7bfbd69cfc4e967edb808d679f777bc6702c7d\
             39f23369a9d9bacfa530e26304231461b2eb05e2c39be9fcda6c19078c6a9d1b",
        ];
        let ctr = [
            "874d6191b620e3261bef6864990db6ce9806f66b7970fdff8617187bb9fffdff\
             5ae4df3edbd5d35e5b4f09020db03eab1e031dda2fbe03d1792170a0f3009cee",
            "1abc932417521ca24f2b0459fe7e6e0b090339ec0aa6faefd5ccc2c6f4ce8e94\
             1e36b26bd1ebc670d1bd1d665620abf74f78a7f6d29809585a97daec58c6b050",
            "601ec313775789a5b7a7f504bbf3d228f443e3ca4d62b59aca84e990cacaf5c5\
             2b0930daa23de94ce87017ba2d84988ddfc9c58db67aada613c2dd08457941a6",
        ];
        let iv = array("000102030405060708090a0b0c0d0e0f");
        let counter = array("f0f1f2f3f4f5f6f7f8f9fafbfcfdfeff");
        for ((key, cbc), ctr) in KEYS.iter().zip(cbc).zip(ctr) {
            let key = AesKey::new(&hex(key)).unwrap();
            let packed = key.cbc_encrypt(&iv, &hex(PLAIN));
            assert_eq!(packed[..64], hex(cbc));
            assert_eq!(key.cbc_decrypt(&iv, &packed).unwrap(), hex(PLAIN));
            assert_eq!(key.ctr(&counter, 128, &hex(PLAIN)).unwrap(), hex(ctr));
        }
        assert!(AesKey::new(&[0; 20]).is_err());
    }

    #[test]
    fn el_relleno_de_cbc() {
        let key = AesKey::new(&[1; 16]).unwrap();
        for len in 0..70 {
            let data: Vec<u8> = (0..len).collect();
            let packed = key.cbc_encrypt(&[9; 16], &data);
            assert_eq!(packed.len(), data.len() / 16 * 16 + 16);
            assert_eq!(key.cbc_decrypt(&[9; 16], &packed).unwrap(), data);
        }
        // Cambiar el vector inicial cambia el último byte del único bloque: así se prueban todos los rellenos.
        let packed = key.cbc_encrypt(&[0; 16], &[0; 15]);
        let good: Vec<u8> = (0..=255_u8)
            .filter(|x| key.cbc_decrypt(&array(&format!("{}{x:02x}", "00".repeat(15))), &packed).is_ok())
            .collect();
        assert_eq!(good, [0]);
        let whole = key.cbc_encrypt(&[0; 16], &[]);
        assert_eq!(key.cbc_decrypt(&[1; 16], &whole), Err(CryptoError::BadTag));
        for bad in [0x11_u8, 0xff, 0x80] {
            let iv = [bad ^ 16; 16];
            assert_eq!(key.cbc_decrypt(&iv, &whole), Err(CryptoError::BadTag), "{bad}");
        }
        assert!(key.cbc_decrypt(&[0; 16], &[]).is_err() && key.cbc_decrypt(&[0; 16], &[0; 17]).is_err());
    }

    #[test]
    fn el_contador_da_la_vuelta_en_sus_bits() {
        let key = AesKey::new(&[3; 16]).unwrap();
        let zeros = [0; 32];
        let out = key.ctr(&array("aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaff"), 8, &zeros).unwrap();
        assert_eq!(out[16..], key.ctr(&array("aaaaaaaaaaaaaaaaaaaaaaaaaaaaaa00"), 128, &zeros[..16]).unwrap());
        assert!(key.ctr(&[0; 16], 1, &zeros).is_ok() && key.ctr(&[0; 16], 1, &[0; 33]).is_err());
        assert!(key.ctr(&[0; 16], 0, &[]).is_err() && key.ctr(&[0; 16], 129, &[]).is_err());
    }

    /// Casos 5, 6, 11, 12, 17 y 18 de «The Galois/Counter Mode of Operation»: números de un solo uso de 8 y de 60 bytes.
    #[test]
    fn gcm_con_otros_tamanos() {
        let plain = hex("d9313225f88406e5a55909c5aff5269a86a7a9531534f7da2e4c303d8a318a72\
                         1c3c0c95956809532fcf0e2449a6b525b16aedf5aa0de657ba637b39");
        let aad = hex("feedfacedeadbeeffeedfacedeadbeefabaddad2");
        let long = hex("9313225df88406e555909c5aff5269aa6a7a9538534f7da1e4c303d2a318a728\
                        c3c0c95156809539fcf0e2429a6b525416aedbf5a0de6a57a637b39b");
        let key = hex("feffe9928665731c6d6a8f9467308308feffe9928665731c6d6a8f9467308308");
        for (size, iv, start, tag) in [
            (16, &hex("cafebabefacedbad"), "61353b4c2806934a", "3612d2e79e3b0785561be14aaca2fccb"),
            (16, &long, "8ce24998625615b6", "619cc5aefffe0bfa462af43c1699d050"),
            (24, &hex("cafebabefacedbad"), "0f10f599ae14a154", "65dcc57fcf623a24094fcca40d3533f8"),
            (24, &long, "d27e88681ce3243c", "dcf566ff291c25bbb8568fc3d376a6d9"),
            (32, &hex("cafebabefacedbad"), "c3762df1ca787d32", "3a337dbf46a792c45e454913fe2ea8f2"),
            (32, &long, "5a8def2f0c9e53f1", "a44a8266ee1c8eb0c8b5d4cf5ae9f19a"),
        ] {
            let key = AesKey::new(&key[..size]).unwrap();
            let packed = key.gcm_seal(iv, &aad, &plain, 16);
            assert_eq!((&packed[..8], &packed[60..]), (&hex(start)[..], &hex(tag)[..]), "{size} {}", iv.len());
            assert_eq!(key.gcm_open(iv, &aad, &packed, 16).unwrap(), plain);
            let short = key.gcm_seal(iv, &aad, &plain, 12);
            assert_eq!((short.len(), &short[..]), (72, &packed[..72]));
            assert_eq!(key.gcm_open(iv, &aad, &short, 12).unwrap(), plain);
            assert_eq!(key.gcm_open(iv, &aad[1..], &packed, 16), Err(CryptoError::BadTag));
            assert_eq!(key.gcm_open(iv, &aad, &[1; 9], 16), Err(CryptoError::BadTag));
        }
    }

    /// RFC 3394, 4.1 a 4.6.
    #[test]
    fn vectores_del_envoltorio_de_claves() {
        let secret = "000102030405060708090a0b0c0d0e0f101112131415161718191a1b1c1d1e1f";
        let data = hex("00112233445566778899aabbccddeeff000102030405060708090a0b0c0d0e0f");
        for (size, len, expected) in [
            (16, 16, "1fa68b0a8112b447aef34bd8fb5a7b829d3e862371d2cfe5"),
            (24, 16, "96778b25ae6ca435f92b5b97c050aed2468ab8a17ad84e5d"),
            (32, 16, "64e8c3f9ce0f5ba263e9777905818a2a93c8191e7d6e8ae7"),
            (24, 24, "031d33264e15d33268f24ec260743edce1c6c7ddee725a936ba814915c6762d2"),
            (32, 24, "a8f9bc1612c68b3ff6e6f4fbe30e71e4769c8b80a32cb8958cd5d17d6b254da1"),
            (32, 32, "28c9f404c4b810f4cbccb35cfb87f8263f5786e2d80ed326cbc7f0e71a99f43bfb988b9b7a02dd21"),
        ] {
            let key = AesKey::new(&hex(secret)[..size]).unwrap();
            let packed = key.wrap(&data[..len]).unwrap();
            assert_eq!(packed, hex(expected));
            assert_eq!(key.unwrap(&packed).unwrap(), data[..len]);
            let mut bad = packed.clone();
            bad[9] ^= 1;
            assert_eq!(key.unwrap(&bad), Err(CryptoError::BadTag));
        }
        let key = AesKey::new(&[0; 16]).unwrap();
        assert!(key.wrap(&[0; 8]).is_err() && key.wrap(&[0; 17]).is_err() && key.unwrap(&[0; 16]).is_err());
    }
}
