//! Poly1305 (RFC 8439, 2.5): evalúa un polinomio módulo 2¹³⁰ − 5 en un punto secreto.
//!
//! Los números van en tres *limbos* de 44, 44 y 42 bits. Al no llenar las palabras de 64, los productos se suman en 128 bits sin
//! desbordar y las llevadas se propagan una vez al final. Y como 2¹³⁰ ≡ 5, lo que se sale por arriba vuelve por abajo multiplicado por 5.

const MASK_44: u64 = (1 << 44) - 1;
const MASK_42: u64 = (1 << 42) - 1;

pub(super) struct Poly1305 {
    r: [u64; 3],
    accumulator: [u64; 3],
    pad: u128,
}

fn limbs(value: u128) -> [u64; 3] {
    [value as u64 & MASK_44, (value >> 44) as u64 & MASK_44, (value >> 88) as u64]
}

impl Poly1305 {
    /// La clave **no** se puede repetir: con dos mensajes se despeja.
    pub(super) fn new(key: &[u8; 32]) -> Poly1305 {
        let (r, pad) = key.split_at(16);
        let word = |half: &[u8]| u128::from_le_bytes(half.try_into().expect("media clave son 16 bytes"));
        // La norma pone a cero 22 bits de `r` para que las implementaciones puedan retrasar las llevadas.
        let r = word(r) & 0x0fff_fffc_0fff_fffc_0fff_fffc_0fff_ffff;
        Poly1305 { r: limbs(r), accumulator: [0; 3], pad: word(pad) }
    }

    /// Añade datos completados con ceros hasta un múltiplo de 16, como hace la construcción de la RFC 8439 con cada parte.
    pub(super) fn update_padded(&mut self, data: &[u8]) {
        let (blocks, rest) = data.as_chunks::<16>();
        for block in blocks {
            self.block(u128::from_le_bytes(*block));
        }
        if !rest.is_empty() {
            let mut block = [0; 16];
            block[..rest.len()].copy_from_slice(rest);
            self.block(u128::from_le_bytes(block));
        }
    }

    #[inline(always)]
    fn block(&mut self, block: u128) {
        let [r0, r1, r2] = self.r;
        let [m0, m1, m2] = limbs(block);
        let [a0, a1, a2] = self.accumulator;
        // El bit 128 marca que el bloque está completo: así dos mensajes que solo difieren en ceros finales no coinciden.
        let (h0, h1, h2) = (a0 + m0, a1 + m1, a2 + m2 + (1 << 40));
        // 2¹³² ≡ 20: el limbo 3 pesa 132 bits.
        let (s1, s2) = (r1 * 20, r2 * 20);
        let product = |a: u64, b: u64| u128::from(a) * u128::from(b);
        let d0 = product(h0, r0) + product(h1, s2) + product(h2, s1);
        let d1 = product(h0, r1) + product(h1, r0) + product(h2, s2) + (d0 >> 44);
        let d2 = product(h0, r2) + product(h1, r1) + product(h2, r0) + (d1 >> 44);
        let low = (d0 as u64 & MASK_44) + (d2 >> 42) as u64 * 5;
        self.accumulator = [low & MASK_44, (d1 as u64 & MASK_44) + (low >> 44), d2 as u64 & MASK_42];
    }

    pub(super) fn finish(self) -> [u8; 16] {
        let [mut h0, mut h1, mut h2] = self.accumulator;
        // Dos vueltas dejan cada limbo dentro de su tamaño.
        for _ in 0..2 {
            h1 += h0 >> 44;
            h0 &= MASK_44;
            h2 += h1 >> 44;
            h1 &= MASK_44;
            h0 += (h2 >> 42) * 5;
            h2 &= MASK_42;
        }
        h1 += h0 >> 44;
        h0 &= MASK_44;
        // Si `h ≥ 2¹³⁰ − 5`, sumarle 5 se sale de 130 bits, y lo que queda es `h − p`.
        let g0 = h0 + 5;
        let g1 = h1 + (g0 >> 44);
        let g2 = h2 + (g1 >> 44);
        let mask = crate::ct::mask(g2 >> 42);
        let [h0, h1, h2] = crate::ct::select(mask, &[h0, h1, h2], &[g0 & MASK_44, g1 & MASK_44, g2 & MASK_42]);
        let value = u128::from(h0) | u128::from(h1) << 44 | u128::from(h2) << 88;
        value.wrapping_add(self.pad).to_le_bytes()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::testing::hex;

    fn mac(key: &str, blocks: &str) -> Vec<u8> {
        let mut mac = Poly1305::new(&hex(key).try_into().unwrap());
        mac.update_padded(&hex(blocks));
        mac.finish().to_vec()
    }

    /// Del apéndice A.3 de la RFC 8439: los casos que descubren reducciones a medias.
    #[test]
    fn casos_limite_de_la_reduccion() {
        let r = |r: &str| format!("{r}{}", "00".repeat(16));
        let ones = "ff".repeat(16);
        assert_eq!(mac(&r("02000000000000000000000000000000"), &ones), hex("03000000000000000000000000000000"));
        assert_eq!(
            mac(&format!("02000000000000000000000000000000{ones}"), "02000000000000000000000000000000"),
            hex("03000000000000000000000000000000")
        );
        let one = r("01000000000000000000000000000000");
        assert_eq!(
            mac(&one, &format!("{ones}f0{}11000000000000000000000000000000", "ff".repeat(15))),
            hex("05000000000000000000000000000000")
        );
        assert_eq!(
            mac(&one, &format!("{ones}fb{}{}", "fe".repeat(15), "01".repeat(16))),
            hex("00000000000000000000000000000000")
        );
        assert_eq!(
            mac(&r("02000000000000000000000000000000"), &format!("fd{}", "ff".repeat(15))),
            hex("faffffffffffffffffffffffffffffff")
        );
    }
}
