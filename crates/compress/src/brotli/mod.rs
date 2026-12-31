//! Brotli (RFC 7932), el formato de `Content-Encoding: br` y de WOFF2.
//!
//! ```
//! let packed = [0x8b, 0x01, 0x80, 0x48, 0x6f, 0x6c, 0x61, 0x03];
//! assert_eq!(faro_compress::brotli::decompress(&packed, 100).unwrap(), b"Hola");
//! ```

mod codes;
mod dictionary;
mod tables;

use self::codes::CodeGroup;
use self::tables::{BLOCK_COUNT, COMMAND_CELLS, CONTEXT_LUT, COPY, INSERT, SHORT_DISTANCES};
use crate::bits::{BitReader, Leftover, Stop};
use crate::output::Output;
use crate::stream::{Format, Status};
use crate::{Error, Result};

/// Descomprime un flujo Brotli completo. Falla si la salida pasa de `limit` bytes.
pub fn decompress(data: &[u8], limit: u64) -> Result<Vec<u8>> {
    crate::decompress(Format::Brotli, data, limit)
}

/// Las tres clases de símbolos, cada una con sus códigos y su división en bloques.
const LITERAL: usize = 0;
const COMMAND: usize = 1;
const DISTANCE: usize = 2;

const COMMAND_ALPHABET: usize = 704;
const BLOCK_COUNT_ALPHABET: usize = 26;

/// Dónde se ha quedado. Un paso que no encuentra todos sus datos no deja huella: al volver se repite entero. Por eso los pasos son cortos,
/// también en las cabeceras, que pueden ocupar cientos de kilobytes: repetir una entera con cada paquete sería cuadrático.
#[derive(Clone, Copy)]
enum State {
    StreamHeader,
    MetaBlock,
    /// Bytes de metadatos que hay que saltar.
    Metadata(usize),
    Uncompressed,
    /// Tipos de bloque de una clase de símbolos.
    BlockTypes(usize),
    DistanceParameters,
    /// Modo de contexto de los literales de cada tipo de bloque.
    ContextMode(usize),
    /// Cuántos códigos hay para literales o distancias, y cómo se comprime su mapa de contextos.
    ContextMapHeader(usize),
    /// Entrada del mapa que toca leer.
    ContextMap {
        kind: usize,
        at: usize,
        max_run: u32,
    },
    ContextMapEnd(usize),
    /// Códigos de una clase.
    Codes(usize),
    Command,
    Literals,
    Distance,
    Copy(usize),
    /// Posición en la palabra del diccionario que se está escribiendo.
    Word(usize),
    EndOfMetaBlock,
    Done,
}

/// La división en bloques de una clase de símbolos.
struct Blocks {
    types: usize,
    /// Códigos para el tipo y la duración del bloque siguiente.
    codes: CodeGroup,
    current: usize,
    previous: usize,
    /// Símbolos que quedan en el bloque.
    left: u32,
}

impl Blocks {
    fn single() -> Blocks {
        // Un bloque único dura más que cualquier metabloque.
        Blocks { types: 1, codes: CodeGroup::default(), current: 0, previous: 1, left: u32::MAX }
    }

    fn read(r: &mut BitReader) -> Result<Blocks, Stop> {
        let mut blocks = Blocks { types: read_count(r)?, ..Blocks::single() };
        if blocks.types > 1 {
            blocks.codes.read(r, blocks.types + 2)?;
            blocks.codes.read(r, BLOCK_COUNT_ALPHABET)?;
            blocks.left = blocks.read_duration(r)?;
        }
        Ok(blocks)
    }

    fn read_duration(&self, r: &mut BitReader) -> Result<u32, Stop> {
        let (base, extra) = BLOCK_COUNT[self.codes.symbol(1, r)? as usize];
        Ok(base + r.take(extra.into())?)
    }

    /// Pasa al bloque siguiente si se ha acabado este.
    #[inline(always)]
    fn renew(&mut self, reader: &mut BitReader) -> Result<bool, Stop> {
        if self.left != 0 {
            return Ok(false);
        }
        self.switch(reader)?;
        Ok(true)
    }

    fn switch(&mut self, reader: &mut BitReader) -> Result<(), Stop> {
        let mut r = *reader;
        let next = match self.codes.symbol(0, &mut r)? as usize {
            0 => self.previous,
            1 => (self.current + 1) % self.types,
            n => n - 2,
        };
        self.left = self.read_duration(&mut r)?;
        (self.previous, self.current) = (self.current, next);
        *reader = r;
        Ok(())
    }
}

