//! La mitad privada de RSA.
//!
//! Elevar al exponente secreto se hace por separado módulo cada primo (teorema chino del resto), que es cuatro veces más rápido, con la aritmética de
//! tiempo constante de [`bignum`]. Un solo error de cálculo en una de las mitades bastaría para factorizar el módulo, así que cada resultado se
//! comprueba con la clave pública antes de darlo.

use std::io;

use super::{RsaPublicKey, generate, padding, strip_zeros};
use crate::bignum::{self, Montgomery};
use crate::hash::HashAlgorithm;
use crate::{CryptoError, Random, ct};

/// Los números de una clave privada, con el byte alto primero y sin ceros delante, como en la RFC 8017, 3.2.
#[derive(Clone, Default)]
#[allow(missing_docs, reason = "los nombres son los de la norma")]
pub struct RsaParts {
    pub n: Vec<u8>,
    pub e: Vec<u8>,
    pub d: Vec<u8>,
    pub p: Vec<u8>,
    pub q: Vec<u8>,
    pub dp: Vec<u8>,
    pub dq: Vec<u8>,
    pub qi: Vec<u8>,
}

/// Una clave privada de RSA.
///
/// ```
/// use faro_crypto::{SystemRandom, hash::HashAlgorithm, rsa::RsaPrivateKey};
///
/// let mut azar = SystemRandom::new()?;
/// let clave = RsaPrivateKey::generate(1024, 65537, &mut azar, &|| false)?.expect("nadie la ha parado");
/// let resumen = HashAlgorithm::Sha256.digest(b"hola");
/// let firma = clave.sign_pkcs1(HashAlgorithm::Sha256, &resumen)?;
/// clave.public_key().verify_pkcs1(HashAlgorithm::Sha256, &resumen, &firma)?;
/// # Ok::<(), Box<dyn std::error::Error>>(())
/// ```
#[derive(Clone)]
pub struct RsaPrivateKey {
    public: RsaPublicKey,
    d: Vec<u64>,
    p: Montgomery,
    q: Montgomery,
    dp: Vec<u64>,
    dq: Vec<u64>,
    /// `q⁻¹ mod p`, en forma de Montgomery.
    qi: Vec<u64>,
}

impl RsaPrivateKey {
    /// La clave que forman esos números. Falla si no encajan entre sí. No se comprueba que `p` y `q` sean primos.
    pub fn from_parts(parts: &RsaParts) -> Result<RsaPrivateKey, CryptoError> {
        let bad = CryptoError::BadKey;
        let public = RsaPublicKey::new(&parts.n, &parts.e)?;
        let len = strip_zeros(&parts.p).len().max(strip_zeros(&parts.q).len()).div_ceil(8);
        // Los dos primos se tratan como si midieran lo mismo. Uno mucho más grande que el otro no es una clave de verdad.
        let whole = public.n.modulus().len();
        if len == 0 || 2 * len > whole + 2 {
            return Err(bad);
        }
        let read = |bytes: &[u8], len: usize| {
            let bytes = strip_zeros(bytes);
            (bytes.len() <= 8 * len).then(|| bignum::from_bytes(bytes, len)).ok_or(bad)
        };
        let (p, q) = (read(&parts.p, len)?, read(&parts.q, len)?);
        let (dp, dq, qi) = (read(&parts.dp, len)?, read(&parts.dq, len)?, read(&parts.qi, len)?);
        let d = read(&parts.d, whole)?;
        let is_small = |x: &[u64]| x[0] < 3 && x[1..].iter().all(|limb| *limb == 0);
        if p[0] & q[0] & 1 == 0 || is_small(&p) || is_small(&q) {
            return Err(bad);
        }
        let less_one = |x: &[u64]| {
            let mut out = x.to_vec();
            out[0] ^= 1;
            out
        };
        let (p_less, q_less) = (less_one(&p), less_one(&q));
        // `x · e ≡ 1` módulo cada primo menos uno: es lo que hace que elevar a `d` deshaga elevar a `e`.
        let undoes = |x: &[u64], modulus: &[u64]| {
            bignum::equal(&bignum::rem(&bignum::mul_small(x, public.exponent, 0), modulus), &[1])
        };
        let good = bignum::equal(&bignum::mul(&p, &q), public.n.modulus())
            & undoes(&d, &p_less)
            & undoes(&d, &q_less)
            & undoes(&dp, &p_less)
            & undoes(&dq, &q_less)
            & bignum::less(&dp, &p)
            & bignum::less(&dq, &q)
            & bignum::less(&qi, &p)
            & bignum::less(&d, public.n.modulus());
        let (p, q) = (Montgomery::new(p), Montgomery::new(q));
        let qi = p.encode(&qi);
        let good = good & bignum::equal(&p.decode(&p.mul(&qi, &p.encode(q.modulus()))), &[1]);
        if good == 0 {
            return Err(bad);
        }
        Ok(RsaPrivateKey { public, d, p, q, dp, dq, qi })
    }

