//! Compresor DEFLATE: búsqueda de repeticiones y códigos de Huffman a medida de cada bloque.
//!
//! ```
//! use faro_compress::{deflate, inflate};
//!
//! let text = b"en un lugar de la Mancha, de cuyo nombre no quiero acordarme, no quiero acordarme ".repeat(20);
//! let packed = deflate::compress(&text, deflate::Level::Best);
//! assert!(packed.len() < text.len() / 10);
//! assert_eq!(inflate::decompress(&packed, 10_000).unwrap(), text);
//! ```

mod huffman;
mod matcher;

use self::huffman::{canonical_codes, limited_lengths};
use self::matcher::{Matcher, Token};
use crate::inflate::{
    CODE_LENGTH_ORDER, DISTANCE_BASE, DISTANCE_EXTRA, LENGTH_BASE, LENGTH_EXTRA, fixed_literal_lengths,
};
use crate::prefix::MAX_BITS;

/// Cuánto esfuerzo se pone en comprimir.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Level {
    /// Nada: solo se envuelve.
    Store,
    /// Rápido, con repeticiones cercanas.
    Fast,
    /// El equilibrio de siempre, parecido al nivel 6 de zlib.
    #[default]
    Default,
    /// Lo más pequeño, varias veces más lento.
    Best,
}

/// Comprime sin envoltorio. Nunca ocupa más de cinco bytes de más por cada 65535 de entrada, y uno.
pub fn compress(data: &[u8], level: Level) -> Vec<u8> {
    let mut out = Vec::new();
    compress_into(data, level, &mut out);
    out
}

/// Símbolos por bloque: bastantes para que compense describir sus códigos y pocos para que estos se adapten a los datos.
const BLOCK_TOKENS: usize = 32 * 1024;

/// Lo mismo que [`compress`], a continuación de lo que haya en `out`.
pub(crate) fn compress_into(data: &[u8], level: Level, out: &mut Vec<u8>) {
    let mut writer = BitWriter { out, bits: 0, count: 0 };
    if level == Level::Store || data.is_empty() {
        write_stored(&mut writer, data, true);
        return;
    }
    let mut matcher = Matcher::new(data, level);
    let mut tokens = Vec::with_capacity(BLOCK_TOKENS.min(data.len()) + 1);
    let mut start = 0;
    loop {
        tokens.clear();
        let end = matcher.fill(&mut tokens, BLOCK_TOKENS);
        let last = end == data.len();
        write_block(&mut writer, &tokens, &data[start..end], last);
        start = end;
        if last {
            break;
        }
    }
    writer.align();
}

/// Comprime `data[from..]`, que sigue a algo ya comprimido: lo que hay delante solo sirve para repetirlo. `tail` son los bits que no completaban un
/// octeto, que siguen pendientes si este tramo no es el último.
pub(crate) fn compress_piece(
    data: &[u8],
    from: usize,
    level: Level,
    is_last: bool,
    tail: &mut (u64, u32),
    out: &mut Vec<u8>,
) {
    let mut writer = BitWriter { out, bits: tail.0, count: tail.1 };
    if from == data.len() {
        if is_last {
            // Un bloque sin nada, con los códigos fijos, que es lo que menos ocupa.
            writer.put(1 | 1 << 1, 3);
            writer.put(0, 7);
        }
    } else if level == Level::Store {
        write_stored(&mut writer, &data[from..], is_last);
    } else {
        let mut matcher = Matcher::new(data, level).starting_at(from);
        let mut tokens = Vec::with_capacity(BLOCK_TOKENS.min(data.len() - from) + 1);
        let mut start = from;
        while start < data.len() {
            tokens.clear();
            let end = matcher.fill(&mut tokens, BLOCK_TOKENS);
            write_block(&mut writer, &tokens, &data[start..end], is_last && end == data.len());
            start = end;
        }
    }
    if is_last {
        writer.align();
    }
    *tail = (writer.bits, writer.count);
}

