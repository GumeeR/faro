//! Aritmética módulo 2²⁵⁵ − 19, el campo de X25519 y Ed25519.
//!
//! Cinco limbos de 51 bits dentro de palabras de 64. Los 13 bits que sobran dejan sumar sin propagar llevadas, y como 2²⁵⁵ ≡ 19, lo que se
//! sale por arriba vuelve por abajo multiplicado por 19. Un número tiene varias representaciones; [`Fe::to_bytes`] da la única canónica.

use crate::ct;

const MASK: u64 = (1 << 51) - 1;

/// Un elemento del campo. Entre operaciones, cada limbo ocupa como mucho 52 bits.
#[derive(Clone, Copy)]
pub(super) struct Fe([u64; 5]);

impl Fe {
    pub(super) const ZERO: Fe = Fe([0; 5]);
    pub(super) const ONE: Fe = Fe([1, 0, 0, 0, 0]);

    pub(super) const fn from_limbs(limbs: [u64; 5]) -> Fe {
        Fe(limbs)
    }

    /// Lee 32 bytes, primero el bajo, sin mirar el bit más alto. Admite valores sin reducir, como pide la RFC 7748.
    pub(super) fn from_bytes(bytes: &[u8; 32]) -> Fe {
        let word = |i: usize| u64::from_le_bytes(std::array::from_fn(|j| bytes[i + j]));
        Fe([
            word(0) & MASK,
            (word(6) >> 3) & MASK,
            (word(12) >> 6) & MASK,
            (word(19) >> 1) & MASK,
            (word(24) >> 12) & MASK,
        ])
    }

    /// El único representante menor que el módulo.
    pub(super) fn to_bytes(self) -> [u8; 32] {
        let Fe(mut h) = self.carry().carry();
        // `quotient` es 1 si `h ≥ p`: entonces `h + 19` se sale de 255 bits.
        let quotient = h.iter().fold(19, |carry, limb| (limb + carry) >> 51);
        h[0] += 19 * quotient;
        for i in 0..4 {
            h[i + 1] += h[i] >> 51;
            h[i] &= MASK;
        }
        h[4] &= MASK;
        let words = [h[0] | h[1] << 51, h[1] >> 13 | h[2] << 38, h[2] >> 26 | h[3] << 25, h[3] >> 39 | h[4] << 12];
        std::array::from_fn(|i| words[i / 8].to_le_bytes()[i % 8])
    }

    #[inline(always)]
    fn carry(self) -> Fe {
        let Fe(mut h) = self;
        for i in 0..4 {
            h[i + 1] += h[i] >> 51;
            h[i] &= MASK;
        }
        h[0] += 19 * (h[4] >> 51);
        h[4] &= MASK;
        Fe(h)
    }

    #[inline(always)]
    pub(super) fn add(&self, other: &Fe) -> Fe {
        Fe(std::array::from_fn(|i| self.0[i] + other.0[i])).carry()
    }

    #[inline(always)]
    pub(super) fn sub(&self, other: &Fe) -> Fe {
        // Se suma antes 4·p, que es cero en el campo, para que ningún limbo quede negativo.
        const FOUR_P: [u64; 5] = [4 * (MASK - 18), 4 * MASK, 4 * MASK, 4 * MASK, 4 * MASK];
        Fe(std::array::from_fn(|i| self.0[i] + FOUR_P[i] - other.0[i])).carry()
    }

    pub(super) fn negate(&self) -> Fe {
        Fe::ZERO.sub(self)
    }

    #[inline(always)]
    pub(super) fn mul(&self, other: &Fe) -> Fe {
        let (a, b) = (&self.0, &other.0);
        let product = |i: usize, j: usize| u128::from(a[i]) * u128::from(b[j]);
        // Lo que pasa del limbo 4 pesa 2²⁵⁵ más, es decir, 19 veces.
        let wrapped = |i: usize, j: usize| u128::from(a[i]) * u128::from(19 * b[j]);
        Fe::reduce([
            product(0, 0) + wrapped(1, 4) + wrapped(2, 3) + wrapped(3, 2) + wrapped(4, 1),
            product(0, 1) + product(1, 0) + wrapped(2, 4) + wrapped(3, 3) + wrapped(4, 2),
            product(0, 2) + product(1, 1) + product(2, 0) + wrapped(3, 4) + wrapped(4, 3),
            product(0, 3) + product(1, 2) + product(2, 1) + product(3, 0) + wrapped(4, 4),
            product(0, 4) + product(1, 3) + product(2, 2) + product(3, 1) + product(4, 0),
        ])
    }

