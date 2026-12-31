//! DEFLATE (RFC 1951), el formato que hay dentro de zlib, gzip, PNG y WOFF.
//!
//! ```
//! use faro_compress::{deflate, inflate};
//!
//! let packed = deflate::compress(b"tres tristes tigres, tres tristes tigres", deflate::Level::Default);
//! assert_eq!(inflate::decompress(&packed, 1000).unwrap(), b"tres tristes tigres, tres tristes tigres");
//! ```

use std::sync::OnceLock;

use crate::bits::{BitReader, Leftover, Stop};
use crate::output::{Output, SLACK, copy_fast};
use crate::prefix::{self, Fill, INVALID, SUBTABLE};
use crate::stream::{Format, Status};
use crate::{Error, Result};

/// Descomprime un flujo DEFLATE sin envoltorio. Falla si la salida pasa de `limit` bytes.
pub fn decompress(data: &[u8], limit: u64) -> Result<Vec<u8>> {
    crate::decompress(Format::Deflate, data, limit)
}

/// Hasta dónde llegan las copias hacia atrás.
pub(crate) const WINDOW: usize = 32 * 1024;

/// La copia más larga.
const MAX_MATCH: usize = 258;

// Entrada de las tablas, además de lo que fija `prefix`: en los bits 8 a 11, la longitud del código sin contar los bits extra; en los 16
// altos, el literal, la longitud base o la distancia base.
const LITERAL: u32 = 1 << 13;
const END_OF_BLOCK: u32 = 1 << 12;

const LITERAL_ROOT: u32 = 11;
const DISTANCE_ROOT: u32 = 8;
// Tamaños que bastan para el peor código posible con esas raíces (2342 y 402), redondeados a una potencia de dos: con el índice
// enmascarado, el compilador sabe que nunca se sale.
const LITERAL_SIZE: usize = 4096;
const DISTANCE_SIZE: usize = 512;

pub(crate) const LENGTH_BASE: [u16; 29] =
    [3, 4, 5, 6, 7, 8, 9, 10, 11, 13, 15, 17, 19, 23, 27, 31, 35, 43, 51, 59, 67, 83, 99, 115, 131, 163, 195, 227, 258];
pub(crate) const LENGTH_EXTRA: [u8; 29] =
    [0, 0, 0, 0, 0, 0, 0, 0, 1, 1, 1, 1, 2, 2, 2, 2, 3, 3, 3, 3, 4, 4, 4, 4, 5, 5, 5, 5, 0];
pub(crate) const DISTANCE_BASE: [u16; 30] = [
    1, 2, 3, 4, 5, 7, 9, 13, 17, 25, 33, 49, 65, 97, 129, 193, 257, 385, 513, 769, 1025, 1537, 2049, 3073, 4097, 6145,
    8193, 12289, 16385, 24577,
];
pub(crate) const DISTANCE_EXTRA: [u8; 30] =
    [0, 0, 0, 0, 1, 1, 2, 2, 3, 3, 4, 4, 5, 5, 6, 6, 7, 7, 8, 8, 9, 9, 10, 10, 11, 11, 12, 12, 13, 13];
/// En qué orden van las longitudes del código que describe a los otros dos.
pub(crate) const CODE_LENGTH_ORDER: [usize; 19] = [16, 17, 18, 0, 8, 7, 9, 6, 10, 5, 11, 4, 12, 3, 13, 2, 14, 1, 15];

/// Las tablas de los dos códigos de un bloque.
struct Codes {
    literal: Vec<u32>,
    distance: Vec<u32>,
}

impl Codes {
    fn new(literal: &[u8], distance: &[u8]) -> Result<Codes> {
        let mut codes =
            Codes { literal: Vec::with_capacity(LITERAL_SIZE), distance: Vec::with_capacity(DISTANCE_SIZE) };
        codes.set(literal, distance)?;
        Ok(codes)
    }

