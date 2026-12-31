//! Códigos de Huffman óptimos con longitud limitada.

/// La longitud de código de cada símbolo que minimiza el tamaño total sin pasar de `max` bits. Los que no aparecen quedan a 0.
///
/// Es el algoritmo «package-merge»: cada código de longitud `l` equivale a comprar una moneda de cada valor 2^-1 … 2^-l, y se trata de reunir
/// `n - 1` gastando lo mínimo. En cada nivel se juntan de dos en dos las monedas más baratas y el paquete vale para el nivel siguiente.
pub(super) fn limited_lengths(counts: &[u32], max: usize) -> Vec<u8> {
    let mut lengths = vec![0u8; counts.len()];
    let mut leaves: Vec<(u64, usize)> =
        counts.iter().enumerate().filter(|&(_, &n)| n > 0).map(|(symbol, &n)| (n.into(), symbol)).collect();
    // Un código necesita dos símbolos para estar completo: se inventan los que falten, porque hay descompresores que rechazan los de uno.
    let missing = 2usize.saturating_sub(leaves.len());
    leaves.extend(counts.iter().enumerate().filter(|&(_, &n)| n == 0).map(|(symbol, _)| (0, symbol)).take(missing));
    leaves.sort_unstable();
    debug_assert!(leaves.len() <= 1 << max);

    // Cada nivel guarda si sus elementos, de barato a caro, son hojas o paquetes: con eso basta para recorrerlos hacia atrás.
    let mut levels: Vec<Vec<bool>> = Vec::with_capacity(max);
    let mut packages: Vec<u64> = Vec::new();
    for _ in 0..max {
        let mut merged = Vec::with_capacity(leaves.len() + packages.len());
        let mut kinds = Vec::with_capacity(merged.capacity());
        let (mut a, mut b) = (leaves.iter().map(|l| l.0).peekable(), packages.iter().copied().peekable());
        loop {
            let is_leaf = match (a.peek(), b.peek()) {
                (Some(x), Some(y)) => x <= y,
                (Some(_), None) => true,
                (None, Some(_)) => false,
                (None, None) => break,
            };
            merged.extend(if is_leaf { a.next() } else { b.next() });
            kinds.push(is_leaf);
        }
        packages = merged.as_chunks::<2>().0.iter().map(|[x, y]| x + y).collect();
        levels.push(kinds);
    }
    let mut take = 2 * leaves.len() - 2;
    for kinds in levels.iter().rev() {
        let picked = kinds[..take].iter().filter(|&&is_leaf| is_leaf).count();
        for &(_, symbol) in &leaves[..picked] {
            lengths[symbol] += 1;
        }
        take = 2 * (take - picked);
    }
    lengths
}

/// Los códigos que corresponden a unas longitudes, ya del revés: el primer bit que se escribe es el menos significativo.
pub(super) fn canonical_codes(lengths: &[u8]) -> Vec<u16> {
    let mut next = [0u32; 17];
    for &l in lengths {
        next[usize::from(l) + 1] += u32::from(l != 0);
    }
    for l in 1..next.len() {
        next[l] = (next[l] + next[l - 1]) << 1;
    }
    // `next[l + 1]` cuenta los de longitud `l`, así que tras acumular `next[l] / 2 · 2` es el primer código de esa longitud.
    lengths
        .iter()
        .map(|&l| {
            if l == 0 {
                return 0;
            }
            let code = next[usize::from(l)] as u16;
            next[usize::from(l)] += 1;
            code.reverse_bits() >> (16 - l)
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn longitudes_optimas_y_limitadas() {
        assert_eq!(limited_lengths(&[5, 9, 12, 13, 16, 45], 15), [4, 4, 3, 3, 3, 1]);
        // Con frecuencias de Fibonacci el código óptimo sería una cadena de 19 niveles.
        let mut counts = vec![1u32, 1];
        while counts.len() < 20 {
            counts.push(counts[counts.len() - 1] + counts[counts.len() - 2]);
        }
        for max in [5, 7, 15] {
            let lengths = limited_lengths(&counts, max);
            assert!(lengths.iter().all(|&l| (1..=max).contains(&usize::from(l))));
            assert_eq!(lengths.iter().map(|&l| 1 << (max - usize::from(l))).sum::<usize>(), 1 << max, "completo");
        }
        assert_eq!(limited_lengths(&[0, 0, 7, 0], 15), [1, 0, 1, 0]);
        assert_eq!(limited_lengths(&[0, 0, 0], 15), [1, 1, 0]);
    }

    #[test]
    fn codigos_canonicos() {
        // El ejemplo de la RFC 1951, sección 3.2.2.
        let codes = canonical_codes(&[3, 3, 3, 3, 3, 2, 4, 4]);
        let expected = [0b010, 0b011, 0b100, 0b101, 0b110, 0b00, 0b1110, 0b1111];
        for (i, (code, l)) in codes.iter().zip([3, 3, 3, 3, 3, 2, 4, 4]).enumerate() {
            assert_eq!(code.reverse_bits() >> (16 - l), expected[i]);
        }
    }
}
