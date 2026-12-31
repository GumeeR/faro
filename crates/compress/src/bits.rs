//! Lectura de bits de menor a mayor peso, que es el orden de DEFLATE y de Brotli.

use crate::Error;

/// Por qué se detiene un paso de la descompresión.
pub(crate) enum Stop {
    /// Faltan datos: hay que repetir el paso desde el principio cuando lleguen.
    Input,
    Error(Error),
}

impl From<Error> for Stop {
    fn from(e: Error) -> Stop {
        Stop::Error(e)
    }
}

/// Los bits que quedan sin usar del último byte leído. Pasan de una llamada a la siguiente cuando los datos llegan a trozos.
#[derive(Clone, Copy, Default)]
pub(crate) struct Leftover {
    bits: u8,
    count: u8,
}

/// Lector sobre los datos que hay ahora mismo. Copiarlo es barato, y es la forma de volver atrás si un paso se queda a medias.
#[derive(Clone, Copy)]
pub(crate) struct BitReader<'a> {
    data: &'a [u8],
    pos: usize,
    /// Los `count` bits más bajos son válidos. Por encima puede haber bits ya cargados que [`refill`](Self::refill) vuelve a poner.
    pub bits: u64,
    pub count: u32,
}

impl<'a> BitReader<'a> {
    pub fn new(data: &'a [u8], left: Leftover) -> BitReader<'a> {
        BitReader { data, pos: 0, bits: u64::from(left.bits), count: u32::from(left.count) }
    }

    /// Cuántos bytes se han gastado y qué bits sobran del último.
    pub fn finish(self) -> (usize, Leftover) {
        let count = self.count % 8;
        let bits = (self.bits & ((1 << count) - 1)) as u8;
        (self.pos - (self.count / 8) as usize, Leftover { bits, count: count as u8 })
    }

    /// Deja al menos 56 bits cargados, o todos los que queden.
    #[inline(always)]
    pub fn refill(&mut self) {
        if let Some(word) = self.data.get(self.pos..).and_then(|d| d.first_chunk::<8>()) {
            // Se cargan ocho bytes aunque no quepan enteros: los que sobran se vuelven a cargar, iguales, la próxima vez.
            self.bits |= u64::from_le_bytes(*word) << self.count;
            self.pos += ((63 - self.count) >> 3) as usize;
            self.count |= 56;
        } else {
            self.refill_tail();
        }
    }

    #[cold]
    fn refill_tail(&mut self) {
        while self.count < 56 && self.pos < self.data.len() {
            self.bits |= u64::from(self.data[self.pos]) << self.count;
            self.pos += 1;
            self.count += 8;
        }
    }

    /// Verdadero si quedan bytes de sobra para que `refill` cargue siempre 56 bits.
    #[inline(always)]
    pub fn is_ample(&self) -> bool {
        self.data.len() - self.pos >= 8
    }

    /// Asegura `n` bits (56 como mucho).
    #[inline(always)]
    pub fn need(&mut self, n: u32) -> Result<(), Stop> {
        if self.count < n {
            self.refill();
            if self.count < n {
                return Err(Stop::Input);
            }
        }
        Ok(())
    }

    /// Descarta `n` bits ya cargados.
    #[inline(always)]
    pub fn skip(&mut self, n: u32) {
        debug_assert!(n <= self.count);
        self.bits >>= n;
        self.count -= n;
    }

    /// Lee un número de `n` bits (32 como mucho).
    #[inline(always)]
    pub fn take(&mut self, n: u32) -> Result<u32, Stop> {
        self.need(n)?;
        let value = (self.bits & ((1u64 << n) - 1)) as u32;
        self.skip(n);
        Ok(value)
    }

    /// Descarta los bits que faltan para empezar un byte y los devuelve.
    pub fn align(&mut self) -> u32 {
        let n = self.count % 8;
        let padding = (self.bits & ((1 << n) - 1)) as u32;
        self.skip(n);
        padding
    }

    /// Los bytes que quedan, tras [`align`](Self::align). Se consumen con [`advance`](Self::advance).
    pub fn bytes(&mut self) -> &'a [u8] {
        self.pos -= (self.count / 8) as usize;
        (self.bits, self.count) = (0, 0);
        &self.data[self.pos..]
    }

    pub fn advance(&mut self, n: usize) {
        self.pos += n;
    }
}