struct BitWriter<'a> {
    out: &'a mut Vec<u8>,
    bits: u64,
    count: u32,
}

impl BitWriter<'_> {
    #[inline]
    fn put(&mut self, value: u32, n: u32) {
        self.bits |= u64::from(value) << self.count;
        self.count += n;
        if self.count >= 32 {
            self.out.extend_from_slice(&(self.bits as u32).to_le_bytes());
            self.bits >>= 32;
            self.count -= 32;
        }
    }

    fn align(&mut self) {
        let bytes = self.count.div_ceil(8) as usize;
        self.out.extend_from_slice(&self.bits.to_le_bytes()[..bytes]);
        (self.bits, self.count) = (0, 0);
    }
}

/// El símbolo de una longitud y los bits extra que lo completan.
fn length_symbol(len: usize) -> (usize, u32, u32) {
    let i = LENGTH_BASE.partition_point(|&base| usize::from(base) <= len) - 1;
    (257 + i, (len - usize::from(LENGTH_BASE[i])) as u32, LENGTH_EXTRA[i].into())
}

fn distance_symbol(distance: usize) -> (usize, u32, u32) {
    let i = DISTANCE_BASE.partition_point(|&base| usize::from(base) <= distance) - 1;
    (i, (distance - usize::from(DISTANCE_BASE[i])) as u32, DISTANCE_EXTRA[i].into())
}

/// Los códigos de un bloque: longitud y bits de cada símbolo.
struct Book {
    literal: Vec<u8>,
    distance: Vec<u8>,
}

impl Book {
    /// Bits que ocupan los datos con estos códigos.
    fn cost(&self, literals: &[u32], distances: &[u32]) -> u64 {
        let sum = |lengths: &[u8], counts: &[u32], extra: &dyn Fn(usize) -> u8| -> u64 {
            let each = lengths.iter().zip(counts).enumerate();
            each.map(|(i, (&l, &n))| u64::from(n) * u64::from(l + extra(i))).sum()
        };
        sum(&self.literal, literals, &|i| i.checked_sub(257).and_then(|i| LENGTH_EXTRA.get(i)).copied().unwrap_or(0))
            + sum(&self.distance, distances, &|i| DISTANCE_EXTRA.get(i).copied().unwrap_or(0))
    }

    fn write(&self, w: &mut BitWriter, tokens: &[Token]) {
        let literal = canonical_codes(&self.literal);
        let distance = canonical_codes(&self.distance);
        let put = |w: &mut BitWriter, codes: &[u16], lengths: &[u8], symbol: usize| {
            w.put(codes[symbol].into(), lengths[symbol].into());
        };
        for token in tokens {
            match *token {
                Token::Literal(byte) => put(w, &literal, &self.literal, byte.into()),
                Token::Match { len, distance: back } => {
                    let (symbol, extra, bits) = length_symbol(len.into());
                    put(w, &literal, &self.literal, symbol);
                    w.put(extra, bits);
                    let (symbol, extra, bits) = distance_symbol(back.into());
                    put(w, &distance, &self.distance, symbol);
                    w.put(extra, bits);
                }
            }
        }
        put(w, &literal, &self.literal, 256);
    }
}

/// Escribe un bloque de la forma que menos ocupe.
fn write_block(w: &mut BitWriter, tokens: &[Token], data: &[u8], last: bool) {
    let (mut literals, mut distances) = ([0u32; 286], [0u32; 30]);
    literals[256] = 1;
    for token in tokens {
        match *token {
            Token::Literal(byte) => literals[usize::from(byte)] += 1,
            Token::Match { len, distance } => {
                literals[length_symbol(len.into()).0] += 1;
                distances[distance_symbol(distance.into()).0] += 1;
            }
        }
    }
    let own = Book { literal: limited_lengths(&literals, MAX_BITS), distance: limited_lengths(&distances, MAX_BITS) };
    let header = DynamicHeader::new(&own);
    let fixed = Book { literal: fixed_literal_lengths().to_vec(), distance: vec![5; 30] };

    let own_cost = header.cost() + own.cost(&literals, &distances);
    let fixed_cost = fixed.cost(&literals, &distances);
    let stored_cost = (data.len() as u64 + 5 * (data.len() as u64).div_ceil(65535)) * 8;
    if stored_cost <= own_cost.min(fixed_cost) {
        write_stored(w, data, last);
    } else if fixed_cost <= own_cost {
        w.put(u32::from(last) | 1 << 1, 3);
        fixed.write(w, tokens);
    } else {
        w.put(u32::from(last) | 2 << 1, 3);
        header.write(w);
        own.write(w, tokens);
    }
}

