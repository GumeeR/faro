//! Iconos y cursores de Windows: una lista de imágenes del mismo dibujo en varios tamaños, cada una en BMP o en PNG.

use crate::reader::Reader;
use crate::{Decoded, Error, Format, Options, Result, bmp, png};

struct Entry<'a> {
    data: &'a [u8],
    width: u32,
    height: u32,
    bits: u16,
    hotspot: (u16, u16),
}

impl Entry<'_> {
    fn is_png(&self) -> bool {
        Format::detect(self.data) == Some(Format::Png)
    }
}

/// Lee la lista. Las medidas del directorio caben en un byte y a menudo mienten: se miran las de la propia imagen cuando se puede.
fn entries(data: &[u8]) -> Result<Vec<Entry<'_>>> {
    let mut r = Reader::at(data, 2);
    let is_cursor = r.u16_le()? == 2;
    let count = r.u16_le()?;
    let mut entries = Vec::new();
    for _ in 0..count {
        let Ok([width, height, _, _]) = r.array::<4>() else { break };
        // Un icono dice aquí los planos y los bits; un cursor, el punto que señala.
        let (Ok(planes), Ok(bits), Ok(size), Ok(offset)) = (r.u16_le(), r.u16_le(), r.u32_le(), r.u32_le()) else {
            break;
        };
        let Some(rest) = data.get(offset as usize..) else { continue };
        let side = |v: u8| if v == 0 { 256 } else { u32::from(v) };
        let mut entry = Entry {
            data: &rest[..rest.len().min(size as usize)],
            width: side(width),
            height: side(height),
            bits: if is_cursor { 0 } else { bits },
            hotspot: if is_cursor { (planes, bits) } else { (0, 0) },
        };
        // Miles de entradas pueden apuntar a los mismos datos: aquí solo se puede leer algo de tamaño fijo de cada una.
        let real = if entry.is_png() { png::stored_dimensions(entry.data) } else { bmp::icon_dimensions(entry.data) };
        if let Ok((width, height)) = real {
            (entry.width, entry.height) = (width, height);
        }
        if entry.bits == 0 {
            entry.bits = if entry.is_png() { 32 } else { bmp::icon_bits(entry.data).unwrap_or(0) };
        }
        entries.push(entry);
    }
    if entries.is_empty() {
        return Err(if count == 0 { Error::Invalid("icono sin imágenes") } else { Error::Truncated });
    }
    Ok(entries)
}

/// De mejor a peor para lo que se pide: a igual tamaño, la de más colores.
fn sort(entries: &mut [Entry], options: &Options) {
    entries.sort_by_key(|e| {
        let side = e.width.max(e.height);
        let area = u64::from(e.width) * u64::from(e.height);
        // Primero las que llegan al tamaño pedido, de menor a mayor; luego las que no, de mayor a menor.
        let rank = match options.icon_size {
            Some(wanted) if side >= wanted => (0, area),
            _ => (1, u64::MAX - area),
        };
        (rank, u16::MAX - e.bits)
    });
}

pub(crate) fn dimensions(data: &[u8], options: &Options) -> Result<(u32, u32)> {
    let mut entries = entries(data)?;
    sort(&mut entries, options);
    // De la elegida sí se mira si está girada.
    let best = &entries[0];
    let turned = if best.is_png() { png::dimensions(best.data).ok() } else { None };
    Ok(turned.unwrap_or((best.width, best.height)))
}

pub(crate) fn decode(data: &[u8], options: &Options) -> Result<Decoded> {
    let format = Format::detect(data).unwrap_or(Format::Ico);
    let mut entries = entries(data)?;
    sort(&mut entries, options);
    let mut failure = Error::Truncated;
    // Si la mejor está estropeada, la siguiente sirve. No se insiste mucho: la lista puede tener miles de entradas a los mismos datos.
    for (i, entry) in entries.iter().take(8).enumerate() {
        let decoded = if entry.is_png() {
            crate::decode_with(entry.data, options).map(|d| (d.image().clone(), d.complete))
        } else {
            bmp::decode_icon(entry.data, options)
        };
        match decoded {
            Ok((image, complete)) => {
                let mut decoded = Decoded::still(format, image, complete);
                decoded.hotspot = (format == Format::Cur).then_some(entry.hotspot);
                return Ok(decoded);
            }
            Err(e) if i == 0 => failure = e,
            Err(_) => {}
        }
    }
    Err(failure)
}
