//! Escritura de PNG.

use std::collections::HashMap;

use faro_base::Image;
use faro_compress::{Crc32, deflate::Level, zlib};

use super::filter::paeth;

/// Codifica una imagen con el esfuerzo normal.
pub fn encode(image: &Image) -> Vec<u8> {
    encode_with(image, Level::Default)
}

/// Codifica una imagen. Elige el tipo de color más pequeño que la guarda sin perder nada: paleta, gris, RGB o RGBA.
///
/// Los píxeles vuelven a salir idénticos, incluido el color de los transparentes.
pub fn encode_with(image: &Image, level: Level) -> Vec<u8> {
    let encoding = Encoding::choose(image);
    let mut out = b"\x89PNG\r\n\x1a\n".to_vec();

    let mut header = Vec::with_capacity(13);
    header.extend_from_slice(&image.width().to_be_bytes());
    header.extend_from_slice(&image.height().to_be_bytes());
    let (color, depth) = encoding.color_type();
    header.extend_from_slice(&[depth, color, 0, 0, 0]);
    write_chunk(&mut out, b"IHDR", &header);
    if let Encoding::Palette { colors, .. } = &encoding {
        let rgb: Vec<u8> = colors.iter().flat_map(|c| [c[0], c[1], c[2]]).collect();
        write_chunk(&mut out, b"PLTE", &rgb);
        // Los transparentes van delante, así que basta con guardar la opacidad de esos.
        let alpha: Vec<u8> = colors.iter().map(|c| c[3]).take_while(|&a| a != 255).collect();
        if !alpha.is_empty() {
            write_chunk(&mut out, b"tRNS", &alpha);
        }
    }
    write_chunk(&mut out, b"IDAT", &zlib::compress(&encoding.filtered_rows(image), level));
    write_chunk(&mut out, b"IEND", &[]);
    out
}

fn write_chunk(out: &mut Vec<u8>, kind: &[u8; 4], data: &[u8]) {
    out.extend_from_slice(&(data.len() as u32).to_be_bytes());
    out.extend_from_slice(kind);
    out.extend_from_slice(data);
    let mut sum = Crc32::new();
    sum.update(kind);
    sum.update(data);
    out.extend_from_slice(&sum.value().to_be_bytes());
}

/// Cómo se guarda cada píxel.
enum Encoding {
    Palette { colors: Vec<[u8; 4]>, index: HashMap<[u8; 4], u8>, depth: u8 },
    Gray,
    GrayAlpha,
    Rgb,
    Rgba,
}

impl Encoding {
    fn choose(image: &Image) -> Encoding {
        let pixels = image.data().as_chunks::<4>().0;
        let opaque = image.is_opaque();
        let gray = pixels.iter().all(|&[r, g, b, _]| r == g && g == b);
        let mut colors: HashMap<[u8; 4], u8> = HashMap::new();
        for pixel in pixels {
            if !colors.contains_key(pixel) {
                if colors.len() == 256 {
                    return match (gray, opaque) {
                        (true, true) => Encoding::Gray,
                        (true, false) => Encoding::GrayAlpha,
                        (false, true) => Encoding::Rgb,
                        (false, false) => Encoding::Rgba,
                    };
                }
                colors.insert(*pixel, 0);
            }
        }
        if gray && opaque && colors.len() > 16 {
            return Encoding::Gray;
        }
        // Orden fijo: el mismo dibujo da siempre el mismo archivo.
        let mut list: Vec<[u8; 4]> = colors.keys().copied().collect();
        list.sort_unstable_by_key(|&[r, g, b, a]| (a, r, g, b));
        for (i, color) in list.iter().enumerate() {
            colors.insert(*color, i as u8);
        }
        let depth = match list.len() {
            0..=2 => 1,
            3..=4 => 2,
            5..=16 => 4,
            _ => 8,
        };
        Encoding::Palette { colors: list, index: colors, depth }
    }

    /// El tipo de color y los bits por canal de la cabecera.
    fn color_type(&self) -> (u8, u8) {
        match self {
            Encoding::Gray => (0, 8),
            Encoding::Rgb => (2, 8),
            Encoding::Palette { depth, .. } => (3, *depth),
            Encoding::GrayAlpha => (4, 8),
            Encoding::Rgba => (6, 8),
        }
    }

    fn pack_row(&self, row: &[u8], out: &mut Vec<u8>) {
        out.clear();
        let pixels = row.as_chunks::<4>().0;
        match self {
            Encoding::Gray => out.extend(pixels.iter().map(|p| p[0])),
            Encoding::GrayAlpha => out.extend(pixels.iter().flat_map(|p| [p[0], p[3]])),
            Encoding::Rgb => out.extend(pixels.iter().flat_map(|p| [p[0], p[1], p[2]])),
            Encoding::Rgba => out.extend_from_slice(row),
            Encoding::Palette { index, depth, .. } => {
                for group in pixels.chunks(usize::from(8 / depth)) {
                    let byte = group.iter().fold(0u16, |byte, pixel| byte << depth | u16::from(index[pixel]));
                    // Al final de la fila pueden sobrar bits.
                    let missing = 8 - group.len() as u8 * depth;
                    out.push((byte << missing) as u8);
                }
            }
        }
    }

    /// Todas las filas con el filtro que mejor le va a cada una.
    fn filtered_rows(&self, image: &Image) -> Vec<u8> {
        let distance = match self {
            Encoding::Gray | Encoding::Palette { .. } => 1,
            Encoding::GrayAlpha => 2,
            Encoding::Rgb => 3,
            Encoding::Rgba => 4,
        };
        // Los índices de una paleta no se parecen a los de al lado aunque sus colores sí: filtrarlos los estropea.
        let filters = if matches!(self, Encoding::Palette { .. }) { 0..=0 } else { 0..=4u8 };
        let (mut out, mut row, mut above) = (Vec::new(), Vec::new(), Vec::new());
        let (mut best, mut candidate) = (Vec::new(), Vec::new());
        for y in 0..image.height() {
            self.pack_row(image.row(y), &mut row);
            above.resize(row.len(), 0);
            let mut lowest = u64::MAX;
            for kind in filters.clone() {
                apply_filter(kind, distance, &row, &above, &mut candidate);
                // La regla práctica de la norma: cuanto más cerca de cero están las diferencias, mejor se comprimen.
                let cost = candidate.iter().map(|&b| u64::from((b as i8).unsigned_abs())).sum();
                if cost < lowest {
                    lowest = cost;
                    std::mem::swap(&mut best, &mut candidate);
                    out.truncate(y as usize * (row.len() + 1));
                    out.push(kind);
                }
            }
            out.extend_from_slice(&best);
            std::mem::swap(&mut row, &mut above);
        }
        out
    }
}

/// Resta a cada byte la predicción del filtro.
fn apply_filter(kind: u8, n: usize, row: &[u8], above: &[u8], out: &mut Vec<u8>) {
    out.clear();
    let left = |i: usize| if i >= n { row[i - n] } else { 0 };
    let corner = |i: usize| if i >= n { above[i - n] } else { 0 };
    match kind {
        0 => out.extend_from_slice(row),
        1 => out.extend((0..row.len()).map(|i| row[i].wrapping_sub(left(i)))),
        2 => out.extend(row.iter().zip(above).map(|(&x, &b)| x.wrapping_sub(b))),
        3 => out.extend((0..row.len()).map(|i| row[i].wrapping_sub(left(i).midpoint(above[i])))),
        _ => out.extend((0..row.len()).map(|i| row[i].wrapping_sub(paeth(left(i), above[i], corner(i))))),
    }
}
