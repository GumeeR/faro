//! Producto de números enormes con la transformada rápida de Fourier.
//!
//! Multiplicar dos números es multiplicar dos polinomios, el de sus cifras, y ver cuánto valen en la base. Un polinomio también se puede
//! describir por lo que vale en muchos puntos, y así multiplicar es trivial: punto a punto. La transformada pasa de una descripción a la
//! otra en `n·log n` pasos si los puntos son las raíces de la unidad.
//!
//! En vez de números complejos, que se redondean, se usan enteros módulo un primo que también tiene raíces de la unidad de sobra:
//! `2^64 - 2^32 + 1`. Reducir módulo ese primo solo necesita sumas y restas.

use super::mag::{Mag, trim};

const PRIME: u64 = 0xffff_ffff_0000_0001;
/// `2^64 mod PRIME`
const WRAP: u64 = 0xffff_ffff;
/// Sus potencias dan todos los números menores que el primo, menos el cero.
const GENERATOR: u64 = 7;
/// Cada cifra de 64 bits son cuatro coeficientes. Con 16 bits, la suma de los productos cabe de sobra por debajo del primo.
const PIECES: usize = 4;
const PIECE_BITS: usize = 16;

/// `a * b`
pub(super) fn mul(a: &[u64], b: &[u64]) -> Mag {
    let size = ((a.len() + b.len()) * PIECES).next_power_of_two();
    let mut product = coefficients(a, size);
    let roots = Roots::new(root_of_unity(size), size);
    roots.evaluate(&mut product);
    if std::ptr::eq(a, b) {
        product.iter_mut().for_each(|x| *x = times(*x, *x));
    } else {
        let mut other = coefficients(b, size);
        roots.evaluate(&mut other);
        product.iter_mut().zip(other).for_each(|(x, y)| *x = times(*x, y));
    }
    Roots::new(inverse(root_of_unity(size)), size).interpolate(&mut product);

    // Los coeficientes no han llegado a dar la vuelta al primo, así que son los de verdad. Falta llevarse lo que no cabe en cada uno.
    let scale = inverse(size as u64);
    let mut out = vec![0; a.len() + b.len()];
    let mut carry = 0_u128;
    for (word, piece) in out.iter_mut().zip(product.as_chunks::<PIECES>().0) {
        for (i, &x) in piece.iter().enumerate() {
            carry += u128::from(times(x, scale));
            *word |= (carry as u64 & 0xffff) << (i * PIECE_BITS);
            carry >>= PIECE_BITS;
        }
    }
    debug_assert_eq!(carry, 0, "el producto cabe en la suma de las cifras");
    trim(out)
}

fn coefficients(digits: &[u64], size: usize) -> Vec<u64> {
    let mut out = Vec::with_capacity(size);
    out.extend(digits.iter().flat_map(|&d| [d & 0xffff, d >> 16 & 0xffff, d >> 32 & 0xffff, d >> 48]));
    out.resize(size, 0);
    out
}

/// Las potencias de una raíz de la unidad de orden `size`, y las de su cuadrado, y las del cuadrado de este… Cada nivel, seguido en
/// memoria, que es como se usan.
struct Roots(Vec<Vec<u64>>);

impl Roots {
    fn new(root: u64, size: usize) -> Roots {
        let powers = std::iter::successors(Some(1), |&power| Some(times(power, root)));
        let mut levels = vec![powers.take(size / 2).collect::<Vec<u64>>()];
        while let Some(last) = levels.last().filter(|last| last.len() > 1) {
            levels.push(last.iter().copied().step_by(2).collect());
        }
        Roots(levels)
    }

    /// De coeficientes a valores en las raíces de la unidad, que quedan desordenados: no importa, porque los dos factores quedan igual.
    fn evaluate(&self, values: &mut [u64]) {
        fn step(values: &mut [u64], levels: &[Vec<u64>]) {
            let Some((powers, rest)) = levels.split_first() else { return };
            let (low, high) = values.split_at_mut(powers.len());
            for ((x, y), &power) in low.iter_mut().zip(high.iter_mut()).zip(powers) {
                (*x, *y) = (plus(*x, *y), times(minus(*x, *y), power));
            }
            step(low, rest);
            step(high, rest);
        }
        step(values, &self.0);
    }

