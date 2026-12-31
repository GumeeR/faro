//! P-256 y P-384 (NIST SP 800-186): intercambio de claves (ECDH) y firmas (ECDSA).
//!
//! Las dos son curvas `y² = x³ − 3x + b` y comparten todo el código; solo cambian los números y el tamaño. Los puntos van en
//! coordenadas proyectivas, `(x/z, y/z)`, para no dividir en cada suma.

use std::io;

use super::Group;
use crate::hash::HashAlgorithm;
use crate::kdf::Hmac;
use crate::modulus::{Elem, Modulus, from_be_bytes, to_be_bytes};
use crate::{CryptoError, Random, ct};

/// Una curva de NIST.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum NistCurve {
    /// `secp256r1`, unos 128 bits de seguridad.
    P256,
    /// `secp384r1`, unos 192.
    P384,
}

impl NistCurve {
    /// Bytes de una coordenada, de una clave privada y del secreto compartido.
    pub const fn field_len(self) -> usize {
        match self {
            NistCurve::P256 => 32,
            NistCurve::P384 => 48,
        }
    }
}

#[derive(Clone, Copy)]
struct Point<const N: usize> {
    x: Elem<N>,
    y: Elem<N>,
    z: Elem<N>,
}

struct Curve<const N: usize> {
    field: Modulus<N>,
    order: Modulus<N>,
    b: Elem<N>,
    generator: Point<N>,
}

impl<const N: usize> Curve<N> {
    const fn new(p: [u64; N], order: [u64; N], b: [u64; N], x: [u64; N], y: [u64; N]) -> Curve<N> {
        let field = Modulus::new(p);
        let (b, x, y, z) = (field.encode(&b), field.encode(&x), field.encode(&y), field.one);
        Curve { field, order: Modulus::new(order), b, generator: Point { x, y, z } }
    }
}

static P256: Curve<4> = Curve::new(
    [0xffff_ffff_ffff_ffff, 0x0000_0000_ffff_ffff, 0x0000_0000_0000_0000, 0xffff_ffff_0000_0001],
    [0xf3b9_cac2_fc63_2551, 0xbce6_faad_a717_9e84, 0xffff_ffff_ffff_ffff, 0xffff_ffff_0000_0000],
    [0x3bce_3c3e_27d2_604b, 0x651d_06b0_cc53_b0f6, 0xb3eb_bd55_7698_86bc, 0x5ac6_35d8_aa3a_93e7],
    [0xf4a1_3945_d898_c296, 0x7703_7d81_2deb_33a0, 0xf8bc_e6e5_63a4_40f2, 0x6b17_d1f2_e12c_4247],
    [0xcbb6_4068_37bf_51f5, 0x2bce_3357_6b31_5ece, 0x8ee7_eb4a_7c0f_9e16, 0x4fe3_42e2_fe1a_7f9b],
);

static P384: Curve<6> = Curve::new(
    [
        0x0000_0000_ffff_ffff,
        0xffff_ffff_0000_0000,
        0xffff_ffff_ffff_fffe,
        0xffff_ffff_ffff_ffff,
        0xffff_ffff_ffff_ffff,
        0xffff_ffff_ffff_ffff,
    ],
    [
        0xecec_196a_ccc5_2973,
        0x581a_0db2_48b0_a77a,
        0xc763_4d81_f437_2ddf,
        0xffff_ffff_ffff_ffff,
        0xffff_ffff_ffff_ffff,
        0xffff_ffff_ffff_ffff,
    ],
    [
        0x2a85_c8ed_d3ec_2aef,
        0xc656_398d_8a2e_d19d,
        0x0314_088f_5013_875a,
        0x181d_9c6e_fe81_4112,
        0x988e_056b_e3f8_2d19,
        0xb331_2fa7_e23e_e7e4,
    ],
    [
        0x3a54_5e38_7276_0ab7,
        0x5502_f25d_bf55_296c,
        0x59f7_41e0_8254_2a38,
        0x6e1d_3b62_8ba7_9b98,
        0x8eb1_c71e_f320_ad74,
        0xaa87_ca22_be8b_0537,
    ],
    [
        0x7a43_1d7c_90ea_0e5f,
        0x0a60_b1ce_1d7e_819d,
        0xe9da_3113_b5f0_b8c0,
        0xf8f4_1dbd_289a_147c,
        0x5d9e_98bf_9292_dc29,
        0x3617_de4a_9626_2c6f,
    ],
);

