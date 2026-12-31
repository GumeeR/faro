//! Claves nuevas de RSA: buscar dos primos grandes al azar.

use std::io;

use super::private::is_one;
use super::{MAX_BITS, RsaParts, strip_zeros};
use crate::Random;
use crate::bignum::{self, Montgomery};

/// Los primos por los que se divide antes de hacer la prueba cara: descartan nueve de cada diez números.
const SMALL_PRIMES_BELOW: u32 = 2000;

/// Los números de una clave nueva, o `None` si se deja a medias.
pub(super) fn parts(
    bits: usize,
    exponent: u32,
    random: &mut dyn Random,
    stop: &dyn Fn() -> bool,
) -> io::Result<Option<RsaParts>> {
    // Los dos exponentes que se usan de verdad, y los dos son primos, que simplifica todo lo de debajo.
    if !(512..=MAX_BITS).contains(&bits) || !bits.is_multiple_of(8) || !matches!(exponent, 3 | 65537) {
        return Err(io::Error::new(io::ErrorKind::InvalidInput, "no se hacen claves así"));
    }
    let small = small_primes();
    let half = bits / 2;
    let len = half.div_ceil(64);
    let Some(p) = prime(half, exponent, &small, random, stop)? else { return Ok(None) };
    let q = loop {
        let Some(q) = prime(half, exponent, &small, random, stop)? else { return Ok(None) };
        // Si se parecieran mucho, el módulo se factorizaría buscando cerca de su raíz. Con primos al azar no pasa nunca.
        if (half - 100..half).any(|i| (p[i / 64] ^ q[i / 64]) >> (i % 64) & 1 == 1) {
            break q;
        }
    };
    let less_one = |x: &[u64]| {
        let mut out = x.to_vec();
        out[0] ^= 1;
        out
    };
    let (p_less, q_less) = (less_one(&p), less_one(&q));
    let field = Montgomery::new(p.clone());
    let mut minus_two = p.clone();
    bignum::sub(&mut minus_two, &[2]);
    // Por el pequeño teorema de Fermat, `q^(p−2)` es la inversa de `q`.
    let inverse = field.decode(&field.pow(&field.encode(&q), &minus_two));
    let bytes = |x: &[u64]| strip_zeros(&bignum::to_bytes(x, 8 * x.len())).to_vec();
    Ok(Some(RsaParts {
        n: bytes(&bignum::mul(&p, &q)),
        e: strip_zeros(&exponent.to_be_bytes()).to_vec(),
        d: bytes(&undo(&bignum::mul(&p_less, &q_less), exponent)),
        dp: bytes(&undo(&p_less, exponent)[..len]),
        dq: bytes(&undo(&q_less, exponent)[..len]),
        qi: bytes(&inverse),
        p: bytes(&p),
        q: bytes(&q),
    }))
}

/// La inversa del exponente `e`, que es primo, módulo `m`, que no es múltiplo suyo.
///
/// Es `(1 + k·m) / e` con la única `k` que hace exacta la división, `−m⁻¹ mod e`: así solo hay que invertir un número pequeño.
fn undo(m: &[u64], e: u32) -> Vec<u64> {
    let rest = |x: u64| u64::from(bignum::div_small(&mut [x], e));
    let base = u64::from(bignum::div_small(&mut m.to_vec(), e));
    let mut inverse = 1;
    for bit in (0..32).rev() {
        inverse = rest(inverse * inverse);
        if (e - 2) >> bit & 1 == 1 {
            inverse = rest(inverse * base);
        }
    }
    let mut out = bignum::mul_small(m, u64::from(e) - inverse, 1);
    let left = bignum::div_small(&mut out, e);
    debug_assert_eq!(left, 0);
    out
}

fn small_primes() -> Vec<u32> {
    (3..SMALL_PRIMES_BELOW)
        .step_by(2)
        .filter(|n| (3..).step_by(2).take_while(|d| d * d <= *n).all(|d| n % d != 0))
        .collect()
}

