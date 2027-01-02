//! WebP con pérdidas: un fotograma clave de VP8 (RFC 6386).

mod bits;
mod filter;
mod output;
mod predict;
mod tables;

use faro_base::Image;

use self::bits::BoolReader;
use self::filter::{Plane, Strength, filter_block};
use self::output::{Planes, to_rgba};
use self::predict::{Mode, STRIDE, SubMode, U, V, Work, Y, inverse_walsh_hadamard};
use self::tables::{AC_STEPS, BLOCK_MODES, COEFFICIENT_UPDATES, COEFFICIENTS, DC_STEPS};
use crate::{Error, Result};

const FRAME_HEADER: usize = 10;

pub(super) fn dimensions(data: &[u8]) -> Result<(u32, u32)> {
    let &[tag, _, _, a, b, c, wl, wh, hl, hh] = data.first_chunk::<FRAME_HEADER>().ok_or(Error::Truncated)?;
    if tag & 1 != 0 || [a, b, c] != [0x9d, 0x01, 0x2a] {
        return Err(Error::Invalid("cabecera de WebP con pérdidas"));
    }
    // Los dos bits altos piden ampliar la imagen al enseñarla; nadie los usa.
    let size = |low, high| u32::from(u16::from_le_bytes([low, high]) & 0x3fff);
    let (width, height) = (size(wl, wh), size(hl, hh));
    if width == 0 || height == 0 { Err(Error::Invalid("mide cero píxeles")) } else { Ok((width, height)) }
}

/// Decodifica la imagen, opaca, y dice cuántas filas hay de verdad.
pub(super) fn decode(data: &[u8]) -> Result<(Image, usize)> {
    let (width, height) = dimensions(data)?;
    let (decoder, blocks_done) = read(data, width, height)?;
    let rows = (blocks_done * 16).min(height as usize);
    let mut image = Image::new(width, height);
    to_rgba(&decoder.planes, &mut image, rows);
    Ok((image, rows))
}

/// Si se va a poder leer al menos la primera fila de bloques.
pub(super) fn has_first_row(data: &[u8]) -> bool {
    dimensions(data).is_ok_and(|(width, _)| read(data, width, 1).is_ok_and(|(_, done)| done > 0))
}

/// Lee las filas que hagan falta para llegar a esa altura, y dice cuántas de bloques han salido.
fn read(data: &[u8], width: u32, height: u32) -> Result<(Decoder, usize)> {
    let first_len = (u32::from_le_bytes([data[0], data[1], data[2], 0]) >> 5) as usize;
    let body = &data[FRAME_HEADER..];
    let (first, rest) = body.split_at(first_len.min(body.len()));
    let mut r = BoolReader::new(first);
    let header = Header::read(&mut r)?;
    let partitions = split_partitions(rest, header.partitions)?;
    let mut decoder = Decoder::new(header, width as usize, height as usize);
    let blocks_done = decoder.run(&mut r, partitions);
    Ok((decoder, blocks_done))
}

/// Los coeficientes van en una o varias partes, una de cada tantas filas, para poder decodificarlas en paralelo. Delante, sus tamaños.
fn split_partitions(data: &[u8], count: usize) -> Result<Vec<BoolReader<'_>>> {
    let (sizes, mut rest) = data.split_at_checked(3 * (count - 1)).ok_or(Error::Truncated)?;
    let mut partitions = Vec::with_capacity(count);
    for &[a, b, c] in sizes.as_chunks::<3>().0 {
        let (part, after) = rest.split_at((u32::from_le_bytes([a, b, c, 0]) as usize).min(rest.len()));
        partitions.push(BoolReader::new(part));
        rest = after;
    }
    partitions.push(BoolReader::new(rest));
    Ok(partitions)
}

/// Un paso de cuantización para el coeficiente continuo y otro para los alternos.
type Steps = [i32; 2];