    /// Una clave nueva de ese tamaño, entre 512 y 8192 bits y múltiplo de 8, con 3 o 65537 de exponente.
    ///
    /// Cuesta: décimas de segundo con 2048 bits y varios segundos con 8192. De vez en cuando se pregunta a `stop` si sigue haciendo falta, y si dice que
    /// no, sale `None`.
    pub fn generate(
        bits: usize,
        exponent: u32,
        random: &mut dyn Random,
        stop: &dyn Fn() -> bool,
    ) -> io::Result<Option<RsaPrivateKey>> {
        Ok(generate::parts(bits, exponent, random, stop)?
            .map(|parts| RsaPrivateKey::from_parts(&parts).expect("los números recién hechos encajan")))
    }

    /// La mitad pública.
    pub fn public_key(&self) -> &RsaPublicKey {
        &self.public
    }

    /// Sus números, para guardarla.
    pub fn parts(&self) -> RsaParts {
        let bytes = |x: &[u64]| strip_zeros(&bignum::to_bytes(x, 8 * x.len())).to_vec();
        RsaParts {
            n: self.public.modulus(),
            e: self.public.exponent(),
            d: bytes(&self.d),
            p: bytes(self.p.modulus()),
            q: bytes(self.q.modulus()),
            dp: bytes(&self.dp),
            dq: bytes(&self.dq),
            qi: bytes(&self.p.decode(&self.qi)),
        }
    }

    /// `x^d mod n`, con `x` menor que el módulo.
    fn raise(&self, x: &[u64]) -> Result<Vec<u64>, CryptoError> {
        let len = self.p.modulus().len();
        let mut wide = x.to_vec();
        wide.resize(2 * len, 0);
        let one = self.p.pow(&self.p.encode_wide(&wide), &self.dp);
        let two = self.q.decode(&self.q.pow(&self.q.encode_wide(&wide), &self.dq));
        // `two + q · ((one − two) · q⁻¹ mod p)`
        let factor = self.p.decode(&self.p.mul(&self.p.sub(&one, &self.p.encode(&two)), &self.qi));
        let mut out = bignum::mul(&factor, self.q.modulus());
        bignum::add(&mut out, &two);
        out.truncate(self.public.n.modulus().len());
        out.resize(self.public.n.modulus().len(), 0);
        let is_right = bignum::equal(&self.public.raise(&out), x);
        if is_right == 0 { Err(CryptoError::BadKey) } else { Ok(out) }
    }

    fn sign(&self, block: &[u8]) -> Result<Vec<u8>, CryptoError> {
        let value = bignum::from_bytes(block, self.public.n.modulus().len());
        Ok(bignum::to_bytes(&self.raise(&value)?, self.public.byte_len()))
    }

    /// Firma con RSASSA-PKCS1-v1_5 un mensaje del que ya se tiene el resumen. Falla si la clave es demasiado pequeña para ese resumen.
    pub fn sign_pkcs1(&self, algorithm: HashAlgorithm, digest: &[u8]) -> Result<Vec<u8>, CryptoError> {
        self.sign(&padding::pkcs1(algorithm, digest, self.public.byte_len()).ok_or(CryptoError::BadKey)?)
    }

    /// Firma con RSASSA-PSS. `salt` tiene que ser imprevisible, o estar vacía.
    pub fn sign_pss(&self, algorithm: HashAlgorithm, salt: &[u8], digest: &[u8]) -> Result<Vec<u8>, CryptoError> {
        self.sign(&padding::pss(algorithm, digest, salt, self.public.bits).ok_or(CryptoError::BadKey)?)
    }

    /// Descifra lo de [`RsaPublicKey::encrypt_oaep`].
    pub fn decrypt_oaep(&self, algorithm: HashAlgorithm, label: &[u8], data: &[u8]) -> Result<Vec<u8>, CryptoError> {
        let bad = CryptoError::BadTag;
        let len = self.public.byte_len();
        let value = bignum::from_bytes(data, self.public.n.modulus().len());
        // Lo cifrado no es secreto.
        if data.len() != len || bignum::less(&value, self.public.n.modulus()) == 0 {
            return Err(bad);
        }
        let block = bignum::to_bytes(&self.raise(&value)?, len);
        padding::open_oaep(algorithm, label, &block).ok_or(bad)
    }
}

