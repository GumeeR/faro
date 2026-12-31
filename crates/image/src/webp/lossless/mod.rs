//! WebP sin pérdidas (VP8L): predicción, paletas y copias, todo con códigos de Huffman.
//!
//! Los píxeles se manejan como enteros ARGB de 32 bits, que es como los define el formato.

mod codes;
mod transform;

use faro_base::Image;

use self::codes::{BitReader, Codes, ColorCache};
use self::transform::Transform;
use crate::{Error, Result};

const SIGNATURE: u8 = 0x2f;

/// Ancho y alto de la cabecera de cinco bytes.
pub(super) fn dimensions(data: &[u8]) -> Result<(u32, u32)> {
    let &[signature, a, b, c, d] = data.first_chunk::<5>().ok_or(Error::Truncated)?;
    let bits = u32::from_le_bytes([a, b, c, d]);
    if signature != SIGNATURE || bits >> 29 != 0 {
        return Err(Error::Invalid("cabecera de WebP sin pérdidas"));
    }
    Ok(((bits & 0x3fff) + 1, (bits >> 14 & 0x3fff) + 1))
}

/// Decodifica la imagen y dice cuántas filas hay de verdad: menos que el alto si los datos están cortados.
pub(super) fn decode(data: &[u8], width: u32, height: u32) -> Result<(Image, usize)> {
    let mut image = Image::new(width, height);
    let (pixels, rows) = decode_argb(data.get(5..).unwrap_or(&[]), width as usize, height as usize)?;
    for (out, argb) in image.data_mut().as_chunks_mut::<4>().0.iter_mut().zip(pixels) {
        let [a, r, g, b] = argb.to_be_bytes();
        *out = [r, g, b, a];
    }
    Ok((image, rows))
}

/// Un plano de opacidad: una imagen sin cabecera con los valores en el verde.
pub(super) fn decode_alpha(data: &[u8], width: u32, height: u32) -> Result<Vec<u8>> {
    let (pixels, rows) = decode_argb(data, width as usize, height as usize)?;
    if rows < height as usize {
        return Err(Error::Truncated);
    }
    Ok(pixels.into_iter().map(|argb| (argb >> 8) as u8).collect())
}

fn decode_argb(data: &[u8], width: usize, height: usize) -> Result<(Vec<u32>, usize)> {
    let mut r = BitReader::new(data);
    let mut transforms: Vec<Transform> = Vec::new();
    let mut packed_width = width;
    while r.take(1) == 1 {
        let transform = Transform::read(&mut r, packed_width, height)?;
        if transforms.iter().any(|t| t.kind() == transform.kind()) {
            return Err(Error::Invalid("transformación de WebP repetida"));
        }
        packed_width = transform.packed_width(packed_width);
        transforms.push(transform);
    }
    let (mut pixels, done) = decode_entropy_image(&mut r, packed_width, height, true)?;
    // Lo que sobra tras la última fila completa no se puede deshacer.
    let rows = done / packed_width;
    pixels.truncate(rows * packed_width);
    for transform in transforms.iter().rev() {
        pixels = transform.undo(pixels, rows);
    }
    Ok((pixels, rows))
}

/// Una imagen auxiliar de las que describen transformaciones y códigos. Tiene que estar entera.
fn decode_sub_image(r: &mut BitReader, width: usize, height: usize) -> Result<Vec<u32>> {
    let (pixels, done) = decode_entropy_image(r, width, height, false)?;
    if done < width * height { Err(Error::Truncated) } else { Ok(pixels) }
}

/// Qué código toca en cada parte de la imagen.
struct CodeMap {
    /// Lado de los cuadros, en potencias de dos.
    bits: u32,
    wide: usize,
    groups: Vec<u16>,
}