fn write_stored(w: &mut BitWriter, data: &[u8], last: bool) {
    let mut rest = data;
    loop {
        let (piece, after) = rest.split_at(rest.len().min(65535));
        w.put(u32::from(last && after.is_empty()), 3);
        w.align();
        w.out.extend_from_slice(&(piece.len() as u16).to_le_bytes());
        w.out.extend_from_slice(&(!(piece.len() as u16)).to_le_bytes());
        w.out.extend_from_slice(piece);
        rest = after;
        if rest.is_empty() {
            return;
        }
    }
}

/// La descripción de los códigos de un bloque: sus longitudes, con las repeticiones abreviadas y comprimidas a su vez.
struct DynamicHeader {
    literals: usize,
    distances: usize,
    /// Símbolo, y valor y número de sus bits extra.
    items: Vec<(u8, u8, u8)>,
    lengths: Vec<u8>,
    described: usize,
}

impl DynamicHeader {
    fn new(book: &Book) -> DynamicHeader {
        let used = |lengths: &[u8], min: usize| lengths.iter().rposition(|&l| l != 0).map_or(min, |i| (i + 1).max(min));
        let (literals, distances) = (used(&book.literal, 257), used(&book.distance, 1));
        let all = [&book.literal[..literals], &book.distance[..distances]].concat();
        let mut items = Vec::new();
        for run in all.chunk_by(|a, b| a == b) {
            let (value, mut n) = (run[0], run.len());
            if value == 0 {
                while n >= 3 {
                    let take = n.min(138);
                    items.push(if take <= 10 { (17, take as u8 - 3, 3) } else { (18, take as u8 - 11, 7) });
                    n -= take;
                }
            } else {
                items.push((value, 0, 0));
                n -= 1;
                while n >= 3 {
                    let take = n.min(6);
                    items.push((16, take as u8 - 3, 2));
                    n -= take;
                }
            }
            items.extend(std::iter::repeat_n((value, 0, 0), n));
        }
        let mut counts = [0u32; 19];
        items.iter().for_each(|&(symbol, ..)| counts[usize::from(symbol)] += 1);
        let lengths = limited_lengths(&counts, 7);
        let described = CODE_LENGTH_ORDER.iter().rposition(|&s| lengths[s] != 0).map_or(4, |i| (i + 1).max(4));
        DynamicHeader { literals, distances, items, lengths, described }
    }

    fn cost(&self) -> u64 {
        let items: u64 = self.items.iter().map(|&(s, _, extra)| u64::from(self.lengths[usize::from(s)] + extra)).sum();
        14 + 3 * self.described as u64 + items
    }

    fn write(&self, w: &mut BitWriter) {
        w.put(self.literals as u32 - 257, 5);
        w.put(self.distances as u32 - 1, 5);
        w.put(self.described as u32 - 4, 4);
        for &symbol in &CODE_LENGTH_ORDER[..self.described] {
            w.put(self.lengths[symbol].into(), 3);
        }
        let codes = canonical_codes(&self.lengths);
        for &(symbol, extra, bits) in &self.items {
            w.put(codes[usize::from(symbol)].into(), self.lengths[usize::from(symbol)].into());
            w.put(extra.into(), bits.into());
        }
    }
}
