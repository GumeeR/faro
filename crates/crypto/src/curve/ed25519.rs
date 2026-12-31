//! Ed25519 (RFC 8032): firmas sobre la curva de Edwards `−x² + y² = 1 + d·x²·y²`, módulo 2²⁵⁵ − 19.

use super::Group;
use super::field25519::Fe;
use crate::CryptoError;
use crate::hash::{Digest, HashAlgorithm, Hasher};
use crate::modulus::{Elem, Modulus};

/// Bytes de una firma.
pub const SIGNATURE_LEN: usize = 64;

/// `−121665/121666`, el parámetro de la curva, y su doble.
const D: Fe = Fe::from_limbs([0x34dca135978a3, 0x1a8283b156ebd, 0x5e7a26001c029, 0x739c663a03cbb, 0x52036cee2b6ff]);
const D2: Fe = Fe::from_limbs([0x69b9426b2f159, 0x35050762add7a, 0x3cf44c0038052, 0x6738cc7407977, 0x2406d9dc56dff]);
const SQRT_MINUS_ONE: Fe =
    Fe::from_limbs([0x61b274a0ea0b0, 0xd5a5fc8f189d, 0x7ef5e9cbd0c60, 0x78595a6804c9e, 0x2b8324804fc1d]);

/// El punto que genera el grupo: el de `y = 4/5` y `x` par.
const GENERATOR: Point = Point {
    x: Fe::from_limbs([0x62d608f25d51a, 0x412a4b4f6592a, 0x75b7171a4b31d, 0x1ff60527118fe, 0x216936d3cd6e5]),
    y: Fe::from_limbs([0x6666666666658, 0x4cccccccccccc, 0x1999999999999, 0x3333333333333, 0x6666666666666]),
    z: Fe::ONE,
    t: Fe::from_limbs([0x68ab3a5b7dda3, 0xeea2a5eadbb, 0x2af8df483c27e, 0x332b375274732, 0x67875f0fd78b7]),
};

/// El orden del generador: 2²⁵² + 27742317777372353535851937790883648493.
const ORDER: Modulus<4> = Modulus::new([0x5812_631a_5cf5_d3ed, 0x14de_f9de_a2f7_9cd6, 0, 0x1000_0000_0000_0000]);

/// Coordenadas extendidas: `(x/z, y/z)`, con `t = x·y/z`.
#[derive(Clone, Copy)]
struct Point {
    x: Fe,
    y: Fe,
    z: Fe,
    t: Fe,
}

struct Edwards;

impl Group for Edwards {
    type Point = Point;

    fn identity(&self) -> Point {
        Point { x: Fe::ZERO, y: Fe::ONE, z: Fe::ONE, t: Fe::ZERO }
    }

    /// Hisil, Wong, Carter y Dawson (2008). En esta curva vale para todas las parejas, sin excepciones.
    fn add(&self, p: &Point, q: &Point) -> Point {
        let a = p.y.sub(&p.x).mul(&q.y.sub(&q.x));
        let b = p.y.add(&p.x).mul(&q.y.add(&q.x));
        let c = p.t.mul(&D2).mul(&q.t);
        let d = p.z.mul(&q.z.add(&q.z));
        let (e, f, g, h) = (b.sub(&a), d.sub(&c), d.add(&c), b.add(&a));
        Point { x: e.mul(&f), y: g.mul(&h), z: f.mul(&g), t: e.mul(&h) }
    }

    fn select(mask: u64, a: &Point, b: &Point) -> Point {
        Point {
            x: Fe::select(mask, &a.x, &b.x),
            y: Fe::select(mask, &a.y, &b.y),
            z: Fe::select(mask, &a.z, &b.z),
            t: Fe::select(mask, &a.t, &b.t),
        }
    }
}

impl Point {
    /// La coordenada `y` y, en el bit que sobra, la paridad de `x`.
    fn compress(&self) -> [u8; 32] {
        let inverse = self.z.invert();
        let mut out = self.y.mul(&inverse).to_bytes();
        out[31] |= u8::from(self.x.mul(&inverse).is_odd()) << 7;
        out
    }