pub(crate) struct Brotli {
    left: Leftover,
    state: State,
    /// Hasta dónde llegan las copias. Más allá empieza el diccionario.
    window: usize,
    last: bool,
    /// Bytes que faltan por escribir en el metabloque.
    remaining: usize,
    blocks: [Blocks; 3],
    postfix_bits: u32,
    direct: u32,
    context_modes: Vec<u8>,
    /// Qué código corresponde a cada tipo de bloque y contexto, para literales y distancias.
    context_maps: [Vec<u8>; 2],
    map_code: CodeGroup,
    codes: [CodeGroup; 3],
    code_counts: [usize; 3],
    /// Tipos de bloque de literales que usan un solo código, sea cual sea el contexto: se leen por un camino más rápido.
    flat_literals: Vec<bool>,
    insert: usize,
    copy: usize,
    implicit_distance: bool,
    /// Las cuatro últimas distancias, de más reciente a más antigua.
    recent: [usize; 4],
    word: Vec<u8>,
    /// Los dos últimos bytes, por si el literal siguiente llega cuando ya no están en la historia.
    context: [u8; 2],
}

impl Brotli {
    pub fn new() -> Brotli {
        Brotli {
            left: Leftover::default(),
            state: State::StreamHeader,
            window: 0,
            last: false,
            remaining: 0,
            blocks: std::array::from_fn(|_| Blocks::single()),
            postfix_bits: 0,
            direct: 0,
            context_modes: Vec::new(),
            context_maps: Default::default(),
            map_code: CodeGroup::default(),
            codes: Default::default(),
            code_counts: [1; 3],
            flat_literals: Vec::new(),
            insert: 0,
            copy: 0,
            implicit_distance: false,
            recent: [4, 11, 15, 16],
            word: Vec::new(),
            context: [0; 2],
        }
    }

    pub fn window(&self) -> usize {
        self.window
    }

    /// Avanza todo lo posible. Devuelve cuántos bytes de la entrada ha gastado: los demás hay que volver a dárselos.
    pub fn run(&mut self, input: &[u8], out: &mut Output) -> Result<(usize, Status)> {
        let mut reader = BitReader::new(input, self.left);
        let result = loop {
            let mut r = reader;
            match self.step(&mut r, out) {
                Ok(None) => reader = r,
                Ok(Some(status)) => {
                    reader = r;
                    break Ok(status);
                }
                Err(Stop::Input) => {
                    // Los pasos que avanzan símbolo a símbolo confirman lo leído en `self` y en el lector a la vez.
                    if matches!(self.state, State::Literals | State::Uncompressed | State::Metadata(_)) {
                        reader = r;
                    }
                    break Ok(Status::NeedsInput);
                }
                Err(Stop::Error(e)) => break Err(e),
            }
        };
        let (used, left) = reader.finish();
        self.left = left;
        result.map(|status| (used, status))
    }

