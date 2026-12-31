//! El envoltorio de zlib (RFC 1950): dos bytes de cabecera, DEFLATE y un Adler-32.

use crate::checksum::Adler32;
use crate::deflate::{self, Level};
use crate::inflate::Inflate;
use crate::output::Output;
use crate::stream::{Format, Status};
use crate::{Error, Result};

/// Descomprime un flujo zlib completo. Falla si la salida pasa de `limit` bytes.
pub fn decompress(data: &[u8], limit: u64) -> Result<Vec<u8>> {
    crate::decompress(Format::Zlib, data, limit)
}

/// Comprime con el envoltorio de zlib.
///
/// ```
/// use faro_compress::zlib;
///
/// let packed = zlib::compress(b"hola hola hola", Default::default());
/// assert_eq!(zlib::decompress(&packed, 100).unwrap(), b"hola hola hola");
/// ```
pub fn compress(data: &[u8], level: Level) -> Vec<u8> {
    // Ventana de 32 KiB y el nivel, que es informativo; los cinco últimos bits hacen que la cabecera sea múltiplo de 31.
    let mut out = match level {
        Level::Store | Level::Fast => vec![0x78, 0x01],
        Level::Default => vec![0x78, 0x9c],
        Level::Best => vec![0x78, 0xda],
    };
    deflate::compress_into(data, level, &mut out);
    let mut sum = Adler32::new();
    sum.update(data);
    out.extend_from_slice(&sum.value().to_be_bytes());
    out
}

enum State {
    Header,
    Body,
    Trailer,
    Done,
}

pub(crate) struct Zlib {
    state: State,
    /// Acepta DEFLATE sin envoltorio si la cabecera no es de zlib.
    sniff: bool,
    /// Se está leyendo sin envoltorio.
    raw: bool,
    inflate: Inflate,
    sum: Adler32,
}

impl Zlib {
    pub fn new(sniff: bool) -> Zlib {
        Zlib { state: State::Header, sniff, raw: false, inflate: Inflate::new(), sum: Adler32::new() }
    }

    pub fn run(&mut self, input: &[u8], out: &mut Output) -> Result<(usize, Status)> {
        let mut used = 0;
        loop {
            let rest = &input[used..];
            match self.state {
                State::Header => {
                    let Some(&[method, flags]) = rest.first_chunk::<2>() else { return Ok((used, Status::NeedsInput)) };
                    match check_header(method, flags) {
                        Ok(()) => used += 2,
                        // Un bloque DEFLATE no puede pasar por cabecera de zlib sin tener basura en el relleno, así que no hay ambigüedad.
                        Err(_) if self.sniff => self.raw = true,
                        Err(e) => return Err(e),
                    }
                    self.state = State::Body;
                }
                State::Body => {
                    let before = out.pos;
                    let result = self.inflate.run(rest, out);
                    self.sum.update(&out.buf[before..out.pos]);
                    let (n, status) = result?;
                    used += n;
                    if status != Status::Done {
                        return Ok((used, status));
                    }
                    self.state = if self.raw { State::Done } else { State::Trailer };
                }
                State::Trailer => {
                    let Some(&stored) = rest.first_chunk::<4>() else { return Ok((used, Status::NeedsInput)) };
                    let (stored, computed) = (u32::from_be_bytes(stored), self.sum.value());
                    if stored != computed {
                        return Err(Error::Checksum { stored, computed });
                    }
                    used += 4;
                    self.state = State::Done;
                }
                State::Done => return Ok((used, Status::Done)),
            }
        }
    }
}

fn check_header(method: u8, flags: u8) -> Result<()> {
    if !u16::from_be_bytes([method, flags]).is_multiple_of(31) {
        Err(Error::Header("no es zlib"))
    } else if method & 15 != 8 || method >> 4 > 7 {
        Err(Error::Header("método de compresión de zlib desconocido"))
    } else if flags & 0x20 != 0 {
        Err(Error::Header("pide un diccionario acordado de antemano"))
    } else {
        Ok(())
    }
}