/// Lo que comparten los macrobloques de un segmento.
#[derive(Debug, Clone, Copy, Default)]
struct Segment {
    luma: Steps,
    /// Los continuos del brillo, cuando van aparte.
    luma_dc: Steps,
    chroma: Steps,
    /// Filtro de los macrobloques con una predicción para todo, y de los que tienen una por bloque.
    strength: [Strength; 2],
}

/// Probabilidades de los coeficientes: por tipo de bloque, banda y contexto.
type Coefficients = [[[[u8; 11]; 3]; 8]; 4];

struct Header {
    segments: [Segment; 4],
    /// Con qué probabilidades se lee el segmento de cada macrobloque, si cambia de uno a otro.
    segment_map: Option<[u8; 3]>,
    simple_filter: bool,
    filters: bool,
    partitions: usize,
    coefficients: Box<Coefficients>,
    /// Probabilidad de que un macrobloque tenga coeficientes, si se dice.
    skip: Option<u8>,
}

impl Header {
    fn read(r: &mut BoolReader) -> Result<Header> {
        // Espacio de color y si hay que recortar: solo existe un valor de cada en la práctica.
        r.number(2);

        let (mut segmented, mut absolute, mut segment_map) = (false, false, None);
        let (mut quantizers, mut levels) = ([0; 4], [0; 4]);
        if r.flag() {
            segmented = true;
            let has_map = r.flag();
            if r.flag() {
                absolute = r.flag();
                quantizers = std::array::from_fn(|_| r.optional(7));
                levels = std::array::from_fn(|_| r.optional(6));
            }
            if has_map {
                segment_map = Some(std::array::from_fn(|_| if r.flag() { r.number(8) as u8 } else { 255 }));
            }
        }

        let simple_filter = r.flag();
        let level = r.number(6);
        let sharpness = r.number(3);
        // Ajustes por tipo de macrobloque. En una imagen fija solo cuentan el primero de cada grupo.
        let (mut frame_delta, mut mode_delta) = (0, 0);
        let adjusts = r.flag();
        if adjusts && r.flag() {
            let deltas: [i32; 8] = std::array::from_fn(|_| r.optional(6));
            (frame_delta, mode_delta) = (deltas[0], deltas[4]);
        }

        let partitions = 1 << r.number(2);
        let base = r.number(7);
        let [luma_dc, second_dc, second_ac, chroma_dc, chroma_ac] = std::array::from_fn(|_| r.optional(4));
        // Si estas probabilidades valen para los fotogramas siguientes: no los hay.
        r.flag();
        let mut coefficients = Box::new(COEFFICIENTS);
        for (kind, updates) in coefficients.iter_mut().zip(&COEFFICIENT_UPDATES) {
            for (slot, &update) in
                kind.as_flattened_mut().as_flattened_mut().iter_mut().zip(updates.as_flattened().as_flattened())
            {
                if r.bit(update) {
                    *slot = r.number(8) as u8;
                }
            }
        }
        let skip = r.flag().then(|| r.number(8) as u8);
        if r.is_starved() {
            return Err(Error::Truncated);
        }

        let segments = std::array::from_fn(|i| {
            let own = |values: [i32; 4], base: i32| match (segmented, absolute) {
                (false, _) => base,
                (true, true) => values[i],
                (true, false) => base + values[i],
            };
            let q = own(quantizers, base);
            let dc = |delta: i32, max: i32| i32::from(DC_STEPS[(q + delta).clamp(0, max) as usize]);
            let ac = |delta: i32| i32::from(AC_STEPS[(q + delta).clamp(0, 127) as usize]);
            let level = own(levels, level);
            let strength = |inner: bool| {
                let adjusted = if adjusts { level + frame_delta + if inner { mode_delta } else { 0 } } else { level };
                filter_strength(adjusted.clamp(0, 63), sharpness, inner)
            };
            Segment {
                luma: [dc(luma_dc, 127), ac(0)],
                luma_dc: [dc(second_dc, 127) * 2, ((ac(second_ac) * 101_581) >> 16).max(8)],
                chroma: [dc(chroma_dc, 117), ac(chroma_ac)],
                strength: [strength(false), strength(true)],
            }
        });
        Ok(Header { segments, segment_map, simple_filter, filters: level > 0, partitions, coefficients, skip })
    }
}

