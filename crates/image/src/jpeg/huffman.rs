//! Códigos de Huffman de JPEG y lectura de bits, de mayor a menor peso.

use crate::{Error, Result};

/// Bits con los que se busca de una vez. Casi todos los códigos caben, y muchos con su valor detrás.
const LOOK: u32 = 10;

/// Una tabla de Huffman.
#[derive(Clone)]
pub(super) struct Table {
    /// Para cada principio de `LOOK` bits: longitud del código en el byte alto y símbolo en el bajo. Cero si el código es más largo.
    look: [u16; 1 << LOOK],
    /// Si además del código cabe el valor que lo sigue: valor en los 16 bits altos, ceros que lo preceden y bits gastados en total. Cero si
    /// no cabe.
    whole: [i32; 1 << LOOK],
    /// Para cada longitud, el primer código que ya es más largo, alineado a 16 bits, y la distancia de un código a su símbolo.
    limit: [u32; 18],
    delta: [i32; 17],
    symbols: [u8; 256],
}

impl Table {
    /// Con el número de códigos de cada longitud, de 1 a 16, y los símbolos en orden.
    pub fn new(counts: &[u8; 16], values: &[u8]) -> Result<Table> {
        let mut table =
            Table { look: [0; 1 << LOOK], whole: [0; 1 << LOOK], limit: [0; 18], delta: [0; 17], symbols: [0; 256] };
        table
            .symbols
            .get_mut(..values.len())
            .ok_or(Error::Invalid("tabla de Huffman de JPEG"))?
            .copy_from_slice(values);
        let (mut code, mut index) = (0u32, 0usize);
        for (length, &count) in (1u32..).zip(counts) {
            table.delta[length as usize] = index as i32 - code as i32;
            for _ in 0..count {
                if code >= 1 << length {
                    return Err(Error::Invalid("tabla de Huffman de JPEG"));
                }
                if length <= LOOK {
                    let symbol = *values.get(index).ok_or(Error::Invalid("tabla de Huffman de JPEG"))?;
                    let start = (code << (LOOK - length)) as usize;
                    table.look[start..start + (1 << (LOOK - length))].fill((length as u16) << 8 | u16::from(symbol));
                }
                code += 1;
                index += 1;
            }
            table.limit[length as usize] = code << (16 - length);
            code <<= 1;
        }
        table.limit[17] = u32::MAX;
        for (bits, whole) in (0u32..).zip(&mut table.whole) {
            let entry = u32::from(table.look[bits as usize]);
            let (length, zeros, size) = (entry >> 8, entry >> 4 & 15, entry & 15);
            if length > 0 && size > 0 && length + size <= LOOK {
                let value = extend(bits >> (LOOK - length - size) & ((1 << size) - 1), size);
                *whole = value << 16 | (zeros << 8 | (length + size)) as i32;
            }
        }
        Ok(table)
    }
}

/// El valor con signo que representan `size` bits: la mitad de abajo son los negativos.
#[inline(always)]
fn extend(value: u32, size: u32) -> i32 {
    let value = value as i32;
    if value < 1 << (size - 1) { value - (1 << size) + 1 } else { value }
}

/// Lee bits de un tramo comprimido, que acaba en el primer marcador.
pub(super) struct Bits<'a> {
    data: &'a [u8],
    pos: usize,
    /// Los bits cargados están arriba; por debajo hay ceros o bits que se volverán a cargar.
    bits: u64,
    count: u32,
    /// Ceros inventados porque el tramo se había acabado.
    invented: u32,
}

