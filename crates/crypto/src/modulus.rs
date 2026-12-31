//! Aritmética módulo un primo de tamaño fijo, en la forma de Montgomery.
//!
//! Dividir es lo caro de trabajar módulo `m`. Montgomery lo evita: en lugar de `x` se guarda `x·R mod m`, con `R = 2^(64·N)`. El
//! producto de dos números así lleva una `R` de más, y quitarla es dividir por una potencia de dos: se suma un múltiplo de `m` que haga
//! ceros los bits bajos y se tiran. Las mismas operaciones sirven para los campos y los órdenes de P-256, P-384 y Ed25519.
//!
//! Los números son `N` limbos de 64 bits, el menos significativo primero. Ninguna operación tiene ramas que dependan de los valores.

use crate::ct;

/// Un número en forma de Montgomery, siempre menor que el módulo. El tipo evita confundirlo con un entero normal.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct Elem<const N: usize>(pub(crate) [u64; N]);

impl<const N: usize> Elem<N> {
    pub(crate) const ZERO: Elem<N> = Elem([0; N]);
}

/// Un módulo primo con lo que Montgomery necesita saber de él, calculado al compilar.
pub(crate) struct Modulus<const N: usize> {
    m: [u64; N],
    /// `R mod m`: el 1 en forma de Montgomery.
    pub(crate) one: Elem<N>,
    /// `R² mod m`: multiplicar por él pasa a forma de Montgomery.
    r_squared: Elem<N>,
    /// `-m⁻¹ mod 2⁶⁴`.
    inverse: u64,
}

// La biblioteca estándar tiene `carrying_add` y compañía, pero todavía no se pueden usar al compilar.

/// `a + b + carry`, y si se ha desbordado.
#[inline(always)]
const fn add_carry(a: u64, b: u64, carry: bool) -> (u64, bool) {
    let (sum, first) = a.overflowing_add(b);
    let (sum, second) = sum.overflowing_add(carry as u64);
    (sum, first | second)
}

/// `a - b - borrow`, y si no cabía.
#[inline(always)]
const fn sub_borrow(a: u64, b: u64, borrow: bool) -> (u64, bool) {
    let (difference, first) = a.overflowing_sub(b);
    let (difference, second) = difference.overflowing_sub(borrow as u64);
    (difference, first | second)
}

/// `a·b + c + d`, que siempre cabe en dos palabras: la baja y la alta.
#[inline(always)]
const fn mul_add(a: u64, b: u64, c: u64, d: u64) -> (u64, u64) {
    let wide = a as u128 * b as u128 + c as u128 + d as u128;
    (wide as u64, (wide >> 64) as u64)
}

/// `a - b`, y si no cabía.
const fn subtract<const N: usize>(a: &[u64; N], b: &[u64; N]) -> ([u64; N], bool) {
    let (mut out, mut borrow, mut i) = ([0; N], false, 0);
    while i < N {
        (out[i], borrow) = sub_borrow(a[i], b[i], borrow);
        i += 1;
    }
    (out, borrow)
}

// Las funciones `const` no admiten `for` ni cierres: de ahí los `while`.
impl<const N: usize> Modulus<N> {
    /// `m` tiene que ser impar.
    pub(crate) const fn new(m: [u64; N]) -> Modulus<N> {
        assert!(m[0] & 1 == 1);
        // Newton: cada vuelta duplica los bits correctos de la inversa módulo una potencia de dos.
        let (mut inverse, mut i) = (1_u64, 0);
        while i < 6 {
            inverse = inverse.wrapping_mul(2_u64.wrapping_sub(m[0].wrapping_mul(inverse)));
            i += 1;
        }
        let mut modulus = Modulus { m, one: Elem([0; N]), r_squared: Elem([0; N]), inverse: inverse.wrapping_neg() };
        // Duplicando el 1 se llega a R y después a R².
        let (mut power, mut i) = (Elem([0; N]), 0);
        power.0[0] = 1;
        while i < 128 * N {
            power = modulus.add(&power, &power);
            i += 1;
            if i == 64 * N {
                modulus.one = power;
            }
        }
        modulus.r_squared = power;
        modulus
    }

