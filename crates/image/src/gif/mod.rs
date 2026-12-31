//! GIF 87a y 89a, con sus animaciones.

mod lzw;

use faro_base::Image;

use crate::animation::{RawFrame, frame_duration};
use crate::canvas::{Blend, Dispose};
use crate::reader::Reader;
use crate::{Area, Error, Options, Result};

const EXTENSION: u8 = 0x21;
const IMAGE: u8 = 0x2c;
const TRAILER: u8 = 0x3b;
const GRAPHIC_CONTROL: u8 = 0xf9;
const APPLICATION: u8 = 0xff;

type Palette = Vec<[u8; 3]>;

/// La cabecera de un fotograma.
struct Descriptor {
    area: Area,
    flags: u8,
}

impl Descriptor {
    fn parse(r: &mut Reader) -> Result<Descriptor> {
        let mut number = || r.u16_le().map(u32::from);
        let area = Area { x: number()?, y: number()?, width: number()?, height: number()? };
        Ok(Descriptor { area, flags: r.u8()? })
    }
}

/// Lo que dice del fotograma siguiente el bloque de control que lo precede.
#[derive(Debug, Clone, Copy)]
struct Control {
    dispose: Dispose,
    centiseconds: u16,
    transparent: Option<u8>,
}

impl Default for Control {
    fn default() -> Control {
        Control { dispose: Dispose::Keep, centiseconds: 0, transparent: None }
    }
}

#[derive(Debug, Clone)]
pub(crate) struct Source {
    width: u32,
    height: u32,
    palette: Option<Palette>,
    /// Vueltas que pide la extensión de Netscape; sin ella, una.
    plays: Option<u32>,
    pos: usize,
    max_pixels: u64,
}

/// Medidas del lienzo. Son las de la pantalla lógica, salvo que el primer fotograma se salga: hay archivos que la declaran mal y los navegadores
/// la agrandan.
pub(crate) fn dimensions(data: &[u8]) -> Result<(u32, u32)> {
    let mut r = Reader::at(data, 6);
    let (mut width, mut height) = (u32::from(r.u16_le()?), u32::from(r.u16_le()?));
    let flags = r.u8()?;
    r.take(2)?;
    read_palette(&mut r, flags)?;
    loop {
        match r.u8() {
            Ok(EXTENSION) => {
                r.take_up_to(1);
                read_sub_blocks(&mut r);
            }
            Ok(IMAGE) => {
                if let Ok(Descriptor { area, .. }) = Descriptor::parse(&mut r) {
                    (width, height) = (width.max(area.x + area.width), height.max(area.y + area.height));
                }
                break;
            }
            _ => break,
        }
    }
    Ok((width, height))
}

impl Source {
    pub fn open(data: &[u8], options: &Options) -> Result<Source> {
        let (width, height) = dimensions(data)?;
        let mut r = Reader::at(data, 10);
        let flags = r.u8()?;
        // El color de fondo y la proporción de los píxeles no los usa ningún navegador.
        r.take(2)?;
        let palette = read_palette(&mut r, flags)?;
        Ok(Source { width, height, palette, plays: Some(1), pos: r.pos(), max_pixels: options.max_pixels })
    }

    pub fn size(&self) -> (u32, u32) {
        (self.width, self.height)
    }

    pub fn plays(&self) -> Option<u32> {
        self.plays
    }

