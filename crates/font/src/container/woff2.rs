//! WOFF2 (W3C, 2022): todas las tablas en un solo flujo de Brotli, y algunas escritas de otra manera para que encojan más.

use faro_compress::brotli;

use super::glyphs::{Outlines, metrics};
use super::{Cursor, DAMAGED, Placed, TOO_LARGE, directory_size, pad, write_directory};
use crate::Error;
use crate::bytes::Read;

/// Las etiquetas que se escriben con un número.
const KNOWN: [&[u8; 4]; 63] = [
    b"cmap", b"head", b"hhea", b"hmtx", b"maxp", b"name", b"OS/2", b"post", b"cvt ", b"fpgm", b"glyf", b"loca",
    b"prep", b"CFF ", b"VORG", b"EBDT", b"EBLC", b"gasp", b"hdmx", b"kern", b"LTSH", b"PCLT", b"VDMX", b"vhea",
    b"vmtx", b"BASE", b"GDEF", b"GPOS", b"GSUB", b"EBSC", b"JSTF", b"MATH", b"CBDT", b"CBLC", b"COLR", b"CPAL",
    b"SVG ", b"sbix", b"acnt", b"avar", b"bdat", b"bloc", b"bsln", b"cvar", b"fdsc", b"feat", b"fmtx", b"fvar",
    b"gvar", b"hsty", b"just", b"lcar", b"mort", b"morx", b"opbd", b"prop", b"trak", b"Zapf", b"Silf", b"Glat",
    b"Gloc", b"Feat", b"Sill",
];

/// Una tabla del directorio.
struct Entry {
    tag: [u8; 4],
    /// Está escrita de la otra manera.
    is_transformed: bool,
    /// Lo que ocupa en el flujo.
    len: usize,
}

/// Una fuente del archivo: qué tablas usa.
struct Member {
    flavor: [u8; 4],
    tables: Vec<usize>,
}

/// Tablas de un archivo. Una fuente tiene unas veinte, y una colección comparte casi todas.
const MAX_TABLES: usize = 4096;

