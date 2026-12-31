//! `sbix`: glifos que son imágenes, como los emoji de Apple.
//!
//! La tabla trae cada glifo dibujado a varios tamaños. La de los emoji de macOS ocupa 190 MB, así que aquí solo se lee
//! lo que hace falta de ella.

use std::ops::Range;

use crate::bytes::Read;
use crate::file::Table;

pub(crate) struct Sbix {
    table: Table,
    strikes: Vec<Strike>,
}

/// Los glifos a un tamaño.
struct Strike {
    offset: usize,
    ppem: u16,
}

/// Una imagen PNG sin descodificar.
pub(crate) struct Bitmap {
    pub png: Vec<u8>,
    pub width: u32,
    pub height: u32,
    /// Píxeles por em para los que está dibujada.
    pub ppem: u16,
    /// Dónde va su esquina inferior izquierda respecto al lápiz, en píxeles de la imagen y con la y hacia arriba.
    pub origin: (i16, i16),
    /// Verdadero si se dibuja como en un espejo.
    pub is_mirrored: bool,
}

/// Tamaños distintos que se miran. La de Apple tiene nueve.
const MAX_STRIKES: usize = 64;
/// Glifos que se refieren a otros glifos.
const MAX_REFERENCES: usize = 4;

impl Sbix {
    pub fn parse(table: Table) -> Option<Sbix> {
        let count = table.read(0..8)?.offset32_at(4)?.min(MAX_STRIKES);
        let offsets = table.read(8..8 + count * 4)?;
        let strike = |i: usize| {
            let offset = offsets.offset32_at(i * 4)?;
            Some(Strike { offset, ppem: table.read(offset..offset.checked_add(2)?)?.u16_at(0)? })
        };
        let mut strikes: Vec<Strike> = (0..count).filter_map(strike).collect();
        strikes.sort_by_key(|strike| strike.ppem);
        Some(Sbix { table, strikes })
    }

    /// La imagen de un glifo que mejor se ve a `ppem` píxeles por em: encoger una grande queda mejor que agrandar una
    /// pequeña.
    pub fn bitmap(&self, glyph: u16, ppem: f32) -> Option<Bitmap> {
        let enough = self.strikes.partition_point(|strike| f32::from(strike.ppem) < ppem);
        let (smaller, larger) = self.strikes.split_at(enough);
        larger.iter().chain(smaller.iter().rev()).find_map(|strike| self.read(strike, glyph))
    }

    fn read(&self, strike: &Strike, glyph: u16) -> Option<Bitmap> {
        let (mut glyph, mut is_mirrored) = (glyph, false);
        for _ in 0..MAX_REFERENCES {
            let data = self.table.read(self.glyph_range(strike, glyph)?)?;
            let content = data.tail(8)?;
            match &data.array_at::<4>(4)? {
                b"png " => {
                    // La primera parte de un PNG es siempre su tamaño.
                    let (width, height) = (content.u32_at(16)?, content.u32_at(20)?);
                    let origin = (data.i16_at(0)?, data.i16_at(2)?);
                    let (png, ppem) = (content.to_vec(), strike.ppem);
                    return Some(Bitmap { png, width, height, ppem, origin, is_mirrored });
                }
                b"dupe" => {}
                b"flip" => is_mirrored = !is_mirrored,
                _ => return None,
            }
            glyph = content.u16_at(0)?;
        }
        None
    }

    fn glyph_range(&self, strike: &Strike, glyph: u16) -> Option<Range<usize>> {
        let at = strike.offset.checked_add(4 + usize::from(glyph) * 4)?;
        let pair = self.table.read(at..at.checked_add(8)?)?;
        let (start, end) = (pair.offset32_at(0)?, pair.offset32_at(4)?);
        (start < end).then_some(strike.offset.checked_add(start)?..strike.offset.checked_add(end)?)
    }
}
