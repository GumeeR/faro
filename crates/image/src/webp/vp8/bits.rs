//! El decodificador aritmético de VP8 (RFC 6386, sección 7): cada bit se lee sabiendo con qué probabilidad es cero.

/// Lee bits de una partición. Al acabarse los datos da ceros y lo recuerda.
pub(super) struct BoolReader<'a> {
    data: &'a [u8],
    /// Los bits cargados. Los que hay a partir de `count` se comparan con el intervalo.
    value: u64,
    /// Ancho del intervalo, menos uno: entre 127 y 254.
    range: u32,
    /// Bits cargados por debajo de los ocho que se comparan. Negativo si hay que cargar más.
    count: i32,
    invented: u32,
}

impl<'a> BoolReader<'a> {
    pub fn new(data: &'a [u8]) -> BoolReader<'a> {
        BoolReader { data, value: 0, range: 254, count: -8, invented: 0 }
    }

    #[inline(always)]
    fn load(&mut self) {
        if let Some(word) = self.data.first_chunk::<8>() {
            // Siete bytes: el octavo no cabría junto a los bits que quedan.
            self.value = self.value << 56 | u64::from_be_bytes(*word) >> 8;
            self.data = &self.data[7..];
            self.count += 56;
        } else {
            self.load_tail();
        }
    }

    #[cold]
    fn load_tail(&mut self) {
        let byte = match self.data.split_first() {
            Some((&byte, rest)) => {
                self.data = rest;
                byte
            }
            None => {
                self.invented = self.invented.saturating_add(1);
                0
            }
        };
        self.value = self.value << 8 | u64::from(byte);
        self.count += 8;
    }

    /// Un bit que es cero con probabilidad `probability / 256`.
    #[inline(always)]
    pub fn bit(&mut self, probability: u8) -> bool {
        if self.count < 0 {
            self.load();
        }
        let split = (self.range * u32::from(probability)) >> 8;
        let value = (self.value >> self.count) as u32;
        let bit = value > split;
        let width = if bit {
            self.value -= u64::from(split + 1) << self.count;
            self.range - split
        } else {
            split + 1
        };
        // El intervalo vuelve a ocupar ocho bits.
        let shift = width.leading_zeros() - 24;
        self.range = (width << shift) - 1;
        self.count -= shift as i32;
        bit
    }

    /// Un bit cualquiera.
    pub fn flag(&mut self) -> bool {
        self.bit(128)
    }

    /// Un número de `n` bits, de mayor a menor peso.
    pub fn number(&mut self, n: u32) -> i32 {
        (0..n).fold(0, |value, _| value << 1 | i32::from(self.flag()))
    }

    /// Un número de `n` bits con el signo detrás.
    pub fn signed(&mut self, n: u32) -> i32 {
        let value = self.number(n);
        if self.flag() { -value } else { value }
    }

    /// Un número con signo que solo está si lo dice el bit de delante; si no, cero.
    pub fn optional(&mut self, n: u32) -> i32 {
        if self.flag() { self.signed(n) } else { 0 }
    }

    /// Verdadero si se ha leído más allá del final. El codificador puede ahorrarse los últimos ceros, así que se perdona algún byte.
    pub fn is_starved(&self) -> bool {
        self.invented > 2
    }
}
