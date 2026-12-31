//! Curvas elípticas: P-256 y P-384 para certificados e intercambio de claves, X25519 para el intercambio y Ed25519 para firmas.

pub mod ed25519;
mod field25519;
pub mod nist;
pub mod x25519;

use crate::ct;

/// Un grupo escrito con sumas. Lo común a las curvas de NIST y a la de Edwards es cómo se multiplica por un número muy grande.
trait Group {
    type Point: Copy;

    fn identity(&self) -> Self::Point;

    /// Tiene que valer para cualquier pareja, también para un punto consigo mismo y con el neutro: no hay casos aparte que delaten nada.
    fn add(&self, a: &Self::Point, b: &Self::Point) -> Self::Point;

    fn double(&self, a: &Self::Point) -> Self::Point {
        self.add(a, a)
    }

    /// `b` si la máscara es todo unos y `a` si es cero.
    fn select(mask: u64, a: &Self::Point, b: &Self::Point) -> Self::Point;

    /// `0·p, 1·p, … 15·p`.
    fn multiples(&self, p: &Self::Point) -> [Self::Point; 16] {
        let mut table = [self.identity(); 16];
        for i in 1..16 {
            table[i] = self.add(&table[i - 1], p);
        }
        table
    }

    /// `scalar·p` sin que el tiempo dependa de `scalar`: cuatro bits cada vez, leyendo la tabla entera y sumando también los ceros.
    fn multiply(&self, scalar: &[u64], p: &Self::Point) -> Self::Point {
        let table = self.multiples(p);
        let mut out = self.identity();
        for digit in nibbles(scalar) {
            for _ in 0..4 {
                out = self.double(&out);
            }
            let mut chosen = table[0];
            for (i, entry) in table.iter().enumerate().skip(1) {
                chosen = Self::select(ct::mask_eq(digit, i as u64), &chosen, entry);
            }
            out = self.add(&out, &chosen);
        }
        out
    }

    /// `a·p + b·q`, compartiendo las duplicaciones. **Solo para comprobar firmas**: el tiempo depende de `a` y `b`.
    fn multiply_public(&self, a: &[u64], p: &Self::Point, b: &[u64], q: &Self::Point) -> Self::Point {
        let (table_p, table_q) = (self.multiples(p), self.multiples(q));
        let mut out = self.identity();
        for (a, b) in nibbles(a).zip(nibbles(b)) {
            for _ in 0..4 {
                out = self.double(&out);
            }
            if a != 0 {
                out = self.add(&out, &table_p[a as usize]);
            }
            if b != 0 {
                out = self.add(&out, &table_q[b as usize]);
            }
        }
        out
    }
}

/// Los grupos de cuatro bits, empezando por el más alto.
fn nibbles(scalar: &[u64]) -> impl Iterator<Item = u64> {
    scalar.iter().rev().flat_map(|limb| (0..16).rev().map(move |i| (limb >> (4 * i)) & 15))
}