/// Renes, Costello y Batina, «Complete addition formulas for prime order elliptic curves» (2016), algoritmos 4 y 6. Valen para
/// cualquier pareja de puntos, incluidos los iguales, los opuestos y el infinito: así no hay casos especiales que delaten la clave ni
/// errores escondidos en los que casi nunca se dan.
impl<const N: usize> Group for Curve<N> {
    type Point = Point<N>;

    /// El punto del infinito.
    fn identity(&self) -> Point<N> {
        Point { x: Elem::ZERO, y: self.field.one, z: Elem::ZERO }
    }

    fn add(&self, p: &Point<N>, q: &Point<N>) -> Point<N> {
        let f = &self.field;
        let triple = |a: &Elem<N>| f.add(&f.add(a, a), a);
        // `a₁b₂ + a₂b₁` con un solo producto, porque `a₁a₂` y `b₁b₂` ya se conocen.
        let cross = |a1, b1, a2, b2, aa, bb| f.sub(&f.sub(&f.mul(&f.add(a1, b1), &f.add(a2, b2)), aa), bb);
        let (xx, yy, zz) = (f.mul(&p.x, &q.x), f.mul(&p.y, &q.y), f.mul(&p.z, &q.z));
        let xy = cross(&p.x, &p.y, &q.x, &q.y, &xx, &yy);
        let yz = cross(&p.y, &p.z, &q.y, &q.z, &yy, &zz);
        let xz = cross(&p.x, &p.z, &q.x, &q.z, &xx, &zz);

        let zz3 = triple(&zz);
        let s = triple(&f.sub(&xz, &f.mul(&self.b, &zz)));
        let t = triple(&f.sub(&f.sub(&f.mul(&self.b, &xz), &zz3), &xx));
        let u = f.sub(&triple(&xx), &zz3);
        let (plus, minus) = (f.add(&yy, &s), f.sub(&yy, &s));
        Point {
            x: f.sub(&f.mul(&plus, &xy), &f.mul(&yz, &t)),
            y: f.add(&f.mul(&plus, &minus), &f.mul(&u, &t)),
            z: f.add(&f.mul(&minus, &yz), &f.mul(&xy, &u)),
        }
    }

    fn double(&self, p: &Point<N>) -> Point<N> {
        let f = &self.field;
        let twice = |a: &Elem<N>| f.add(a, a);
        let triple = |a: &Elem<N>| f.add(&f.add(a, a), a);
        let (xx, yy, zz) = (f.square(&p.x), f.square(&p.y), f.square(&p.z));
        let (xy2, xz2) = (twice(&f.mul(&p.x, &p.y)), twice(&f.mul(&p.x, &p.z)));
        let yz2 = twice(&f.mul(&p.y, &p.z));

        let zz3 = triple(&zz);
        let s = triple(&f.sub(&f.mul(&self.b, &zz), &xz2));
        let t = triple(&f.sub(&f.sub(&f.mul(&self.b, &xz2), &zz3), &xx));
        let u = f.sub(&triple(&xx), &zz3);
        let (plus, minus) = (f.add(&yy, &s), f.sub(&yy, &s));
        Point {
            x: f.sub(&f.mul(&minus, &xy2), &f.mul(&t, &yz2)),
            y: f.add(&f.mul(&minus, &plus), &f.mul(&u, &t)),
            z: twice(&twice(&f.mul(&yz2, &yy))),
        }
    }

    fn select(mask: u64, a: &Point<N>, b: &Point<N>) -> Point<N> {
        Point {
            x: Elem(ct::select(mask, &a.x.0, &b.x.0)),
            y: Elem(ct::select(mask, &a.y.0, &b.y.0)),
            z: Elem(ct::select(mask, &a.z.0, &b.z.0)),
        }
    }
}

