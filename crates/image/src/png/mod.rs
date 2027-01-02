//! PNG (tercera edición, con APNG): lectura de todas sus variantes y escritura.
//!
//! ```
//! let mut image = faro_base::Image::new(8, 8);
//! image.set_pixel(3, 3, [0, 0, 0, 255]);
//! let bytes = faro_image::png::encode(&image);
//! assert_eq!(*faro_image::decode(&bytes)?.image(), image);
//! # Ok::<(), faro_image::Error>(())
//! ```

mod chunks;
mod encode;
mod filter;
mod pixels;

use std::sync::mpsc::sync_channel;

use faro_base::Image;
use faro_compress::{Decoder, Format as Compression};

use self::chunks::{Chunk, FrameControl};
use self::pixels::{PixelFormat, Transparency};
use crate::animation::{RawFrame, frame_duration};
use crate::canvas::{Blend, Dispose};
use crate::color::{self, Converter};
use crate::exif::Orientation;
use crate::{Area, Error, Result};

pub use encode::{encode, encode_with};

const SIGNATURE_LEN: usize = 8;

/// Lo que dice el trozo `IHDR`.
#[derive(Debug, Clone, Copy)]
struct Header {
    width: u32,
    height: u32,
    format: PixelFormat,
    interlaced: bool,
}

impl Header {
    fn parse(data: &[u8]) -> Result<Header> {
        let &[a, b, c, d, e, f, g, h, depth, color, compression, filter, interlace] =
            data.first_chunk::<13>().ok_or(Error::Truncated)?;
        let (width, height) = (u32::from_be_bytes([a, b, c, d]), u32::from_be_bytes([e, f, g, h]));
        let format = PixelFormat::new(color, depth).ok_or(Error::Invalid("tipo de color de PNG desconocido"))?;
        if compression != 0 || filter != 0 || interlace > 1 {
            return Err(Error::Invalid("método de compresión, filtro o entrelazado de PNG desconocido"));
        }
        if width == 0 || height == 0 || width > i32::MAX as u32 || height > i32::MAX as u32 {
            return Err(Error::Invalid("medidas de PNG"));
        }
        Ok(Header { width, height, format, interlaced: interlace == 1 })
    }
}

/// La cabecera, que es siempre lo primero.
fn read_header(data: &[u8]) -> Result<Header> {
    let head = data.get(SIGNATURE_LEN..).ok_or(Error::Truncated)?;
    let (start, body) = head.split_at_checked(8).ok_or(Error::Truncated)?;
    if start != b"\0\0\0\x0dIHDR" {
        return Err(Error::Invalid("falta la cabecera de PNG"));
    }
    Header::parse(body)
}

/// Ancho y alto sin mirar si se enseña girada: cuesta lo mismo por grande que sea el archivo.
pub(crate) fn stored_dimensions(data: &[u8]) -> Result<(u32, u32)> {
    read_header(data).map(|header| (header.width, header.height))
}

pub(crate) fn dimensions(data: &[u8]) -> Result<(u32, u32)> {
    let header = read_header(data)?;
    // Falta saber si se enseña girada. Lo dice un trozo que va delante de los píxeles.
    let (mut pos, mut orientation) = (SIGNATURE_LEN, Orientation::NORMAL);
    while let Some(chunk) = Chunk::read(data, pos) {
        match &chunk.kind {
            b"IDAT" => break,
            b"eXIf" if chunk.is_intact() => orientation = Orientation::read(chunk.data),
            _ => {}
        }
        pos = chunk.end;
    }
    Ok(orientation.size(header.width, header.height))
}

/// Un PNG abierto, con todo lo que va delante de los píxeles.
#[derive(Debug, Clone)]
pub(crate) struct Source {
    header: Header,
    orientation: Orientation,
    transparency: Transparency,
    converter: Option<Converter>,
    /// Fotogramas y repeticiones de un APNG.
    animation: Option<(u32, u32)>,
    /// El control que precede a los primeros píxeles, si estos forman parte de la animación.
    first: Option<FrameControl>,
    /// Fotogramas ya leídos.
    read: u32,
    /// El trozo que toca leer.
    pos: usize,
}

impl Source {
    pub fn open(data: &[u8]) -> Result<Source> {
        let (mut source, space) = Source::read_head(data)?;
        source.converter = space.converter(source.header.format.is_gray());
        Ok(source)
    }