    /// Un paso. `None` si hay que dar otro.
    fn step(&mut self, r: &mut BitReader, out: &mut Output) -> Result<Option<Status>, Stop> {
        match self.state {
            State::StreamHeader => {
                self.window = (1 << read_window_bits(r)?) - 16;
                self.state = State::MetaBlock;
            }
            State::MetaBlock => self.state = self.meta_block_header(r)?,
            State::Metadata(len) => {
                let n = len.min(r.bytes().len());
                r.advance(n);
                self.state = State::Metadata(len - n);
                if n < len {
                    return Err(Stop::Input);
                }
                self.state = State::EndOfMetaBlock;
            }
            State::Uncompressed => {
                let data = r.bytes();
                let n = out.write(&data[..self.remaining.min(data.len())]);
                r.advance(n);
                self.remaining -= n;
                if self.remaining > 0 {
                    return if out.room() == 0 { Ok(Some(Status::NeedsOutput)) } else { Err(Stop::Input) };
                }
                self.remember_context(out);
                self.state = State::EndOfMetaBlock;
            }
            State::BlockTypes(kind) => {
                self.blocks[kind] = Blocks::read(r)?;
                self.state = if kind < DISTANCE { State::BlockTypes(kind + 1) } else { State::DistanceParameters };
            }
            State::DistanceParameters => {
                self.postfix_bits = r.take(2)?;
                self.direct = r.take(4)? << self.postfix_bits;
                self.context_modes.clear();
                self.state = State::ContextMode(0);
            }
            State::ContextMode(block_type) => {
                self.context_modes.push(r.take(2)? as u8);
                let more = block_type + 1 < self.blocks[LITERAL].types;
                self.state = if more { State::ContextMode(block_type + 1) } else { State::ContextMapHeader(LITERAL) };
            }
            State::ContextMapHeader(kind) => self.state = self.context_map_header(kind, r)?,
            State::ContextMap { kind, at, max_run } => {
                self.state = self.context_map_entry(kind, at, max_run, r)?;
            }
            State::ContextMapEnd(kind) => {
                if r.take(1)? == 1 {
                    undo_move_to_front(&mut self.context_maps[map_index(kind)]);
                }
                self.state = self.after_context_map(kind);
            }
            State::Codes(kind) => {
                let alphabet = match kind {
                    LITERAL => 256,
                    COMMAND => COMMAND_ALPHABET,
                    _ => 16 + self.direct as usize + (48 << self.postfix_bits),
                };
                self.codes[kind].read(r, alphabet)?;
                if self.codes[kind].len() == self.code_counts[kind] {
                    self.state = if kind < DISTANCE { State::Codes(kind + 1) } else { State::Command };
                }
            }
            State::Command => self.command(r)?,
            State::Literals => {
                if self.literals(r, out)? {
                    return Ok(Some(Status::NeedsOutput));
                }
                self.state = if self.remaining == 0 { State::EndOfMetaBlock } else { State::Distance };
            }
            State::Distance => self.distance(r, out)?,
            State::Copy(distance) => {
                self.copy -= out.copy(distance, self.copy);
                if self.copy > 0 {
                    return Ok(Some(Status::NeedsOutput));
                }
                self.end_of_copy(out);
            }
            State::Word(at) => {
                let n = out.write(&self.word[at..]);
                if at + n < self.word.len() {
                    self.state = State::Word(at + n);
                    return Ok(Some(Status::NeedsOutput));
                }
                self.end_of_copy(out);
            }
            State::EndOfMetaBlock => {
                self.state = State::MetaBlock;
                if self.last {
                    check_padding(r)?;
                    self.state = State::Done;
                }
            }
            State::Done => return Ok(Some(Status::Done)),
        }
        Ok(None)
    }

    fn meta_block_header(&mut self, r: &mut BitReader) -> Result<State, Stop> {
        self.last = r.take(1)? == 1;
        self.remaining = 0;
        if self.last && r.take(1)? == 1 {
            return Ok(State::EndOfMetaBlock);
        }
        let nibbles = r.take(2)? + 4;
        if nibbles == 7 {
            // Metadatos: bytes que no son parte de la salida.
            if r.take(1)? == 1 {
                return Err(Error::Data("bit reservado de Brotli").into());
            }
            let bytes = r.take(2)?;
            let mut len = 0;
            if bytes > 0 {
                len = r.take(8 * bytes)? as usize + 1;
                if bytes > 1 && (len - 1) >> (8 * (bytes - 1)) == 0 {
                    return Err(Error::Data("longitud de metadatos con ceros de más").into());
                }
            }
            check_padding(r)?;
            return Ok(State::Metadata(len));
        }
        let len = r.take(4 * nibbles)? as usize;
        if nibbles > 4 && len >> (4 * (nibbles - 1)) == 0 {
            return Err(Error::Data("longitud de metabloque con ceros de más").into());
        }
        self.remaining = len + 1;
        if !self.last && r.take(1)? == 1 {
            check_padding(r)?;
            return Ok(State::Uncompressed);
        }
        Ok(State::BlockTypes(LITERAL))
    }

    fn context_map_header(&mut self, kind: usize, r: &mut BitReader) -> Result<State, Stop> {
        let count = read_count(r)?;
        let mut max_run = 0;
        if count > 1 {
            if r.take(1)? == 1 {
                max_run = r.take(4)? + 1;
            }
            self.map_code.clear();
            self.map_code.read(r, count + max_run as usize)?;
        }
        self.code_counts[kind] = count;
        let map = &mut self.context_maps[map_index(kind)];
        map.clear();
        map.resize(self.blocks[kind].types << context_bits(kind), 0);
        // Con un solo código el mapa es todo ceros y no viene.
        Ok(if count > 1 { State::ContextMap { kind, at: 0, max_run } } else { self.after_context_map(kind) })
    }

