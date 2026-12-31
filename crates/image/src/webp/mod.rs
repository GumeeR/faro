//! WebP: el contenedor RIFF, y dentro, imágenes con pérdidas (VP8) o sin ellas (VP8L), con opacidad y animaciones.

mod alpha;
mod lossless;
mod vp8;

use faro_base::Image;

use crate::animation::{RawFrame, frame_duration};
use crate::canvas::{Blend, Dispose};
use crate::color::Converter;
use crate::reader::Reader;
use crate::{Area, Error, Result};

const RIFF_HEADER: usize = 12;

const HAS_ANIMATION: u8 = 0x02;

/// Un trozo del contenedor, que puede estar cortado.
struct Chunk<'a> {
    kind: [u8; 4],
    data: &'a [u8],
    whole: bool,
}

/// Lee el trozo que empieza en `r` y pasa al siguiente, que está en posición par.
fn next_chunk<'a>(r: &mut Reader<'a>) -> Option<Chunk<'a>> {
    let kind = r.array().ok()?;
    let len = r.u32_le().ok()? as usize;
    let data = r.take_up_to(len);
    r.take_up_to(len % 2);
    Some(Chunk { kind, data, whole: data.len() == len })
}

/// Medidas que dice la cabecera de una imagen suelta.
fn bitstream_size(chunk: &Chunk) -> Option<Result<(u32, u32)>> {
    match &chunk.kind {
        b"VP8 " => Some(vp8::dimensions(chunk.data)),
        b"VP8L" => Some(lossless::dimensions(chunk.data)),
        _ => None,
    }
}

pub(crate) fn dimensions(data: &[u8]) -> Result<(u32, u32)> {
    let mut r = Reader::at(data, RIFF_HEADER);
    while let Some(chunk) = next_chunk(&mut r) {
        if &chunk.kind == b"VP8X" {
            let mut r = Reader::at(chunk.data, 4);
            return Ok((r.u24_le()? + 1, r.u24_le()? + 1));
        }
        if let Some(size) = bitstream_size(&chunk) {
            return size;
        }
    }
    Err(Error::Truncated)
}

#[derive(Debug, Clone)]
pub(crate) struct Source {
    width: u32,
    height: u32,
    animated: bool,
    plays: Option<u32>,
    converter: Option<Converter>,
    pos: usize,
    done: bool,
}

impl Source {
    pub fn open(data: &[u8]) -> Result<Source> {
        let (width, height) = dimensions(data)?;
        let mut source =
            Source { width, height, animated: false, plays: Some(1), converter: None, pos: RIFF_HEADER, done: false };
        let mut r = Reader::at(data, RIFF_HEADER);
        let mut has_profile = false;
        // Hasta la primera imagen o el primer fotograma.
        loop {
            source.pos = r.pos();
            let Some(chunk) = next_chunk(&mut r) else { break };
            match &chunk.kind {
                b"VP8X" => source.animated = chunk.data.first().is_some_and(|flags| flags & HAS_ANIMATION != 0),
                // Solo cuenta el primero: preparar una conversión cuesta mucho más que los bytes que ocupa pedirla.
                b"ICCP" if !has_profile => (has_profile, source.converter) = (true, Converter::from_icc(chunk.data)),
                // El color de fondo que hay delante lo ignoran todos los navegadores.
                b"ANIM" => {
                    source.plays = match Reader::at(chunk.data, 4).u16_le()? {
                        0 => None,
                        n => Some(n.into()),
                    };
                }
                b"VP8 " | b"VP8L" | b"ALPH" | b"ANMF" => break,
                _ => {}
            }
        }
        Ok(source)
    }

    pub fn size(&self) -> (u32, u32) {
        (self.width, self.height)
    }

    pub fn plays(&self) -> Option<u32> {
        self.plays
    }

    pub fn is_still(&self) -> bool {
        !self.animated
    }

    pub fn next(&mut self, data: &[u8]) -> Result<Option<RawFrame>> {
        if self.done {
            return Ok(None);
        }
        let mut r = Reader::at(data, self.pos);
        if !self.animated {
            self.done = true;
            let (mut image, complete) = read_image(&mut r, self.width, self.height)?;
            self.convert(&mut image);
            let area = Area { x: 0, y: 0, width: self.width, height: self.height };
            let duration = std::time::Duration::ZERO;
            return Ok(Some(RawFrame {
                image,
                area,
                duration,
                dispose: Dispose::Keep,
                blend: Blend::Replace,
                complete,
            }));
        }
        while let Some(chunk) = next_chunk(&mut r) {
            self.pos = r.pos();
            if &chunk.kind != b"ANMF" {
                continue;
            }
            let mut r = Reader::new(chunk.data);
            let mut number = || r.u24_le();
            let (x, y) = (number()? * 2, number()? * 2);
            let area = Area { x, y, width: number()? + 1, height: number()? + 1 };
            let milliseconds = number()?;
            let flags = r.u8()?;
            if x + area.width > self.width || y + area.height > self.height {
                return Err(Error::Invalid("fotograma fuera de la imagen"));
            }
            let (mut image, complete) = read_image(&mut r, area.width, area.height)?;
            self.convert(&mut image);
            return Ok(Some(RawFrame {
                image,
                area,
                duration: frame_duration(milliseconds.into()),
                dispose: if flags & 1 != 0 { Dispose::Clear } else { Dispose::Keep },
                blend: if flags & 2 != 0 { Blend::Replace } else { Blend::Over },
                complete: complete && chunk.whole,
            }));
        }
        Ok(None)
    }

    fn convert(&self, image: &mut Image) {
        if let Some(converter) = &self.converter {
            converter.apply(image);
        }
    }
}

/// Lee una imagen, con su opacidad si va aparte. Devuelve también si está entera.
fn read_image(r: &mut Reader, width: u32, height: u32) -> Result<(Image, bool)> {
    let mut opacity = None;
    while let Some(chunk) = next_chunk(r) {
        let Some(size) = bitstream_size(&chunk) else {
            if &chunk.kind == b"ALPH" {
                opacity = Some(chunk.data);
            }
            continue;
        };
        if size? != (width, height) {
            return Err(Error::Invalid("la imagen de WebP no mide lo que dice el contenedor"));
        }
        let (mut image, rows) = match &chunk.kind {
            b"VP8L" => lossless::decode(chunk.data, width, height)?,
            _ => vp8::decode(chunk.data)?,
        };
        if rows == 0 {
            return Err(Error::Truncated);
        }
        if let (Some(data), b"VP8 ") = (opacity, &chunk.kind) {
            // Con la opacidad estropeada se ve al menos la imagen.
            let _ = alpha::apply(data, &mut image, rows);
        }
        return Ok((image, rows == height as usize));
    }
    Err(Error::Truncated)
}
