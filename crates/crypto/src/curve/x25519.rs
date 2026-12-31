//! X25519 (RFC 7748): el intercambio de claves que usa casi toda la web.
//!
//! Cada parte publica `clave·G` y calcula `clave·(clave·G del otro)`: las dos llegan al mismo punto y quien mira no puede. Basta con la
//! coordenada `u`, y la escalera de Montgomery hace lo mismo para cada bit de la clave sea 0 o 1.

use super::field25519::Fe;
use crate::CryptoError;
use crate::ct;

/// Bytes de las claves, de los puntos y del secreto.
pub const LEN: usize = 32;

/// La clave pública que corresponde a unos bytes secretos cualesquiera.
pub fn public_key(secret: &[u8; LEN]) -> [u8; LEN] {
    let mut base = [0; LEN];
    base[0] = 9;
    ladder(secret, &base)
}

/// El secreto compartido con quien tiene la clave pública `peer`.
///
/// Falla si sale cero, que solo pasa cuando `peer` es uno de los pocos puntos de orden pequeño: alguien quiere que el secreto sea
/// predecible (RFC 8446, 7.4.2).
///
/// ```
/// use faro_crypto::x25519;
///
/// let (ana, blas) = ([1; 32], [2; 32]);
/// let secreto = x25519::shared_secret(&ana, &x25519::public_key(&blas))?;
/// assert_eq!(secreto, x25519::shared_secret(&blas, &x25519::public_key(&ana))?);
/// # Ok::<(), faro_crypto::CryptoError>(())
/// ```
pub fn shared_secret(secret: &[u8; LEN], peer: &[u8; LEN]) -> Result<[u8; LEN], CryptoError> {
    let shared = ladder(secret, peer);
    if ct::equal(&shared, &[0; LEN]) { Err(CryptoError::BadKey) } else { Ok(shared) }
}

fn ladder(secret: &[u8; LEN], point: &[u8; LEN]) -> [u8; LEN] {
    // Los tres bits bajos a cero quitan el cofactor; el bit 254 fijo evita que la longitud de la clave se note.
    let mut k = *secret;
    k[0] &= 248;
    k[31] = (k[31] & 127) | 64;

    let x1 = Fe::from_bytes(point);
    // Invariante: (x3 : z3) − (x2 : z2) es siempre el punto de partida.
    let (mut x2, mut z2, mut x3, mut z3) = (Fe::ONE, Fe::ZERO, x1, Fe::ONE);
    let mut swapped = 0;
    for t in (0..255).rev() {
        let bit = u64::from(k[t / 8] >> (t % 8)) & 1;
        let mask = ct::mask(swapped ^ bit);
        swapped = bit;
        Fe::swap(mask, &mut x2, &mut x3);
        Fe::swap(mask, &mut z2, &mut z3);

        let a = x2.add(&z2);
        let b = x2.sub(&z2);
        let da = x3.sub(&z3).mul(&a);
        let cb = x3.add(&z3).mul(&b);
        let (aa, bb) = (a.square(), b.square());
        let e = aa.sub(&bb);
        x3 = da.add(&cb).square();
        z3 = da.sub(&cb).square().mul(&x1);
        x2 = aa.mul(&bb);
        z2 = e.mul(&aa.add(&e.mul_small(121_665)));
    }
    let mask = ct::mask(swapped);
    Fe::swap(mask, &mut x2, &mut x3);
    Fe::swap(mask, &mut z2, &mut z3);
    x2.mul(&z2.invert()).to_bytes()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::testing::array;

    #[test]
    fn vectores_de_la_rfc_7748() {
        for (scalar, u, expected) in [
            (
                "a546e36bf0527c9d3b16154b82465edd62144c0ac1fc5a18506a2244ba449ac4",
                "e6db6867583030db3594c1a424b15f7c726624ec26b3353b10a903a6d0ab1c4c",
                "c3da55379de9c6908e94ea4df28d084f32eccf03491c71f754b4075577a28552",
            ),
            (
                "4b66e9d4d1b4673c5ad22691957d6af5c11b6421e0ea01d42ca4169e7918ba0d",
                "e5210f12786811d3f4b7959d0538ae2c31dbe7106fc03c3efc4cd549c715a493",
                "95cbde9476e8907d7aade45cb4b873f88b595a68799fa152e6f8f7647aac7957",
            ),
        ] {
            assert_eq!(shared_secret(&array(scalar), &array(u)), Ok(array(expected)));
        }
    }

    #[test]
    fn mil_iteraciones_de_la_rfc_7748() {
        let mut k = [0; 32];
        k[0] = 9;
        let mut u = k;
        for i in 1..=1000 {
            (k, u) = (ladder(&k, &u), k);
            if i == 1 {
                assert_eq!(k, array("422c8e7a6227d7bca1350b3e2bb7279f7897b87bb6854b783c60e80311ae3079"));
            }
        }
        assert_eq!(k, array("684cf59ba83309552800ef566f2f4d3c1c3887c49360e3875f2eb94d99532c51"));
    }

    #[test]
    fn diffie_hellman_de_la_rfc_7748() {
        let alice = array("77076d0a7318a57d3c16c17251b26645df4c2f87ebc0992ab177fba51db92c2a");
        let bob = array("5dab087e624a8a4b79e17f8b83800ee66f3bb1292618b6fd1c2f8b27ff88e0eb");
        assert_eq!(public_key(&alice), array("8520f0098930a754748b7ddcb43ef75a0dbf3a0d26381af4eba4a98eaa9b4e6a"));
        let shared = array("4a5d9d5ba4ce2de1728e3bf480350f25e07e21c947d19e3376f09b3c1e161742");
        assert_eq!(shared_secret(&alice, &public_key(&bob)), Ok(shared));
        assert_eq!(shared_secret(&bob, &public_key(&alice)), Ok(shared));
    }

    #[test]
    fn los_puntos_de_orden_pequeno_se_rechazan() {
        // 0, 1, p − 1, p, p + 1 y los dos de orden 8.
        for point in [
            "0000000000000000000000000000000000000000000000000000000000000000",
            "0100000000000000000000000000000000000000000000000000000000000000",
            "ecffffffffffffffffffffffffffffffffffffffffffffffffffffffffffff7f",
            "edffffffffffffffffffffffffffffffffffffffffffffffffffffffffffff7f",
            "eeffffffffffffffffffffffffffffffffffffffffffffffffffffffffffff7f",
            "e0eb7a7c3b41b8ae1656e3faf19fc46ada098deb9c32b1fd866205165f49b800",
            "5f9c95bca3508c24b1d0b1559c83ef5b04445cc4581c8e86d8224eddd09f1157",
        ] {
            assert_eq!(shared_secret(&[0x42; 32], &array(point)), Err(CryptoError::BadKey), "{point}");
        }
    }
}
