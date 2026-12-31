//! Lo que comparten todos los formatos: descomprimir de una vez o a medida que llegan los datos.

use crate::brotli::Brotli;
use crate::gzip::Gzip;
use crate::inflate::{self, Inflate};
use crate::output::Output;
use crate::zlib::Zlib;
use crate::{Error, Result};

/// En qué formato vienen los datos.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Format {
    /// DEFLATE sin envoltorio.
    Deflate,
    /// DEFLATE con la cabecera y la suma de zlib.
    Zlib,
    /// Uno o varios miembros de gzip.
    Gzip,
    /// Brotli.
    Brotli,
    /// Lo que HTTP llama `deflate`: debería ser zlib, pero hay servidores que mandan DEFLATE sin envoltorio. Se acepta cualquiera de los
    /// dos, como en los navegadores.
    HttpDeflate,
}

impl Format {
    /// El que corresponde a un valor de la cabecera `Content-Encoding`, sin distinguir mayúsculas. `None` si no se admite (`zstd`) o si no
    /// es una compresión (`identity`).
    pub fn from_content_encoding(name: &str) -> Option<Format> {
        let is = |other: &str| name.trim().eq_ignore_ascii_case(other);
        if is("gzip") || is("x-gzip") {
            Some(Format::Gzip)
        } else if is("deflate") {
            Some(Format::HttpDeflate)
        } else if is("br") {
            Some(Format::Brotli)
        } else {
            None
        }
    }
}

/// Por qué se ha parado un descompresor.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Status {
    NeedsInput,
    NeedsOutput,
    Done,
}

/// El descompresor de cada formato. Todos leen de una porción de la entrada, escriben en un [`Output`] y se pueden parar en cualquier byte.
enum Engine {
    Deflate(Box<Inflate>),
    Zlib(Box<Zlib>),
    Gzip(Box<Gzip>),
    Brotli(Box<Brotli>),
}

impl Engine {
    fn new(format: Format, is_single: bool) -> Engine {
        match format {
            Format::Deflate => Engine::Deflate(Box::new(Inflate::new())),
            Format::Zlib => Engine::Zlib(Box::new(Zlib::new(false))),
            Format::HttpDeflate => Engine::Zlib(Box::new(Zlib::new(true))),
            Format::Gzip => Engine::Gzip(Box::new(Gzip::new(is_single))),
            Format::Brotli => Engine::Brotli(Box::new(Brotli::new())),
        }
    }

    fn run(&mut self, input: &[u8], out: &mut Output) -> Result<(usize, Status)> {
        match self {
            Engine::Deflate(e) => e.run(input, out),
            Engine::Zlib(e) => e.run(input, out),
            Engine::Gzip(e) => e.run(input, out),
            Engine::Brotli(e) => e.run(input, out),
        }
    }

    /// Verdadero si los datos pueden acabarse aquí aunque el descompresor pida más: entre dos miembros de gzip.
    fn may_end(&self) -> bool {
        matches!(self, Engine::Gzip(e) if e.between_members())
    }

    /// Cuánta historia hay que conservar.
    fn window(&self) -> usize {
        match self {
            Engine::Brotli(e) => e.window(),
            _ => inflate::WINDOW,
        }
    }
}

/// Descomprime unos datos completos. Falla si la salida pasa de `limit` bytes, y no reserva mucho más de lo que va escribiendo: un
/// archivo diminuto que se infla sin fin no agota la memoria.
///
/// Lo que haya detrás del final del flujo no se mira.
///
/// ```
/// use faro_compress::{Error, Format, decompress};
///
/// let bomb = faro_compress::gzip::compress(&[0; 1_000_000], Default::default());
/// assert_eq!(decompress(Format::Gzip, &bomb, 50_000), Err(Error::TooLarge { limit: 50_000 }));
/// ```
pub fn decompress(format: Format, data: &[u8], limit: u64) -> Result<Vec<u8>> {
    let limit_bytes = usize::try_from(limit).unwrap_or(usize::MAX);
    let mut engine = Engine::new(format, false);
    let guess = data.len().saturating_mul(4).max(1024);
    let mut out = Output { buf: vec![0; guess.min(limit_bytes)], ..Output::default() };
    let mut input = data;
    loop {
        let (used, status) = engine.run(input, &mut out)?;
        input = &input[used..];
        match status {
            Status::NeedsInput if !engine.may_end() => return Err(Error::Truncated),
            Status::Done | Status::NeedsInput => {
                out.buf.truncate(out.pos);
                out.buf.shrink_to_fit();
                return Ok(out.buf);
            }
            Status::NeedsOutput if out.buf.len() == limit_bytes => return Err(Error::TooLarge { limit }),
            Status::NeedsOutput => {
                let len = out.buf.len().saturating_mul(2).max(1024).min(limit_bytes);
                out.buf.resize(len, 0);
            }
        }
    }
}