impl<const N: usize> Curve<N> {
    /// Las coordenadas de siempre, o `None` si es el infinito.
    fn affine(&self, p: &Point<N>) -> Option<([u64; N], [u64; N])> {
        if p.z == Elem::ZERO {
            return None;
        }
        let inverse = self.field.invert(&p.z);
        let coordinate = |c| self.field.decode(&self.field.mul(c, &inverse));
        Some((coordinate(&p.x), coordinate(&p.y)))
    }

    /// Lee un punto sin comprimir (`04 ‖ x ‖ y`) y comprueba que está en la curva.
    ///
    /// Sin esa comprobación, un atacante manda puntos de otra curva más débil y va sacando la clave trozo a trozo. Como el grupo tiene
    /// orden primo, estar en la curva basta.
    fn decode_point(&self, bytes: &[u8]) -> Result<Point<N>, CryptoError> {
        let [4, coordinates @ ..] = bytes else { return Err(CryptoError::BadKey) };
        if coordinates.len() != 16 * N {
            return Err(CryptoError::BadKey);
        }
        let (x, y) = coordinates.split_at(8 * N);
        let f = &self.field;
        let read =
            |bytes| from_be_bytes(bytes).filter(|v| f.contains(v)).map(|v| f.encode(&v)).ok_or(CryptoError::BadKey);
        let (x, y) = (read(x)?, read(y)?);
        let three_x = f.add(&f.add(&x, &x), &x);
        let right = f.add(&f.sub(&f.mul(&f.square(&x), &x), &three_x), &self.b);
        if f.square(&y) == right { Ok(Point { x, y, z: f.one }) } else { Err(CryptoError::BadKey) }
    }

    /// `02 ‖ x` o `03 ‖ x` a `04 ‖ x ‖ y`. No hay nada secreto.
    fn decompress(&self, bytes: &[u8]) -> Result<Vec<u8>, CryptoError> {
        let [sign @ (2 | 3), rest @ ..] = bytes else { return Err(CryptoError::BadKey) };
        if rest.len() != 8 * N {
            return Err(CryptoError::BadKey);
        }
        let f = &self.field;
        let x = from_be_bytes(rest).filter(|x| f.contains(x)).ok_or(CryptoError::BadKey)?;
        let x = f.encode(&x);
        let three_x = f.add(&f.add(&x, &x), &x);
        let right = f.add(&f.sub(&f.mul(&f.square(&x), &x), &three_x), &self.b);
        // En los dos campos el primo deja 3 al dividir por 4, y la raíz es elevar a `(p + 1) / 4`, que es `⌊p / 4⌋ + 1`.
        let minus_one = f.decode(&f.sub(&Elem::ZERO, &f.one));
        let mut power = f.one;
        for bit in (2..64 * N).rev() {
            power = f.square(&power);
            if minus_one[bit / 64] >> (bit % 64) & 1 == 1 {
                power = f.mul(&power, &right);
            }
        }
        let mut y = f.mul(&right, &power);
        if f.square(&y) != right {
            return Err(CryptoError::BadKey);
        }
        if f.decode(&y)[0] & 1 != u64::from(sign & 1) {
            y = f.sub(&Elem::ZERO, &y);
        }
        Ok([&[4], rest, &to_be_bytes(&f.decode(&y))].concat())
    }

    /// Una clave privada: un número entre 1 y el orden menos 1.
    fn decode_scalar(&self, bytes: &[u8]) -> Result<[u64; N], CryptoError> {
        from_be_bytes(bytes).filter(|s| self.order.contains(s) && *s != [0; N]).ok_or(CryptoError::BadKey)
    }

    fn public_key(&self, secret: &[u64; N]) -> Vec<u8> {
        let (x, y) = self.affine(&self.multiply(secret, &self.generator)).expect("la clave no es múltiplo del orden");
        [vec![4], to_be_bytes(&x), to_be_bytes(&y)].concat()
    }