    /// Resta `m` si `carry·R + value ≥ m`. Como mucho sobra un `m`.
    const fn reduce_once(&self, value: [u64; N], carry: bool) -> Elem<N> {
        let (reduced, borrow) = subtract(&value, &self.m);
        // Se queda el original solo si la resta no cabía y tampoco había llevada.
        let keep = ((borrow & !carry) as u64).wrapping_neg();
        let (mut out, mut i) = ([0; N], 0);
        while i < N {
            out[i] = reduced[i] ^ (keep & (reduced[i] ^ value[i]));
            i += 1;
        }
        Elem(out)
    }

    #[inline(always)]
    pub(crate) const fn add(&self, a: &Elem<N>, b: &Elem<N>) -> Elem<N> {
        let (mut out, mut carry, mut i) = ([0; N], false, 0);
        while i < N {
            (out[i], carry) = add_carry(a.0[i], b.0[i], carry);
            i += 1;
        }
        self.reduce_once(out, carry)
    }

    #[inline(always)]
    pub(crate) fn sub(&self, a: &Elem<N>, b: &Elem<N>) -> Elem<N> {
        let (difference, borrow) = subtract(&a.0, &b.0);
        // Si no cabía se suma `m`; si cabía, se suma cero.
        let mask = ct::mask(u64::from(borrow));
        let (mut out, mut carry) = ([0; N], false);
        for i in 0..N {
            (out[i], carry) = add_carry(difference[i], self.m[i] & mask, carry);
        }
        Elem(out)
    }

    /// `a·b/R mod m`. Alterna una fila de la multiplicación con una de la reducción (método CIOS).
    ///
    /// El resultado es correcto aunque uno de los factores pase de `m`, mientras el otro no: `a·b < m·R` es lo único que hace falta.
    #[inline]
    pub(crate) const fn mul(&self, a: &Elem<N>, b: &Elem<N>) -> Elem<N> {
        let (mut t, mut overflow) = ([0_u64; N], false);
        let mut i = 0;
        while i < N {
            let (mut carry, mut j) = (0, 0);
            while j < N {
                (t[j], carry) = mul_add(a.0[j], b.0[i], t[j], carry);
                j += 1;
            }
            let (top, first) = carry.overflowing_add(overflow as u64);
            // Este múltiplo de `m` pone a cero el limbo más bajo, que se descarta.
            let q = t[0].wrapping_mul(self.inverse);
            let (_, mut carry) = mul_add(q, self.m[0], t[0], 0);
            let mut j = 1;
            while j < N {
                (t[j - 1], carry) = mul_add(q, self.m[j], t[j], carry);
                j += 1;
            }
            let (last, second) = top.overflowing_add(carry);
            t[N - 1] = last;
            overflow = first | second;
            i += 1;
        }
        self.reduce_once(t, overflow)
    }

    #[inline(always)]
    pub(crate) fn square(&self, a: &Elem<N>) -> Elem<N> {
        self.mul(a, a)
    }

    /// Pasa un entero a forma de Montgomery. Si es mayor que `m`, lo reduce.
    pub(crate) const fn encode(&self, value: &[u64; N]) -> Elem<N> {
        self.mul(&Elem(*value), &self.r_squared)
    }

    /// El entero de siempre, menor que `m`.
    pub(crate) fn decode(&self, value: &Elem<N>) -> [u64; N] {
        let mut one = [0; N];
        one[0] = 1;
        self.mul(value, &Elem(one)).0
    }

    /// Reduce un número del doble de tamaño: `low + high·R`.
    pub(crate) fn encode_wide(&self, low: &[u64; N], high: &[u64; N]) -> Elem<N> {
        self.add(&self.encode(low), &self.encode(&self.encode(high).0))
    }

