//! Autenticación con clave y derivación de claves: HMAC, HKDF, PBKDF2 y la PRF de TLS 1.2.

use crate::CryptoError;
use crate::hash::{Digest, HashAlgorithm, Hasher};

/// HMAC (RFC 2104): un resumen que solo puede calcular quien tiene la clave.
///
/// Clonarlo después de [`Hmac::new`] ahorra volver a procesar la clave, que es la mitad del trabajo con mensajes cortos.
///
/// ```
/// use faro_crypto::{hash::HashAlgorithm, kdf::Hmac};
///
/// let mut mac = Hmac::new(HashAlgorithm::Sha256, b"clave");
/// mac.update(b"mensaje");
/// assert_eq!(mac.finish().len(), 32);
/// ```
#[derive(Clone)]
pub struct Hmac {
    inner: Hasher,
    outer: Hasher,
}

impl Hmac {
    /// Prepara la clave, de cualquier longitud.
    pub fn new(algorithm: HashAlgorithm, key: &[u8]) -> Hmac {
        let mut block = [0; 128];
        let block = &mut block[..algorithm.block_len()];
        if key.len() > block.len() {
            block[..algorithm.output_len()].copy_from_slice(&algorithm.digest(key));
        } else {
            block[..key.len()].copy_from_slice(key);
        }
        let (mut inner, mut outer) = (Hasher::new(algorithm), Hasher::new(algorithm));
        block.iter_mut().for_each(|b| *b ^= 0x36);
        inner.update(block);
        block.iter_mut().for_each(|b| *b ^= 0x36 ^ 0x5c);
        outer.update(block);
        Hmac { inner, outer }
    }

    /// Añade datos.
    pub fn update(&mut self, data: &[u8]) {
        self.inner.update(data);
    }

    /// El código de autenticación.
    pub fn finish(mut self) -> Digest {
        self.outer.update(&self.inner.finish());
        self.outer.finish()
    }

    /// El código de unos datos que ya están enteros, en varias partes.
    pub fn mac(algorithm: HashAlgorithm, key: &[u8], parts: &[&[u8]]) -> Digest {
        Hmac::new(algorithm, key).mac_parts(parts)
    }

    fn mac_parts(&self, parts: &[&[u8]]) -> Digest {
        let mut mac = self.clone();
        parts.iter().for_each(|part| mac.update(part));
        mac.finish()
    }
}

/// `HKDF-Extract` (RFC 5869, 2.2): concentra un secreto con forma, como un punto de una curva, en una clave uniforme.
pub fn hkdf_extract(algorithm: HashAlgorithm, salt: &[u8], secret: &[u8]) -> Digest {
    Hmac::mac(algorithm, salt, &[secret])
}

/// `HKDF-Expand` (RFC 5869, 2.3): de una clave uniforme, tantas como hagan falta. `info` va en partes y dice para qué es cada una.
///
/// Falla si se piden más de 255 resúmenes de salida.
pub fn hkdf_expand(algorithm: HashAlgorithm, key: &[u8], info: &[&[u8]], out: &mut [u8]) -> Result<(), CryptoError> {
    let keyed = Hmac::new(algorithm, key);
    let mut previous: Option<Digest> = None;
    for (i, chunk) in out.chunks_mut(algorithm.output_len()).enumerate() {
        let counter = u8::try_from(i + 1).map_err(|_| CryptoError::OutputTooLong)?;
        let mut mac = keyed.clone();
        if let Some(previous) = &previous {
            mac.update(previous);
        }
        info.iter().for_each(|part| mac.update(part));
        mac.update(&[counter]);
        let block = mac.finish();
        chunk.copy_from_slice(&block[..chunk.len()]);
        previous = Some(block);
    }
    Ok(())
}

/// PBKDF2 con HMAC (RFC 8018, 5.2): de una contraseña, una clave, gastando a propósito `iterations` vueltas por cada bloque de salida.
///
/// Con cientos de miles de vueltas tarda. Cada mil se pregunta a `stop` si se deja, y entonces devuelve falso y `out` no sirve.
pub fn pbkdf2(
    algorithm: HashAlgorithm,
    password: &[u8],
    salt: &[u8],
    iterations: u32,
    out: &mut [u8],
    stop: &dyn Fn() -> bool,
) -> bool {
    let keyed = Hmac::new(algorithm, password);
    for (i, chunk) in out.chunks_mut(algorithm.output_len()).enumerate() {
        let mut block = keyed.mac_parts(&[salt, &(i as u32).wrapping_add(1).to_be_bytes()]);
        let mut sum = block.to_vec();
        for turn in 1..iterations {
            if turn % 1024 == 0 && stop() {
                return false;
            }
            block = keyed.mac_parts(&[&block]);
            sum.iter_mut().zip(&*block).for_each(|(s, b)| *s ^= b);
        }
        chunk.copy_from_slice(&sum[..chunk.len()]);
    }
    true
}

