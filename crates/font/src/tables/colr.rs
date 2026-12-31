//! `COLR` y `CPAL`: glifos hechos con varios dibujos de un color cada uno, puestos uno encima de otro.
//!
//! Se lee la versión 0. La 1 añade degradados y transformaciones; las fuentes que solo traen esa se dibujan con el
//! color del texto.

use faro_base::Color;

use crate::bytes::{Bytes, Read, binary_search};

pub(crate) struct Colr {
    data: Bytes,
    /// Los colores de la primera paleta.
    palette: Vec<Color>,
}

/// Capas que se dibujan de un glifo. Con las de sobra, una fuente maliciosa podría llenar la memoria.
const MAX_LAYERS: usize = 256;
/// Número de color que significa «el del texto».
const TEXT_COLOR: u16 = 0xffff;
/// El de las capas cuyo color no está en la paleta. Chromium las pinta así de chillonas para que se note que la fuente
/// está mal.
const MISSING_COLOR: Color = Color::rgb(1.0, 0.0, 1.0);

impl Colr {
    pub fn parse(colr: Bytes, cpal: &[u8]) -> Colr {
        Colr { data: colr, palette: first_palette(cpal).unwrap_or_default() }
    }

    /// Los glifos que forman otro, del de más abajo al de más arriba, con su color. `None` en el color significa el del
    /// texto.
    pub fn layers(&self, glyph: u16) -> Option<Vec<(u16, Option<Color>)>> {
        let (count, records) = (self.data.offset16_at(2)?, self.data.offset32_at(4)?);
        let (_, base) = binary_search(self.data.tail(records)?, count, 6, |r| Some(glyph.cmp(&r.u16_at(0)?)))?;
        let (first, count) = (base.offset16_at(2)?, base.offset16_at(4)?.min(MAX_LAYERS));
        let layers = self.data.part(self.data.offset32_at(8)?.checked_add(first * 4)?, count * 4)?;
        let layer = |layer: &[u8; 4]| {
            let [glyph, color] = [0, 2].map(|at| u16::from_be_bytes([layer[at], layer[at + 1]]));
            let color =
                (color != TEXT_COLOR).then(|| self.palette.get(usize::from(color)).copied().unwrap_or(MISSING_COLOR));
            (glyph, color)
        };
        Some(layers.as_chunks::<4>().0.iter().map(layer).collect())
    }
}

fn first_palette(cpal: &[u8]) -> Option<Vec<Color>> {
    let (count, first) = (cpal.offset16_at(2)?, cpal.offset16_at(12)?);
    let colors = cpal.part(cpal.offset32_at(8)?.checked_add(first * 4)?, count * 4)?;
    Some(colors.as_chunks::<4>().0.iter().map(|[b, g, r, a]| Color::from_rgba8(*r, *g, *b, *a)).collect())
}
