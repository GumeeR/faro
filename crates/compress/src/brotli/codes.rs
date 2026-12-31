//! Los códigos de prefijo de Brotli (RFC 7932, sección 3) y los grupos que forman.

use super::tables::{CODE_LENGTH_CODE, CODE_LENGTH_ORDER};
use crate::Error;
use crate::bits::{BitReader, Stop};
use crate::prefix::{self, Fill, SUBTABLE};

const ROOT: u32 = 8;

/// Varios códigos seguidos en una sola tabla. La entrada lleva el símbolo en los 16 bits altos.
#[derive(Default)]
pub(super) struct CodeGroup {
    table: Vec<u32>,
    starts: Vec<u32>,
}

impl CodeGroup {
    pub fn clear(&mut self) {
        self.table.clear();
        self.starts.clear();
    }

    pub fn len(&self) -> usize {
        self.starts.len()
    }

    /// Lee otro código, para un alfabeto de `alphabet` símbolos.
    pub fn read(&mut self, r: &mut BitReader, alphabet: usize) -> Result<(), Stop> {
        let mut lengths = [0u8; MAX_ALPHABET];
        let lengths = &mut lengths[..alphabet];
        let single = read_lengths(r, lengths)?;
        let start = self.table.len();
        match single {
            // El único símbolo no gasta ningún bit.
            Some(symbol) => self.table.resize(start + (1 << ROOT), u32::from(symbol) << 16),
            None => {
                if prefix::build(&mut self.table, lengths, ROOT, |symbol, _| (symbol as u32) << 16) != Fill::Complete {
                    return Err(Error::Data("código de prefijo de Brotli incompleto").into());
                }
            }
        }
        self.starts.push(start as u32);
        Ok(())
    }

    /// Decodifica un símbolo con el código `index`. Deja al menos 32 bits cargados si quedan datos.
    #[inline(always)]
    pub fn symbol(&self, index: usize, r: &mut BitReader) -> Result<u32, Stop> {
        let start = self.starts[index] as usize;
        r.refill();
        let mut e = self.table[start + (r.bits & ((1 << ROOT) - 1)) as usize];
        if e & SUBTABLE != 0 {
            e = self.table[start + (e >> 16) as usize + ((r.bits >> ROOT) & ((1 << (e & 15)) - 1)) as usize];
        }
        let len = e & 255;
        if len > r.count {
            return Err(Stop::Input);
        }
        r.skip(len);
        Ok(e >> 16)
    }
}

/// El alfabeto mayor es el de órdenes, con 704 símbolos.
const MAX_ALPHABET: usize = 704;

/// Lee las longitudes de un código. Si tiene un solo símbolo, lo devuelve.
fn read_lengths(r: &mut BitReader, lengths: &mut [u8]) -> Result<Option<u16>, Stop> {
    match r.take(2)? {
        1 => read_simple(r, lengths),
        skipped => read_complex(r, lengths, skipped as usize),
    }
}

/// De uno a cuatro símbolos escritos tal cual, con una de cinco formas de árbol.
fn read_simple(r: &mut BitReader, lengths: &mut [u8]) -> Result<Option<u16>, Stop> {
    let width = usize::BITS - (lengths.len() - 1).leading_zeros();
    let count = r.take(2)? as usize + 1;
    let mut symbols = [0usize; 4];
    for i in 0..count {
        let symbol = r.take(width)? as usize;
        if symbol >= lengths.len() || symbols[..i].contains(&symbol) {
            return Err(Error::Data("símbolo repetido o fuera del alfabeto").into());
        }
        symbols[i] = symbol;
    }
    let shape: &[u8] = match count {
        1 => return Ok(Some(symbols[0] as u16)),
        2 => &[1, 1],
        3 => &[1, 2, 2],
        _ if r.take(1)? == 0 => &[2, 2, 2, 2],
        _ => &[1, 2, 3, 3],
    };
    for (&symbol, &len) in symbols.iter().zip(shape) {
        lengths[symbol] = len;
    }
    Ok(None)
}

/// Las longitudes de todos los símbolos, comprimidas con otro código.
fn read_complex(r: &mut BitReader, lengths: &mut [u8], skipped: usize) -> Result<Option<u16>, Stop> {
    let mut code_lengths = [0u8; 18];
    let mut space = 32i32;
    let mut used = 0;
    for &symbol in &CODE_LENGTH_ORDER[skipped..] {
        r.refill();
        let (bits, value) = CODE_LENGTH_CODE[(r.bits & 15) as usize];
        r.need(bits.into())?;
        r.skip(bits.into());
        code_lengths[symbol] = value;
        if value != 0 {
            used += 1;
            space -= 32 >> value;
            if space <= 0 {
                break;
            }
        }
    }
    if space != 0 && used != 1 {
        return Err(Error::Data("código de las longitudes de Brotli").into());
    }
    let mut table = Vec::with_capacity(32);
    if used == 1 {
        let only = code_lengths.iter().position(|&l| l != 0).unwrap_or(0) as u32;
        table.resize(32, only << 16);
    } else {
        prefix::build(&mut table, &code_lengths, 5, |symbol, _| (symbol as u32) << 16);
    }

    let mut space = 1i32 << prefix::MAX_BITS;
    let (mut at, mut previous, mut repeat, mut repeated) = (0usize, 8u8, 0usize, 0u8);
    while at < lengths.len() && space > 0 {
        r.refill();
        let e = table[(r.bits & 31) as usize];
        r.need(e & 255)?;
        r.skip(e & 255);
        let code = (e >> 16) as u8;
        if code < 16 {
            repeat = 0;
            lengths[at] = code;
            at += 1;
            if code != 0 {
                previous = code;
                space -= (1 << prefix::MAX_BITS) >> code;
            }
            continue;
        }
        // 16 repite la última longitud distinta de cero y 17 repite ceros. Dos seguidos iguales no se suman: el segundo multiplica.
        let (value, extra) = if code == 16 { (previous, 2) } else { (0, 3) };
        if repeated != value {
            (repeat, repeated) = (0, value);
        }
        let before = repeat;
        if repeat > 0 {
            repeat = (repeat - 2) << extra;
        }
        repeat += r.take(extra)? as usize + 3;
        let run = repeat - before;
        let Some(slots) = lengths.get_mut(at..at + run) else {
            return Err(Error::Data("sobran longitudes de código en Brotli").into());
        };
        slots.fill(value);
        at += run;
        if value != 0 {
            space -= (run as i32) << (prefix::MAX_BITS as u8 - value);
        }
    }
    if space != 0 {
        return Err(Error::Data("código de prefijo de Brotli incompleto").into());
    }
    Ok(None)
}