/// Descompresor al que se le dan los datos según llegan.
///
/// ```
/// use faro_compress::{Decoder, Format, gzip};
///
/// let packed = gzip::compress(b"una respuesta que llega a pedazos", Default::default());
/// let mut decoder = Decoder::new(Format::Gzip, 1 << 20);
/// let mut text = Vec::new();
/// for piece in packed.chunks(5) {
///     decoder.push(piece, &mut text)?; // `text` ya se puede usar hasta donde llegue
/// }
/// decoder.finish()?;
/// assert_eq!(text, b"una respuesta que llega a pedazos");
/// # Ok::<(), faro_compress::Error>(())
/// ```
pub struct Decoder {
    engine: Engine,
    is_single: bool,
    out: Output,
    /// Lo que no se pudo usar aún porque un paso de la descompresión necesita más datos. Son unos cientos de bytes como mucho.
    pending: Vec<u8>,
    limit: u64,
    produced: u64,
    /// Hasta cuántos bytes puede dar antes de pararse.
    pause_at: u64,
    is_paused: bool,
    done: bool,
    failure: Option<Error>,
}

/// Lo más que se entrega de una vez con [`Decoder::push_with`].
const MAX_PIECE: usize = 64 * 1024;

impl Decoder {
    /// Un descompresor que fallará si la salida, en total, pasa de `limit` bytes.
    pub fn new(format: Format, limit: u64) -> Decoder {
        Decoder {
            engine: Engine::new(format, false),
            is_single: false,
            out: Output::default(),
            pending: Vec::new(),
            limit,
            produced: 0,
            pause_at: u64::MAX,
            is_paused: false,
            done: false,
            failure: None,
        }
    }

    /// Uno que espera un solo flujo y nada detrás: si llega algo más, falla con [`Error::Trailing`]. Es lo que pide `DecompressionStream`.
    pub fn single(format: Format, limit: u64) -> Decoder {
        Decoder { engine: Engine::new(format, true), is_single: true, ..Decoder::new(format, limit) }
    }

    /// Descomprime otro trozo y añade a `out` todo lo que salga de él. Si hay un error, `out` tiene lo que se pudo descomprimir antes, y las
    /// llamadas siguientes devuelven el mismo error. Lo que llega después del final se ignora.
    ///
    /// Unos pocos bytes de entrada pueden dar megabytes: `out` crece hasta el límite del descompresor, sin más freno. Con datos de los que no
    /// hay que fiarse y un límite grande, es mejor [`push_with`](Self::push_with).
    pub fn push(&mut self, input: &[u8], out: &mut Vec<u8>) -> Result<()> {
        self.push_with(input, &mut |piece| {
            out.extend_from_slice(piece);
            true
        })
    }

    /// Como [`push`](Self::push), pero entrega lo que va saliendo en trozos de 64 KB como mucho y no lo junta en ningún sitio: por mucho que
    /// se infle, lo único que ocupa memoria es la ventana del formato.
    ///
    /// `sink` devuelve falso si no quiere más. El descompresor se da entonces por terminado e ignora todo lo que le llegue después.
    ///
    /// ```
    /// use faro_compress::{Decoder, Format, gzip};
    ///
    /// let bomb = gzip::compress(&[0; 1_000_000], Default::default());
    /// let mut decoder = Decoder::new(Format::Gzip, u64::MAX);
    /// let mut seen = 0;
    /// decoder.push_with(&bomb, &mut |piece| {
    ///     seen += piece.len();
    ///     seen < 100_000
    /// })?;
    /// assert!(seen < 100_000 + 65_536 && decoder.is_done());
    /// # Ok::<(), faro_compress::Error>(())
    /// ```
    pub fn push_with(&mut self, input: &[u8], sink: &mut dyn FnMut(&[u8]) -> bool) -> Result<()> {
        if let Some(e) = self.failure {
            return Err(e);
        }
        if self.done {
            self.failure = (self.is_single && !input.is_empty()).then_some(Error::Trailing);
            return self.failure.map_or(Ok(()), Err);
        }
        let mut result = if self.pending.is_empty() {
            self.advance(input, sink).map(|used| self.pending.extend_from_slice(&input[used..]))
        } else {
            let mut joined = std::mem::take(&mut self.pending);
            joined.extend_from_slice(input);
            self.advance(&joined, sink).map(|used| {
                joined.drain(..used);
                self.pending = joined;
            })
        };
        if self.is_single && self.done && !self.pending.is_empty() {
            result = result.and(Err(Error::Trailing));
        }
        if self.done {
            // Ya no hacen falta: una respuesta terminada puede seguir viva mucho tiempo.
            (self.pending, self.out) = (Vec::new(), Output::default());
        }
        self.failure = result.err();
        result
    }

