//! Comprimir a medida que llegan los datos.

use crate::checksum::{Adler32, Crc32};
use crate::deflate::{self, Level};
use crate::inflate::WINDOW;
use crate::stream::Format;

/// Cuánto se junta antes de comprimir un tramo.
const PIECE: usize = 128 * 1024;

/// Compresor al que se le dan los datos según llegan.
///
/// Guarda como mucho la ventana de DEFLATE y 128 KB de datos por comprimir, por largo que sea el flujo.
///
/// ```
/// use faro_compress::{Encoder, Format, deflate::Level, gzip};
///
/// let mut encoder = Encoder::new(Format::Gzip, Level::Default).expect("gzip se sabe comprimir");
/// let mut packed = Vec::new();
/// for piece in ["una respuesta ", "que sale ", "a pedazos"] {
///     encoder.push(piece.as_bytes(), &mut packed);
/// }
/// encoder.finish(&mut packed);
/// assert_eq!(gzip::decompress(&packed, 100)?, b"una respuesta que sale a pedazos");
/// # Ok::<(), faro_compress::Error>(())
/// ```
pub struct Encoder {
    format: Format,
    level: Level,
    /// Lo último que ya se ha comprimido, que todavía se puede repetir, y detrás lo que falta.
    data: Vec<u8>,
    done: usize,
    /// Los bits que aún no completan un octeto.
    tail: (u64, u32),
    crc: Crc32,
    adler: Adler32,
    total: u32,
    has_started: bool,
}

impl Encoder {
    /// Un compresor sin datos. `None` si el formato no es DEFLATE, zlib o gzip, que son los que se saben comprimir.
    pub fn new(format: Format, level: Level) -> Option<Encoder> {
        let is_known = matches!(format, Format::Deflate | Format::Zlib | Format::Gzip);
        is_known.then(|| Encoder {
            format,
            level,
            data: Vec::new(),
            done: 0,
            tail: (0, 0),
            crc: Crc32::new(),
            adler: Adler32::new(),
            total: 0,
            has_started: false,
        })
    }

    /// Añade datos, y a `out`, lo que ya se pueda dar por comprimido. La cabecera sale con los primeros.
    pub fn push(&mut self, mut input: &[u8], out: &mut Vec<u8>) {
        self.start(out);
        match self.format {
            Format::Gzip => self.crc.update(input),
            Format::Zlib => self.adler.update(input),
            _ => {}
        }
        // La longitud se guarda módulo 2^32.
        self.total = self.total.wrapping_add(input.len() as u32);
        while !input.is_empty() {
            let (piece, rest) = input.split_at(input.len().min(PIECE - (self.data.len() - self.done)));
            self.data.extend_from_slice(piece);
            input = rest;
            if self.data.len() - self.done == PIECE {
                deflate::compress_piece(&self.data, self.done, self.level, false, &mut self.tail, out);
                self.data.drain(..self.data.len() - WINDOW);
                self.done = self.data.len();
            }
        }
    }

    /// Comprime lo que quede y cierra el flujo.
    pub fn finish(mut self, out: &mut Vec<u8>) {
        self.start(out);
        deflate::compress_piece(&self.data, self.done, self.level, true, &mut self.tail, out);
        match self.format {
            Format::Gzip => {
                out.extend_from_slice(&self.crc.value().to_le_bytes());
                out.extend_from_slice(&self.total.to_le_bytes());
            }
            Format::Zlib => out.extend_from_slice(&self.adler.value().to_be_bytes()),
            _ => {}
        }
    }

    fn start(&mut self, out: &mut Vec<u8>) {
        if std::mem::replace(&mut self.has_started, true) {
            return;
        }
        match self.format {
            // El último es el sistema: 19 es el de Apple, que es lo que pone Chromium en un Mac.
            Format::Gzip => out.extend_from_slice(&[0x1f, 0x8b, 8, 0, 0, 0, 0, 0, 0, 19]),
            Format::Zlib => out.extend_from_slice(&[0x78, 0x9c]),
            _ => {}
        }
    }
}