/// Literales, copias y colores recientes. Devuelve los píxeles y cuántos se han leído.
fn decode_entropy_image(r: &mut BitReader, width: usize, height: usize, is_main: bool) -> Result<(Vec<u32>, usize)> {
    let cache_bits = match r.take(1) {
        0 => 0,
        _ => match r.take(4) {
            bits @ 1..=11 => bits,
            _ => return Err(Error::Invalid("memoria de colores de WebP")),
        },
    };
    let mut cache = ColorCache::new(cache_bits);
    let mut map = None;
    let mut group_count = 1;
    if is_main && r.take(1) == 1 {
        let bits = r.take(3) + 2;
        let wide = width.div_ceil(1 << bits);
        let groups: Vec<u16> =
            decode_sub_image(r, wide, height.div_ceil(1 << bits))?.into_iter().map(|argb| (argb >> 8) as u16).collect();
        group_count = usize::from(groups.iter().copied().max().unwrap_or(0)) + 1;
        map = Some(CodeMap { bits, wide, groups });
    }
    // Hay archivos que declaran miles de códigos y usan unos pocos: los demás se leen, pero no se guardan.
    let mut used = vec![map.is_none(); group_count];
    if let Some(map) = &map {
        map.groups.iter().for_each(|&g| used[usize::from(g)] = true);
    }
    let mut groups = Vec::with_capacity(group_count.min(1 << 12));
    for used in used {
        let codes = Codes::read(r, cache_bits)?;
        groups.push(if used { Some(codes) } else { None });
    }
    if r.is_starved() {
        return Err(Error::Truncated);
    }

    let total = width * height;
    let mut pixels: Vec<u32> = vec![0; total];
    let (mut at, mut x, mut y) = (0, 0, 0);
    while at < total {
        let codes = match &map {
            Some(map) => &groups[usize::from(map.groups[(y >> map.bits) * map.wide + (x >> map.bits)])],
            None => &groups[0],
        };
        let codes = codes.as_ref().expect("se han guardado todos los que usa el mapa");
        // Dentro del mismo cuadro, el código no cambia.
        let stop = map.as_ref().map_or(width, |map| width.min(((x >> map.bits) + 1) << map.bits));
        while x < stop {
            let green = codes.green(r);
            if green >= 256 {
                let (done, copied) = match green - 256 {
                    length @ 0..24 => {
                        let length = r.prefixed(length);
                        let distance = plane_distance(codes.distance(r), width);
                        if r.is_starved() {
                            return Ok((pixels, at));
                        }
                        if distance > at || length > total - at {
                            return Err(Error::Invalid("copia fuera de la imagen de WebP"));
                        }
                        for i in at..at + length {
                            pixels[i] = pixels[i - distance];
                        }
                        cache.extend(&pixels[at..at + length]);
                        (length, true)
                    }
                    index => {
                        pixels[at] = cache.get(index as usize - 24);
                        (1, false)
                    }
                };
                at += done;
                x += done;
                if copied {
                    // Una copia puede acabar en otra fila y en otro cuadro.
                    (x, y) = (x % width, y + x / width);
                    break;
                }
            } else {
                pixels[at] = codes.literal(r, green);
                cache.insert(pixels[at]);
                at += 1;
                x += 1;
            }
            if r.is_starved() {
                return Ok((pixels, at - 1));
            }
        }
        if x == width {
            (x, y) = (0, y + 1);
        }
    }
    Ok((pixels, at))
}

/// Las 120 distancias más frecuentes, que apuntan a los píxeles de alrededor: filas hacia arriba en los cuatro bits altos y, en los
/// bajos, 8 menos las columnas hacia la izquierda.
const NEARBY: [u8; 120] = [
    0x18, 0x07, 0x17, 0x19, 0x28, 0x06, 0x27, 0x29, 0x16, 0x1a, 0x26, 0x2a, 0x38, 0x05, 0x37, 0x39, 0x15, 0x1b, 0x36,
    0x3a, 0x25, 0x2b, 0x48, 0x04, 0x47, 0x49, 0x14, 0x1c, 0x35, 0x3b, 0x46, 0x4a, 0x24, 0x2c, 0x58, 0x45, 0x4b, 0x34,
    0x3c, 0x03, 0x57, 0x59, 0x13, 0x1d, 0x56, 0x5a, 0x23, 0x2d, 0x44, 0x4c, 0x55, 0x5b, 0x33, 0x3d, 0x68, 0x02, 0x67,
    0x69, 0x12, 0x1e, 0x66, 0x6a, 0x22, 0x2e, 0x54, 0x5c, 0x43, 0x4d, 0x65, 0x6b, 0x32, 0x3e, 0x78, 0x01, 0x77, 0x79,
    0x53, 0x5d, 0x11, 0x1f, 0x64, 0x6c, 0x42, 0x4e, 0x76, 0x7a, 0x21, 0x2f, 0x75, 0x7b, 0x31, 0x3f, 0x63, 0x6d, 0x52,
    0x5e, 0x00, 0x74, 0x7c, 0x41, 0x4f, 0x10, 0x20, 0x62, 0x6e, 0x30, 0x73, 0x7d, 0x51, 0x5f, 0x40, 0x72, 0x7e, 0x61,
    0x6f, 0x50, 0x71, 0x7f, 0x60, 0x70,
];

/// De un código de distancia a cuántos píxeles hacia atrás.
fn plane_distance(code: usize, width: usize) -> usize {
    match NEARBY.get(code - 1) {
        None => code - NEARBY.len(),
        Some(&packed) => {
            let (rows, columns) = (usize::from(packed >> 4), 8 - isize::from(packed as i8 & 15));
            (rows * width).checked_add_signed(columns).unwrap_or(0).max(1)
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn las_distancias_cercanas_son_todas_distintas() {
        let mut seen: Vec<u8> = NEARBY.to_vec();
        seen.sort_unstable();
        seen.dedup();
        assert_eq!(seen.len(), 120);
        // En la fila propia solo se puede ir hacia la izquierda.
        assert!(NEARBY.iter().all(|&v| v >= 0x10 || v & 15 < 8));
        assert_eq!([1, 2, 3, 4, 121].map(|code| plane_distance(code, 100)), [100, 1, 101, 99, 1]);
        assert_eq!(plane_distance(4, 1), 1, "en una imagen de una columna no hay nada a la derecha");
    }
}
