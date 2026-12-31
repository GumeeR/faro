//! Azar reproducible y pruebas de propiedades.

use std::panic::{AssertUnwindSafe, catch_unwind, resume_unwind};

/// Generador xoshiro256**. Rápido y de buena calidad, pero **predecible**: no sirve para claves ni para testigos.
#[derive(Debug, Clone)]
pub struct Rng([u64; 4]);

impl Rng {
    /// La misma semilla da siempre la misma secuencia.
    pub fn new(seed: u64) -> Rng {
        // SplitMix64 reparte los bits de la semilla: sin él, semillas parecidas darían secuencias parecidas.
        let mut s = seed;
        Rng(std::array::from_fn(|_| {
            s = s.wrapping_add(0x9e37_79b9_7f4a_7c15);
            let z = (s ^ (s >> 30)).wrapping_mul(0xbf58_476d_1ce4_e5b9);
            let z = (z ^ (z >> 27)).wrapping_mul(0x94d0_49bb_1331_11eb);
            z ^ (z >> 31)
        }))
    }

    /// 64 bits.
    pub fn u64(&mut self) -> u64 {
        let s = &mut self.0;
        let out = s[1].wrapping_mul(5).rotate_left(7).wrapping_mul(9);
        let t = s[1] << 17;
        s[2] ^= s[0];
        s[3] ^= s[1];
        s[1] ^= s[2];
        s[0] ^= s[3];
        s[2] ^= t;
        s[3] = s[3].rotate_left(45);
        out
    }

    /// Entero en `0..n`. Con `n = 0` devuelve 0.
    pub fn below(&mut self, n: usize) -> usize {
        ((u128::from(self.u64()) * n as u128) >> 64) as usize
    }

    /// Entero entre los dos extremos, ambos incluidos.
    pub fn between(&mut self, lo: i64, hi: i64) -> i64 {
        debug_assert!(lo <= hi);
        let span = hi.wrapping_sub(lo) as u64;
        if span == u64::MAX {
            return self.u64() as i64;
        }
        lo.wrapping_add(((u128::from(self.u64()) * (u128::from(span) + 1)) >> 64) as i64)
    }

    /// Real en `[0, 1)`.
    pub fn f64(&mut self) -> f64 {
        (self.u64() >> 11) as f64 / (1u64 << 53) as f64
    }

    /// Real en `[0, 1)`.
    pub fn f32(&mut self) -> f32 {
        (self.u64() >> 40) as f32 / (1u32 << 24) as f32
    }

    /// Verdadero con probabilidad `p`.
    pub fn chance(&mut self, p: f64) -> bool {
        self.f64() < p
    }

    /// Un elemento al azar.
    ///
    /// # Panics
    ///
    /// Si la lista está vacía.
    pub fn pick<'a, T>(&mut self, items: &'a [T]) -> &'a T {
        &items[self.below(items.len())]
    }

    /// `n` bytes.
    pub fn bytes(&mut self, n: usize) -> Vec<u8> {
        (0..n).map(|_| self.u64() as u8).collect()
    }
}

/// Repite una prueba con `cases` semillas distintas. Si alguna falla, dice cuál: `SEMILLA=123 cargo test nombre`
/// repite solo ese caso.
///
/// ```
/// faro_base::rng::check("suma conmutativa", 100, |rng| {
///     let (a, b) = (rng.below(1000), rng.below(1000));
///     assert_eq!(a + b, b + a);
/// });
/// ```
pub fn check(name: &str, cases: u64, property: impl Fn(&mut Rng)) {
    if let Some(seed) = std::env::var("SEMILLA").ok().and_then(|s| s.parse().ok()) {
        return property(&mut Rng::new(seed));
    }
    for seed in 0..cases {
        if let Err(panic) = catch_unwind(AssertUnwindSafe(|| property(&mut Rng::new(seed)))) {
            eprintln!("«{name}» falla con SEMILLA={seed}");
            resume_unwind(panic);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn es_reproducible_y_respeta_los_limites() {
        let (mut a, mut b) = (Rng::new(7), Rng::new(7));
        for _ in 0..1000 {
            assert_eq!(a.u64(), b.u64());
        }
        let mut seen = [false; 5];
        for _ in 0..200 {
            seen[a.below(5)] = true;
            assert!((-3..=3).contains(&a.between(-3, 3)));
            assert!((0.0..1.0).contains(&a.f32()));
        }
        assert_eq!(seen, [true; 5]);
        assert_eq!(a.below(0), 0);
        a.between(i64::MIN, i64::MAX);
    }

    #[test]
    #[should_panic(expected = "siete")]
    fn check_propaga_el_fallo() {
        let calls = std::cell::Cell::new(0);
        check("a propósito", 100, |_| {
            calls.set(calls.get() + 1);
            assert!(calls.get() != 7, "siete");
        });
    }
}