impl<'a> Bits<'a> {
    pub fn new(data: &'a [u8], pos: usize) -> Bits<'a> {
        Bits { data, pos, bits: 0, count: 0, invented: 0 }
    }

    /// Deja al menos 48 bits cargados. Si se acaba el tramo, los completa con ceros.
    #[inline(always)]
    pub fn refill(&mut self) {
        if self.count >= 48 {
            return;
        }
        if let Some(word) = self.data.get(self.pos..).and_then(|d| d.first_chunk::<8>()) {
            let word = u64::from_be_bytes(*word);
            // Ningún byte vale 0xff: no hay marcadores ni bytes de relleno, y se cargan todos a la vez.
            if (!word).wrapping_sub(0x0101_0101_0101_0101) & word & 0x8080_8080_8080_8080 == 0 {
                self.bits |= word >> self.count;
                let bytes = (63 - self.count) / 8;
                self.pos += bytes as usize;
                self.count += bytes * 8;
                return;
            }
        }
        self.refill_slowly();
    }

    #[cold]
    fn refill_slowly(&mut self) {
        // Puede haber bits de más por debajo de los válidos: aquí se cargan de uno en uno y hay que quitarlos.
        if self.count == 0 {
            self.bits = 0;
        } else {
            self.bits &= u64::MAX << (64 - self.count);
        }
        while self.count <= 56 {
            let byte = match self.data.get(self.pos..).unwrap_or(&[]) {
                [0xff, 0, ..] => {
                    self.pos += 2;
                    0xff
                }
                // Los 0xff repetidos delante de un marcador son relleno.
                [0xff, 0xff, ..] => {
                    self.pos += 1;
                    continue;
                }
                [byte, ..] if *byte != 0xff => {
                    self.pos += 1;
                    *byte
                }
                _ => {
                    self.invented += 8;
                    0
                }
            };
            self.bits |= u64::from(byte) << (56 - self.count);
            self.count += 8;
        }
    }

    /// Verdadero si se han gastado bits que no estaban en el archivo.
    #[inline(always)]
    pub fn is_starved(&self) -> bool {
        self.invented > self.count
    }

    /// Verdadero si tras los datos no hay marcador: el archivo está cortado.
    pub fn is_cut(&self) -> bool {
        self.data.len().saturating_sub(self.pos) < 2
    }

    #[inline(always)]
    fn skip(&mut self, n: u32) {
        self.bits <<= n;
        self.count -= n;
    }

    /// `n` bits, de 1 a 16, que ya deben estar cargados.
    #[inline(always)]
    fn take_loaded(&mut self, n: u32) -> u32 {
        let value = (self.bits >> (64 - n)) as u32;
        self.skip(n);
        value
    }

    /// `n` bits, hasta 16.
    pub fn take(&mut self, n: u32) -> u32 {
        if n == 0 {
            return 0;
        }
        self.refill();
        self.take_loaded(n)
    }

    /// Un símbolo; deja al menos 32 bits cargados.
    #[inline(always)]
    pub fn symbol(&mut self, table: &Table) -> u8 {
        self.refill();
        self.symbol_loaded(table)
    }

    #[inline(always)]
    fn symbol_loaded(&mut self, table: &Table) -> u8 {
        let entry = table.look[(self.bits >> (64 - LOOK)) as usize];
        if entry != 0 {
            self.skip(u32::from(entry >> 8));
            return entry as u8;
        }
        self.long_symbol(table)
    }

    #[cold]
    fn long_symbol(&mut self, table: &Table) -> u8 {
        let code = (self.bits >> 48) as u32;
        let length = (LOOK as usize + 1..17).find(|&l| code < table.limit[l]);
        let Some(length) = length else {
            // No existe. libjpeg gasta un bit más de los que puede tener un código y lo da por cero.
            self.skip(17);
            return 0;
        };
        self.skip(length as u32);
        let index = (code >> (16 - length)) as i32 + table.delta[length];
        table.symbols[index as usize & 255]
    }

    /// Un valor con signo de `size` bits.
    #[inline(always)]
    fn signed(&mut self, size: u32) -> i32 {
        if size == 0 {
            return 0;
        }
        let value = self.take_loaded(size);
        extend(value, size)
    }

    /// La diferencia de un coeficiente continuo con el anterior.
    pub fn dc_difference(&mut self, table: &Table) -> i32 {
        let size = u32::from(self.symbol(table)).min(16);
        self.signed(size)
    }

    /// El siguiente coeficiente alterno: ceros que lo preceden, tamaño y valor. Con tamaño cero, los «ceros» son el código especial.
    #[inline(always)]
    pub fn ac(&mut self, table: &Table) -> (usize, u32, i32) {
        self.refill();
        let whole = table.whole[(self.bits >> (64 - LOOK)) as usize];
        if whole != 0 {
            self.skip((whole & 255) as u32);
            return ((whole >> 8 & 255) as usize, 1, whole >> 16);
        }
        let symbol = self.symbol_loaded(table);
        let size = u32::from(symbol & 15);
        (usize::from(symbol >> 4), size, self.signed(size))
    }

    /// Descarta lo que quede del tramo y se coloca detrás del marcador de reinicio que toca, el número `expected` (0 a 7).
    ///
    /// Si el marcador que hay es otro, decide como libjpeg: uno algo posterior significa que se ha perdido un trozo, y se deja donde está para
    /// cuando le llegue el turno; uno anterior se salta.
    pub fn restart(&mut self, expected: u8) {
        (self.bits, self.count, self.invented) = (0, 0, 0);
        loop {
            let rest = self.data.get(self.pos..).unwrap_or(&[]);
            let Some(at) = rest.windows(2).position(|w| w[0] == 0xff && !matches!(w[1], 0 | 0xff)) else {
                self.pos = self.data.len();
                return;
            };
            let marker = rest[at + 1];
            self.pos += at;
            if !matches!(marker, 0xd0..=0xd7) {
                if marker >= 0xc0 {
                    return;
                }
                self.pos += 2;
                continue;
            }
            match (marker - 0xd0).wrapping_sub(expected) & 7 {
                1 | 2 => return,
                6 | 7 => self.pos += 2,
                _ => {
                    self.pos += 2;
                    return;
                }
            }
        }
    }

    /// Dónde sigue el archivo: en el primer marcador detrás de lo leído.
    pub fn end(&self) -> usize {
        // Los bits cargados de más pueden haber pasado bytes, nunca un marcador.
        self.pos
    }
}