    fn shared_secret(&self, secret: &[u64; N], peer: &[u8]) -> Result<Vec<u8>, CryptoError> {
        let point = self.multiply(secret, &self.decode_point(peer)?);
        self.affine(&point).map(|(x, _)| to_be_bytes(&x)).ok_or(CryptoError::BadKey)
    }

    /// Los bits de un resumen que caben en el orden, los más altos primero (FIPS 186-5, 6.4). Puede no estar reducido.
    fn digest_to_integer(digest: &[u8]) -> [u64; N] {
        from_be_bytes(&digest[..digest.len().min(8 * N)]).expect("está recortado")
    }

    fn verify(&self, key: &Point<N>, digest: &[u8], r: &[u8], s: &[u8]) -> Result<(), CryptoError> {
        let bad = |_| CryptoError::BadSignature;
        let (r, s) = (self.decode_scalar(r).map_err(bad)?, self.decode_scalar(s).map_err(bad)?);
        let n = &self.order;
        let inverse = n.invert(&n.encode(&s));
        let u1 = n.decode(&n.mul(&n.encode(&Self::digest_to_integer(digest)), &inverse));
        let u2 = n.decode(&n.mul(&n.encode(&r), &inverse));
        let point = self.multiply_public(&u1, &self.generator, &u2, key);
        let (x, _) = self.affine(&point).ok_or(CryptoError::BadSignature)?;
        // `x` se compara módulo el orden, que es algo menor que el campo.
        if n.encode(&x) == n.encode(&r) { Ok(()) } else { Err(CryptoError::BadSignature) }
    }

    /// Firma con el número de un solo uso de la RFC 6979, que sale de la clave y del mensaje: repetirlo o elegirlo mal revela la clave.
    fn sign(&self, secret: &[u64; N], algorithm: HashAlgorithm, message: &[u8]) -> (Vec<u8>, Vec<u8>) {
        let n = &self.order;
        let digest = Self::digest_to_integer(&algorithm.digest(message));
        let reduced = to_be_bytes(&n.decode(&n.encode(&digest)));
        let mut generator = NonceGenerator::new(algorithm, &to_be_bytes(secret), &reduced);
        loop {
            // La probabilidad de repetir el bucle es de 2⁻³² en P-256 y muchísimo menor en P-384.
            let candidate = generator.next(8 * N);
            let Ok(k) = self.decode_scalar(&candidate) else { continue };
            let Some((x, _)) = self.affine(&self.multiply(&k, &self.generator)) else { continue };
            let r = n.encode(&x);
            let sum = n.add(&n.encode(&digest), &n.mul(&r, &n.encode(secret)));
            let s = n.mul(&n.invert(&n.encode(&k)), &sum);
            if r != Elem::ZERO && s != Elem::ZERO {
                return (to_be_bytes(&n.decode(&r)), to_be_bytes(&n.decode(&s)));
            }
        }
    }
}

/// HMAC_DRBG tal como lo usa la RFC 6979, 3.2.
struct NonceGenerator {
    algorithm: HashAlgorithm,
    k: Vec<u8>,
    v: Vec<u8>,
    used: bool,
}

impl NonceGenerator {
    fn new(algorithm: HashAlgorithm, secret: &[u8], digest: &[u8]) -> NonceGenerator {
        let len = algorithm.output_len();
        let mut generator = NonceGenerator { algorithm, k: vec![0; len], v: vec![1; len], used: false };
        generator.stir(0, &[secret, digest]);
        generator.stir(1, &[secret, digest]);
        generator
    }

    fn stir(&mut self, separator: u8, extra: &[&[u8]]) {
        let mut mac = Hmac::new(self.algorithm, &self.k);
        mac.update(&self.v);
        mac.update(&[separator]);
        extra.iter().for_each(|part| mac.update(part));
        self.k = mac.finish().to_vec();
        self.v = Hmac::mac(self.algorithm, &self.k, &[&self.v]).to_vec();
    }