    /// Lo contrario, con las raíces inversas y sin dividir por el tamaño.
    fn interpolate(&self, values: &mut [u64]) {
        fn step(values: &mut [u64], levels: &[Vec<u64>]) {
            let Some((powers, rest)) = levels.split_first() else { return };
            let (low, high) = values.split_at_mut(powers.len());
            step(low, rest);
            step(high, rest);
            for ((x, y), &power) in low.iter_mut().zip(high.iter_mut()).zip(powers) {
                let turned = times(*y, power);
                (*x, *y) = (plus(*x, turned), minus(*x, turned));
            }
        }
        step(values, &self.0);
    }
}

/// Una raíz de la unidad de orden `size`, que es una potencia de dos.
fn root_of_unity(size: usize) -> u64 {
    power(GENERATOR, (PRIME - 1) / size as u64)
}

/// `1 / x`, por el pequeño teorema de Fermat.
fn inverse(x: u64) -> u64 {
    power(x, PRIME - 2)
}

fn power(mut base: u64, mut exponent: u64) -> u64 {
    let mut out = 1;
    while exponent > 0 {
        if exponent & 1 == 1 {
            out = times(out, base);
        }
        base = times(base, base);
        exponent >>= 1;
    }
    out
}

fn plus(a: u64, b: u64) -> u64 {
    let (sum, overflows) = a.overflowing_add(b);
    if overflows || sum >= PRIME { sum.wrapping_sub(PRIME) } else { sum }
}

fn minus(a: u64, b: u64) -> u64 {
    let (difference, borrows) = a.overflowing_sub(b);
    if borrows { difference.wrapping_add(PRIME) } else { difference }
}

fn times(a: u64, b: u64) -> u64 {
    let product = u128::from(a) * u128::from(b);
    // Módulo el primo, `2^64` es `2^32 - 1` y `2^96` es `-1`.
    let (low, high) = (product as u64, (product >> 64) as u64);
    let (rest, borrows) = low.overflowing_sub(high >> 32);
    let rest = if borrows { rest.wrapping_sub(WRAP) } else { rest };
    let (sum, overflows) = rest.overflowing_add((high & WRAP) * WRAP);
    let sum = if overflows { sum.wrapping_add(WRAP) } else { sum };
    if sum >= PRIME { sum - PRIME } else { sum }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn la_aritmetica_modular_es_la_de_los_restos() {
        let nasty = [0, 1, 2, WRAP - 1, WRAP, WRAP + 1, PRIME / 2, PRIME - WRAP, PRIME - 2, PRIME - 1];
        for a in nasty {
            for b in nasty {
                let rest = |x: u128| (x % u128::from(PRIME)) as u64;
                assert_eq!(times(a, b), rest(u128::from(a) * u128::from(b)), "{a} * {b}");
                assert_eq!(plus(a, b), rest(u128::from(a) + u128::from(b)), "{a} + {b}");
                assert_eq!(minus(a, b), rest(u128::from(a) + u128::from(PRIME - b)), "{a} - {b}");
            }
            assert!(a == 0 || times(a, inverse(a)) == 1);
        }
    }

    #[test]
    fn el_producto_de_los_mayores_no_se_desborda() {
        for size in [1, 2, 3, 64, 100, 1000] {
            // (2^n - 1)² = 2^2n - 2·2^n + 1
            let ones = vec![u64::MAX; size];
            let mut expected = vec![0; 2 * size];
            expected[0] = 1;
            expected[size..].fill(u64::MAX);
            expected[size] = u64::MAX - 1;
            assert_eq!(mul(&ones, &ones), expected, "{size}");
            assert_eq!(mul(&ones, &ones.clone()), expected, "{size}");
        }
    }
}