    /// Como [`push`](Self::push), pero se para en cuanto ha añadido `most` bytes, o unos pocos más, y entonces devuelve verdadero: hay que volver a
    /// llamarlo, sin datos nuevos, para que siga. Así quien recibe marca el paso, y una bomba no pasa de ser una espera.
    ///
    /// ```
    /// use faro_compress::{Decoder, Format, gzip};
    ///
    /// let bomb = gzip::compress(&[0; 1_000_000], Default::default());
    /// let (mut decoder, mut out) = (Decoder::new(Format::Gzip, u64::MAX), Vec::new());
    /// assert!(decoder.push_some(&bomb, &mut out, 1000)?);
    /// assert!(out.len() < 100_000);
    /// while decoder.push_some(&[], &mut out, 1000)? {}
    /// decoder.finish()?;
    /// assert_eq!(out.len(), 1_000_000);
    /// # Ok::<(), faro_compress::Error>(())
    /// ```
    pub fn push_some(&mut self, input: &[u8], out: &mut Vec<u8>, most: usize) -> Result<bool> {
        self.pause_at = self.produced.saturating_add(most as u64);
        self.is_paused = false;
        let result = self.push(input, out);
        self.pause_at = u64::MAX;
        result.map(|()| self.is_paused)
    }

    fn advance(&mut self, input: &[u8], sink: &mut dyn FnMut(&[u8]) -> bool) -> Result<usize> {
        let mut used = 0;
        loop {
            let before = self.out.pos;
            let result = self.engine.run(&input[used..], &mut self.out);
            let fresh = &self.out.buf[before..self.out.pos];
            let allowed = (self.limit - self.produced).min(fresh.len() as u64) as usize;
            for piece in fresh[..allowed].chunks(MAX_PIECE) {
                self.produced += piece.len() as u64;
                if !sink(piece) {
                    self.done = true;
                    return Ok(input.len());
                }
            }
            if allowed < fresh.len() {
                return Err(Error::TooLarge { limit: self.limit });
            }
            let (n, status) = result?;
            used += n;
            if status == Status::NeedsOutput && self.produced >= self.pause_at {
                self.make_room();
                self.is_paused = true;
                return Ok(used);
            }
            match status {
                Status::NeedsInput => return Ok(used),
                Status::Done => {
                    self.done = true;
                    return Ok(used);
                }
                Status::NeedsOutput => self.make_room(),
            }
        }
    }

    /// Crece hasta vez y media la ventana y, desde ahí, desliza la historia. Así una respuesta corta no reserva la ventana entera, que en
    /// Brotli puede ser de 16 MB.
    fn make_room(&mut self) {
        let window = self.engine.window();
        let full = window + (window / 2).max(16 * 1024);
        if self.out.buf.len() < full {
            let len = (self.out.buf.len() * 2).clamp(16 * 1024, full);
            self.out.buf.resize(len, 0);
        } else {
            self.out.slide(window);
        }
    }

    /// Verdadero cuando el flujo ha llegado a su final y es correcto, o si quien recibía ya no quiso más. En gzip solo lo sabe [`finish`](Self::finish), porque siempre puede
    /// venir otro miembro detrás.
    pub fn is_done(&self) -> bool {
        self.done
    }

    /// Declara que no hay más datos. Devuelve el error que hubiera, o [`Error::Truncated`] si el flujo no había terminado. Los navegadores
    /// enseñan igualmente lo que llegó.
    pub fn finish(&self) -> Result<()> {
        match self.failure {
            Some(e) => Err(e),
            None if self.done || self.engine.may_end() => Ok(()),
            None => Err(Error::Truncated),
        }
    }

    /// Bytes que han salido hasta ahora.
    pub fn produced(&self) -> u64 {
        self.produced
    }
}