    /// `a⁻¹`, y 0 si `a` es 0. Por el pequeño teorema de Fermat es `a^(m-2)`.
    ///
    /// Las ramas son sobre el exponente, que es público.
    pub(crate) fn invert(&self, a: &Elem<N>) -> Elem<N> {
        let mut two = [0; N];
        two[0] = 2;
        let (exponent, _) = subtract(&self.m, &two);
        let mut powers = [self.one; 16];
        for i in 1..16 {
            powers[i] = self.mul(&powers[i - 1], a);
        }
        let mut out = self.one;
        for limb in exponent.iter().rev() {
            for shift in (0..16).rev() {
                for _ in 0..4 {
                    out = self.square(&out);
                }
                out = self.mul(&out, &powers[(limb >> (4 * shift)) as usize & 15]);
            }
        }
        out
    }

    /// ¿Está ya reducido?
    pub(crate) fn contains(&self, value: &[u64; N]) -> bool {
        subtract(value, &self.m).1
    }
}

/// Lee un entero sin signo, primero el byte alto. `None` si no cabe en `N` limbos.
pub(crate) fn from_be_bytes<const N: usize>(bytes: &[u8]) -> Option<[u64; N]> {
    if bytes.len() > 8 * N {
        return None;
    }
    let mut out = [0; N];
    for (limb, chunk) in out.iter_mut().zip(bytes.rchunks(8)) {
        *limb = chunk.iter().fold(0, |acc, b| acc << 8 | u64::from(*b));
    }
    Some(out)
}

/// Escribe el número entero en `8·N` bytes, primero el alto.
pub(crate) fn to_be_bytes<const N: usize>(limbs: &[u64; N]) -> Vec<u8> {
    limbs.iter().rev().flat_map(|limb| limb.to_be_bytes()).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Un módulo de 128 bits, para poder contrastar con `u128`: 2¹²⁷ − 1, que es primo.
    const M: Modulus<2> = Modulus::new([u64::MAX, u64::MAX >> 1]);
    const P: u128 = u128::MAX >> 1;

    fn split(x: u128) -> [u64; 2] {
        [x as u64, (x >> 64) as u64]
    }

    fn multiply(mut a: u128, mut b: u128) -> u128 {
        let mut out = 0;
        while b > 0 {
            out = if b & 1 == 1 { (out + a) % P } else { out };
            a = (a + a) % P;
            b >>= 1;
        }
        out
    }

    #[test]
    fn suma_resta_producto_e_inversa() {
        faro_base::rng::check("Montgomery", 500, |rng| {
            let mut number = || match rng.below(6) {
                0 => rng.below(3) as u128,
                1 => P - 1 - rng.below(3) as u128,
                _ => (u128::from(rng.u64()) << 64 | u128::from(rng.u64())) % P,
            };
            let (a, b) = (number(), number());
            let (x, y) = (M.encode(&split(a)), M.encode(&split(b)));
            assert_eq!(M.decode(&M.add(&x, &y)), split((a + b) % P), "{a} + {b}");
            assert_eq!(M.decode(&M.sub(&x, &y)), split((a + P - b) % P), "{a} - {b}");
            assert_eq!(M.decode(&M.mul(&x, &y)), split(multiply(a, b)), "{a} · {b}");
            if a != 0 {
                assert_eq!(M.mul(&x, &M.invert(&x)), M.one, "1 / {a}");
            }
            // 2¹²⁸ ≡ 2 módulo 2¹²⁷ − 1.
            assert_eq!(M.decode(&M.encode_wide(&split(a), &split(b))), split((a + (b + b) % P) % P));
        });
    }

    #[test]
    fn bytes_de_ida_y_vuelta() {
        assert_eq!(from_be_bytes::<2>(&[1, 0, 0, 0, 0, 0, 0, 0, 2]), Some([2, 1]));
        assert_eq!(from_be_bytes::<1>(&[0; 9]), None);
        assert_eq!(to_be_bytes(&[2_u64, 1]), [0, 0, 0, 0, 0, 0, 0, 1, 0, 0, 0, 0, 0, 0, 0, 2]);
    }
}