    /// Lee hasta donde empiezan los píxeles. El color queda por preparar.
    fn read_head(data: &[u8]) -> Result<(Source, color::PngSpace)> {
        let header = read_header(data)?;
        let mut source = Source {
            header,
            orientation: Orientation::NORMAL,
            transparency: Transparency::default(),
            converter: None,
            animation: None,
            first: None,
            read: 0,
            pos: SIGNATURE_LEN,
        };
        let mut space = color::PngSpace::default();
        while let Some(chunk) = Chunk::read(data, source.pos) {
            if &chunk.kind == b"IDAT" {
                break;
            }
            source.pos = chunk.end;
            // Un trozo auxiliar dañado se ignora; uno esencial impide seguir.
            if !chunk.is_intact() {
                if chunk.is_critical() {
                    return Err(if chunk.is_whole() {
                        Error::Invalid("trozo de PNG dañado")
                    } else {
                        Error::Truncated
                    });
                }
                continue;
            }
            match &chunk.kind {
                b"PLTE" => source.transparency.set_palette(chunk.data)?,
                b"tRNS" => source.transparency.set_transparent(chunk.data, source.header.format),
                b"acTL" => source.animation = chunks::animation_control(chunk.data),
                b"fcTL" => source.first = FrameControl::parse(chunk.data, header.width, header.height).ok(),
                b"eXIf" => source.orientation = Orientation::read(chunk.data),
                b"IEND" => return Err(Error::Invalid("PNG sin píxeles")),
                kind => space.read_chunk(kind, chunk.data),
            }
        }
        if source.header.format.is_indexed() && source.transparency.palette_len() == 0 && source.pos < data.len() {
            return Err(Error::Invalid("falta la paleta de PNG"));
        }
        Ok((source, space))
    }

    /// Las medidas, girada si hace falta, si se va a poder leer al menos una fila del primer fotograma. Solo lee esa.
    pub fn foresee(data: &[u8]) -> Option<(u32, u32)> {
        let (mut source, _) = Source::read_head(data).ok()?;
        let header = source.header;
        let (kind, width, height) = match (source.animation, source.first) {
            (None, _) => (b"IDAT", header.width, header.height),
            (_, Some(first)) => (b"IDAT", first.area.width, first.area.height),
            _ => {
                let first = source.next_control(data).ok()??;
                (b"fdAT", first.area.width, first.area.height)
            }
        };
        // La primera pasada de una entrelazada lleva una de cada ocho filas.
        let mut rows = Rows::new(header, width, height.min(8));
        // Si falla más adelante se ve lo que haya hasta ahí.
        let _ = decompress(data, &mut source.pos, kind, |raw| {
            rows.push(raw, &source.transparency)?;
            if rows.has_any() { Err(Stop::Done) } else { Ok(()) }
        });
        rows.has_any().then(|| source.orientation.size(header.width, header.height))
    }

    pub fn size(&self) -> (u32, u32) {
        (self.header.width, self.header.height)
    }

    pub fn orientation(&self) -> Orientation {
        self.orientation
    }

    pub fn plays(&self) -> Option<u32> {
        match self.animation {
            Some((_, 0)) => None,
            Some((_, plays)) => Some(plays),
            None => Some(1),
        }
    }

    pub fn is_still(&self) -> bool {
        self.animation.is_none()
    }

    pub fn next(&mut self, data: &[u8]) -> Result<Option<RawFrame>> {
        let Some((frames, _)) = self.animation else {
            if self.read > 0 {
                return Ok(None);
            }
            self.read = 1;
            let (image, complete) = self.read_pixels(data, b"IDAT", self.header.width, self.header.height)?;
            let area = Area { x: 0, y: 0, width: image.width(), height: image.height() };
            let duration = std::time::Duration::ZERO;
            return Ok(Some(RawFrame {
                image,
                area,
                duration,
                dispose: Dispose::Keep,
                blend: Blend::Replace,
                complete,
            }));
        };
        if self.read >= frames {
            return Ok(None);
        }
        let (control, kind) = match self.first.take() {
            Some(control) => (control, b"IDAT"),
            None => match self.next_control(data)? {
                Some(control) => (control, b"fdAT"),
                None => return Ok(None),
            },
        };
        let (image, complete) = self.read_pixels(data, kind, control.area.width, control.area.height)?;
        // Antes del primer fotograma no hay nada a lo que volver.
        let dispose =
            if self.read == 0 && control.dispose == Dispose::Restore { Dispose::Clear } else { control.dispose };
        self.read += 1;
        Ok(Some(RawFrame {
            image,
            area: control.area,
            duration: frame_duration(control.milliseconds),
            dispose,
            blend: control.blend,
            complete,
        }))
    }

    /// Busca el control del fotograma siguiente.
    fn next_control(&mut self, data: &[u8]) -> Result<Option<FrameControl>> {
        while let Some(chunk) = Chunk::read(data, self.pos) {
            if &chunk.kind == b"IEND" || !chunk.is_whole() {
                break;
            }
            self.pos = chunk.end;
            if &chunk.kind == b"fcTL" {
                if !chunk.is_intact() {
                    return Err(Error::Invalid("control de fotograma dañado"));
                }
                return FrameControl::parse(chunk.data, self.header.width, self.header.height).map(Some);
            }
        }
        Ok(None)
    }