    fn context_map_entry(&mut self, kind: usize, at: usize, max_run: u32, r: &mut BitReader) -> Result<State, Stop> {
        let map = &mut self.context_maps[map_index(kind)];
        let symbol = self.map_code.symbol(0, r)?;
        let at = if symbol == 0 || symbol > max_run {
            map[at] = symbol.saturating_sub(max_run) as u8;
            at + 1
        } else {
            at + (1 << symbol) + r.take(symbol)? as usize
        };
        if at > map.len() {
            return Err(Error::Data("mapa de contextos demasiado largo").into());
        }
        Ok(if at < map.len() { State::ContextMap { kind, at, max_run } } else { State::ContextMapEnd(kind) })
    }

    fn after_context_map(&mut self, kind: usize) -> State {
        if kind == LITERAL {
            let map = &self.context_maps[0];
            self.flat_literals.clear();
            self.flat_literals.extend(map.chunks(64).map(|codes| codes.iter().all(|&c| c == codes[0])));
            return State::ContextMapHeader(DISTANCE);
        }
        self.code_counts[COMMAND] = self.blocks[COMMAND].types;
        self.codes.iter_mut().for_each(CodeGroup::clear);
        State::Codes(LITERAL)
    }

    /// Lee una orden: cuántos literales vienen y cuánto se copia después.
    fn command(&mut self, r: &mut BitReader) -> Result<(), Stop> {
        let blocks = &mut self.blocks[COMMAND];
        if blocks.renew(r)? {
            // El cambio de bloque queda confirmado aparte: es otro paso.
            return Ok(());
        }
        let symbol = self.codes[COMMAND].symbol(blocks.current, r)? as usize;
        let (insert_from, copy_from) = COMMAND_CELLS[symbol >> 6];
        let (insert, insert_extra) = INSERT[usize::from(insert_from) + ((symbol >> 3) & 7)];
        let (copy, copy_extra) = COPY[usize::from(copy_from) + (symbol & 7)];
        self.insert = (insert + r.take(insert_extra.into())?) as usize;
        self.copy = (copy + r.take(copy_extra.into())?) as usize;
        blocks.left -= 1;
        self.implicit_distance = symbol < 128;
        if self.insert > self.remaining {
            return Err(Error::Data("literales de más en un metabloque").into());
        }
        self.remaining -= self.insert;
        self.state = if self.insert > 0 { State::Literals } else { State::Distance };
        Ok(())
    }

    /// Escribe los literales pendientes. Devuelve verdadero si se ha llenado la salida.
    ///
    /// Aquí se confirma cada literal por separado, tanto en `self` como en el lector.
    fn literals(&mut self, reader: &mut BitReader, out: &mut Output) -> Result<bool, Stop> {
        let blocks = &mut self.blocks[LITERAL];
        let codes = &self.codes[LITERAL];
        while self.insert > 0 {
            blocks.renew(reader)?;
            let run = self.insert.min(blocks.left as usize).min(out.room());
            if run == 0 {
                return Ok(true);
            }
            let slots = &mut out.buf[out.pos..out.pos + run];
            let map = &self.context_maps[0][blocks.current * 64..][..64];
            let [mut last, mut before] = self.context;
            let mut done = 0;
            let mut result = Ok(());
            if self.flat_literals[blocks.current] {
                let code = usize::from(map[0]);
                for slot in slots.iter_mut() {
                    match codes.symbol(code, reader) {
                        Ok(symbol) => *slot = symbol as u8,
                        Err(e) => {
                            result = Err(e);
                            break;
                        }
                    }
                    done += 1;
                }
                match slots[..done] {
                    [.., a, b] => [last, before] = [b, a],
                    [b] => [last, before] = [b, last],
                    [] => {}
                }
            } else {
                let [by_last, by_before] = &CONTEXT_LUT[usize::from(self.context_modes[blocks.current])];
                for slot in slots.iter_mut() {
                    let context = by_last[usize::from(last)] | by_before[usize::from(before)];
                    match codes.symbol(usize::from(map[usize::from(context & 63)]), reader) {
                        Ok(symbol) => {
                            *slot = symbol as u8;
                            [last, before] = [symbol as u8, last];
                        }
                        Err(e) => {
                            result = Err(e);
                            break;
                        }
                    }
                    done += 1;
                }
            }
            self.context = [last, before];
            out.pos += done;
            self.insert -= done;
            blocks.left -= done as u32;
            result?;
        }
        Ok(false)
    }