/// Desenvuelve un archivo. Falla si lo que sale, o lo que haya que juntar por el camino, pasa de `limit` bytes.
pub(super) fn unpack(data: &[u8], limit: usize) -> Result<Vec<u8>, Error> {
    let mut head = Cursor::new(data);
    head.take(4)?;
    let flavor: [u8; 4] = head.take(4)?.array_at(0).ok_or(DAMAGED)?;
    head.take(4)?;
    let count = usize::from(head.u16()?);
    head.take(6)?;
    let packed = head.u32()? as usize;
    head.take(24)?;

    if count > MAX_TABLES {
        return Err(TOO_LARGE);
    }
    let mut entries: Vec<Entry> = Vec::new();
    let mut total = 0usize;
    for _ in 0..count {
        let entry = entry(&mut head)?;
        total = total.checked_add(entry.len).filter(|total| *total <= limit).ok_or(TOO_LARGE)?;
        entries.push(entry);
    }
    let is_collection = &flavor == b"ttcf";
    let members = if is_collection {
        collection(&mut head, count)?
    } else {
        vec![Member { flavor, tables: (0..count).collect() }]
    };

    let stream = brotli::decompress(head.take(packed)?, total as u64).map_err(|_| DAMAGED)?;
    let mut rest = Cursor::new(&stream);
    let parts: Vec<&[u8]> = entries.iter().map(|entry| rest.take(entry.len)).collect::<Result<_, _>>()?;

    // Los contornos van aparte: de ellos sale también `loca` y, a veces, parte de `hmtx`.
    let mut outlines: Vec<Option<Outlines>> = entries.iter().map(|_| None).collect();
    let mut written = 0;
    for (i, _) in entries.iter().enumerate().filter(|(_, e)| &e.tag == b"glyf" && e.is_transformed) {
        let made = Outlines::rebuild(parts[i], limit - written)?;
        written += made.glyf.len() + made.loca.len();
        outlines[i] = Some(made);
    }
    // La primera fuente que usa cada tabla.
    let mut owners: Vec<Option<&Member>> = vec![None; entries.len()];
    for member in &members {
        for &table in &member.tables {
            owners[table].get_or_insert(member);
        }
    }
    // Una tabla que acompaña a otra de la misma fuente.
    let beside = |i: usize, tag: &[u8; 4]| owners[i]?.tables.iter().copied().find(|t| &entries[*t].tag == tag);

    let directories: usize = members.iter().map(|m| directory_size(m.tables.len())).sum();
    let start = if is_collection { 12 + 4 * members.len() } else { 0 };
    if start + directories > limit {
        return Err(TOO_LARGE);
    }
    let mut out = vec![0; start + directories];
    let mut placed = Vec::with_capacity(entries.len());
    for (i, entry) in entries.iter().enumerate() {
        let offset = out.len();
        match &entry.tag {
            b"glyf" if entry.is_transformed => {
                out.extend_from_slice(&outlines[i].as_ref().ok_or(DAMAGED)?.glyf);
            }
            b"loca" if entry.is_transformed => {
                let glyf = beside(i, b"glyf").and_then(|t| outlines[t].as_ref()).ok_or(DAMAGED)?;
                out.extend_from_slice(&glyf.loca);
            }
            b"hmtx" if entry.is_transformed => {
                let long = beside(i, b"hhea").and_then(|t| parts[t].offset16_at(34)).ok_or(DAMAGED)?;
                let outlines = beside(i, b"glyf").and_then(|t| outlines[t].as_ref()).ok_or(DAMAGED)?;
                out.extend(metrics(parts[i], long, &outlines.left)?);
            }
            b"head" => {
                out.extend_from_slice(parts[i]);
                // Los desplazamientos de una `loca` rehecha son siempre de 32 bits, y es `head` quien lo dice.
                if outlines.iter().any(Option::is_some) {
                    let format = out.get_mut(offset + 50..offset + 52).ok_or(DAMAGED)?;
                    format.copy_from_slice(&1u16.to_be_bytes());
                }
            }
            _ if entry.is_transformed => return Err(DAMAGED),
            _ => out.extend_from_slice(parts[i]),
        }
        // Lo que se ha descomprimido ya estaba contado, pero muchas tablas pueden rehacerse a partir de la misma.
        if out.len() > limit {
            return Err(TOO_LARGE);
        }
        placed.push(Placed { tag: entry.tag, offset, len: out.len() - offset });
        pad(&mut out);
    }

    if is_collection {
        out[..4].copy_from_slice(b"ttcf");
        out[4..8].copy_from_slice(&[0, 1, 0, 0]);
        out[8..12].copy_from_slice(&(members.len() as u32).to_be_bytes());
    }
    let mut at = start;
    for (i, member) in members.iter().enumerate() {
        if is_collection {
            out[12 + 4 * i..16 + 4 * i].copy_from_slice(&(at as u32).to_be_bytes());
        }
        let tables: Vec<Placed> = member.tables.iter().map(|t| placed[*t]).collect();
        write_directory(&mut out, at, member.flavor, &tables);
        at += directory_size(tables.len());
    }
    Ok(out)
}

fn entry(head: &mut Cursor<'_>) -> Result<Entry, Error> {
    let flags = head.u8()?;
    let tag = match KNOWN.get(usize::from(flags & 0x3f)) {
        Some(tag) => **tag,
        None => head.take(4)?.array_at(0).ok_or(DAMAGED)?,
    };
    let version = flags >> 6;
    // En los contornos, la forma cero es la otra, y la tres, la corriente.
    let is_transformed = if matches!(&tag, b"glyf" | b"loca") {
        match version {
            0 => true,
            3 => false,
            _ => return Err(DAMAGED),
        }
    } else {
        version != 0
    };
    let len = head.long()?;
    Ok(Entry { tag, is_transformed, len: if is_transformed { head.long()? } else { len } })
}