    /// Decodifica los píxeles que hay en una serie de trozos `kind` a partir de la posición actual. Devuelve también si están todos.
    fn read_pixels(&mut self, data: &[u8], kind: &[u8; 4], width: u32, height: u32) -> Result<(Image, bool)> {
        let mut rows = Rows::new(self.header, width, height);
        let transparency = &self.transparency;
        let pos = &mut self.pos;
        let outcome = if u64::from(width) * u64::from(height) < PARALLEL_PIXELS {
            decompress(data, pos, kind, |raw| rows.push(raw, transparency))
        } else {
            // Descomprimir y deshacer los filtros cuestan parecido, y ninguna de las dos cosas se puede partir: se hacen a la vez.
            std::thread::scope(|scope| {
                let (sender, receiver) = sync_channel::<Vec<u8>>(4);
                let rows = &mut rows;
                let drawing = scope.spawn(move || receiver.iter().try_for_each(|raw| rows.push(&raw, transparency)));
                // Si el otro hilo se va, es que ha terminado o que ha encontrado un error, que está en su resultado.
                let outcome = decompress(data, pos, kind, |raw| sender.send(raw.to_vec()).map_err(|_| Stop::Done));
                drop(sender);
                let drawn = drawing.join().unwrap_or(Err(Stop::Failed(Error::Invalid("píxeles de PNG"))));
                drawn.and(outcome)
            })
        };
        if !rows.has_any() {
            return Err(match outcome {
                Err(Stop::Failed(e)) => e,
                _ => Error::Truncated,
            });
        }
        let complete = rows.is_complete();
        let mut image = rows.image;
        if let Some(converter) = &self.converter {
            converter.apply(&mut image);
        }
        Ok((image, complete))
    }
}

/// A partir de este tamaño compensa arrancar otro hilo.
const PARALLEL_PIXELS: u64 = 1_000_000;

/// Por qué se deja de leer píxeles antes de que se acaben sus trozos.
enum Stop {
    /// Ya están todos.
    Done,
    Failed(Error),
}

/// Descomprime una serie de trozos `kind` y va entregando lo que sale. Deja `pos` en el primer trozo de otra clase.
fn decompress(
    data: &[u8],
    pos: &mut usize,
    kind: &[u8; 4],
    mut deliver: impl FnMut(&[u8]) -> Result<(), Stop>,
) -> Result<(), Stop> {
    let mut decoder = Decoder::new(Compression::Zlib, u64::MAX);
    let (mut started, mut outcome) = (false, Ok(()));
    while let Some(chunk) = Chunk::read(data, *pos) {
        if chunk.kind != *kind {
            // Entre el control de un fotograma y sus datos puede haber trozos que no conocemos, pero no otro fotograma.
            if started || chunk.is_critical() || &chunk.kind == b"fcTL" {
                break;
            }
            *pos = chunk.end;
            continue;
        }
        started = true;
        *pos = chunk.end;
        if outcome.is_err() {
            continue;
        }
        // `fdAT` lleva delante un número de orden que solo sirve para detectar trozos perdidos.
        let body = if kind == b"fdAT" { chunk.data.get(4..).unwrap_or(&[]) } else { chunk.data };
        // Sale en trozos pequeños: así no se sale de la caché, y unos pocos bytes que se inflan mucho no llenan la memoria.
        let result = decoder.push_with(body, &mut |raw| {
            outcome = deliver(raw);
            outcome.is_ok()
        });
        if outcome.is_ok() && result.is_err() {
            outcome = Err(Stop::Failed(Error::Invalid("píxeles de PNG mal comprimidos")));
        }
        if outcome.is_ok() && !chunk.is_intact() {
            outcome = Err(Stop::Failed(Error::Truncated));
        }
    }
    outcome
}

/// Las siete pasadas de Adam7: primera columna y fila, y separación entre columnas y filas.
const ADAM7: [(u32, u32, u32, u32); 7] =
    [(0, 0, 8, 8), (4, 0, 8, 8), (0, 4, 4, 8), (2, 0, 4, 4), (0, 2, 2, 4), (1, 0, 2, 2), (0, 1, 1, 2)];

/// Convierte los datos descomprimidos en filas de píxeles según llegan.
struct Rows {
    image: Image,
    header: Header,
    /// La fila anterior, ya sin filtro, y a continuación lo que aún no se ha usado.
    raw: Vec<u8>,
    /// Pasada de Adam7; las imágenes sin entrelazar tienen una sola.
    pass: usize,
    /// Fila dentro de la pasada.
    row: u32,
    line: Vec<u8>,
}