/// Un primo de `bits` bits con los dos más altos a uno, para que el producto de dos tenga justo el doble, y tal que `p − 1` no es múltiplo de `e`.
fn prime(
    bits: usize,
    e: u32,
    small: &[u32],
    random: &mut dyn Random,
    stop: &dyn Fn() -> bool,
) -> io::Result<Option<Vec<u64>>> {
    let len = bits.div_ceil(64);
    let mut bytes = vec![0; bits.div_ceil(8)];
    // Uno de cada `bits/3` impares es primo. Pasar de cien veces eso solo puede ser un generador averiado.
    for _ in 0..100 * bits {
        if stop() {
            return Ok(None);
        }
        random.fill(&mut bytes)?;
        let mut x = bignum::from_bytes(&bytes, len);
        for bit in [bits - 1, bits - 2, 1, 0] {
            // Con los dos bits bajos a uno, `p − 1` solo es divisible por dos una vez, y la prueba de abajo no tiene que contar cuántas.
            x[bit / 64] |= 1 << (bit % 64);
        }
        for bit in bits..64 * len {
            x[bit / 64] &= !(1 << (bit % 64));
        }
        // Se puede tardar distinto con los que se tiran. El que se queda pasa por todas las comprobaciones.
        let has_factor = small.iter().any(|prime| bignum::div_small(&mut x.clone(), *prime) == 0);
        let fits_exponent = |x: &[u64]| bignum::div_small(&mut x.to_vec(), e) != 1;
        if !has_factor && fits_exponent(&x) && is_probably_prime(&x, bits, random)? {
            return Ok(Some(x));
        }
    }
    Err(io::Error::other("el generador de azar del sistema no funciona"))
}

/// La prueba de Miller y Rabin con bases al azar, para un número que deja 3 al dividir por 4.
fn is_probably_prime(x: &[u64], bits: usize, random: &mut dyn Random) -> io::Result<bool> {
    // Con números al azar de este tamaño sobran: la probabilidad de error no llega a 2⁻¹⁰⁰ (FIPS 186-5, tabla B.1).
    let rounds = if bits < 1024 { 40 } else { 8 };
    let field = Montgomery::new(x.to_vec());
    // `(x − 1) / 2`: quitar el bit bajo y dividir es desplazar.
    let half: Vec<u64> = (0..x.len()).map(|i| x[i] >> 1 | x.get(i + 1).copied().unwrap_or(0) << 63).collect();
    let mut bytes = vec![0; 8 * x.len()];
    for _ in 0..rounds {
        random.fill(&mut bytes)?;
        let base = field.encode(&bignum::from_bytes(&bytes, x.len()));
        let power = field.decode(&field.pow(&base, &half));
        let mut next = power.clone();
        bignum::add(&mut next, &[1]);
        // Tiene que ser 1 o −1. Una base múltiplo de `x` no dice nada, pero con números grandes no sale nunca.
        if is_one(&power) | bignum::equal(&next, x) | bignum::equal(&base, &[]) != u64::MAX {
            return Ok(false);
        }
    }
    Ok(true)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::SystemRandom;

    #[test]
    fn reconoce_los_primos() {
        let mut random = SystemRandom::new().unwrap();
        assert_eq!(small_primes()[..6], [3, 5, 7, 11, 13, 17]);
        // Los que dejan 3 al dividir por 4, entre los pequeños, uno por uno.
        let small = small_primes();
        for n in (7..1999_u64).step_by(4) {
            let is_prime = small.contains(&(n as u32));
            assert_eq!(is_probably_prime(&[n], 64, &mut random).unwrap(), is_prime, "{n}");
        }
        // 2¹²⁷ − 1 es primo, y 2⁶⁷ − 1 no lo es aunque Mersenne lo creyera.
        assert!(is_probably_prime(&[u64::MAX, u64::MAX >> 1], 127, &mut random).unwrap());
        assert!(!is_probably_prime(&[u64::MAX, 7], 67, &mut random).unwrap());
    }

    #[test]
    fn la_inversa_del_exponente() {
        for (m, e) in [(40_u64, 3), (1_000_000, 65537), (65538, 65537), (10, 3)] {
            let d = undo(&[m], e);
            assert_eq!((u128::from(d[0]) * u128::from(e) % u128::from(m), d[1]), (1, 0), "{m} {e}");
        }
    }
}