    fn set(&mut self, literal: &[u8], distance: &[u8]) -> Result<()> {
        self.literal.clear();
        let fill = prefix::build(&mut self.literal, literal, LITERAL_ROOT, |symbol, len| {
            let extra = |base: u16, bits: u8| u32::from(base) << 16 | len << 8 | u32::from(bits);
            match symbol {
                0..256 => (symbol as u32) << 16 | LITERAL | len << 8,
                256 => END_OF_BLOCK | len << 8,
                257..286 => extra(LENGTH_BASE[symbol - 257], LENGTH_EXTRA[symbol - 257]),
                _ => INVALID,
            }
        });
        check_fill(fill, "código de literales y longitudes")?;
        self.literal.resize(LITERAL_SIZE, INVALID);

        self.distance.clear();
        let fill = prefix::build(&mut self.distance, distance, DISTANCE_ROOT, |symbol, len| match symbol {
            0..30 => u32::from(DISTANCE_BASE[symbol]) << 16 | len << 8 | u32::from(DISTANCE_EXTRA[symbol]),
            _ => INVALID,
        });
        check_fill(fill, "código de distancias")?;
        self.distance.resize(DISTANCE_SIZE, INVALID);
        Ok(())
    }

    /// Los códigos que fija la norma para los bloques que no traen los suyos.
    fn fixed() -> &'static Codes {
        static FIXED: OnceLock<Codes> = OnceLock::new();
        FIXED.get_or_init(|| {
            Codes::new(&fixed_literal_lengths(), &[5; 32]).expect("los códigos fijos de la norma están completos")
        })
    }
}

/// Longitudes del código fijo de literales.
pub(crate) fn fixed_literal_lengths() -> [u8; 288] {
    std::array::from_fn(|i| match i {
        0..144 => 8,
        144..256 => 9,
        256..280 => 7,
        _ => 8,
    })
}

/// La norma exige códigos completos, pero zlib acepta el de un solo símbolo y el vacío, y hay compresores que los producen.
fn check_fill(fill: Fill, what: &'static str) -> Result<()> {
    match fill {
        Fill::Complete | Fill::Incomplete(0 | 1) => Ok(()),
        Fill::Incomplete(_) | Fill::Over => Err(Error::Data(what)),
    }
}

#[derive(Clone, Copy)]
enum State {
    /// Al principio de un bloque.
    Header,
    /// Faltan estos bytes de un bloque sin comprimir.
    Stored(usize),
    /// Dentro de un bloque comprimido.
    Codes,
    /// Copia a medias porque se llenó la salida.
    Copy {
        distance: usize,
        len: usize,
    },
    Done,
}

/// Descompresor que se puede parar y seguir en cualquier punto.
pub(crate) struct Inflate {
    left: Leftover,
    state: State,
    last_block: bool,
    dynamic: Option<Box<Codes>>,
    uses_fixed: bool,
}

impl Inflate {
    pub fn new() -> Inflate {
        Inflate { left: Leftover::default(), state: State::Header, last_block: false, dynamic: None, uses_fixed: false }
    }

    /// Avanza todo lo posible. Devuelve cuántos bytes de la entrada ha gastado: los demás hay que volver a dárselos.
    pub fn run(&mut self, input: &[u8], out: &mut Output) -> Result<(usize, Status)> {
        let mut reader = BitReader::new(input, self.left);
        let result = self.advance(&mut reader, out);
        let (used, left) = reader.finish();
        self.left = left;
        match result {
            Ok(status) => Ok((used, status)),
            Err(Stop::Input) => Ok((used, Status::NeedsInput)),
            Err(Stop::Error(e)) => Err(e),
        }
    }

    /// Cada paso trabaja con una copia del lector y solo la confirma si llega al final: si faltan datos, no ha pasado nada.
    fn advance(&mut self, reader: &mut BitReader, out: &mut Output) -> Result<Status, Stop> {
        loop {
            match self.state {
                State::Header => {
                    let mut r = *reader;
                    self.state = self.block_header(&mut r)?;
                    *reader = r;
                }
                State::Stored(0) => self.end_block(),
                State::Stored(len) => {
                    let data = reader.bytes();
                    let n = out.write(&data[..len.min(data.len())]);
                    reader.advance(n);
                    self.state = State::Stored(len - n);
                    if n < len {
                        return if out.room() == 0 { Ok(Status::NeedsOutput) } else { Err(Stop::Input) };
                    }
                }
                State::Copy { distance, len } => {
                    let n = out.copy(distance, len);
                    if n < len {
                        self.state = State::Copy { distance, len: len - n };
                        return Ok(Status::NeedsOutput);
                    }
                    self.state = State::Codes;
                }
                State::Codes => {
                    let codes = match &self.dynamic {
                        Some(codes) if !self.uses_fixed => codes,
                        _ => Codes::fixed(),
                    };
                    match decode_block(codes, reader, out)? {
                        BlockStop::End => self.end_block(),
                        BlockStop::Copy { distance, len } => self.state = State::Copy { distance, len },
                        BlockStop::Full => return Ok(Status::NeedsOutput),
                    }
                }
                State::Done => return Ok(Status::Done),
            }
        }
    }

