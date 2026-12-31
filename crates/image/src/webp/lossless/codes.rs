//! Lectura de bits, códigos de Huffman y memoria de colores recientes de VP8L.

use faro_compress::prefix::{self, Fill, SUBTABLE};

use crate::{Error, Result};

/// Lee bits de menor a mayor peso. Al acabarse los datos da ceros y lo recuerda.
pub(super) struct BitReader<'a> {
    data: &'a [u8],
    pos: usize,
    bits: u64,
    count: u32,
    /// Ceros inventados.
    invented: u32,
}

impl<'a> BitReader<'a> {
    pub fn new(data: &'a [u8]) -> BitReader<'a> {
        BitReader { data, pos: 0, bits: 0, count: 0, invented: 0 }
    }

    /// Deja al menos 56 bits cargados.
    #[inline(always)]
    fn refill(&mut self) {
        if let Some(word) = self.data.get(self.pos..).and_then(|d| d.first_chunk::<8>()) {
            self.bits |= u64::from_le_bytes(*word) << self.count;
            self.pos += ((63 - self.count) >> 3) as usize;
            self.count |= 56;
        } else {
            self.refill_tail();
        }
    }

    #[cold]
    fn refill_tail(&mut self) {
        while self.count < 56 {
            match self.data.get(self.pos) {
                Some(&byte) => self.bits |= u64::from(byte) << self.count,
                None => self.invented = self.invented.saturating_add(8),
            }
            self.pos += 1;
            self.count += 8;
        }
    }

    #[inline(always)]
    fn skip(&mut self, n: u32) {
        self.bits >>= n;
        self.count -= n;
    }

    /// Un número de `n` bits, hasta 32.
    #[inline(always)]
    pub fn take(&mut self, n: u32) -> u32 {
        self.refill();
        let value = (self.bits & ((1 << n) - 1)) as u32;
        self.skip(n);
        value
    }

    /// Verdadero si se han gastado bits que no había.
    #[inline(always)]
    pub fn is_starved(&self) -> bool {
        self.invented > self.count
    }

    /// Una longitud o una distancia: el código dice el orden de magnitud y le siguen los bits que faltan. Empiezan en 1.
    pub fn prefixed(&mut self, code: u32) -> usize {
        if code < 4 {
            return code as usize + 1;
        }
        let extra = (code - 2) >> 1;
        (((2 + (code & 1)) << extra) + self.take(extra)) as usize + 1
    }
}

const ROOT: u32 = 8;

/// Una tabla de decodificación. El símbolo está en los 16 bits altos de cada entrada.
struct Table {
    entries: Vec<u32>,
    /// Bits que eligen la entrada principal. Con un solo símbolo, ninguno: un archivo diminuto puede declarar miles de códigos así.
    mask: u64,
}

impl Table {
    /// Un símbolo, con sus bits ya cargados.
    #[inline(always)]
    fn symbol(&self, r: &mut BitReader) -> u32 {
        let mut e = self.entries[(r.bits & self.mask) as usize];
        if e & SUBTABLE != 0 {
            e = self.entries[(e >> 16) as usize + ((r.bits >> ROOT) & ((1 << (e & 15)) - 1)) as usize];
        }
        r.skip(e & 255);
        e >> 16
    }

    fn from_lengths(lengths: &[u8]) -> Result<Table> {
        let mut used = lengths.iter().enumerate().filter(|&(_, &l)| l > 0);
        if let (Some((only, _)), None) = (used.next(), used.next()) {
            // El único símbolo no gasta bits, diga lo que diga su longitud.
            return Ok(Table { entries: vec![(only as u32) << 16], mask: 0 });
        }
        let mut entries = Vec::new();
        match prefix::build(&mut entries, lengths, ROOT, |symbol, _| (symbol as u32) << 16) {
            Fill::Complete => Ok(Table { entries, mask: (1 << ROOT) - 1 }),
            _ => Err(Error::Invalid("código de Huffman de WebP")),
        }
    }