    /// Averigua de dónde se copia: de lo ya escrito o del diccionario.
    fn distance(&mut self, r: &mut BitReader, out: &Output) -> Result<(), Stop> {
        let mut code = 0;
        if !self.implicit_distance {
            let blocks = &mut self.blocks[DISTANCE];
            if blocks.renew(r)? {
                return Ok(());
            }
            let context = self.copy.min(5) - 2;
            let index = self.context_maps[1][blocks.current * 4 + context];
            code = self.codes[DISTANCE].symbol(index.into(), r)?;
        }
        let distance = self.resolve_distance(code, r)?;
        if !self.implicit_distance {
            self.blocks[DISTANCE].left -= 1;
        }
        let reach = self.window.min(out.history());
        if distance <= reach {
            if self.copy > self.remaining {
                return Err(Error::Data("copia más larga que el metabloque").into());
            }
            self.remaining -= self.copy;
            if code != 0 {
                self.recent.rotate_right(1);
                self.recent[0] = distance;
            }
            self.state = State::Copy(distance);
            return Ok(());
        }
        dictionary::word(self.copy, distance - reach - 1, &mut self.word)
            .ok_or(Error::Data("palabra que no está en el diccionario"))?;
        if self.word.len() > self.remaining {
            return Err(Error::Data("palabra más larga que el metabloque").into());
        }
        self.remaining -= self.word.len();
        self.state = State::Word(0);
        Ok(())
    }

    fn resolve_distance(&self, code: u32, r: &mut BitReader) -> Result<usize, Stop> {
        if let Some(&(which, delta)) = SHORT_DISTANCES.get(code as usize) {
            let distance = self.recent[usize::from(which)].checked_add_signed(delta.into()).filter(|&d| d > 0);
            return Ok(distance.ok_or(Error::Data("distancia que no es positiva"))?);
        }
        let code = code - 16;
        if code < self.direct {
            return Ok(code as usize + 1);
        }
        let code = code - self.direct;
        let bits = 1 + (code >> (self.postfix_bits + 1));
        let postfix = code & ((1 << self.postfix_bits) - 1);
        let base = ((2 + ((code >> self.postfix_bits) & 1)) << bits) - 4;
        Ok((((base + r.take(bits)?) << self.postfix_bits) + postfix + self.direct + 1) as usize)
    }

    fn end_of_copy(&mut self, out: &Output) {
        self.remember_context(out);
        self.state = if self.remaining == 0 { State::EndOfMetaBlock } else { State::Command };
    }

    fn remember_context(&mut self, out: &Output) {
        self.context = match out.buf[..out.pos] {
            [.., before, last] => [last, before],
            [last] => [last, 0],
            [] => [0, 0],
        };
    }
}

/// Los literales llevan 64 contextos por tipo de bloque; las distancias, 4.
fn context_bits(kind: usize) -> u32 {
    if kind == LITERAL { 6 } else { 2 }
}

fn map_index(kind: usize) -> usize {
    usize::from(kind != LITERAL)
}

fn check_padding(r: &mut BitReader) -> Result<(), Stop> {
    if r.align() == 0 { Ok(()) } else { Err(Error::Data("relleno de Brotli que no es cero").into()) }
}

fn read_window_bits(r: &mut BitReader) -> Result<u32, Stop> {
    if r.take(1)? == 0 {
        return Ok(16);
    }
    match r.take(3)? {
        0 => match r.take(3)? {
            0 => Ok(17),
            // Reservado: es como empieza la variante de ventana grande, que la web no usa.
            1 => Err(Error::Header("tamaño de ventana de Brotli no admitido").into()),
            n => Ok(8 + n),
        },
        n => Ok(17 + n),
    }
}

/// Un número del 1 al 256: cuántos tipos de bloque o cuántos códigos hay.
fn read_count(r: &mut BitReader) -> Result<usize, Stop> {
    if r.take(1)? == 0 {
        return Ok(1);
    }
    let bits = r.take(3)?;
    Ok((1 << bits) + r.take(bits)? as usize + 1)
}

/// Deshace la transformación «mover al frente» de un mapa de contextos.
fn undo_move_to_front(map: &mut [u8]) {
    let mut order: [u8; 256] = std::array::from_fn(|i| i as u8);
    for slot in map {
        let index = usize::from(*slot);
        let value = order[index];
        order.copy_within(..index, 1);
        order[0] = value;
        *slot = value;
    }
}