/// La función pseudoaleatoria de TLS 1.2 (RFC 5246, 5). Las partes de `seed` se concatenan.
pub fn tls12_prf(algorithm: HashAlgorithm, secret: &[u8], label: &[u8], seed: &[&[u8]], out: &mut [u8]) {
    let keyed = Hmac::new(algorithm, secret);
    let seed: Vec<&[u8]> = [label].into_iter().chain(seed.iter().copied()).collect();
    let mut a = keyed.mac_parts(&seed);
    for chunk in out.chunks_mut(algorithm.output_len()) {
        let mut mac = keyed.clone();
        mac.update(&a);
        seed.iter().for_each(|part| mac.update(part));
        chunk.copy_from_slice(&mac.finish()[..chunk.len()]);
        a = keyed.mac_parts(&[&a]);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::testing::hex;

    #[test]
    fn hmac_de_la_rfc_4231() {
        let mac = |key: &[u8], data: &[u8]| Hmac::mac(HashAlgorithm::Sha256, key, &[data]);
        assert_eq!(
            mac(&[0x0b; 20], b"Hi There")[..],
            hex("b0344c61d8db38535ca8afceaf0bf12b881dc200c9833da726e9376c2e32cff7")
        );
        assert_eq!(
            mac(b"Jefe", b"what do ya want for nothing?")[..],
            hex("5bdcc146bf60754e6a042426089575c75a003f089d2739839dec58b964ec3843")
        );
        assert_eq!(
            mac(&[0xaa; 131], b"Test Using Larger Than Block-Size Key - Hash Key First")[..],
            hex("60e431591ee0b67f0d8a26aacbf5b77f8e0bc6213728c5140546040f0ee37f54")
        );
    }

    #[test]
    fn hkdf_de_la_rfc_5869() {
        let algorithm = HashAlgorithm::Sha256;
        let prk = hkdf_extract(algorithm, &hex("000102030405060708090a0b0c"), &[0x0b; 22]);
        assert_eq!(prk[..], hex("077709362c2e32df0ddc3f0dc47bba6390b6c73bb50f9c3122ec844ad7c2b3e5"));
        let mut okm = [0; 42];
        hkdf_expand(algorithm, &prk, &[&hex("f0f1f2f3f4"), &hex("f5f6f7f8f9")], &mut okm).unwrap();
        assert_eq!(
            okm[..],
            hex("3cb25f25faacd57a90434f64d0362f2a2d2d0a90cf1a5a4c5db02d56ecc4c5bf34007208d5b887185865")
        );
        // Caso 3: sin sal ni contexto.
        let prk = hkdf_extract(algorithm, b"", &[0x0b; 22]);
        hkdf_expand(algorithm, &prk, &[], &mut okm).unwrap();
        assert_eq!(
            okm[..],
            hex("8da4e775a563c18f715f802a063c5a31b8a11f5c5ee1879ec3454e5f3c738d2d9d201395faa4b61a96c8")
        );
    }

    #[test]
    fn hkdf_no_da_mas_de_255_bloques() {
        let expand = |n| hkdf_expand(HashAlgorithm::Sha256, &[1; 32], &[], &mut vec![0; n]);
        assert_eq!(expand(255 * 32), Ok(()));
        assert_eq!(expand(255 * 32 + 1), Err(CryptoError::OutputTooLong));
    }

    /// RFC 6070 (SHA-1) y RFC 7914, 11 (SHA-256).
    #[test]
    fn vectores_de_pbkdf2() {
        use HashAlgorithm::{Sha1, Sha256};
        for (algorithm, password, salt, iterations, expected) in [
            (Sha1, "password", "salt", 1, "0c60c80f961f0e71f3a9b524af6012062fe037a6"),
            (Sha1, "password", "salt", 4096, "4b007901b765489abead49d926f721d065a429c1"),
            (
                Sha1,
                "passwordPASSWORDpassword",
                "saltSALTsaltSALTsaltSALTsaltSALTsalt",
                4096,
                "3d2eec4fe41c849b80c8d83662c0e44a8b291a964cf2f07038",
            ),
            (Sha1, "pass\0word", "sa\0lt", 4096, "56fa6aa75548099dcc37d7f03425e0c3"),
            (
                Sha256,
                "passwd",
                "salt",
                1,
                "55ac046e56e3089fec1691c22544b605f94185216dde0465e68b9d57c20dacbc\
                 49ca9cccf179b645991664b39d77ef317c71b845b1e30bd509112041d3a19783",
            ),
            (
                Sha256,
                "Password",
                "NaCl",
                80000,
                "4ddcd8f60b98be21830cee5ef22701f9641a4418d04c0414aeff08876b34ab56\
                 a1d425a1225833549adb841b51c9b3176a272bdebba1d078478f62b397f33c8d",
            ),
        ] {
            let expected = hex(expected.get(..expected.len() / 2 * 2).unwrap());
            let mut out = vec![0; expected.len()];
            assert!(pbkdf2(algorithm, password.as_bytes(), salt.as_bytes(), iterations, &mut out, &|| false));
            assert_eq!(out, expected, "{password} {iterations}");
        }
        assert!(!pbkdf2(Sha256, b"", b"", 5000, &mut [0; 8], &|| true));
    }
}