    fn next(&mut self, len: usize) -> Vec<u8> {
        if self.used {
            self.stir(0, &[]);
        }
        self.used = true;
        let mut out = Vec::with_capacity(len + self.v.len());
        while out.len() < len {
            self.v = Hmac::mac(self.algorithm, &self.k, &[&self.v]).to_vec();
            out.extend_from_slice(&self.v);
        }
        out.truncate(len);
        out
    }
}

/// Una clave privada, para ECDH o para firmar con ECDSA.
///
/// ```
/// use faro_crypto::{NistCurve, NistPrivateKey, SystemRandom};
///
/// let mut azar = SystemRandom::new()?;
/// let ana = NistPrivateKey::generate(NistCurve::P256, &mut azar)?;
/// let blas = NistPrivateKey::generate(NistCurve::P256, &mut azar)?;
/// assert_eq!(ana.shared_secret(&blas.public_key())?, blas.shared_secret(&ana.public_key())?);
/// # Ok::<(), Box<dyn std::error::Error>>(())
/// ```
pub struct NistPrivateKey(Secret);

enum Secret {
    P256([u64; 4]),
    P384([u64; 6]),
}

impl NistPrivateKey {
    /// Una clave nueva.
    pub fn generate(curve: NistCurve, random: &mut dyn Random) -> io::Result<NistPrivateKey> {
        let mut bytes = vec![0; curve.field_len()];
        // Descartar lo que se sale, en vez de reducirlo, deja todas las claves igual de probables. Falla una de cada 2³² veces; tantos
        // fallos seguidos solo pueden ser un generador averiado.
        for _ in 0..64 {
            random.fill(&mut bytes)?;
            if let Ok(key) = NistPrivateKey::from_bytes(curve, &bytes) {
                return Ok(key);
            }
        }
        Err(io::Error::other("el generador de azar del sistema no funciona"))
    }

    /// La clave que ya se tiene, primero el byte alto.
    pub fn from_bytes(curve: NistCurve, bytes: &[u8]) -> Result<NistPrivateKey, CryptoError> {
        Ok(NistPrivateKey(match curve {
            NistCurve::P256 => Secret::P256(P256.decode_scalar(bytes)?),
            NistCurve::P384 => Secret::P384(P384.decode_scalar(bytes)?),
        }))
    }

    /// La clave pública: un punto sin comprimir, `04 ‖ x ‖ y`.
    pub fn public_key(&self) -> Vec<u8> {
        match &self.0 {
            Secret::P256(secret) => P256.public_key(secret),
            Secret::P384(secret) => P384.public_key(secret),
        }
    }

    /// El secreto compartido con quien tiene la clave pública `peer`: la coordenada `x` del punto común.
    ///
    /// Falla si `peer` no es un punto de la curva.
    pub fn shared_secret(&self, peer: &[u8]) -> Result<Vec<u8>, CryptoError> {
        match &self.0 {
            Secret::P256(secret) => P256.shared_secret(secret, peer),
            Secret::P384(secret) => P384.shared_secret(secret, peer),
        }
    }

    /// Firma un mensaje con ECDSA determinista (RFC 6979). Devuelve `r` y `s`, primero el byte alto.
    pub fn sign(&self, algorithm: HashAlgorithm, message: &[u8]) -> (Vec<u8>, Vec<u8>) {
        match &self.0 {
            Secret::P256(secret) => P256.sign(secret, algorithm, message),
            Secret::P384(secret) => P384.sign(secret, algorithm, message),
        }
    }
}

/// Una clave pública de ECDSA. Construirla comprueba que el punto está en la curva.
#[derive(Clone)]
pub struct NistPublicKey(PublicPoint);

#[derive(Clone)]
enum PublicPoint {
    P256(Point<4>),
    P384(Point<6>),
}

impl NistPublicKey {
    /// Lee un punto sin comprimir, `04 ‖ x ‖ y`.
    pub fn from_bytes(curve: NistCurve, bytes: &[u8]) -> Result<NistPublicKey, CryptoError> {
        Ok(NistPublicKey(match curve {
            NistCurve::P256 => PublicPoint::P256(P256.decode_point(bytes)?),
            NistCurve::P384 => PublicPoint::P384(P384.decode_point(bytes)?),
        }))
    }

