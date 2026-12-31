//! El envoltorio de gzip (RFC 1952): uno o varios miembros, cada uno con cabecera, DEFLATE, CRC-32 y longitud.

use crate::checksum::Crc32;
use crate::deflate::{self, Level};
use crate::inflate::Inflate;
use crate::output::Output;
use crate::stream::{Format, Status};
use crate::{Error, Result};

/// Descomprime un archivo gzip completo, con todos sus miembros. Falla si la salida pasa de `limit` bytes.
pub fn decompress(data: &[u8], limit: u64) -> Result<Vec<u8>> {
    crate::decompress(Format::Gzip, data, limit)
}

/// Comprime en un solo miembro, sin nombre ni fecha.
pub fn compress(data: &[u8], level: Level) -> Vec<u8> {
    let extra_flags = match level {
        Level::Best => 2,
        Level::Fast => 4,
        Level::Store | Level::Default => 0,
    };
    let mut out = vec![0x1f, 0x8b, 8, 0, 0, 0, 0, 0, extra_flags, 255];
    deflate::compress_into(data, level, &mut out);
    out.extend_from_slice(&crate::crc32(data).to_le_bytes());
    // La longitud se guarda módulo 2^32.
    out.extend_from_slice(&(data.len() as u32).to_le_bytes());
    out
}

const HEADER_CRC: u8 = 2;
const EXTRA: u8 = 4;
const NAME: u8 = 8;
const COMMENT: u8 = 16;
const RESERVED: u8 = 0xe0;

#[derive(Clone, Copy)]
enum State {
    /// Los diez bytes fijos.
    Header,
    ExtraLength,
    Extra(usize),
    /// Nombre o comentario: texto acabado en cero. Dice cuál de los dos.
    Text(u8),
    HeaderCrc,
    Body,
    Trailer,
    /// Un miembro completo: puede venir otro.
    Between,
    Done,
}

pub(crate) struct Gzip {
    state: State,
    /// Solo hay un miembro: lo que venga detrás es de otro.
    is_single: bool,
    flags: u8,
    header_sum: Crc32,
    inflate: Inflate,
    sum: Crc32,
    len: u32,
}

impl Gzip {
    pub fn new(is_single: bool) -> Gzip {
        Gzip {
            state: State::Header,
            is_single,
            flags: 0,
            header_sum: Crc32::new(),
            inflate: Inflate::new(),
            sum: Crc32::new(),
            len: 0,
        }
    }

    /// Verdadero si el archivo puede acabar aquí.
    pub fn between_members(&self) -> bool {
        matches!(self.state, State::Between | State::Done)
    }

    pub fn run(&mut self, input: &[u8], out: &mut Output) -> Result<(usize, Status)> {
        let mut used = 0;
        loop {
            let rest = &input[used..];
            // De la cabecera solo hacen falta las marcas; lo demás se salta, pero cuenta para su suma.
            let mut skip = |sum: &mut Crc32, n: usize| {
                sum.update(&rest[..n]);
                used += n;
            };
            match self.state {
                State::Header => {
                    let Some(header) = rest.first_chunk::<10>() else {
                        // Que no es gzip se sabe desde el primer byte.
                        if !b"\x1f\x8b\x08".starts_with(&rest[..rest.len().min(3)]) {
                            return Err(Error::Header("no es gzip"));
                        }
                        return Ok((used, Status::NeedsInput));
                    };
                    if header[..2] != [0x1f, 0x8b] {
                        return Err(Error::Header("no es gzip"));
                    }
                    if header[2] != 8 {
                        return Err(Error::Header("método de compresión de gzip desconocido"));
                    }
                    self.flags = header[3];
                    if self.flags & RESERVED != 0 {
                        return Err(Error::Header("marcas de gzip desconocidas"));
                    }
                    skip(&mut self.header_sum, 10);
                    self.state = self.after(0);
                }
                State::ExtraLength => {
                    let Some(&len) = rest.first_chunk::<2>() else { return Ok((used, Status::NeedsInput)) };
                    skip(&mut self.header_sum, 2);
                    self.state = State::Extra(usize::from(u16::from_le_bytes(len)));
                }
                State::Extra(0) => self.state = self.after(EXTRA),
                State::Extra(_) | State::Text(_) if rest.is_empty() => return Ok((used, Status::NeedsInput)),
                State::Extra(len) => {
                    let n = len.min(rest.len());
                    skip(&mut self.header_sum, n);
                    self.state = State::Extra(len - n);
                }
                State::Text(which) => match rest.iter().position(|&b| b == 0) {
                    Some(end) => {
                        skip(&mut self.header_sum, end + 1);
                        self.state = self.after(which);
                    }
                    None => skip(&mut self.header_sum, rest.len()),
                },
                State::HeaderCrc => {
                    let Some(&stored) = rest.first_chunk::<2>() else { return Ok((used, Status::NeedsInput)) };
                    let (stored, computed) = (u32::from(u16::from_le_bytes(stored)), self.header_sum.value() & 0xffff);
                    if stored != computed {
                        return Err(Error::Checksum { stored, computed });
                    }
                    used += 2;
                    self.state = State::Body;
                }
                State::Body => {
                    let before = out.pos;
                    let result = self.inflate.run(rest, out);
                    let fresh = &out.buf[before..out.pos];
                    self.sum.update(fresh);
                    self.len = self.len.wrapping_add(fresh.len() as u32);
                    let (n, status) = result?;
                    used += n;
                    if status != Status::Done {
                        return Ok((used, status));
                    }
                    self.state = State::Trailer;
                }
                State::Trailer => {
                    let Some(&trailer) = rest.first_chunk::<8>() else { return Ok((used, Status::NeedsInput)) };
                    let trailer = u64::from_le_bytes(trailer);
                    let (stored, computed) = (trailer as u32, self.sum.value());
                    if stored != computed {
                        return Err(Error::Checksum { stored, computed });
                    }
                    if (trailer >> 32) as u32 != self.len {
                        return Err(Error::Data("la longitud guardada por gzip no coincide"));
                    }
                    used += 8;
                    let state = if self.is_single { State::Done } else { State::Between };
                    *self = Gzip { state, ..Gzip::new(self.is_single) };
                    out.floor = out.pos;
                }
                State::Between => {
                    // Detrás puede haber relleno o basura, que se ignora como hacen gzip y los navegadores.
                    match rest {
                        [] | [0x1f] => return Ok((used, Status::NeedsInput)),
                        [0x1f, 0x8b, ..] => self.state = State::Header,
                        _ => self.state = State::Done,
                    }
                }
                State::Done => return Ok((used, Status::Done)),
            }
        }
    }

    /// El siguiente campo opcional de la cabecera después de `field`; van en el orden de sus bits, salvo la suma, que cierra.
    fn after(&self, field: u8) -> State {
        for next in [EXTRA, NAME, COMMENT] {
            if next > field && self.flags & next != 0 {
                return if next == EXTRA { State::ExtraLength } else { State::Text(next) };
            }
        }
        if self.flags & HEADER_CRC != 0 { State::HeaderCrc } else { State::Body }
    }
}