fn filter_strength(level: i32, sharpness: i32, inner: bool) -> Strength {
    if level == 0 {
        return Strength { inner, ..Strength::default() };
    }
    let mut interior = level;
    if sharpness > 0 {
        interior = (interior >> if sharpness > 4 { 2 } else { 1 }).min(9 - sharpness);
    }
    let interior = interior.max(1);
    let detail = match level {
        40.. => 2,
        15.. => 1,
        _ => 0,
    };
    Strength { limit: 2 * level + interior, interior, detail, inner }
}

/// Lo que se lee de un macrobloque antes que sus coeficientes.
#[derive(Debug, Clone, Copy)]
struct Block {
    segment: usize,
    skip: bool,
    luma: Luma,
    chroma: Mode,
}

#[derive(Debug, Clone, Copy)]
enum Luma {
    Whole(Mode),
    /// Una predicción por cada bloque de 4×4.
    Split([SubMode; 16]),
}

/// Qué bloques de los vecinos tenían coeficientes: es el contexto para leer los siguientes.
#[derive(Debug, Clone, Copy, Default)]
struct NonZero {
    luma: [bool; 4],
    chroma: [[bool; 2]; 2],
    luma_dc: bool,
}

struct Decoder {
    header: Header,
    /// Macrobloques a lo ancho y a lo alto.
    wide: usize,
    high: usize,
    planes: Planes,
    /// Predicciones de los bloques de encima, cuatro por macrobloque.
    modes_above: Vec<SubMode>,
    nonzero_above: Vec<NonZero>,
    strengths: Vec<Strength>,
    work: Work,
}

impl Decoder {
    fn new(header: Header, width: usize, height: usize) -> Decoder {
        let (wide, high) = (width.div_ceil(16), height.div_ceil(16));
        let blocks = wide * high;
        Decoder {
            header,
            wide,
            high,
            planes: Planes {
                y: vec![0; blocks * 256],
                u: vec![0; blocks * 64],
                v: vec![0; blocks * 64],
                stride: wide * 16,
            },
            modes_above: vec![SubMode::Dc; wide * 4],
            nonzero_above: vec![NonZero::default(); wide],
            strengths: vec![Strength::default(); blocks],
            work: Work::new(),
        }
    }

    /// Decodifica todas las filas de macrobloques que se pueda y las filtra. Devuelve cuántas.
    fn run(&mut self, r: &mut BoolReader, mut partitions: Vec<BoolReader>) -> usize {
        let count = partitions.len();
        let mut done = 0;
        for y in 0..self.high {
            let tokens = &mut partitions[y % count];
            let mut modes_left = [SubMode::Dc; 4];
            let mut nonzero_left = NonZero::default();
            for x in 0..self.wide {
                let block = self.read_modes(r, x, &mut modes_left);
                let mut coefficients = [[0i16; 16]; 24];
                let any = self.read_coefficients(tokens, &block, x, &mut nonzero_left, &mut coefficients);
                let split = matches!(block.luma, Luma::Split(_));
                let mut strength = self.header.segments[block.segment].strength[usize::from(split)];
                strength.inner |= any;
                self.strengths[y * self.wide + x] = strength;
                self.reconstruct(&block, x, y, &coefficients);
            }
            if r.is_starved() || tokens.is_starved() {
                break;
            }
            done += 1;
        }
        // La predicción usa las muestras sin filtrar, así que el filtro va al final.
        if self.header.filters {
            self.filter(done);
        }
        done
    }