    /// Recupera `x` de `x² = (y² − 1)/(d·y² + 1)`. Falla si no hay raíz o si la codificación no es la canónica.
    fn decompress(bytes: &[u8; 32]) -> Option<Point> {
        let sign = bytes[31] >> 7 == 1;
        let mut canonical = *bytes;
        canonical[31] &= 0x7f;
        let y = Fe::from_bytes(&canonical);
        if y.to_bytes() != canonical {
            return None;
        }
        let yy = y.square();
        let (u, v) = (yy.sub(&Fe::ONE), yy.mul(&D).add(&Fe::ONE));
        // Candidata: u·v³·(u·v⁷)^((p−5)/8). Su cuadrado por v es u o −u; en el segundo caso se arregla con √−1.
        let v3 = v.square().mul(&v);
        let mut x = u.mul(&v3).mul(&u.mul(&v3.square()).mul(&v).power_p58());
        let check = x.square().mul(&v);
        if check.equals(&u.negate()) {
            x = x.mul(&SQRT_MINUS_ONE);
        } else if !check.equals(&u) {
            return None;
        }
        if x.equals(&Fe::ZERO) && sign {
            return None;
        }
        if x.is_odd() != sign {
            x = x.negate();
        }
        Some(Point { x, y, z: Fe::ONE, t: x.mul(&y) })
    }

    fn negate(&self) -> Point {
        Point { x: self.x.negate(), y: self.y, z: self.z, t: self.t.negate() }
    }
}

fn limbs(bytes: &[u8]) -> [u64; 4] {
    std::array::from_fn(|i| u64::from_le_bytes(std::array::from_fn(|j| bytes[8 * i + j])))
}

/// Un resumen de 512 bits, reducido módulo el orden. El sesgo es despreciable porque le sobran 260 bits.
fn scalar(digest: &Digest) -> Elem<4> {
    ORDER.encode_wide(&limbs(&digest[..32]), &limbs(&digest[32..]))
}

fn sha512(parts: &[&[u8]]) -> Digest {
    let mut hasher = Hasher::new(HashAlgorithm::Sha512);
    parts.iter().for_each(|part| hasher.update(part));
    hasher.finish()
}

/// Comprueba una firma. No es secreto nada de lo que recibe, así que no se cuida el tiempo.
///
/// Es la variante estricta: exige codificaciones canónicas y `s` menor que el orden, para que nadie pueda fabricar otra firma válida a
/// partir de una.
pub fn verify(public_key: &[u8; 32], message: &[u8], signature: &[u8; SIGNATURE_LEN]) -> Result<(), CryptoError> {
    let key = Point::decompress(public_key).ok_or(CryptoError::BadKey)?;
    let (r, s) = signature.split_first_chunk::<32>().expect("la firma mide 64 bytes");
    let s = limbs(s);
    if !ORDER.contains(&s) {
        return Err(CryptoError::BadSignature);
    }
    let k = ORDER.decode(&scalar(&sha512(&[r, public_key, message])));
    // La firma dice s·G = R + k·A. Se despeja R y se compara.
    let expected = Edwards.multiply_public(&s, &GENERATOR, &k, &key.negate());
    if expected.compress() == *r { Ok(()) } else { Err(CryptoError::BadSignature) }
}

/// Una clave para firmar.
pub struct SigningKey {
    scalar: Elem<4>,
    prefix: [u8; 32],
    public: [u8; 32],
}

impl SigningKey {
    /// La clave que sale de 32 bytes secretos.
    pub fn from_seed(seed: &[u8; 32]) -> SigningKey {
        let digest = sha512(&[seed]);
        let mut low = [0; 32];
        low.copy_from_slice(&digest[..32]);
        low[0] &= 248;
        low[31] = (low[31] & 127) | 64;
        let mut prefix = [0; 32];
        prefix.copy_from_slice(&digest[32..]);
        let public = Edwards.multiply(&limbs(&low), &GENERATOR).compress();
        SigningKey { scalar: ORDER.encode(&limbs(&low)), prefix, public }
    }

    /// La clave con la que otros comprueban las firmas.
    pub fn public_key(&self) -> [u8; 32] {
        self.public
    }

