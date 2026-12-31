//! Sumas de comprobación de zlib (Adler-32), gzip y PNG (CRC-32).

/// `TABLES[k][b]` es el CRC del byte `b` seguido de `k` ceros. Con ocho tablas se avanza de ocho en ocho bytes.
static TABLES: [[u32; 256]; 8] = {
    let mut t = [[0u32; 256]; 8];
    let mut i = 0;
    while i < 256 {
        let mut c = i as u32;
        let mut bit = 0;
        while bit < 8 {
            c = if c & 1 != 0 { 0xedb8_8320 ^ (c >> 1) } else { c >> 1 };
            bit += 1;
        }
        t[0][i] = c;
        i += 1;
    }
    let mut k = 1;
    while k < 8 {
        let mut i = 0;
        while i < 256 {
            t[k][i] = (t[k - 1][i] >> 8) ^ t[0][(t[k - 1][i] & 255) as usize];
            i += 1;
        }
        k += 1;
    }
    t
};

/// CRC-32 (polinomio de Ethernet) que se calcula a trozos.
#[derive(Debug, Clone, Copy, Default)]
pub struct Crc32(u32);

impl Crc32 {
    /// El de cero bytes.
    pub fn new() -> Crc32 {
        Crc32(0)
    }

    /// Añade más datos.
    pub fn update(&mut self, data: &[u8]) {
        let mut c = !self.0;
        let (words, rest) = data.as_chunks::<8>();
        for word in words {
            let v = u64::from_le_bytes(*word) ^ u64::from(c);
            c = (0..8).fold(0, |acc, k| acc ^ TABLES[7 - k][(v >> (8 * k)) as usize & 255]);
        }
        for &b in rest {
            c = TABLES[0][((c ^ u32::from(b)) & 255) as usize] ^ (c >> 8);
        }
        self.0 = !c;
    }

    /// El valor hasta ahora.
    pub fn value(self) -> u32 {
        self.0
    }
}

/// CRC-32 de unos datos.
///
/// ```
/// assert_eq!(faro_compress::crc32(b"123456789"), 0xcbf4_3926);
/// ```
pub fn crc32(data: &[u8]) -> u32 {
    let mut c = Crc32::new();
    c.update(data);
    c.value()
}

/// Adler-32 que se calcula a trozos.
#[derive(Debug, Clone, Copy)]
pub(crate) struct Adler32 {
    a: u32,
    b: u32,
}

impl Adler32 {
    const MODULUS: u32 = 65521;

    pub fn new() -> Adler32 {
        Adler32 { a: 1, b: 0 }
    }

    pub fn update(&mut self, data: &[u8]) {
        // Con 5552 bytes las sumas aún caben en 32 bits, y el resto se calcula una vez por tramo.
        for run in data.chunks(5552) {
            // De 16 en 16: `b` suma cada byte tantas veces como le quedan por delante, así que basta con acumular por columnas y
            // el compilador lo reparte en registros vectoriales.
            let (blocks, rest) = run.as_chunks::<16>();
            let (mut columns, mut prefix, mut total) = ([0u32; 16], 0u32, 0u32);
            for block in blocks {
                prefix += total;
                for (column, &byte) in columns.iter_mut().zip(block) {
                    *column += u32::from(byte);
                }
                total += block.iter().map(|&x| u32::from(x)).sum::<u32>();
            }
            self.b = (self.b + self.a * (blocks.len() * 16) as u32) % Self::MODULUS;
            let weighted: u32 = columns.iter().zip((1..=16).rev()).map(|(&c, weight)| c * weight).sum();
            self.b = (self.b + (prefix % Self::MODULUS) * 16 + weighted % Self::MODULUS) % Self::MODULUS;
            self.a += total;
            for &byte in rest {
                self.a += u32::from(byte);
                self.b += self.a;
            }
            self.a %= Self::MODULUS;
            self.b %= Self::MODULUS;
        }
    }

    pub fn value(self) -> u32 {
        self.b << 16 | self.a
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn valores_conocidos_y_a_trozos() {
        let adler = |d: &[u8]| {
            let mut a = Adler32::new();
            a.update(d);
            a.value()
        };
        assert_eq!(adler(b"Wikipedia"), 0x11e6_0398);
        assert_eq!(adler(b""), 1);
        assert_eq!(crc32(b""), 0);

        // La definición, byte a byte, con el peor caso para los desbordamientos.
        for data in [vec![255u8; 70_001], (0..40_003u32).map(|i| (i * 7 + i / 251) as u8).collect()] {
            let (mut a, mut b) = (1u64, 0u64);
            for &x in &data {
                a = (a + u64::from(x)) % 65521;
                b = (b + a) % 65521;
            }
            assert_eq!(u64::from(adler(&data)), b << 16 | a);
            let (mut whole, mut parts) = (Crc32::new(), Crc32::new());
            whole.update(&data);
            data.chunks(13).for_each(|c| parts.update(c));
            assert_eq!(whole.value(), parts.value());
        }
    }
}