    fn read_modes(&mut self, r: &mut BoolReader, x: usize, left: &mut [SubMode; 4]) -> Block {
        let segment = match self.header.segment_map {
            Some([a, b, c]) => match r.bit(a) {
                false => usize::from(r.bit(b)),
                true => 2 + usize::from(r.bit(c)),
            },
            None => 0,
        };
        let skip = self.header.skip.is_some_and(|p| r.bit(p));
        let above = &mut self.modes_above[x * 4..][..4];
        let luma = if r.bit(145) {
            let mode = match r.bit(156) {
                true => {
                    if r.bit(128) {
                        Mode::TrueMotion
                    } else {
                        Mode::Horizontal
                    }
                }
                false => {
                    if r.bit(163) {
                        Mode::Vertical
                    } else {
                        Mode::Dc
                    }
                }
            };
            // Para los vecinos cuenta como si todos sus bloques usaran la predicción equivalente.
            let same = match mode {
                Mode::Dc => SubMode::Dc,
                Mode::TrueMotion => SubMode::TrueMotion,
                Mode::Vertical => SubMode::Vertical,
                Mode::Horizontal => SubMode::Horizontal,
            };
            above.fill(same);
            left.fill(same);
            Luma::Whole(mode)
        } else {
            let mut modes = [SubMode::Dc; 16];
            for (row, left) in modes.as_chunks_mut::<4>().0.iter_mut().zip(left) {
                for (mode, above) in row.iter_mut().zip(above.iter_mut()) {
                    *mode = read_sub_mode(r, &BLOCK_MODES[*above as usize][*left as usize]);
                    (*above, *left) = (*mode, *mode);
                }
            }
            Luma::Split(modes)
        };
        let chroma = if !r.bit(142) {
            Mode::Dc
        } else if !r.bit(114) {
            Mode::Vertical
        } else if r.bit(183) {
            Mode::TrueMotion
        } else {
            Mode::Horizontal
        };
        Block { segment, skip, luma, chroma }
    }

    /// Lee los coeficientes de los 24 bloques, ya multiplicados por su paso. Devuelve si había alguno.
    fn read_coefficients(
        &mut self,
        r: &mut BoolReader,
        block: &Block,
        x: usize,
        left: &mut NonZero,
        out: &mut [[i16; 16]; 24],
    ) -> bool {
        let above = &mut self.nonzero_above[x];
        let split = matches!(block.luma, Luma::Split(_));
        if block.skip {
            // Los continuos aparte solo existen en los de una predicción: los demás no cambian ese contexto.
            let keep = |old: NonZero| NonZero { luma_dc: split && old.luma_dc, ..NonZero::default() };
            (*above, *left) = (keep(*above), keep(*left));
            return false;
        }
        let segment = &self.header.segments[block.segment];
        let tables = &self.header.coefficients;
        let mut any = false;
        let (mut kind, mut first) = (3, 0);
        if !split {
            let mut values = [0; 16];
            let context = usize::from(above.luma_dc) + usize::from(left.luma_dc);
            let last = read_block(r, &tables[1], context, segment.luma_dc, 0, &mut values);
            (above.luma_dc, left.luma_dc) = (last > 0, last > 0);
            for (block, dc) in out.iter_mut().zip(inverse_walsh_hadamard(&values)) {
                block[0] = dc;
            }
            (kind, first) = (0, 1);
        }
        let mut read = |above: &mut bool, left: &mut bool, kind: usize, steps, first, out: &mut [i16; 16]| {
            let context = usize::from(*above) + usize::from(*left);
            let last = read_block(r, &tables[kind], context, steps, first, out);
            (*above, *left) = (last > first, last > first);
            // Los de una predicción traen el continuo aparte: ya está puesto y también cuenta.
            any |= last > 1 || out[0] != 0;
        };
        for (y, left) in left.luma.iter_mut().enumerate() {
            for (x, above) in above.luma.iter_mut().enumerate() {
                read(above, left, kind, segment.luma, first, &mut out[y * 4 + x]);
            }
        }
        for plane in 0..2 {
            for (y, left) in left.chroma[plane].iter_mut().enumerate() {
                for (x, above) in above.chroma[plane].iter_mut().enumerate() {
                    read(above, left, 2, segment.chroma, 0, &mut out[16 + plane * 4 + y * 2 + x]);
                }
            }
        }
        any
    }