    /// Completa un punto escrito solo con `x` y la paridad de `y` (`02 ‖ x` o `03 ‖ x`). Falla si no está en la curva.
    pub fn decompress(curve: NistCurve, bytes: &[u8]) -> Result<Vec<u8>, CryptoError> {
        match curve {
            NistCurve::P256 => P256.decompress(bytes),
            NistCurve::P384 => P384.decompress(bytes),
        }
    }

    /// Comprueba la firma `(r, s)` de un mensaje del que ya se tiene el resumen. `r` y `s` van con el byte alto primero.
    pub fn verify(&self, digest: &[u8], r: &[u8], s: &[u8]) -> Result<(), CryptoError> {
        match &self.0 {
            PublicPoint::P256(point) => P256.verify(point, digest, r, s),
            PublicPoint::P384(point) => P384.verify(point, digest, r, s),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::testing::hex;

    fn group_laws<const N: usize>(curve: &Curve<N>) {
        let g = &curve.generator;
        let bytes = |p: &Point<N>| curve.affine(p);
        let encoded = [vec![4], to_be_bytes(&bytes(g).unwrap().0), to_be_bytes(&bytes(g).unwrap().1)].concat();
        assert!(curve.decode_point(&encoded).is_ok(), "el generador está en la curva");
        let zero = curve.identity();
        assert_eq!(bytes(&curve.add(g, &zero)), bytes(g));
        assert_eq!(bytes(&curve.double(&zero)), None);
        assert_eq!(bytes(&curve.add(g, g)), bytes(&curve.double(g)));
        // (n − 1)·G = −G, y sumarle G da el infinito.
        let n_minus_1 = curve.order.decode(&curve.order.sub(&Elem::ZERO, &curve.order.one));
        let minus_g = curve.multiply(&n_minus_1, g);
        assert_eq!(bytes(&minus_g).unwrap().0, bytes(g).unwrap().0);
        assert_eq!(bytes(&curve.add(&minus_g, g)), None);
        faro_base::rng::check("grupo", 20, |rng| {
            let [a, b]: [[u64; N]; 2] =
                std::array::from_fn(|_| curve.order.decode(&curve.order.encode(&std::array::from_fn(|_| rng.u64()))));
            let sum = curve.order.decode(&curve.order.add(&curve.order.encode(&a), &curve.order.encode(&b)));
            let separately = curve.add(&curve.multiply(&a, g), &curve.multiply(&b, g));
            assert_eq!(bytes(&curve.multiply(&sum, g)), bytes(&separately));
            assert_eq!(bytes(&curve.multiply_public(&a, g, &b, g)), bytes(&separately));
        });
    }

    #[test]
    fn leyes_del_grupo() {
        group_laws(&P256);
        group_laws(&P384);
    }

    #[test]
    fn puntos_comprimidos() {
        for curve in [NistCurve::P256, NistCurve::P384] {
            for secret in 1..20 {
                let mut bytes = vec![0; curve.field_len()];
                *bytes.last_mut().unwrap() = secret;
                let point = NistPrivateKey::from_bytes(curve, &bytes).unwrap().public_key();
                let half = [&[2 + (point.last().unwrap() & 1)], &point[1..1 + curve.field_len()]].concat();
                assert_eq!(NistPublicKey::decompress(curve, &half).unwrap(), point);
                assert!(NistPublicKey::decompress(curve, &half[1..]).is_err());
            }
            // Ninguna de las dos curvas tiene un punto con esa `x`.
            let missing = [vec![2], vec![0xff; curve.field_len()]].concat();
            assert!(NistPublicKey::decompress(curve, &missing).is_err());
        }
    }

    /// RFC 6979, A.2.5 y A.2.6, con los mensajes «sample» y «test».
    #[test]
    fn firmas_de_la_rfc_6979() {
        let p256 = "c9afa9d845ba75166b5c215767b1d6934e50c3db36e89b127b8a622b120f6721";
        let p384 = "6b9d3dad2e1b8c1c05b19875b6659f4de23c3b667bf297ba9aa47740787137d8\
                    96d5724e4c70a825f872c9ea60d2edf5";
        for (curve, key, algorithm, message, r, s) in [
            (
                NistCurve::P256,
                p256,
                HashAlgorithm::Sha256,
                "sample",
                "efd48b2aacb6a8fd1140dd9cd45e81d69d2c877b56aaf991c34d0ea84eaf3716",
                "f7cb1c942d657c41d436c7a1b6e29f65f3e900dbb9aff4064dc4ab2f843acda8",
            ),
            (
                NistCurve::P256,
                p256,
                HashAlgorithm::Sha256,
                "test",
                "f1abb023518351cd71d881567b1ea663ed3efcf6c5132b354f28d3b0b7d38367",
                "019f4113742a2b14bd25926b49c649155f267e60d3814b4c0cc84250e46f0083",
            ),
            (
                NistCurve::P384,
                p384,
                HashAlgorithm::Sha384,
                "sample",
                "94edbb92a5ecb8aad4736e56c691916b3f88140666ce9fa73d64c4ea95ad133c\
                 81a648152e44acf96e36dd1e80fabe46",
                "99ef4aeb15f178cea1fe40db2603138f130e740a19624526203b6351d0a3a94f\
                 a329c145786e679e7b82c71a38628ac8",
            ),
        ] {
            let key = NistPrivateKey::from_bytes(curve, &hex(key)).unwrap();
            assert_eq!(key.sign(algorithm, message.as_bytes()), (hex(r), hex(s)), "{curve:?} «{message}»");
            let public = NistPublicKey::from_bytes(curve, &key.public_key()).unwrap();
            public.verify(&algorithm.digest(message.as_bytes()), &hex(r), &hex(s)).unwrap();
            let other = algorithm.digest(b"otro");
            assert_eq!(public.verify(&other, &hex(r), &hex(s)), Err(CryptoError::BadSignature));
        }
    }

    #[test]
    fn los_puntos_falsos_se_rechazan() {
        let key = NistPrivateKey::from_bytes(NistCurve::P256, &[7; 32]).unwrap();
        let good = key.public_key();
        let mut off_curve = good.clone();
        off_curve[64] ^= 1;
        let mut compressed = good[..33].to_vec();
        compressed[0] = 2;
        // `x = p`: es 0 sin reducir.
        let mut unreduced = good.clone();
        unreduced[1..33].copy_from_slice(&hex("ffffffff00000001000000000000000000000000ffffffffffffffffffffffff"));
        for bad in [&off_curve[..], &compressed, &unreduced, &good[..64], &[0], &[]] {
            assert_eq!(key.shared_secret(bad), Err(CryptoError::BadKey));
        }
        assert!(key.shared_secret(&good).is_ok());
    }

    #[test]
    fn r_y_s_fuera_de_rango() {
        let key = NistPrivateKey::from_bytes(NistCurve::P256, &[7; 32]).unwrap();
        let public = NistPublicKey::from_bytes(NistCurve::P256, &key.public_key()).unwrap();
        let digest = HashAlgorithm::Sha256.digest(b"hola");
        let (r, s) = key.sign(HashAlgorithm::Sha256, b"hola");
        public.verify(&digest, &r, &s).unwrap();
        let order = hex("ffffffff00000000ffffffffffffffffbce6faada7179e84f3b9cac2fc632551");
        for (r, s) in [(&r, &order), (&order, &s), (&vec![0; 32], &s), (&r, &vec![]), (&vec![1; 33], &s)] {
            assert_eq!(public.verify(&digest, r, s), Err(CryptoError::BadSignature));
        }
    }

    #[test]
    fn las_claves_privadas_imposibles_se_rechazan() {
        let order = hex("ffffffff00000000ffffffffffffffffbce6faada7179e84f3b9cac2fc632551");
        for bad in [&[0; 32][..], &order, &[0xff; 32], &[1; 33]] {
            assert!(NistPrivateKey::from_bytes(NistCurve::P256, bad).is_err());
        }
    }
}