    /// Firma un mensaje. No necesita azar: el número de un solo uso sale del mensaje y de la clave.
    pub fn sign(&self, message: &[u8]) -> [u8; SIGNATURE_LEN] {
        let nonce = scalar(&sha512(&[&self.prefix, message]));
        let r = Edwards.multiply(&ORDER.decode(&nonce), &GENERATOR).compress();
        let k = scalar(&sha512(&[&r, &self.public, message]));
        let s = ORDER.decode(&ORDER.add(&nonce, &ORDER.mul(&k, &self.scalar)));
        let mut out = [0; SIGNATURE_LEN];
        out[..32].copy_from_slice(&r);
        for (chunk, limb) in out[32..].as_chunks_mut().0.iter_mut().zip(s) {
            *chunk = limb.to_le_bytes();
        }
        out
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::testing::{array, hex};

    #[test]
    fn las_constantes_cumplen_su_definicion() {
        let small = |n: u32| Fe::ONE.mul_small(n);
        assert!(D.mul(&small(121_666)).equals(&small(121_665).negate()));
        assert!(D2.equals(&D.add(&D)));
        assert!(SQRT_MINUS_ONE.square().equals(&Fe::ONE.negate()));
        assert!(GENERATOR.y.mul(&small(5)).equals(&small(4)));
        assert!(GENERATOR.t.equals(&GENERATOR.x.mul(&GENERATOR.y)));
        let base = Point::decompress(&GENERATOR.compress()).unwrap();
        assert!(base.x.equals(&GENERATOR.x) && !base.x.is_odd());
        // El orden por el generador es el neutro.
        let zero = Edwards.multiply(&ORDER.decode(&Elem::ZERO), &GENERATOR);
        assert_eq!(zero.compress(), Edwards.identity().compress());
        let mut order_minus_one = ORDER.decode(&ORDER.sub(&Elem::ZERO, &ORDER.one));
        assert_eq!(Edwards.multiply(&order_minus_one, &GENERATOR).compress(), GENERATOR.negate().compress());
        order_minus_one[0] += 1;
        assert_eq!(Edwards.multiply(&order_minus_one, &GENERATOR).compress(), Edwards.identity().compress());
    }

    #[test]
    fn vectores_de_la_rfc_8032() {
        for (seed, public, message, signature) in [
            (
                "9d61b19deffd5a60ba844af492ec2cc44449c5697b326919703bac031cae7f60",
                "d75a980182b10ab7d54bfed3c964073a0ee172f3daa62325af021a68f707511a",
                "",
                "e5564300c360ac729086e2cc806e828a84877f1eb8e5d974d873e06522490155\
                 5fb8821590a33bacc61e39701cf9b46bd25bf5f0595bbe24655141438e7a100b",
            ),
            (
                "4ccd089b28ff96da9db6c346ec114e0f5b8a319f35aba624da8cf6ed4fb8a6fb",
                "3d4017c3e843895a92b70aa74d1b7ebc9c982ccf2ec4968cc0cd55f12af4660c",
                "72",
                "92a009a9f0d4cab8720e820b5f642540a2b27b5416503f8fb3762223ebdb69da\
                 085ac1e43e15996e458f3613d0f11d8c387b2eaeb4302aeeb00d291612bb0c00",
            ),
            (
                "c5aa8df43f9f837bedb7442f31dcb7b166d38535076f094b85ce3a2e0b4458f7",
                "fc51cd8e6218a1a38da47ed00230f0580816ed13ba3303ac5deb911548908025",
                "af82",
                "6291d657deec24024827e69c3abe01a30ce548a284743a445e3680d7db5ac3ac\
                 18ff9b538d16f290ae67f760984dc6594a7c15e9716ed28dc027beceea1ec40a",
            ),
        ] {
            let key = SigningKey::from_seed(&array(seed));
            assert_eq!(key.public_key(), array(public));
            assert_eq!(key.sign(&hex(message))[..], hex(signature));
            verify(&array(public), &hex(message), &array(signature)).unwrap();
        }
    }

    #[test]
    fn rechaza_firmas_alteradas_y_maleables() {
        let key = SigningKey::from_seed(&[5; 32]);
        let signature = key.sign(b"hola");
        for bit in 0..512 {
            let mut bad = signature;
            bad[bit / 8] ^= 1 << (bit % 8);
            assert!(verify(&key.public_key(), b"hola", &bad).is_err(), "bit {bit}");
        }
        assert!(verify(&key.public_key(), b"holb", &signature).is_err());
        // `s + orden` cumple la misma ecuación, pero es otra firma.
        let mut malleable = signature;
        let order = [0x5812_631a_5cf5_d3ed_u64, 0x14de_f9de_a2f7_9cd6, 0, 0x1000_0000_0000_0000];
        let mut carry = false;
        for (chunk, limb) in malleable[32..].as_chunks_mut().0.iter_mut().zip(order) {
            let (sum, next) = u64::from_le_bytes(*chunk).carrying_add(limb, carry);
            *chunk = sum.to_le_bytes();
            carry = next;
        }
        assert_eq!(verify(&key.public_key(), b"hola", &malleable), Err(CryptoError::BadSignature));
    }

    #[test]
    fn las_claves_que_no_son_puntos_se_rechazan() {
        // `y = p` (cero sin reducir), y `x = 0` con signo negativo.
        let mut unreduced = [0xff; 32];
        (unreduced[0], unreduced[31]) = (0xed, 0x7f);
        let mut minus_zero = [0; 32];
        (minus_zero[0], minus_zero[31]) = (1, 0x80);
        let mut no_root = [0; 32];
        no_root[0] = 2;
        for key in [unreduced, minus_zero, no_root] {
            assert_eq!(verify(&key, b"", &[0; 64]), Err(CryptoError::BadKey));
        }
    }
}