/// Todo unos si `x` es 1.
pub(super) fn is_one(x: &[u64]) -> u64 {
    ct::mask_eq(x[1..].iter().fold(x[0] ^ 1, |acc, limb| acc | limb), 0)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::SystemRandom;

    fn key(bits: usize, exponent: u32) -> RsaPrivateKey {
        RsaPrivateKey::generate(bits, exponent, &mut SystemRandom::new().unwrap(), &|| false).unwrap().unwrap()
    }

    #[test]
    fn firmar_y_comprobar() {
        let algorithms = [HashAlgorithm::Sha1, HashAlgorithm::Sha256, HashAlgorithm::Sha384, HashAlgorithm::Sha512];
        for (bits, exponent) in [(1024, 65537), (1032, 3), (1040, 65537), (1096, 3), (1536, 3)] {
            let key = key(bits, exponent);
            assert_eq!(key.public_key().bits(), bits);
            for algorithm in algorithms {
                let digest = algorithm.digest(b"mensaje");
                let signature = key.sign_pkcs1(algorithm, &digest).unwrap();
                assert_eq!(key.public.verify_pkcs1(algorithm, &digest, &signature), Ok(()));
                for salt in [&[][..], &[5; 20]] {
                    let Ok(mut signature) = key.sign_pss(algorithm, salt, &digest) else {
                        panic!("{bits} {algorithm:?}")
                    };
                    assert_eq!(key.public.verify_pss(algorithm, salt.len(), &digest, &signature), Ok(()));
                    signature[40] ^= 1;
                    assert!(key.public.verify_pss(algorithm, salt.len(), &digest, &signature).is_err());
                }
            }
            assert!(
                key.sign_pss(HashAlgorithm::Sha512, &[0; 64], &HashAlgorithm::Sha512.digest(b"")).is_err()
                    == (bits < 1040)
            );
        }
    }

    #[test]
    fn cifrar_y_descifrar() {
        let key = key(1024, 65537);
        let mut random = SystemRandom::new().unwrap();
        let algorithm = HashAlgorithm::Sha256;
        for len in [0, 1, 61, 62] {
            let message = vec![7; len];
            let packed = key.public.encrypt_oaep(algorithm, b"et", &message, &mut random).unwrap().unwrap();
            assert_eq!(key.decrypt_oaep(algorithm, b"et", &packed), Ok(message));
            assert_eq!(key.decrypt_oaep(algorithm, b"ot", &packed), Err(CryptoError::BadTag));
            assert_eq!(key.decrypt_oaep(HashAlgorithm::Sha1, b"et", &packed), Err(CryptoError::BadTag));
            assert_eq!(key.decrypt_oaep(algorithm, b"et", &packed[1..]), Err(CryptoError::BadTag));
        }
        assert!(key.public.encrypt_oaep(algorithm, b"", &[0; 63], &mut random).unwrap().is_err());
        assert_eq!(key.decrypt_oaep(algorithm, b"", &[0xff; 128]), Err(CryptoError::BadTag));
        assert_eq!(key.decrypt_oaep(algorithm, b"", &[0; 128]), Err(CryptoError::BadTag));
    }

    #[test]
    fn una_clave_que_no_encaja_no_vale() {
        let parts = key(1024, 65537).parts();
        assert!(RsaPrivateKey::from_parts(&parts).is_ok());
        let change: [fn(&mut RsaParts) -> &mut Vec<u8>; 8] = [
            |p| &mut p.n,
            |p| &mut p.e,
            |p| &mut p.d,
            |p| &mut p.p,
            |p| &mut p.q,
            |p| &mut p.dp,
            |p| &mut p.dq,
            |p| &mut p.qi,
        ];
        for (i, part) in change.iter().enumerate() {
            let mut bad = parts.clone();
            let bytes = part(&mut bad);
            let last = bytes.len() - 1;
            bytes[last] ^= 2;
            assert!(RsaPrivateKey::from_parts(&bad).is_err(), "número {i}");
            let mut bad = parts.clone();
            part(&mut bad).clear();
            assert!(RsaPrivateKey::from_parts(&bad).is_err(), "número {i}, vacío");
        }
        assert!(RsaPrivateKey::generate(1024, 65537, &mut SystemRandom::new().unwrap(), &|| true).unwrap().is_none());
        assert!(RsaPrivateKey::generate(1024, 5, &mut SystemRandom::new().unwrap(), &|| false).is_err());
        assert!(RsaPrivateKey::generate(1023, 3, &mut SystemRandom::new().unwrap(), &|| false).is_err());
    }
}
