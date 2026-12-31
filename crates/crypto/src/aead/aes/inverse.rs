//! AES al revés, con los mismos planos.

use super::{Aes, LANES, PARALLEL, Planes, from_planes, mix_columns, round, sub_bytes, to_planes};

/// La inversa de la caja S.
///
/// `S(x) = A(x⁻¹) + 0x63`, con `A` lineal. Invertir en GF(2⁸) es su propia inversa, así que, si `B` es la inversa de `A`,
/// `S⁻¹(x) = B(S(B(x + 0x63)) + 0x63)`: sirve el circuito que ya hay, con lo mismo delante y detrás.
#[inline(always)]
fn inverse_sub_bytes(planes: &mut Planes) {
    let undo = |q: &mut Planes| {
        // Sumar 0x63 es negar los planos 0, 1, 5 y 6. Cada bit de `B` es la suma de los que están 2, 5 y 7 lugares más abajo.
        let x: Planes = std::array::from_fn(|k| if matches!(k, 0 | 1 | 5 | 6) { !q[k] } else { q[k] });
        *q = std::array::from_fn(|k| x[(k + 2) % 8] ^ x[(k + 5) % 8] ^ x[(k + 7) % 8]);
    };
    undo(planes);
    sub_bytes(planes);
    undo(planes);
}

/// La fila `r` gira `r` columnas a la derecha.
#[inline(always)]
fn inverse_shift_rows(planes: &mut Planes) {
    for x in planes {
        let part = |mask: u64| *x & mask;
        *x = part(0x0000_0000_0000_ffff)
            | (part(0x0000_0000_0fff_0000) << 4)
            | (part(0x0000_0000_f000_0000) >> 12)
            | (part(0x0000_00ff_0000_0000) << 8)
            | (part(0x0000_ff00_0000_0000) >> 8)
            | (part(0x000f_0000_0000_0000) << 12)
            | (part(0xfff0_0000_0000_0000) >> 4);
    }
}

/// La inversa de `MixColumns` es la misma operación tras sumar a cada byte `4·(aᵢ + aᵢ₊₂)`.
#[inline(always)]
fn inverse_mix_columns(planes: &mut Planes) {
    let mut sum: Planes = std::array::from_fn(|k| planes[k] ^ planes[k].rotate_right(32));
    for _ in 0..2 {
        let carry = sum[7];
        sum = std::array::from_fn(|k| {
            let below = if k == 0 { 0 } else { sum[k - 1] };
            if matches!(k, 0 | 1 | 3 | 4) { below ^ carry } else { below }
        });
    }
    planes.iter_mut().zip(sum).for_each(|(x, s)| *x ^= s);
    mix_columns(planes);
}

impl Aes {
    /// Descifra [`PARALLEL`] bloques.
    pub(crate) fn decrypt_words(&self, blocks: &[[u32; 4]; PARALLEL]) -> [[u32; 4]; PARALLEL] {
        let mut state = [[0; LANES]; 8];
        for (lane, group) in blocks.as_chunks().0.iter().enumerate() {
            for (plane, word) in state.iter_mut().zip(to_planes(group)) {
                plane[lane] = word;
            }
        }
        let last = self.round_keys.len() - 1;
        round(&mut state, &self.round_keys[last], |_| ());
        for (i, key) in self.round_keys[..last].iter().enumerate().rev() {
            let is_first = i == last - 1;
            round(&mut state, key, |x| {
                if !is_first {
                    inverse_mix_columns(x);
                }
                inverse_shift_rows(x);
                inverse_sub_bytes(x);
            });
        }
        let mut out = [[0; 4]; PARALLEL];
        for (lane, group) in out.as_chunks_mut().0.iter_mut().enumerate() {
            *group = from_planes(std::array::from_fn(|k| state[k][lane]));
        }
        out
    }
}