/// Las fuentes de una colección, que pueden compartir tablas.
fn collection(head: &mut Cursor<'_>, table_count: usize) -> Result<Vec<Member>, Error> {
    head.take(4)?;
    let mut members = Vec::new();
    for _ in 0..head.short()? {
        let count = head.short()?;
        let flavor = head.take(4)?.array_at(0).ok_or(DAMAGED)?;
        let mut tables = Vec::new();
        for _ in 0..count {
            tables.push(Some(head.short()?).filter(|i| *i < table_count).ok_or(DAMAGED)?);
        }
        members.push(Member { flavor, tables });
    }
    Ok(members)
}

#[cfg(test)]
mod tests {
    use super::*;

    const GLYPHS: usize = 8000;

    /// Un archivo con unos contornos vacíos y `copies` tablas `loca`, que no ocupan nada porque salen todas de ellos.
    fn with_many_locas(copies: usize) -> Vec<u8> {
        let (contours, boxes) = (vec![0; 2 * GLYPHS], vec![0; GLYPHS.div_ceil(32) * 4]);
        let mut outlines = [0u16, 0, GLYPHS as u16, 1].map(u16::to_be_bytes).concat();
        let sizes = [contours.len(), 0, 0, 0, 0, boxes.len(), 0];
        outlines.extend(sizes.iter().flat_map(|len| (*len as u32).to_be_bytes()));
        outlines.extend([contours, boxes].concat());

        let long = |len: usize| [0x80 | (len >> 14) as u8, 0x80 | (len >> 7) as u8, len as u8 & 0x7f];
        let mut directory = vec![10, 0];
        directory.extend(long(outlines.len()));
        directory.extend([11, 0, 0].repeat(copies));

        // Brotli sin comprimir: ventana de 64 KB, un metabloque con los bytes tal cual y otro vacío.
        let head = (outlines.len() as u32 - 1) << 4 | 1 << 20;
        let packed = [&head.to_le_bytes()[..3], &outlines, &[3]].concat();

        let mut file = b"wOF2\0\x01\0\0\0\0\0\0".to_vec();
        file.extend((1 + copies as u16).to_be_bytes());
        file.extend([0; 6]);
        file.extend((packed.len() as u32).to_be_bytes());
        file.extend([0; 24]);
        [file, directory, packed].concat()
    }

    /// Cada copia ocupa tres bytes en el archivo y treinta y dos mil al desenvolverlo.
    #[test]
    fn las_tablas_rehechas_tambien_tienen_tope() {
        const LIMIT: usize = 4 << 20;
        let ten = unpack(&with_many_locas(10), LIMIT).unwrap();
        assert!(ten.len() > 10 * 4 * GLYPHS);
        assert_eq!(unpack(&with_many_locas(1000), LIMIT).err(), Some(TOO_LARGE));
        assert_eq!(unpack(&with_many_locas(5000), LIMIT).err(), Some(TOO_LARGE), "ninguna fuente tiene tantas tablas");
    }

    /// Una colección puede repetir las mismas tablas en miles de fuentes, y cada mención ocupa dieciséis bytes en el directorio.
    #[test]
    fn el_directorio_de_una_coleccion_tambien_tiene_tope() {
        let mut file = b"wOF2ttcf\0\0\0\0\0\x01\0\0\0\0\0\0\0\0\0\x06".to_vec();
        file.extend([0; 24]);
        // Una tabla `cvt ` de un byte, y sesenta fuentes que la nombran mil veces.
        file.extend([8, 1, 0, 1, 0, 0, 60]);
        (0..60).for_each(|_| file.extend([&[253, 3, 232, 0, 1, 0, 0][..], &[0; 1000]].concat()));
        file.extend([0, 0, 0x10, 77, 3, 0]);
        assert!(unpack(&file, 60 * 16_100).is_ok());
        assert_eq!(unpack(&file, 60 * 16_000).err(), Some(TOO_LARGE));
    }
}