    fn read(r: &mut BitReader, alphabet: usize) -> Result<Table> {
        let mut lengths = vec![0u8; alphabet.max(256)];
        if r.take(1) == 1 {
            // Uno o dos símbolos escritos tal cual.
            let two = r.take(1) == 1;
            let wide = r.take(1) == 1;
            lengths[r.take(if wide { 8 } else { 1 }) as usize] = 1;
            if two {
                lengths[r.take(8) as usize] = 1;
            }
        } else {
            read_lengths(r, &mut lengths[..alphabet])?;
        }
        Table::from_lengths(&lengths[..alphabet])
    }
}

/// Las longitudes de un código, comprimidas con otro.
fn read_lengths(r: &mut BitReader, lengths: &mut [u8]) -> Result<()> {
    const ORDER: [usize; 19] = [17, 18, 0, 1, 2, 3, 4, 5, 16, 6, 7, 8, 9, 10, 11, 12, 13, 14, 15];
    let mut described = [0u8; 19];
    let count = r.take(4) as usize + 4;
    for &symbol in &ORDER[..count] {
        described[symbol] = r.take(3) as u8;
    }
    let table = Table::from_lengths(&described)?;
    let mut left = if r.take(1) == 1 {
        let bits = 2 + 2 * r.take(3);
        2 + r.take(bits) as usize
    } else {
        lengths.len()
    };
    if left > lengths.len() {
        return Err(Error::Invalid("demasiadas longitudes de código en WebP"));
    }
    let (mut at, mut previous) = (0, 8);
    while at < lengths.len() && left > 0 {
        left -= 1;
        r.refill();
        let (value, repeat) = match table.symbol(r) {
            16 => (previous, 3 + r.take(2)),
            17 => (0, 3 + r.take(3)),
            18 => (0, 11 + r.take(7)),
            length => {
                if length != 0 {
                    previous = length as u8;
                }
                (length as u8, 1)
            }
        };
        let run = lengths.get_mut(at..at + repeat as usize);
        run.ok_or(Error::Invalid("sobran longitudes de código en WebP"))?.fill(value);
        at += repeat as usize;
    }
    Ok(())
}

/// Los cinco códigos con que se escribe una zona de la imagen.
pub(super) struct Codes {
    /// Verde, longitud de una copia o color reciente.
    green: Table,
    red: Table,
    blue: Table,
    alpha: Table,
    distance: Table,
}

impl Codes {
    pub fn read(r: &mut BitReader, cache_bits: u32) -> Result<Codes> {
        if r.is_starved() {
            return Err(Error::Truncated);
        }
        let recent = if cache_bits > 0 { 1 << cache_bits } else { 0 };
        Ok(Codes {
            green: Table::read(r, 256 + 24 + recent)?,
            red: Table::read(r, 256)?,
            blue: Table::read(r, 256)?,
            alpha: Table::read(r, 256)?,
            distance: Table::read(r, 40)?,
        })
    }

    #[inline(always)]
    pub fn green(&self, r: &mut BitReader) -> u32 {
        r.refill();
        self.green.symbol(r)
    }

    /// El resto de un píxel: tres códigos de hasta 15 bits, que caben en una carga.
    #[inline(always)]
    pub fn literal(&self, r: &mut BitReader, green: u32) -> u32 {
        r.refill();
        let red = self.red.symbol(r);
        let blue = self.blue.symbol(r);
        let alpha = self.alpha.symbol(r);
        alpha << 24 | red << 16 | green << 8 | blue
    }

    /// El código de distancia de una copia, de 1 en adelante.
    pub fn distance(&self, r: &mut BitReader) -> usize {
        r.refill();
        let code = self.distance.symbol(r);
        r.prefixed(code)
    }
}

/// Los últimos colores vistos, cada uno en el hueco que le toca por su resumen.
pub(super) struct ColorCache {
    colors: Vec<u32>,
    shift: u32,
}

impl ColorCache {
    pub fn new(bits: u32) -> ColorCache {
        ColorCache { colors: if bits > 0 { vec![0; 1 << bits] } else { Vec::new() }, shift: 32 - bits.max(1) }
    }

    pub fn get(&self, index: usize) -> u32 {
        self.colors[index]
    }

    #[inline(always)]
    pub fn insert(&mut self, argb: u32) {
        if !self.colors.is_empty() {
            self.colors[(argb.wrapping_mul(0x1e35_a7bd) >> self.shift) as usize] = argb;
        }
    }

    pub fn extend(&mut self, pixels: &[u32]) {
        if !self.colors.is_empty() {
            pixels.iter().for_each(|&argb| self.insert(argb));
        }
    }
}
