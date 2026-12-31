//! Operaciones cuyo tiempo no depende de los valores.
//!
//! Un `if` sobre un bit secreto se nota desde fuera: el procesador tarda distinto por cada rama y su predictor de saltos lo recuerda. Aquí
//! las decisiones se toman con máscaras: `0` o todo unos, combinadas con operaciones de bits que siempre se hacen todas.
//!
//! El compilador, sin embargo, puede darse cuenta de que una máscara solo toma dos valores y volver a poner un salto. [`black_box`] le
//! oculta de dónde sale. La documentación de Rust no lo promete como garantía de seguridad, pero hoy es lo que hay sin ensamblador.

use std::hint::black_box;

/// `0` si el bit es 0 y todo unos si es 1. `bit` tiene que ser 0 o 1.
#[inline(always)]
pub(crate) fn mask(bit: u64) -> u64 {
    debug_assert!(bit <= 1);
    black_box(bit).wrapping_neg()
}

/// Todo unos si `a == b`; si no, `0`.
#[inline(always)]
pub(crate) fn mask_eq(a: u64, b: u64) -> u64 {
    let difference = a ^ b;
    // El bit alto de `x | -x` es 1 para cualquier `x` que no sea cero.
    mask(((difference | difference.wrapping_neg()) >> 63) ^ 1)
}

/// `b` donde la máscara tiene unos y `a` donde tiene ceros.
#[inline(always)]
pub(crate) fn select<const N: usize>(mask: u64, a: &[u64; N], b: &[u64; N]) -> [u64; N] {
    std::array::from_fn(|i| a[i] ^ (mask & (a[i] ^ b[i])))
}

/// Intercambia los dos valores si la máscara es todo unos.
#[inline(always)]
pub(crate) fn swap<const N: usize>(mask: u64, a: &mut [u64; N], b: &mut [u64; N]) {
    for (a, b) in a.iter_mut().zip(b) {
        let difference = mask & (*a ^ *b);
        *a ^= difference;
        *b ^= difference;
    }
}

/// Compara dos secuencias sin parar en la primera diferencia. La longitud no es secreta.
///
/// Con `==`, quien prueba etiquetas falsas puede medir cuántos bytes ha acertado y adivinarlas de uno en uno.
pub fn equal(a: &[u8], b: &[u8]) -> bool {
    a.len() == b.len() && black_box(a.iter().zip(b).fold(0, |acc, (x, y)| acc | (x ^ y))) == 0
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn las_mascaras_y_la_comparacion() {
        assert_eq!((mask(0), mask(1)), (0, u64::MAX));
        assert_eq!((mask_eq(5, 5), mask_eq(5, 4), mask_eq(0, 1 << 63)), (u64::MAX, 0, 0));
        assert_eq!(select(u64::MAX, &[1, 2], &[3, 4]), [3, 4]);
        assert_eq!(select(0, &[1, 2], &[3, 4]), [1, 2]);
        assert!(equal(b"hola", b"hola") && equal(b"", b""));
        assert!(!equal(b"hola", b"holb") && !equal(b"hola", b"hol") && !equal(b"\x80", b"\x00"));
    }
}