    fn end_block(&mut self) {
        self.state = if self.last_block { State::Done } else { State::Header };
    }

    fn block_header(&mut self, r: &mut BitReader) -> Result<State, Stop> {
        let last = r.take(1)? == 1;
        let state = match r.take(2)? {
            0 => {
                r.align();
                let (len, check) = (r.take(16)?, r.take(16)?);
                if len != check ^ 0xffff {
                    return Err(Error::Data("longitud de un bloque sin comprimir").into());
                }
                State::Stored(len as usize)
            }
            1 => {
                self.uses_fixed = true;
                State::Codes
            }
            2 => {
                self.read_dynamic_codes(r)?;
                self.uses_fixed = false;
                State::Codes
            }
            _ => return Err(Error::Data("tipo de bloque").into()),
        };
        self.last_block = last;
        Ok(state)
    }

    fn read_dynamic_codes(&mut self, r: &mut BitReader) -> Result<(), Stop> {
        let literals = r.take(5)? as usize + 257;
        let distances = r.take(5)? as usize + 1;
        let described = r.take(4)? as usize + 4;
        if literals > 286 || distances > 30 {
            return Err(Error::Data("demasiados códigos de longitud o de distancia").into());
        }
        let mut lengths = [0u8; 19];
        for &symbol in &CODE_LENGTH_ORDER[..described] {
            lengths[symbol] = r.take(3)? as u8;
        }
        const ROOT: u32 = 7;
        let mut table = Vec::with_capacity(1 << ROOT);
        match prefix::build(&mut table, &lengths, ROOT, |symbol, _| (symbol as u32) << 16) {
            Fill::Complete | Fill::Incomplete(0) => {}
            _ => return Err(Error::Data("código de las longitudes").into()),
        }

        let mut lengths = [0u8; 286 + 30];
        let total = literals + distances;
        let mut i = 0;
        while i < total {
            r.refill();
            let e = table[(r.bits & ((1 << ROOT) - 1)) as usize];
            // Con menos de siete bits cargados la entrada puede ser falsa: solo vale si los bits que gasta están.
            if e & INVALID != 0 {
                r.need(ROOT)?;
                return Err(Error::Data("código de las longitudes").into());
            }
            r.need(e & 255)?;
            r.skip(e & 255);
            let (value, repeat) = match e >> 16 {
                16 if i == 0 => return Err(Error::Data("repite una longitud que no existe").into()),
                16 => (lengths[i - 1], 3 + r.take(2)? as usize),
                17 => (0, 3 + r.take(3)? as usize),
                18 => (0, 11 + r.take(7)? as usize),
                len => (len as u8, 1),
            };
            let Some(run) = lengths[..total].get_mut(i..i + repeat) else {
                return Err(Error::Data("sobran longitudes de código").into());
            };
            run.fill(value);
            i += repeat;
        }
        if lengths[256] == 0 {
            return Err(Error::Data("falta el código de fin de bloque").into());
        }
        let (literal, distance) = lengths[..total].split_at(literals);
        match &mut self.dynamic {
            Some(codes) => codes.set(literal, distance)?,
            none => *none = Some(Box::new(Codes::new(literal, distance)?)),
        }
        Ok(())
    }
}

enum BlockStop {
    End,
    Copy { distance: usize, len: usize },
    Full,
}

/// Busca un código, con su segunda tabla si es largo.
#[inline(always)]
fn lookup<const SIZE: usize>(table: &[u32; SIZE], root: u32, bits: u64) -> u32 {
    let e = table[(bits & ((1 << root) - 1)) as usize & (SIZE - 1)];
    if e & SUBTABLE == 0 {
        return e;
    }
    let index = (e >> 16) as usize + ((bits >> root) & ((1 << (e & 15)) - 1)) as usize;
    table[index & (SIZE - 1)]
}

/// Valor base más los bits extra, que van detrás del código.
#[inline(always)]
fn with_extra(e: u32, bits: u64) -> usize {
    (e >> 16) as usize + ((bits & ((1 << (e & 63)) - 1)) >> ((e >> 8) & 15)) as usize
}

