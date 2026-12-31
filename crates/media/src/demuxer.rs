//! Lo que tienen en común los contenedores: guardar lo que llega hasta que se pueda usar.

use std::collections::VecDeque;

use crate::{Error, Header, Sample, Time, mp4, webm};

/// Lo que se guarda sin haber podido leer nada todavía.
const MAX_HELD: usize = 512 << 20;

/// Lee un archivo según va llegando.
///
/// Después de un error ya no da nada más, hasta que se haga [`reset`](Self::reset).
#[derive(Default)]
pub struct Demuxer {
    input: Input,
    format: Option<Format>,
    out: Output,
    failure: Option<Error>,
}

enum Format {
    Mp4(mp4::Parser),
    Webm(webm::Parser),
}

/// Los octetos que han llegado y que todavía hacen falta.
#[derive(Default)]
pub(crate) struct Input {
    data: Vec<u8>,
    /// La posición en el archivo del primero.
    start: u64,
}

impl Input {
    /// Lo que hay desde una posición hasta donde se ha llegado. Vacío si ya no está o aún no ha llegado.
    pub fn from(&self, at: u64) -> &[u8] {
        let skip = at.checked_sub(self.start).and_then(|skip| usize::try_from(skip).ok());
        skip.and_then(|skip| self.data.get(skip..)).unwrap_or_default()
    }

    /// Unos octetos concretos, si ya están.
    pub fn part(&self, at: u64, len: usize) -> Option<&[u8]> {
        self.from(at).get(..len)
    }

    /// La posición de lo primero que se guarda.
    pub fn start(&self) -> u64 {
        self.start
    }

    /// La posición a la que se ha llegado.
    pub fn end(&self) -> u64 {
        self.start + self.data.len() as u64
    }

    /// Ya no hace falta lo que hay antes de una posición. Se quita de vez en cuando, para no estar moviendo la memoria con cada trozo.
    fn forget(&mut self, before: u64) {
        let count = before.saturating_sub(self.start).min(self.data.len() as u64) as usize;
        if count == self.data.len() || count > self.data.len() / 2 {
            self.data.drain(..count);
            self.start += count as u64;
        }
    }
}

/// Lo que se ha sacado en claro.
#[derive(Default)]
pub(crate) struct Output {
    pub header: Option<Header>,
    /// Cuántas veces ha llegado una cabecera: puede cambiar a la mitad, con otra calidad.
    pub headers: u32,
    pub samples: VecDeque<Sample>,
}

impl Output {
    pub fn set_header(&mut self, header: Header) {
        self.header = Some(header);
        self.headers += 1;
    }
}

impl Demuxer {
    /// Uno que no ha recibido nada.
    pub fn new() -> Demuxer {
        Demuxer::default()
    }

    /// Añade los octetos siguientes.
    ///
    /// # Errors
    ///
    /// Si el archivo está roto, está cifrado o no se conoce. Lo que se hubiera leído antes sigue valiendo.
    pub fn push(&mut self, data: &[u8]) -> Result<(), Error> {
        if let Some(error) = self.failure {
            return Err(error);
        }
        self.input.data.extend_from_slice(data);
        let done = self.read();
        self.failure = done.err();
        done
    }

    fn read(&mut self) -> Result<(), Error> {
        if self.format.is_none() {
            let head = self.input.from(self.input.start);
            self.format = match head {
                [0x1a, 0x45, 0xdf, 0xa3, ..] => Some(Format::Webm(webm::Parser::default())),
                [_, _, _, _, kind @ .., _] if kind.len() >= 4 && mp4::is_start(&kind[..4]) => {
                    Some(Format::Mp4(mp4::Parser::default()))
                }
                _ if head.len() > 8 => return Err(Error::Unknown),
                _ => return Ok(()),
            };
        }
        let needed = match &mut self.format {
            Some(Format::Mp4(parser)) => parser.read(&self.input, &mut self.out)?,
            Some(Format::Webm(parser)) => parser.read(&self.input, &mut self.out)?,
            None => return Ok(()),
        };
        self.input.forget(needed);
        if self.input.data.len() > MAX_HELD { Err(Error::TooLarge) } else { Ok(()) }
    }

    /// Las pistas y la duración, cuando ya se saben.
    pub fn header(&self) -> Option<&Header> {
        self.out.header.as_ref()
    }

    /// Cuántas cabeceras han llegado. Si cambia, los descodificadores tienen que empezar de nuevo con la última.
    pub fn header_count(&self) -> u32 {
        self.out.headers
    }

    /// La siguiente muestra que está entera. Van en el orden del archivo, con las pistas mezcladas.
    pub fn next_sample(&mut self) -> Option<Sample> {
        self.out.samples.pop_front()
    }

    /// Olvida lo que hubiera a medias, para seguir con otro trozo que empieza de nuevo. Recuerda las pistas.
    pub fn reset(&mut self) {
        self.jump(0);
    }

    /// Lo próximo que se añada estará en esa posición del archivo, en vez de detrás de lo último.
    pub fn jump(&mut self, at: u64) {
        self.input = Input { data: Vec::new(), start: at };
        self.failure = None;
        self.out.samples.clear();
        match &mut self.format {
            Some(Format::Mp4(parser)) => parser.restart(at),
            Some(Format::Webm(parser)) => parser.restart(at),
            None => {}
        }
    }

    /// Hasta qué posición se ha recibido.
    pub fn position(&self) -> u64 {
        self.input.end()
    }

    /// Si para seguir conviene [saltar](Self::jump) a otra posición. Pasa cuando la descripción del archivo está al final, detrás de todos los datos. Sin
    /// saltar también funciona, pero hay que guardarlo todo.
    pub fn wants(&self) -> Option<u64> {
        match &self.format {
            Some(Format::Mp4(parser)) => parser.wants(&self.input),
            _ => None,
        }
    }

    /// Desde qué posición hay que leer para poder enseñar un momento. `None` si el archivo no lo dice.
    pub fn locate(&self, at: Time) -> Option<u64> {
        match self.format.as_ref()? {
            Format::Mp4(parser) => parser.locate(at),
            Format::Webm(parser) => parser.locate(at),
        }
    }
}