    /// Como `mul(self)`, con los productos repetidos hechos una sola vez.
    #[inline(always)]
    pub(super) fn square(&self) -> Fe {
        let a = &self.0;
        let product = |i: usize, x: u64| u128::from(a[i]) * u128::from(x);
        let (twice_0, twice_1) = (2 * a[0], 2 * a[1]);
        let (a3_19, a4_19) = (19 * a[3], 19 * a[4]);
        Fe::reduce([
            product(0, a[0]) + product(1, 2 * a4_19) + product(2, 2 * a3_19),
            product(1, twice_0) + product(2, 2 * a4_19) + product(3, a3_19),
            product(2, twice_0) + product(1, a[1]) + product(3, 2 * a4_19),
            product(3, twice_0) + product(2, twice_1) + product(4, a4_19),
            product(4, twice_0) + product(3, twice_1) + product(2, a[2]),
        ])
    }

    #[inline(always)]
    fn reduce(wide: [u128; 5]) -> Fe {
        let mut out = [0; 5];
        let mut carry = 0;
        for (out, wide) in out.iter_mut().zip(wide) {
            let sum = wide + carry;
            *out = sum as u64 & MASK;
            carry = sum >> 51;
        }
        let low = u128::from(out[0]) + carry * 19;
        out[0] = low as u64 & MASK;
        out[1] += (low >> 51) as u64;
        Fe(out)
    }

    pub(super) fn mul_small(&self, n: u32) -> Fe {
        Fe::reduce(self.0.map(|limb| u128::from(limb) * u128::from(n)))
    }

    fn square_times(self, n: usize) -> Fe {
        (0..n).fold(self, |x, _| x.square())
    }

    /// `x^(2²⁵⁰ − 1)` y `x¹¹`: el tronco común de la inversa y la raíz cuadrada.
    fn power_chain(&self) -> (Fe, Fe) {
        let x2 = self.square();
        let x9 = x2.square_times(2).mul(self);
        let x11 = x9.mul(&x2);
        // `e(n)` es x^(2ⁿ − 1): elevar al cuadrado n veces y multiplicar duplica la cantidad de unos del exponente.
        let e5 = x11.square().mul(&x9);
        let e10 = e5.square_times(5).mul(&e5);
        let e20 = e10.square_times(10).mul(&e10);
        let e40 = e20.square_times(20).mul(&e20);
        let e50 = e40.square_times(10).mul(&e10);
        let e100 = e50.square_times(50).mul(&e50);
        let e200 = e100.square_times(100).mul(&e100);
        (e200.square_times(50).mul(&e50), x11)
    }

    /// `x⁻¹ = x^(p − 2)`, y 0 si `x` es 0.
    pub(super) fn invert(&self) -> Fe {
        let (e250, x11) = self.power_chain();
        e250.square_times(5).mul(&x11)
    }

    /// `x^((p − 5) / 8)`, de donde sale la raíz cuadrada.
    pub(super) fn power_p58(&self) -> Fe {
        self.power_chain().0.square_times(2).mul(self)
    }

    pub(super) fn equals(&self, other: &Fe) -> bool {
        ct::equal(&self.to_bytes(), &other.to_bytes())
    }

    /// El bit bajo del representante canónico: hace de «signo».
    pub(super) fn is_odd(&self) -> bool {
        self.to_bytes()[0] & 1 == 1
    }

    #[inline(always)]
    pub(super) fn select(mask: u64, a: &Fe, b: &Fe) -> Fe {
        Fe(ct::select(mask, &a.0, &b.0))
    }

    #[inline(always)]
    pub(super) fn swap(mask: u64, a: &mut Fe, b: &mut Fe) {
        ct::swap(mask, &mut a.0, &mut b.0);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn random(rng: &mut faro_base::Rng) -> Fe {
        // Limbos en el extremo de lo permitido: ahí es donde desbordaría un producto mal acotado.
        Fe(std::array::from_fn(|_| match rng.below(4) {
            0 => (1 << 52) - 1,
            1 => 0,
            _ => rng.u64() & MASK,
        }))
    }

    #[test]
    fn leyes_del_campo() {
        faro_base::rng::check("campo de 25519", 2000, |rng| {
            let (a, b, c) = (random(rng), random(rng), random(rng));
            assert!(a.mul(&b.add(&c)).equals(&a.mul(&b).add(&a.mul(&c))));
            assert!(a.square().equals(&a.mul(&a)));
            assert!(a.sub(&b).add(&b).equals(&a));
            assert!(a.add(&a.negate()).equals(&Fe::ZERO));
            assert!(a.mul_small(121_665).equals(&a.mul(&Fe([121_665, 0, 0, 0, 0]))));
            assert!(Fe::from_bytes(&a.to_bytes()).equals(&a));
            if !a.equals(&Fe::ZERO) {
                assert!(a.mul(&a.invert()).equals(&Fe::ONE));
            }
        });
    }

    #[test]
    fn el_representante_canonico_es_unico() {
        let p = Fe([MASK - 18, MASK, MASK, MASK, MASK]);
        assert_eq!(p.to_bytes(), [0; 32]);
        assert_eq!(p.add(&Fe::ONE).to_bytes(), Fe::ONE.to_bytes());
        let mut largest = [0xff; 32];
        (largest[0], largest[31]) = (0xec, 0x7f);
        assert_eq!(Fe::ZERO.sub(&Fe::ONE).to_bytes(), largest);
    }
}
