//! WOFF (W3C, 2012): cada tabla, comprimida con zlib por su cuenta.

use faro_compress::zlib;

use super::{Cursor, DAMAGED, MAX_SIZE, Placed, TOO_LARGE, directory_size, pad, write_directory};
use crate::Error;
use crate::bytes::Read;

pub(super) fn unpack(data: &[u8]) -> Result<Vec<u8>, Error> {
    let mut head = Cursor::new(data);
    head.take(4)?;
    let flavor = head.take(4)?.array_at(0).ok_or(DAMAGED)?;
    head.take(4)?;
    let count = usize::from(head.u16()?);
    // Lo que queda de cabecera: la versión de la fuente, los metadatos y los datos privados, que no se usan.
    head.take(30)?;

    // Se leen todas las entradas antes de descomprimir ninguna: así se sabe cuánto van a ocupar.
    let mut entries = Vec::new();
    let mut total = directory_size(count);
    for _ in 0..count {
        let tag = head.take(4)?.array_at(0).ok_or(DAMAGED)?;
        let [offset, packed, len, _] = [head.u32()?, head.u32()?, head.u32()?, head.u32()?].map(|v| v as usize);
        let packed = data.part(offset, packed).ok_or(DAMAGED)?;
        if packed.len() > len {
            return Err(DAMAGED);
        }
        total = total.checked_add(len.next_multiple_of(4)).filter(|total| *total <= MAX_SIZE).ok_or(TOO_LARGE)?;
        entries.push((tag, packed, len));
    }

    let mut out = vec![0; directory_size(count)];
    let mut tables = Vec::with_capacity(count);
    for (tag, packed, len) in entries {
        tables.push(Placed { tag, offset: out.len(), len });
        if packed.len() == len {
            // Lo que no encoge al comprimirlo va tal cual.
            out.extend_from_slice(packed);
        } else {
            let table = zlib::decompress(packed, len as u64).map_err(|_| DAMAGED)?;
            if table.len() != len {
                return Err(DAMAGED);
            }
            out.extend_from_slice(&table);
        }
        pad(&mut out);
    }
    write_directory(&mut out, 0, flavor, &tables);
    Ok(out)
}
