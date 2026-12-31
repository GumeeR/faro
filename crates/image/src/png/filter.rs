//! Los filtros de fila de PNG: cada byte se guarda como la diferencia con una predicción hecha con sus vecinos.

use crate::{Error, Result};

/// Deshace el filtro `kind` de una fila. `n` es la distancia al mismo canal del píxel anterior.
pub(super) fn undo(kind: u8, n: usize, row: &mut [u8], above: &[u8]) -> Result<()> {
    match kind {
        0 => {}
        2 => {
            for (x, &b) in row.iter_mut().zip(above) {
                *x = x.wrapping_add(b);
            }
        }
        1 | 3 | 4 => match n {
            1 => undo_with::<1>(kind, row, above),
            2 => undo_with::<2>(kind, row, above),
            3 => undo_with::<3>(kind, row, above),
            4 => undo_with::<4>(kind, row, above),
            6 => undo_with::<6>(kind, row, above),
            _ => undo_with::<8>(kind, row, above),
        },
        _ => return Err(Error::Invalid("filtro de PNG desconocido")),
    }
    Ok(())
}

/// Los filtros que miran a la izquierda, píxel a píxel. El tamaño fijo permite que los canales de un píxel se calculen a la vez.
fn undo_with<const N: usize>(kind: u8, row: &mut [u8], above: &[u8]) {
    let (mut left, mut corner) = ([0u8; N], [0u8; N]);
    let pixels = row.as_chunks_mut::<N>().0.iter_mut().zip(above.as_chunks::<N>().0);
    match kind {
        1 => {
            for (x, _) in pixels {
                left = std::array::from_fn(|i| x[i].wrapping_add(left[i]));
                *x = left;
            }
        }
        3 => {
            for (x, up) in pixels {
                left = std::array::from_fn(|i| x[i].wrapping_add(left[i].midpoint(up[i])));
                *x = left;
            }
        }
        _ => {
            for (x, up) in pixels {
                left = std::array::from_fn(|i| x[i].wrapping_add(paeth(left[i], up[i], corner[i])));
                *x = left;
                corner = *up;
            }
        }
    }
}

/// De los tres vecinos, el más parecido a `izquierda + arriba - esquina`. En los empates gana el primero.
///
/// La definición compara tres distancias. Esta forma equivalente se ahorra los valores absolutos, y se nota: cada píxel espera al anterior, así
/// que aquí se va casi todo el tiempo de deshacer los filtros.
#[inline(always)]
pub(super) fn paeth(left: u8, up: u8, corner: u8) -> u8 {
    let (a, b, c) = (i32::from(left), i32::from(up), i32::from(corner));
    let (low, high) = (a.min(b), a.max(b));
    let threshold = 3 * c - (a + b);
    let nearest = if high <= threshold { low } else { c };
    (if threshold <= low { high } else { nearest }) as u8
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn paeth_equivale_a_su_definicion() {
        let definition = |a: i32, b: i32, c: i32| {
            let p = a + b - c;
            let (pa, pb, pc) = ((p - a).abs(), (p - b).abs(), (p - c).abs());
            if pa <= pb && pa <= pc {
                a
            } else if pb <= pc {
                b
            } else {
                c
            }
        };
        for a in (0..=255u8).step_by(3) {
            for b in (0..=255u8).step_by(5) {
                for c in 0..=255u8 {
                    assert_eq!(i32::from(paeth(a, b, c)), definition(a.into(), b.into(), c.into()), "{a} {b} {c}");
                }
            }
        }
    }
}
