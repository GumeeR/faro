//! Números enteros de tamaño variable para RSA, en listas de limbos de 64 bits con el menos significativo primero.
//!
//! El tamaño de cada número es público (sale del de la clave), y **nada más lo es**: ninguna función tiene ramas ni índices que dependan de los
//! valores. Los exponentes públicos sí se notan.

use crate::ct;

/// Los bytes, con el alto primero, en `len` limbos. Tienen que caber.
pub(crate) fn from_bytes(bytes: &[u8], len: usize) -> Vec<u64> {
    let mut out = vec![0; len];
    for (i, b) in bytes.iter().rev().enumerate().take(8 * len) {
        out[i / 8] |= u64::from(*b) << (8 * (i % 8));
    }
    out
}

/// Los `len` bytes bajos, con el alto primero.
pub(crate) fn to_bytes(limbs: &[u64], len: usize) -> Vec<u8> {
    (0..len).rev().map(|i| limbs.get(i / 8).map_or(0, |limb| (limb >> (8 * (i % 8))) as u8)).collect()
}

/// `a += b`, y lo que se lleva. `b` no es más largo que `a`.
pub(crate) fn add(a: &mut [u64], b: &[u64]) -> u64 {
    let mut carry = 0;
    for (i, x) in a.iter_mut().enumerate() {
        let sum = u128::from(*x) + u128::from(b.get(i).copied().unwrap_or(0)) + u128::from(carry);
        (*x, carry) = (sum as u64, (sum >> 64) as u64);
    }
    carry
}

/// `a -= b & mask`, y 1 si no cabía. `b` no es más largo que `a`.
fn sub_masked(a: &mut [u64], b: &[u64], mask: u64) -> u64 {
    let mut borrow = 0;
    for (i, x) in a.iter_mut().enumerate() {
        let b = b.get(i).copied().unwrap_or(0) & mask;
        let difference = u128::from(*x).wrapping_sub(u128::from(b)).wrapping_sub(u128::from(borrow));
        (*x, borrow) = (difference as u64, (difference >> 64) as u64 & 1);
    }
    borrow
}

/// `a -= b`, y 1 si no cabía.
pub(crate) fn sub(a: &mut [u64], b: &[u64]) -> u64 {
    sub_masked(a, b, u64::MAX)
}

/// Todo unos si `a < b`. Miden lo mismo.
pub(crate) fn less(a: &[u64], b: &[u64]) -> u64 {
    let mut borrow = 0;
    for (a, b) in a.iter().zip(b) {
        borrow = ((u128::from(*a).wrapping_sub(u128::from(*b)).wrapping_sub(u128::from(borrow))) >> 64) as u64 & 1;
    }
    ct::mask(borrow)
}

/// Resta `m` si `a`, con `top` por encima, no es menor. Miden lo mismo.
fn reduce_once(a: &mut [u64], top: u64, m: &[u64]) {
    // `top` es 0 o 1. Si es 1 hay que restar seguro.
    let keep = less(a, m) & !ct::mask(top);
    sub_masked(a, m, !keep);
}

/// `a · b`.
pub(crate) fn mul(a: &[u64], b: &[u64]) -> Vec<u64> {
    let mut out = vec![0_u64; a.len() + b.len()];
    for (i, x) in a.iter().enumerate() {
        let mut carry = 0;
        for (j, y) in b.iter().enumerate() {
            (out[i + j], carry) = x.carrying_mul_add(*y, out[i + j], carry);
        }
        out[i + b.len()] = carry;
    }
    out
}

/// `a · small + more`, con un limbo más de lo que mide `a`.
pub(crate) fn mul_small(a: &[u64], small: u64, more: u64) -> Vec<u64> {
    let mut carry = more;
    let mut out: Vec<u64> = a
        .iter()
        .map(|x| {
            let low;
            (low, carry) = x.carrying_mul(small, carry);
            low
        })
        .collect();
    out.push(carry);
    out
}

/// Divide por un número público de menos de 32 bits y da el resto. Dividir puede tardar distinto según el dividendo, así que se hace bit a bit.
pub(crate) fn div_small(a: &mut [u64], small: u32) -> u32 {
    let small = u64::from(small);
    let mut rest = 0_u64;
    for limb in a.iter_mut().rev() {
        let mut quotient = 0;
        for bit in (0..64).rev() {
            rest = rest << 1 | (*limb >> bit & 1);
            let fits = (rest.wrapping_sub(small) >> 63) ^ 1;
            rest -= small & ct::mask(fits);
            quotient |= fits << bit;
        }
        *limb = quotient;
    }
    rest as u32
}

/// `a mod m`, con cualquier `m` que no sea cero, también par. Va bit a bit: solo para lo que se hace una vez por clave.
pub(crate) fn rem(a: &[u64], m: &[u64]) -> Vec<u64> {
    let mut out = vec![0; m.len()];
    for limb in a.iter().rev() {
        for bit in (0..64).rev() {
            let top = double(&mut out, limb >> bit & 1);
            reduce_once(&mut out, top, m);
        }
    }
    out
}

