//! Búsqueda de repeticiones con cadenas de posiciones que empiezan por los mismos bytes, como en zlib.

use super::Level;
use crate::inflate::WINDOW;

/// Un literal o una repetición.
#[derive(Debug, Clone, Copy)]
pub(super) enum Token {
    Literal(u8),
    Match { len: u16, distance: u16 },
}

const MIN_MATCH: usize = 3;
const MAX_MATCH: usize = 258;
/// Una repetición de tres bytes desde más lejos que esto ocupa más que los tres literales.
const FAR_FOR_THREE: usize = 4096;

const HASH_BITS: u32 = 15;
const NONE: u32 = u32::MAX;

pub(super) struct Matcher<'a> {
    data: &'a [u8],
    pos: usize,
    /// La última posición con cada resumen, y la anterior a cada una con el mismo.
    head: Vec<u32>,
    previous: Vec<u32>,
    /// Hasta dónde se han apuntado posiciones.
    inserted: usize,
    /// Posiciones que se prueban como mucho.
    chain: usize,
    /// Una repetición de esta longitud se da por buena sin buscar más.
    good: usize,
    /// Antes de aceptar una repetición, mira si empezando un byte después hay otra mejor.
    lazy: bool,
}

impl<'a> Matcher<'a> {
    pub fn new(data: &'a [u8], level: Level) -> Matcher<'a> {
        let (chain, good, lazy) = match level {
            Level::Store | Level::Fast => (6, 32, false),
            Level::Default => (128, 128, true),
            Level::Best => (4096, MAX_MATCH, true),
        };
        let head = vec![NONE; 1 << HASH_BITS];
        Matcher { data, pos: 0, head, previous: vec![NONE; WINDOW], inserted: 0, chain, good, lazy }
    }

    /// Empieza a comprimir ahí. Lo de antes se puede repetir.
    pub fn starting_at(self, pos: usize) -> Matcher<'a> {
        Matcher { pos, ..self }
    }

    /// Añade hasta `count` símbolos y devuelve hasta dónde llegan en los datos.
    pub fn fill(&mut self, tokens: &mut Vec<Token>, count: usize) -> usize {
        let mut held: Option<(usize, usize)> = None;
        while tokens.len() < count && self.pos < self.data.len() {
            let (len, distance) = held.take().unwrap_or_else(|| self.find(self.pos, MIN_MATCH - 1));
            if len < MIN_MATCH {
                tokens.push(Token::Literal(self.data[self.pos]));
                self.pos += 1;
                continue;
            }
            if self.lazy && len < self.good && tokens.len() + 1 < count {
                let next = self.find(self.pos + 1, len);
                if next.0 > len {
                    tokens.push(Token::Literal(self.data[self.pos]));
                    self.pos += 1;
                    held = Some(next);
                    continue;
                }
            }
            tokens.push(Token::Match { len: len as u16, distance: distance as u16 });
            self.pos += len;
        }
        self.pos
    }

    /// Apunta las posiciones anteriores a `end`.
    fn insert_until(&mut self, end: usize) {
        while self.inserted < end {
            if let Some(hash) = self.hash(self.inserted) {
                self.previous[self.inserted % WINDOW] = std::mem::replace(&mut self.head[hash], self.inserted as u32);
            }
            self.inserted += 1;
        }
    }

    fn hash(&self, at: usize) -> Option<usize> {
        let [a, b, c] = *self.data.get(at..)?.first_chunk::<3>()?;
        let key = u32::from_le_bytes([a, b, c, 0]);
        Some((key.wrapping_mul(0x9e37_79b1) >> (32 - HASH_BITS)) as usize)
    }

    /// La repetición más larga que empieza en `at`, si pasa de `best` bytes: longitud y distancia.
    fn find(&mut self, at: usize, mut best: usize) -> (usize, usize) {
        self.insert_until(at);
        let mut found = (0, 0);
        let max = MAX_MATCH.min(self.data.len().saturating_sub(at));
        let Some(hash) = self.hash(at) else { return found };
        let mut candidate = self.head[hash];
        for _ in 0..self.chain {
            let from = candidate as usize;
            // Una posición sobrescrita en la lista circular apunta fuera de la ventana o hacia delante: ahí acaba la cadena.
            if candidate == NONE || from >= at || at - from > WINDOW || best >= max {
                break;
            }
            // Si el byte que haría mejor a esta repetición no coincide, no hace falta comparar el resto.
            if self.data[from + best] == self.data[at + best] {
                let len = common_prefix(&self.data[from..], &self.data[at..at + max]);
                if len > best && (len > MIN_MATCH || at - from <= FAR_FOR_THREE) {
                    best = len;
                    found = (len, at - from);
                    if len >= self.good {
                        break;
                    }
                }
            }
            let next = self.previous[from % WINDOW];
            if next != NONE && next >= candidate {
                break;
            }
            candidate = next;
        }
        found
    }
}

/// Cuántos bytes iguales hay al principio de los dos.
fn common_prefix(a: &[u8], b: &[u8]) -> usize {
    let (wa, wb) = (a.as_chunks::<8>().0, b.as_chunks::<8>().0);
    let equal = wa.iter().zip(wb).take_while(|(x, y)| x == y).count();
    let at = equal * 8;
    at + a[at..].iter().zip(&b[at..]).take_while(|(x, y)| x == y).count()
}