impl Rows {
    fn new(header: Header, width: u32, height: u32) -> Rows {
        let mut rows =
            Rows { image: Image::new(width, height), header, raw: Vec::new(), pass: 0, row: 0, line: Vec::new() };
        rows.start_pass();
        rows
    }

    /// Columnas y filas de la pasada actual.
    fn pass_size(&self) -> (u32, u32) {
        let (width, height) = (self.image.width(), self.image.height());
        if !self.header.interlaced {
            return (width, height);
        }
        let (x, y, dx, dy) = ADAM7[self.pass];
        (width.saturating_sub(x).div_ceil(dx), height.saturating_sub(y).div_ceil(dy))
    }

    fn passes(&self) -> usize {
        if self.header.interlaced { ADAM7.len() } else { 1 }
    }

    fn is_complete(&self) -> bool {
        self.pass == self.passes()
    }

    fn has_any(&self) -> bool {
        self.pass > 0 || self.row > 0
    }

    /// Prepara la primera pasada, desde la actual, que tenga píxeles: en una imagen pequeña algunas están vacías.
    fn start_pass(&mut self) {
        while !self.is_complete() {
            let (width, height) = self.pass_size();
            if width > 0 && height > 0 {
                // Delante de la primera fila se supone una de ceros.
                self.raw.splice(..0, std::iter::repeat_n(0, self.header.format.row_bytes(width)));
                return;
            }
            self.pass += 1;
        }
    }

    /// Recibe más datos descomprimidos y dibuja las filas que se completen.
    fn push(&mut self, raw: &[u8], transparency: &Transparency) -> Result<(), Stop> {
        self.raw.extend_from_slice(raw);
        self.draw_rows(transparency).map_err(Stop::Failed)?;
        if self.is_complete() { Err(Stop::Done) } else { Ok(()) }
    }

    fn draw_rows(&mut self, transparency: &Transparency) -> Result<()> {
        let format = self.header.format;
        while !self.is_complete() {
            let (width, height) = self.pass_size();
            let stride = format.row_bytes(width);
            let mut start = 0;
            // En el búfer: la fila anterior, el byte del filtro y la fila nueva.
            while self.row < height && self.raw.len() - start > 2 * stride {
                let (previous, rest) = self.raw[start..].split_at_mut(stride);
                let (kind, current) = (rest[0], &mut rest[1..=stride]);
                filter::undo(kind, format.pixel_bytes(), current, previous)?;
                if self.header.interlaced {
                    self.line.resize(width as usize * 4, 0);
                    format.expand(current, &mut self.line, transparency);
                    scatter(&mut self.image, &self.line, ADAM7[self.pass], self.row);
                } else {
                    let bytes = width as usize * 4;
                    let line = &mut self.image.data_mut()[self.row as usize * bytes..][..bytes];
                    format.expand(current, line, transparency);
                }
                self.row += 1;
                start += stride + 1;
            }
            self.raw.drain(..start);
            if self.row < height {
                return Ok(());
            }
            self.raw.drain(..stride);
            self.pass += 1;
            self.row = 0;
            self.start_pass();
        }
        Ok(())
    }
}

/// Reparte una fila de una pasada por la imagen. Cada píxel rellena también el hueco que ocuparán los de las pasadas siguientes: así una
/// imagen a medio llegar se ve borrosa en vez de agujereada.
fn scatter(image: &mut Image, line: &[u8], (x0, y0, dx, dy): (u32, u32, u32, u32), row: u32) {
    let (block_width, block_height) = ((dx - x0) as usize, dy - y0);
    let (stride, top) = (image.width() as usize * 4, y0 + row * dy);
    let first = top as usize * stride;
    let pixels = image.data_mut()[first..first + stride].as_chunks_mut::<4>().0;
    for (color, block) in line.as_chunks::<4>().0.iter().zip(pixels[x0 as usize..].chunks_mut(dx as usize)) {
        let n = block_width.min(block.len());
        block[..n].fill(*color);
    }
    for y in 1..block_height.min(image.height() - top) {
        // Las columnas anteriores a `x0` son de otra pasada, que ya las tiene bien.
        let (above, below) = image.data_mut().split_at_mut(first + y as usize * stride);
        let (from, to) = (above[first..].as_chunks::<4>().0, below[..stride].as_chunks_mut::<4>().0);
        for (from, to) in from[x0 as usize..].chunks(dx as usize).zip(to[x0 as usize..].chunks_mut(dx as usize)) {
            let n = block_width.min(from.len()).min(to.len());
            to[..n].copy_from_slice(&from[..n]);
        }
    }
}
