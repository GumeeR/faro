//! GHASH: la mitad de GCM que autentica. Evalúa un polinomio en GF(2¹²⁸), donde sumar es XOR.
//!
//! Multiplicar ahí es multiplicar «sin llevadas». Hay instrucciones para eso, pero pedirlas exige `unsafe`, y las tablas dependen del
//! secreto. Este módulo usa la multiplicación normal del procesador dejando huecos: si solo uno de cada cuatro bits lleva información, las
//! llevadas caen en los huecos y se borran. Es la idea de `ghash_ctmul64` de BearSSL.
//!
//! Supone que la multiplicación de 64 bits tarda siempre lo mismo. Es cierto en los procesadores de 64 bits actuales; no lo era en
//! algunos ARM antiguos.

/// Producto sin llevadas; solo los 64 bits bajos.
#[inline(always)]
fn multiply_low(x: u64, y: u64) -> u64 {
    const HOLES: u64 = 0x1111_1111_1111_1111;
    let x: [u64; 4] = std::array::from_fn(|i| x & (HOLES << i));
    let y: [u64; 4] = std::array::from_fn(|i| y & (HOLES << i));
    let mut out = 0;
    for (k, mask) in (0..4).map(|k| (k, HOLES << k)) {
        // Los bits de `x[i]·y[j]` que importan caen en las posiciones `i + j` módulo 4. Los que se llevan pueden ensuciar las otras tres.
        let sum = (0..4).fold(0, |acc, i| acc ^ x[i].wrapping_mul(y[(4 + k - i) % 4]));
        out |= sum & mask;
    }
    out
}

/// La clave de autenticación, con todo lo que se puede preparar de antemano.
pub(crate) struct GhashKey {
    /// Mitades baja y alta, y su suma para Karatsuba.
    normal: [u64; 3],
    /// Lo mismo con los bits al revés: la mitad alta de un producto es la baja del producto invertido.
    reversed: [u64; 3],
}

/// Un cálculo en curso.
#[derive(Clone)]
pub(crate) struct Ghash<'a> {
    key: &'a GhashKey,
    low: u64,
    high: u64,
}

fn with_sum(low: u64, high: u64) -> [u64; 3] {
    [low, high, low ^ high]
}

impl GhashKey {
    pub(crate) fn new(h: u128) -> GhashKey {
        let (low, high) = (h as u64, (h >> 64) as u64);
        GhashKey { normal: with_sum(low, high), reversed: with_sum(low.reverse_bits(), high.reverse_bits()) }
    }

    pub(crate) fn start(&self) -> Ghash<'_> {
        Ghash { key: self, low: 0, high: 0 }
    }
}

impl Ghash<'_> {
    /// Añade bloques. El último se completa con ceros.
    pub(crate) fn update(&mut self, data: &[u8]) {
        let (blocks, rest) = data.as_chunks::<16>();
        for block in blocks {
            self.block(u128::from_be_bytes(*block));
        }
        if !rest.is_empty() {
            let mut block = [0; 16];
            block[..rest.len()].copy_from_slice(rest);
            self.block(u128::from_be_bytes(block));
        }
    }

    /// Suma el bloque y multiplica por la clave, módulo `x¹²⁸ + x⁷ + x² + x + 1`.
    #[inline(always)]
    fn block(&mut self, block: u128) {
        let low = self.low ^ block as u64;
        let high = self.high ^ (block >> 64) as u64;
        let normal = with_sum(low, high);
        let reversed = with_sum(low.reverse_bits(), high.reverse_bits());
        // Tres productos de 128 bits en vez de cuatro (Karatsuba), cada uno por mitades.
        let lows: [u64; 3] = std::array::from_fn(|i| multiply_low(normal[i], self.key.normal[i]));
        let highs: [u64; 3] =
            std::array::from_fn(|i| multiply_low(reversed[i], self.key.reversed[i]).reverse_bits() >> 1);
        let v0 = lows[0];
        let v1 = highs[0] ^ lows[2] ^ lows[0] ^ lows[1];
        let v2 = lows[1] ^ highs[2] ^ highs[0] ^ highs[1];
        let v3 = highs[1];
        // GCM numera los bits al revés que los enteros, y eso deja el producto desplazado un bit.
        let mut v3 = (v3 << 1) | (v2 >> 63);
        let mut v2 = (v2 << 1) | (v1 >> 63);
        let mut v1 = (v1 << 1) | (v0 >> 63);
        let v0 = v0 << 1;
        // Reducción: primero la palabra más baja y después la siguiente, que ya incluye lo que deja la primera.
        v2 ^= v0 ^ (v0 >> 1) ^ (v0 >> 2) ^ (v0 >> 7);
        v1 ^= (v0 << 63) ^ (v0 << 62) ^ (v0 << 57);
        v3 ^= v1 ^ (v1 >> 1) ^ (v1 >> 2) ^ (v1 >> 7);
        v2 ^= (v1 << 63) ^ (v1 << 62) ^ (v1 << 57);
        (self.low, self.high) = (v2, v3);
    }

    /// Cierra con las longitudes en bits y devuelve el valor.
    pub(crate) fn finish(mut self, aad_len: usize, data_len: usize) -> u128 {
        self.block(((aad_len as u128 * 8) << 64) | (data_len as u128 * 8));
        u128::from(self.high) << 64 | u128::from(self.low)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// La multiplicación bit a bit de NIST SP 800-38D, algoritmo 1.
    fn multiply(x: u128, y: u128) -> u128 {
        let (mut z, mut v) = (0, y);
        for i in 0..128 {
            if x >> (127 - i) & 1 == 1 {
                z ^= v;
            }
            v = (v >> 1) ^ if v & 1 == 1 { 0xe1 << 120 } else { 0 };
        }
        z
    }

    #[test]
    fn multiplica_como_la_definicion() {
        faro_base::rng::check("producto de GHASH", 2000, |rng| {
            let mut word = || match rng.below(8) {
                0 => 0,
                1 => u64::MAX,
                2 => 1,
                3 => 1 << 63,
                _ => rng.u64(),
            };
            let (h, x) = (u128::from(word()) << 64 | u128::from(word()), u128::from(word()) << 64 | u128::from(word()));
            let key = GhashKey::new(h);
            let mut hash = key.start();
            hash.block(x);
            let lengths = 128 << 64;
            assert_eq!(hash.finish(16, 0), multiply(multiply(x, h) ^ lengths, h), "h = {h:#x}, x = {x:#x}");
        });
    }
}