/// `a = 2·a + bit`, y el bit que sale por arriba.
fn double(a: &mut [u64], bit: u64) -> u64 {
    let mut carry = bit;
    for limb in a {
        (*limb, carry) = (*limb << 1 | carry, *limb >> 63);
    }
    carry
}

/// Todo unos si son iguales. Lo que mida uno de más tiene que ser cero.
pub(crate) fn equal(a: &[u64], b: &[u64]) -> u64 {
    let at = |x: &[u64], i: usize| x.get(i).copied().unwrap_or(0);
    ct::mask_eq((0..a.len().max(b.len())).fold(0, |acc, i| acc | (at(a, i) ^ at(b, i))), 0)
}

/// Un módulo impar con lo que necesita la forma de Montgomery (véase [`crate::modulus`]), que aquí se calcula al vuelo.
#[derive(Clone)]
pub(crate) struct Montgomery {
    m: Vec<u64>,
    /// `R² mod m`, con `R = 2^(64·limbos)`.
    r_squared: Vec<u64>,
    /// `-m⁻¹ mod 2⁶⁴`.
    inverse: u64,
}

impl Montgomery {
    /// `m` es impar y mayor que 1. Sus limbos altos pueden ser cero.
    pub(crate) fn new(m: Vec<u64>) -> Montgomery {
        debug_assert!(m[0] & 1 == 1);
        let inverse =
            (0..6).fold(1_u64, |x, _| x.wrapping_mul(2_u64.wrapping_sub(m[0].wrapping_mul(x)))).wrapping_neg();
        let len = m.len();
        // `R·2^len` a fuerza de duplicar; cada cuadrado de Montgomery duplica lo que sobra de `R`, y tras seis sobra otra `R`.
        let mut one = vec![0; len];
        one[0] = 1;
        let mut r_squared = rem(&one, &m);
        for _ in 0..65 * len {
            let top = double(&mut r_squared, 0);
            reduce_once(&mut r_squared, top, &m);
        }
        let mut out = Montgomery { m, r_squared: Vec::new(), inverse };
        for _ in 0..6 {
            r_squared = out.mul(&r_squared, &r_squared);
        }
        out.r_squared = r_squared;
        out
    }

    pub(crate) fn modulus(&self) -> &[u64] {
        &self.m
    }

    /// `a·b/R mod m`. Uno de los dos puede no estar reducido, con tal de que quepa en los mismos limbos.
    pub(crate) fn mul(&self, a: &[u64], b: &[u64]) -> Vec<u64> {
        let mut out = vec![0; self.m.len()];
        self.mul_into(a, b, &mut out);
        out
    }

    fn mul_into(&self, a: &[u64], b: &[u64], t: &mut [u64]) {
        let len = self.m.len();
        let (a, m, t) = (&a[..len], &self.m[..len], &mut t[..len]);
        t.fill(0);
        let mut overflow = 0;
        for b in b {
            let mut carry = 0;
            for (t, a) in t.iter_mut().zip(a) {
                (*t, carry) = a.carrying_mul_add(*b, *t, carry);
            }
            let top = u128::from(carry) + u128::from(overflow);
            let q = t[0].wrapping_mul(self.inverse);
            let (_, mut carry) = q.carrying_mul_add(m[0], t[0], 0);
            for j in 1..len {
                (t[j - 1], carry) = q.carrying_mul_add(m[j], t[j], carry);
            }
            let top = top + u128::from(carry);
            (t[len - 1], overflow) = (top as u64, (top >> 64) as u64);
        }
        reduce_once(t, overflow, m);
    }

    /// Pasa a la forma de Montgomery.
    pub(crate) fn encode(&self, a: &[u64]) -> Vec<u64> {
        self.mul(a, &self.r_squared)
    }

    /// Sale de la forma de Montgomery.
    pub(crate) fn decode(&self, a: &[u64]) -> Vec<u64> {
        let mut one = vec![0; self.m.len()];
        one[0] = 1;
        self.mul(a, &one)
    }

    /// `a mod m` de un número con el doble de limbos y menor que `m·R`, en forma de Montgomery.
    pub(crate) fn encode_wide(&self, a: &[u64]) -> Vec<u64> {
        let (low, high) = a.split_at(self.m.len());
        // `(alto·R + bajo)`: pasar `alto` a Montgomery ya es multiplicarlo por `R`, y hace falta otra vez para dejarlo en esa forma.
        let mut out = self.encode(&self.encode(high));
        let top = add(&mut out, &self.encode(low));
        reduce_once(&mut out, top, &self.m);
        out
    }

    pub(crate) fn sub(&self, a: &[u64], b: &[u64]) -> Vec<u64> {
        let mut out = a.to_vec();
        let borrow = sub(&mut out, b);
        // Si no cabía, se ha dado la vuelta: sumar el módulo lo arregla.
        let fix: Vec<u64> = self.m.iter().map(|limb| limb & ct::mask(borrow)).collect();
        add(&mut out, &fix);
        out
    }