/// Decodifica símbolos hasta que acaba el bloque, se llena la salida o faltan datos.
fn decode_block(codes: &Codes, reader: &mut BitReader, out: &mut Output) -> Result<BlockStop, Stop> {
    let literal: &[u32; LITERAL_SIZE] = codes.literal.as_slice().try_into().expect("tamaño fijado al construirla");
    let distance: &[u32; DISTANCE_SIZE] = codes.distance.as_slice().try_into().expect("tamaño fijado al construirla");
    decode_fast(literal, distance, reader, out);

    // Con cuidado: cerca de los bordes, cada símbolo comprueba si hay datos y sitio.
    loop {
        let mut r = *reader;
        r.refill();
        let e = lookup(literal, LITERAL_ROOT, r.bits);
        take_entry(&mut r, e, "código de literal o longitud")?;
        if e & LITERAL != 0 {
            if out.room() == 0 {
                return Ok(BlockStop::Full);
            }
            out.buf[out.pos] = (e >> 16) as u8;
            out.pos += 1;
            *reader = r;
            continue;
        }
        if e & END_OF_BLOCK != 0 {
            *reader = r;
            return Ok(BlockStop::End);
        }
        let mut before = *reader;
        before.refill();
        let len = with_extra(e, before.bits);
        r.refill();
        let bits = r.bits;
        let e = lookup(distance, DISTANCE_ROOT, bits);
        take_entry(&mut r, e, "código de distancia")?;
        let distance = with_extra(e, bits);
        if distance > out.history() {
            return Err(Error::Data("distancia mayor que lo ya escrito").into());
        }
        *reader = r;
        return Ok(BlockStop::Copy { distance, len });
    }
}

/// Gasta los bits de una entrada si están todos. Una entrada no válida solo es un error si no falta ningún bit por llegar.
#[inline(always)]
fn take_entry(r: &mut BitReader, e: u32, what: &'static str) -> Result<(), Stop> {
    if e & INVALID != 0 {
        r.need(prefix::MAX_BITS as u32)?;
        return Err(Error::Data(what).into());
    }
    r.need(e & 63)?;
    r.skip(e & 63);
    Ok(())
}

/// El bucle que hace casi todo el trabajo. Solo sigue mientras sobran datos y sitio, y por eso no comprueba ninguna de las dos cosas en
/// cada símbolo. Si algo es raro, lo deja sin gastar para que [`decode_block`] dé el error preciso.
fn decode_fast(
    literal: &[u32; LITERAL_SIZE],
    distance: &[u32; DISTANCE_SIZE],
    reader: &mut BitReader,
    out: &mut Output,
) {
    // Una vuelta escribe como mucho dos literales y una copia.
    let Some(end) = out.buf.len().checked_sub(MAX_MATCH + SLACK + 4) else { return };
    let (mut r, mut pos, floor) = (*reader, out.pos, out.floor);
    let buf = out.buf.as_mut_slice();
    while pos < end && r.is_ample() {
        r.refill();
        let mut e = lookup(literal, LITERAL_ROOT, r.bits);
        if e & LITERAL != 0 {
            r.skip(e & 63);
            buf[pos] = (e >> 16) as u8;
            pos += 1;
            e = lookup(literal, LITERAL_ROOT, r.bits);
            if e & LITERAL != 0 {
                r.skip(e & 63);
                buf[pos] = (e >> 16) as u8;
                pos += 1;
                e = lookup(literal, LITERAL_ROOT, r.bits);
                if e & LITERAL != 0 {
                    // Tres códigos de 15 bits caben en los 56 cargados; un cuarto, no.
                    r.skip(e & 63);
                    buf[pos] = (e >> 16) as u8;
                    pos += 1;
                    continue;
                }
            }
        }
        // Los bits que quedan son al menos 26: sirven para reconocer el código, pero una copia puede gastar 48.
        if e & (INVALID | END_OF_BLOCK) != 0 || !r.is_ample() {
            break;
        }
        r.refill();
        let len = with_extra(e, r.bits);
        let bits = r.bits >> (e & 63);
        let d = lookup(distance, DISTANCE_ROOT, bits);
        let back = with_extra(d, bits);
        if d & INVALID != 0 || back > pos - floor {
            break;
        }
        r.skip((e & 63) + (d & 63));
        copy_fast(buf, pos, back, len);
        pos += len;
    }
    *reader = r;
    out.pos = pos;
}