    /// Predice el macrobloque, le suma los coeficientes y lo copia a su sitio.
    fn reconstruct(&mut self, block: &Block, x: usize, y: usize, coefficients: &[[i16; 16]; 24]) {
        self.load_borders(x, y);
        let work = &mut self.work;
        let (has_above, has_left) = (y > 0, x > 0);
        let sub_block = |i: usize| Y + (i / 4) * 4 * STRIDE + (i % 4) * 4;
        let add = |work: &mut Work, at: usize, values: &[i16; 16]| {
            if values.iter().any(|&v| v != 0) {
                work.add_residual(at, values);
            }
        };
        match block.luma {
            Luma::Whole(mode) => {
                work.predict::<16>(Y, mode, has_above, has_left);
                (0..16).for_each(|i| add(work, sub_block(i), &coefficients[i]));
            }
            Luma::Split(modes) => {
                for (i, mode) in modes.into_iter().enumerate() {
                    work.predict_sub_block(sub_block(i), mode);
                    add(work, sub_block(i), &coefficients[i]);
                }
            }
        }
        for (plane, at) in [(0, U), (1, V)] {
            work.predict::<8>(at, block.chroma, has_above, has_left);
            for i in 0..4 {
                add(work, at + (i / 2) * 4 * STRIDE + (i % 2) * 4, &coefficients[16 + plane * 4 + i]);
            }
        }
        let stride = self.planes.stride;
        for (samples, at, size) in [(&mut self.planes.y, Y, 16), (&mut self.planes.u, U, 8), (&mut self.planes.v, V, 8)]
        {
            let stride = stride / 16 * size;
            for row in 0..size {
                let to = (y * size + row) * stride + x * size;
                samples[to..to + size].copy_from_slice(&work.samples[at + row * STRIDE..][..size]);
            }
        }
    }

    /// Pone alrededor del macrobloque las muestras vecinas. Fuera de la imagen valen 127 por arriba y 129 por la izquierda.
    fn load_borders(&mut self, x: usize, y: usize) {
        let work = &mut self.work.samples;
        let stride = self.planes.stride;
        for (samples, at, size) in [(&self.planes.y, Y, 16), (&self.planes.u, U, 8), (&self.planes.v, V, 8)] {
            let stride = stride / 16 * size;
            let start = y * size * stride + x * size;
            for row in 0..size {
                work[at + row * STRIDE - 1] = if x > 0 { samples[start + row * stride - 1] } else { 129 };
            }
            let above = &mut work[at - STRIDE - 1..][..size + 1];
            if y > 0 {
                above[0] = if x > 0 { samples[start - stride - 1] } else { 129 };
                above[1..].copy_from_slice(&samples[start - stride..][..size]);
            } else {
                above.fill(127);
            }
        }
        // Los bloques de la derecha predicen también con las cuatro muestras siguientes de la fila de encima, que son del macrobloque
        // vecino. Las usan los cuatro, también los de abajo, porque el de la derecha aún no existe.
        let after: [u8; 4] = if y == 0 {
            [127; 4]
        } else {
            let row = &self.planes.y[(y * 16 - 1) * stride..][..stride];
            match row.get(x * 16 + 16..x * 16 + 20) {
                Some(next) => [next[0], next[1], next[2], next[3]],
                None => [row[x * 16 + 15]; 4],
            }
        };
        for row in [0, 4, 8, 12] {
            work[Y + row * STRIDE - STRIDE + 16..][..4].copy_from_slice(&after);
        }
    }

    fn filter(&mut self, rows: usize) {
        let Planes { y, u, v, stride } = &mut self.planes;
        let simple = self.header.simple_filter;
        let mut luma = Plane { samples: y, stride: *stride };
        let mut chroma = [u, v].map(|samples| Plane { samples, stride: *stride / 2 });
        for row in 0..rows {
            for column in 0..self.wide {
                let strength = self.strengths[row * self.wide + column];
                filter_block(&mut luma, column, row, 16, simple, strength);
                // El filtro sencillo no toca el color.
                if !simple {
                    chroma.iter_mut().for_each(|plane| filter_block(plane, column, row, 8, simple, strength));
                }
            }
        }
    }
}