    pub fn next(&mut self, data: &[u8]) -> Result<Option<RawFrame>> {
        let mut control = Control::default();
        let mut r = Reader::at(data, self.pos);
        loop {
            match r.u8() {
                Ok(EXTENSION) => {
                    let Ok(label) = r.u8() else { return Ok(None) };
                    self.extension(label, &mut r, &mut control);
                    self.pos = r.pos();
                }
                Ok(IMAGE) => break,
                // El final, un archivo cortado entre dos fotogramas, o basura detrás del último.
                Ok(TRAILER) | Ok(_) | Err(_) => return Ok(None),
            }
        }
        let descriptor = Descriptor::parse(&mut r)?;
        let area = descriptor.area;
        if u64::from(area.width) * u64::from(area.height) > self.max_pixels {
            return Err(Error::TooLarge { width: area.width, height: area.height });
        }
        let local = read_palette(&mut r, descriptor.flags)?;
        let palette = local.as_ref().or(self.palette.as_ref()).ok_or(Error::Invalid("GIF sin paleta"))?;
        let min_code_size = r.u8()?;
        let packed = read_sub_blocks(&mut r);
        self.pos = r.pos();

        let pixels = area.width as usize * area.height as usize;
        let mut indices = vec![0; pixels];
        let decoded = lzw::decode(&packed, min_code_size, &mut indices)?;
        let complete = decoded == pixels;
        if decoded == 0 && pixels > 0 {
            return Err(Error::Truncated);
        }

        // Un índice que se sale de la paleta es negro.
        let mut colors = [[0, 0, 0, 255]; 256];
        for (slot, &[r, g, b]) in colors.iter_mut().zip(palette) {
            *slot = [r, g, b, 255];
        }
        if let Some(index) = control.transparent {
            colors[usize::from(index)] = [0; 4];
        }
        let mut image = Image::new(area.width, area.height);
        if pixels > 0 {
            let interlaced = descriptor.flags & 0x40 != 0;
            for (i, row) in indices[..decoded].chunks(area.width as usize).enumerate() {
                let y = if interlaced { interlaced_row(i as u32, area.height) } else { i as u32 };
                let start = y as usize * area.width as usize;
                let line = &mut image.data_mut().as_chunks_mut::<4>().0[start..][..row.len()];
                for (pixel, &index) in line.iter_mut().zip(row) {
                    *pixel = colors[usize::from(index)];
                }
            }
        }
        Ok(Some(RawFrame {
            image,
            area,
            duration: frame_duration(u64::from(control.centiseconds) * 10),
            dispose: control.dispose,
            blend: Blend::Over,
            complete,
        }))
    }

    fn extension(&mut self, label: u8, r: &mut Reader, control: &mut Control) {
        let body = read_sub_blocks(r);
        match (label, &body[..]) {
            (GRAPHIC_CONTROL, &[flags, low, high, transparent, ..]) => {
                *control = Control {
                    // Los valores 4 en adelante no significan nada. El 4 lo escribían programas que querían decir 3.
                    dispose: match (flags >> 2) & 7 {
                        2 => Dispose::Clear,
                        3 | 4 => Dispose::Restore,
                        _ => Dispose::Keep,
                    },
                    centiseconds: u16::from_le_bytes([low, high]),
                    transparent: (flags & 1 != 0).then_some(transparent),
                };
            }
            (APPLICATION, body) => {
                let Some((name, rest)) = body.split_at_checked(11) else { return };
                if let (b"NETSCAPE2.0" | b"ANIMEXTS1.0", &[1, low, high, ..]) = (name, rest) {
                    // El archivo dice cuántas veces se repite, además de la primera.
                    self.plays = match u16::from_le_bytes([low, high]) {
                        0 => None,
                        n => Some(u32::from(n) + 1),
                    };
                }
            }
            _ => {}
        }
    }
}

fn read_palette(r: &mut Reader, flags: u8) -> Result<Option<Palette>> {
    if flags & 0x80 == 0 {
        return Ok(None);
    }
    let colors = r.take(3 << ((flags & 7) + 1))?;
    Ok(Some(colors.as_chunks().0.to_vec()))
}

/// Une los bloques de hasta 255 bytes en que se reparten los datos. Si el archivo está cortado, lo que haya.
fn read_sub_blocks(r: &mut Reader) -> Vec<u8> {
    let mut out = Vec::new();
    while let Ok(len @ 1..) = r.u8() {
        out.extend_from_slice(r.take_up_to(len.into()));
    }
    out
}

/// En qué fila cae la `i`-ésima de un fotograma entrelazado: primero una de cada ocho, y luego se van rellenando los huecos.
fn interlaced_row(mut i: u32, height: u32) -> u32 {
    for (start, step) in [(0, 8), (4, 8), (2, 4), (1, 2)] {
        let rows = height.saturating_sub(start).div_ceil(step);
        if i < rows {
            return start + i * step;
        }
        i -= rows;
    }
    unreachable!("las cuatro pasadas cubren todas las filas")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn el_entrelazado_cubre_cada_fila_una_vez() {
        for height in 1..40 {
            let mut rows: Vec<u32> = (0..height).map(|i| interlaced_row(i, height)).collect();
            rows.sort_unstable();
            assert!(rows.into_iter().eq(0..height));
        }
        assert_eq!([0, 1, 2, 3, 4, 5].map(|i| interlaced_row(i, 10)), [0, 8, 4, 2, 6, 1]);
    }
}