    /// `base^exponent`, con la base y el resultado en forma de Montgomery. El exponente es secreto: se recorre entero, de cuatro en cuatro bits, y
    /// de la tabla se leen siempre las 16 entradas.
    pub(crate) fn pow(&self, base: &[u64], exponent: &[u64]) -> Vec<u64> {
        let len = self.m.len();
        let mut one = vec![0; len];
        one[0] = 1;
        let mut table = Vec::with_capacity(16 * len);
        table.extend(self.encode(&one));
        for i in 1..16 {
            let next = self.mul(&table[(i - 1) * len..], base);
            table.extend(next);
        }
        let mut power = table[..len].to_vec();
        let (mut entry, mut spare) = (vec![0; len], vec![0; len]);
        for limb in exponent.iter().rev() {
            for shift in (0..16).rev() {
                for _ in 0..4 {
                    self.mul_into(&power, &power, &mut spare);
                    std::mem::swap(&mut power, &mut spare);
                }
                let digit = limb >> (4 * shift) & 15;
                entry.fill(0);
                for (i, row) in table.chunks_exact(len).enumerate() {
                    let mask = ct::mask_eq(i as u64, digit);
                    entry.iter_mut().zip(row).for_each(|(e, r)| *e |= r & mask);
                }
                self.mul_into(&power, &entry, &mut spare);
                std::mem::swap(&mut power, &mut spare);
            }
        }
        power
    }

    /// [`pow`](Self::pow) con un exponente público, que no es cero.
    pub(crate) fn pow_public(&self, base: &[u64], exponent: u64) -> Vec<u64> {
        let mut power = base.to_vec();
        for bit in (0..exponent.ilog2()).rev() {
            power = self.mul(&power, &power);
            if exponent >> bit & 1 == 1 {
                power = self.mul(&power, base);
            }
        }
        power
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Con números de 64 bits se puede comprobar todo con la aritmética de siempre.
    #[test]
    fn como_la_aritmetica_corriente() {
        faro_base::rng::check("bignum", 300, |rng| {
            let (a, b) = (u128::from(rng.u64()) << 64 | u128::from(rng.u64()), rng.u64() | 1);
            let limbs = [a as u64, (a >> 64) as u64];
            assert_eq!(rem(&limbs, &[b]), [(a % u128::from(b)) as u64]);
            let small = rng.u64() as u32 | 1;
            let mut quotient = limbs;
            assert_eq!(u128::from(div_small(&mut quotient, small)), a % u128::from(small));
            assert_eq!(u128::from(quotient[1]) << 64 | u128::from(quotient[0]), a / u128::from(small));
            let m = Montgomery::new(vec![b, 0]);
            let (x, y) = (rng.u64() % b, rng.u64() % b);
            let product = m.decode(&m.mul(&m.encode(&[x, 0]), &m.encode(&[y, 0])));
            assert_eq!(product, [(u128::from(x) * u128::from(y) % u128::from(b)) as u64, 0]);
            let difference = m.decode(&m.sub(&m.encode(&[x, 0]), &m.encode(&[y, 0])));
            assert_eq!(difference, [((u128::from(x) + u128::from(b) - u128::from(y)) % u128::from(b)) as u64, 0]);
            let mut expected = 1_u128 % u128::from(b);
            let exponent = rng.below(200) as u64;
            (0..exponent).for_each(|_| expected = expected * u128::from(x) % u128::from(b));
            assert_eq!(m.decode(&m.pow(&m.encode(&[x, 0]), &[exponent])), [expected as u64, 0]);
            if exponent > 0 {
                assert_eq!(m.decode(&m.pow_public(&m.encode(&[x, 0]), exponent)), [expected as u64, 0]);
            }
            // `(q·m + r)` con el doble de limbos.
            let wide = add_wide(&mul(&[b, 0], &[rng.u64(), rng.u64()]), x);
            assert_eq!(m.decode(&m.encode_wide(&wide)), [x, 0]);
        });
    }

    fn add_wide(a: &[u64], small: u64) -> Vec<u64> {
        let mut out = a.to_vec();
        add(&mut out, &[small]);
        out
    }

    #[test]
    fn bytes_y_comparaciones() {
        let limbs = from_bytes(&[1, 2, 3, 4, 5, 6, 7, 8, 9], 2);
        assert_eq!(limbs, [0x0203_0405_0607_0809, 1]);
        assert_eq!(to_bytes(&limbs, 9), [1, 2, 3, 4, 5, 6, 7, 8, 9]);
        assert_eq!(to_bytes(&limbs, 2), [8, 9]);
        assert_eq!((less(&[1, 2], &[0, 3]), less(&[1, 2], &[1, 2]), less(&[2, 2], &[1, 2])), (u64::MAX, 0, 0));
        assert_eq!((equal(&[1, 0], &[1]), equal(&[1, 1], &[1])), (u64::MAX, 0));
        assert_eq!(mul_small(&[u64::MAX], 3, 1), [u64::MAX - 1, 2]);
    }
}
