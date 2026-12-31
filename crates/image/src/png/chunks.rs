//! Los trozos en que se divide un PNG, y los que controlan una animación.

use faro_compress::Crc32;

use crate::canvas::{Blend, Dispose};
use crate::reader::Reader;
use crate::{Area, Error, Result};

/// Un trozo, que puede estar a medias si es el último de un archivo cortado.
pub(super) struct Chunk<'a> {
    pub kind: [u8; 4],
    pub data: &'a [u8],
    /// La suma guardada, si ha llegado.
    crc: Option<u32>,
    /// Dónde empieza el siguiente.
    pub end: usize,
}

impl<'a> Chunk<'a> {
    pub fn read(data: &'a [u8], pos: usize) -> Option<Chunk<'a>> {
        let mut r = Reader::at(data, pos);
        let len = r.u32_be().ok()? as usize;
        let kind = r.array().ok()?;
        let body = r.take_up_to(len);
        let crc = if body.len() == len { r.u32_be().ok() } else { None };
        let end = if crc.is_some() { r.pos() } else { data.len() };
        Some(Chunk { kind, data: body, crc, end })
    }

    /// Ha llegado entero.
    pub fn is_whole(&self) -> bool {
        self.crc.is_some()
    }

    /// Ha llegado entero y no está dañado.
    pub fn is_intact(&self) -> bool {
        let mut sum = Crc32::new();
        sum.update(&self.kind);
        sum.update(self.data);
        self.crc == Some(sum.value())
    }

    /// Los que empiezan por mayúscula no se pueden ignorar.
    pub fn is_critical(&self) -> bool {
        self.kind[0].is_ascii_uppercase()
    }
}

/// Fotogramas y repeticiones de `acTL`. Sin fotogramas no es una animación.
pub(super) fn animation_control(data: &[u8]) -> Option<(u32, u32)> {
    let mut r = Reader::new(data);
    let (frames, plays) = (r.u32_be().ok()?, r.u32_be().ok()?);
    (frames > 0).then_some((frames, plays))
}

/// Un trozo `fcTL`: dónde y cómo se dibuja un fotograma, y cuánto dura.
#[derive(Debug, Clone, Copy)]
pub(super) struct FrameControl {
    pub area: Area,
    pub milliseconds: u64,
    pub dispose: Dispose,
    pub blend: Blend,
}

impl FrameControl {
    /// El fotograma tiene que caber en una imagen de estas medidas.
    pub fn parse(data: &[u8], width: u32, height: u32) -> Result<FrameControl> {
        let mut r = Reader::new(data);
        r.u32_be()?;
        let area = Area { width: r.u32_be()?, height: r.u32_be()?, x: r.u32_be()?, y: r.u32_be()? };
        let (numerator, denominator) = (u64::from(r.u16_be()?), u64::from(r.u16_be()?));
        let fits = |offset: u32, len: u32, max: u32| len > 0 && offset.checked_add(len).is_some_and(|end| end <= max);
        if !fits(area.x, area.width, width) || !fits(area.y, area.height, height) {
            return Err(Error::Invalid("fotograma fuera de la imagen"));
        }
        let dispose = match r.u8()? {
            0 => Dispose::Keep,
            1 => Dispose::Clear,
            2 => Dispose::Restore,
            _ => return Err(Error::Invalid("forma de retirar un fotograma desconocida")),
        };
        let blend = match r.u8()? {
            0 => Blend::Replace,
            1 => Blend::Over,
            _ => return Err(Error::Invalid("mezcla de fotogramas desconocida")),
        };
        // Sin denominador, son centésimas.
        let milliseconds = numerator * 1000 / if denominator == 0 { 100 } else { denominator };
        Ok(FrameControl { area, milliseconds, dispose, blend })
    }
}