/// Recorre el árbol de predicciones de 4×4 (sección 11.2).
fn read_sub_mode(r: &mut BoolReader, p: &[u8; 9]) -> SubMode {
    if !r.bit(p[0]) {
        SubMode::Dc
    } else if !r.bit(p[1]) {
        SubMode::TrueMotion
    } else if !r.bit(p[2]) {
        SubMode::Vertical
    } else if !r.bit(p[3]) {
        if !r.bit(p[4]) {
            SubMode::Horizontal
        } else if !r.bit(p[5]) {
            SubMode::RightDown
        } else {
            SubMode::VerticalRight
        }
    } else if !r.bit(p[6]) {
        SubMode::LeftDown
    } else if !r.bit(p[7]) {
        SubMode::VerticalLeft
    } else if !r.bit(p[8]) {
        SubMode::HorizontalDown
    } else {
        SubMode::HorizontalUp
    }
}

/// Lee un bloque de coeficientes desde el número `first` (sección 13). Devuelve uno más que el último que no es cero, o `first` si
/// no hay ninguno.
fn read_block(
    r: &mut BoolReader,
    probabilities: &[[[u8; 11]; 3]; 8],
    context: usize,
    steps: Steps,
    first: usize,
    out: &mut [i16; 16],
) -> usize {
    /// Los coeficientes se agrupan en ocho bandas con probabilidades parecidas. Hay uno de más para poder mirar siempre el siguiente.
    const BANDS: [usize; 17] = [0, 1, 2, 3, 6, 4, 5, 6, 6, 6, 6, 6, 6, 6, 6, 7, 0];
    const ZIGZAG: [usize; 16] = [0, 1, 4, 8, 5, 2, 3, 6, 9, 12, 13, 10, 7, 11, 14, 15];
    let mut n = first;
    let mut p = &probabilities[BANDS[n]][context];
    while n < 16 {
        if !r.bit(p[0]) {
            return n;
        }
        // Tras un cero no se pregunta si se ha acabado: el último nunca es cero.
        while !r.bit(p[1]) {
            n += 1;
            if n == 16 {
                return 16;
            }
            p = &probabilities[BANDS[n]][0];
        }
        let next = &probabilities[BANDS[n + 1]];
        let value = if r.bit(p[2]) {
            let value = read_large_value(r, p);
            p = &next[2];
            value
        } else {
            p = &next[1];
            1
        };
        let value = if r.flag() { -value } else { value };
        out[ZIGZAG[n]] = (value * steps[usize::from(n > 0)]) as i16;
        n += 1;
    }
    16
}

/// Un coeficiente de dos o más.
fn read_large_value(r: &mut BoolReader, p: &[u8; 11]) -> i32 {
    if !r.bit(p[3]) {
        return if r.bit(p[4]) { 3 + i32::from(r.bit(p[5])) } else { 2 };
    }
    if !r.bit(p[6]) {
        return if r.bit(p[7]) {
            7 + 2 * i32::from(r.bit(165)) + i32::from(r.bit(145))
        } else {
            5 + i32::from(r.bit(159))
        };
    }
    // Los grandes: una categoría y sus bits, cada uno con su probabilidad.
    const CATEGORIES: [&[u8]; 4] = [
        &[173, 148, 140],
        &[176, 155, 140, 135],
        &[180, 157, 141, 134, 130],
        &[254, 254, 243, 230, 196, 177, 153, 140, 133, 130, 129],
    ];
    let high = r.bit(p[8]);
    let category = 2 * usize::from(high) + usize::from(r.bit(p[9 + usize::from(high)]));
    let extra = CATEGORIES[category].iter().fold(0, |value, &p| value << 1 | i32::from(r.bit(p)));
    3 + (8 << category) + extra
}
