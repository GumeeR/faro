//! `cmap`: de caracteres a glifos.
//!
//! Una fuente puede traer varias tablas, una por codificación. Se elige la más completa de las que hablan Unicode y, si
//! no hay ninguna, la de Mac Roman de las fuentes viejas de Apple.

use std::cmp::Ordering;
use std::sync::OnceLock;

use super::name::to_mac_roman;
use crate::bytes::{Bytes, Read, binary_search};

/// Glifos de 256 caracteres seguidos; cero es «no está».
type Page = [u16; 256];

pub(crate) struct Cmap {
    data: Bytes,
    main: Option<Subtable>,
    /// Dónde está la tabla de formato 14, la de los selectores de variación.
    selectors: Option<usize>,
    /// Los caracteres del plano básico ya consultados. Componer un texto pregunta por las mismas letras miles de veces,
    /// y llenar una página cuesta lo mismo que unas pocas búsquedas.
    pages: Box<[OnceLock<Box<Page>>]>,
}

#[derive(Clone, Copy)]
struct Subtable {
    offset: usize,
    format: u16,
    encoding: Encoding,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Encoding {
    Unicode,
    /// Fuentes de símbolos (Wingdings): los dibujos están en U+F000–F0FF, pero se piden con letras corrientes.
    Symbol,
    MacRoman,
}

/// Lo que dice una fuente de un carácter seguido de un selector de variación.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Variant {
    /// El glifo de siempre ya es esa variante.
    Default,
    /// Un glifo propio.
    Glyph(u16),
}

impl Cmap {
    pub fn parse(data: Bytes) -> Cmap {
        let count = data.offset16_at(2).unwrap_or(0);
        let mut main = None;
        let mut best = 0;
        let mut selectors = None;
        for record in data.tail(4).unwrap_or_default().as_chunks::<8>().0.iter().take(count) {
            let (Some(platform), Some(encoding), Some(offset)) =
                (record.u16_at(0), record.u16_at(2), record.offset32_at(4))
            else {
                break;
            };
            let Some(format) = data.u16_at(offset) else { continue };
            if (platform, encoding, format) == (0, 5, 14) {
                selectors = Some(offset);
            }
            // Mismo orden de preferencia que HarfBuzz: símbolos, Unicode entero, plano básico y, al final, Mac Roman.
            let (rank, encoding) = match (platform, encoding) {
                (3, 0) => (9, Encoding::Symbol),
                (3, 10) => (8, Encoding::Unicode),
                (0, 6) => (7, Encoding::Unicode),
                (0, 4) => (6, Encoding::Unicode),
                (3, 1) => (5, Encoding::Unicode),
                (0, 3) => (4, Encoding::Unicode),
                (0, 0..=2) => (3, Encoding::Unicode),
                (1, 0) => (1, Encoding::MacRoman),
                _ => continue,
            };
            if rank > best && matches!(format, 0 | 2 | 4 | 6 | 10 | 12 | 13) {
                best = rank;
                main = Some(Subtable { offset, format, encoding });
            }
        }
        let pages = (0..256).map(|_| OnceLock::new()).collect();
        Cmap { data, main, selectors, pages }
    }

    /// El glifo de un carácter, recordando la respuesta. Es la vía rápida para componer texto.
    pub fn glyph(&self, c: u32) -> Option<u16> {
        let Some(page) = self.pages.get((c >> 8) as usize) else { return self.lookup(c) };
        let page = page.get_or_init(|| {
            let first = c & !0xff;
            Box::new(std::array::from_fn(|i| self.lookup(first + i as u32).unwrap_or(0)))
        });
        Some(page[(c & 0xff) as usize]).filter(|g| *g != 0)
    }

    /// El glifo de un carácter, buscándolo en la tabla. Es la vía para preguntar por un carácter suelto a muchas
    /// fuentes.
    pub fn lookup(&self, c: u32) -> Option<u16> {
        let main = self.main?;
        let table = self.data.tail(main.offset)?;
        match main.encoding {
            Encoding::Unicode => lookup(table, main.format, c),
            Encoding::Symbol => lookup(table, main.format, c)
                .or_else(|| if c <= 0xff { lookup(table, main.format, 0xf000 + c) } else { None }),
            Encoding::MacRoman => lookup(table, main.format, to_mac_roman(char::from_u32(c)?)?.into()),
        }
    }

    /// Qué glifo pide un carácter seguido de un selector de variación, o `None` si la fuente no conoce esa pareja.
    pub fn variant(&self, c: u32, selector: u32) -> Option<Variant> {
        let table = self.data.tail(self.selectors?)?;
        let count = table.offset32_at(6)?;
        let (_, record) = binary_search(table.tail(10)?, count, 11, |r| Some(selector.cmp(&r.u24_at(0)?)))?;
        let (defaults, glyphs) = (record.offset32_at(3)?, record.offset32_at(7)?);
        if defaults != 0
            && let Some(ranges) = table.tail(defaults)
            && let Some(count) = ranges.offset32_at(0)
            && binary_search(ranges.tail(4)?, count, 4, |r| {
                let first = r.u24_at(0)?;
                Some(in_range(c, first, first + u32::from(r.u8_at(3)?)))
            })
            .is_some()
        {
            return Some(Variant::Default);
        }
        if glyphs == 0 {
            return None;
        }
        let glyphs = table.tail(glyphs)?;
        let (_, m) = binary_search(glyphs.tail(4)?, glyphs.offset32_at(0)?, 5, |m| Some(c.cmp(&m.u24_at(0)?)))?;
        m.u16_at(3).map(Variant::Glyph)
    }
}

/// Qué grupos de 256 caracteres seguidos puede tener una fuente. Puede decir que sí de alguno que luego no esté, pero
/// nunca al revés: sirve para descartar deprisa las que no.
#[derive(Clone)]
pub(crate) struct Pages([u64; 0x1100 / 64]);

impl Pages {
    pub fn may_have(&self, c: char) -> bool {
        let page = c as usize >> 8;
        self.0[page / 64] >> (page % 64) & 1 != 0
    }

    fn add(&mut self, first: usize, last: usize) {
        for page in first..=last.min(0x10ff) {
            self.0[page / 64] |= 1 << (page % 64);
        }
    }
}

impl Cmap {
    pub fn pages(&self) -> Pages {
        let mut pages = Pages([0; _]);
        let Some((main, table)) = self.main.and_then(|main| Some((main, self.data.tail(main.offset)?))) else {
            return pages;
        };
        // Los tramos van ordenados, así que cada página se marca una sola vez por muchos que haya.
        let mut next = 0;
        let mut add = |first: u32, last: u32| {
            let (first, last) = (first as usize >> 8, last as usize >> 8);
            pages.add(first.max(next), last);
            next = next.max(last.saturating_add(1));
        };
        match main.format {
            4 => {
                let size = table.offset16_at(6).unwrap_or(0) & !1;
                let (ends, starts) = (table.tail(14).unwrap_or_default(), table.tail(16 + size).unwrap_or_default());
                // El último tramo es siempre U+FFFF, que no es ningún carácter.
                let edges = (0..size / 2).map_while(|i| Some((starts.u16_at(i * 2)?, ends.u16_at(i * 2)?)));
                edges.filter(|(first, _)| *first != 0xffff).for_each(|(first, last)| add(first.into(), last.into()));
            }
            12 | 13 => {
                let groups = table
                    .tail(16)
                    .unwrap_or_default()
                    .as_chunks::<12>()
                    .0
                    .iter()
                    .take(table.offset32_at(12).unwrap_or(0));
                groups.for_each(|g| add(g.u32_at(0).unwrap_or(0), g.u32_at(4).unwrap_or(0)));
            }
            // Los demás formatos son de fuentes pequeñas: no merece la pena mirarlos.
            _ => pages.add(0, 0x10ff),
        }
        if main.encoding == Encoding::Symbol {
            pages.add(0, 0);
        }
        pages
    }
}

/// Dónde cae `value` respecto a un intervalo cerrado.
fn in_range(value: u32, first: u32, last: u32) -> Ordering {
    if value < first {
        Ordering::Less
    } else if value > last {
        Ordering::Greater
    } else {
        Ordering::Equal
    }
}

fn lookup(table: &[u8], format: u16, c: u32) -> Option<u16> {
    let glyph = match format {
        0 => (c < 256).then(|| table.u8_at(6 + c as usize)).flatten().map(u16::from),
        2 => high_byte(table, c),
        4 => segments(table, c),
        6 => {
            let index = c.checked_sub(table.u16_at(6)?.into())?;
            (index < table.u16_at(8)?.into()).then(|| table.u16_at(10 + index as usize * 2)).flatten()
        }
        10 => {
            let index = c.checked_sub(table.u32_at(12)?)?;
            (index < table.u32_at(16)?).then(|| table.u16_at(20 + index as usize * 2)).flatten()
        }
        12 | 13 => {
            let groups = table.tail(16)?;
            let find = |g: &[u8]| Some(in_range(c, g.u32_at(0)?, g.u32_at(4)?));
            let (_, group) = binary_search(groups, table.offset32_at(12)?, 12, find)?;
            // El 12 numera seguidos los glifos del grupo; el 13 da el mismo a todos (la fuente «último recurso»).
            let step = if format == 12 { c - group.u32_at(0)? } else { 0 };
            group.u32_at(8)?.checked_add(step).and_then(|g| u16::try_from(g).ok())
        }
        _ => None,
    };
    glyph.filter(|g| *g != 0)
}

/// Formato 2, para codificaciones que mezclan caracteres de uno y dos bytes.
fn high_byte(table: &[u8], c: u32) -> Option<u16> {
    let c = u16::try_from(c).ok()?;
    let (high, low) = (usize::from(c >> 8), c & 0xff);
    let key = table.offset16_at(6 + high * 2)?;
    // La clave cero es la de los caracteres de un solo byte, y solo la usan ellos.
    if (key == 0) != (high == 0) {
        return None;
    }
    let header = 6 + 512 + key;
    let index = low.checked_sub(table.u16_at(header)?)?;
    if index >= table.u16_at(header + 2)? {
        return None;
    }
    let delta = table.u16_at(header + 4)?;
    let glyph = table.u16_at(header + 6 + table.offset16_at(header + 6)? + usize::from(index) * 2)?;
    (glyph != 0).then(|| glyph.wrapping_add(delta))
}

/// Formato 4, el de casi todas las fuentes: tramos del plano básico ordenados por su último carácter.
fn segments(table: &[u8], c: u32) -> Option<u16> {
    let c = u16::try_from(c).ok()?;
    let size = table.offset16_at(6)? & !1;
    let ends = table.part(14, size)?;
    let (mut lo, mut hi) = (0, size / 2);
    while lo < hi {
        let mid = (lo + hi) / 2;
        if ends.u16_at(mid * 2)? < c { lo = mid + 1 } else { hi = mid }
    }
    // Tras los finales hay dos bytes de relleno y luego los principios, las diferencias y los desplazamientos.
    let (starts, deltas, offsets) = (16 + size, 16 + 2 * size, 16 + 3 * size);
    let index = c.checked_sub(table.u16_at(starts + lo * 2).filter(|_| lo * 2 < size)?)?;
    let delta = table.u16_at(deltas + lo * 2)?;
    match table.offset16_at(offsets + lo * 2)? {
        0 => Some(c.wrapping_add(delta)),
        // El desplazamiento se cuenta desde el sitio en que está escrito.
        offset => match table.u16_at(offsets + lo * 2 + offset + usize::from(index) * 2)? {
            0 => None,
            glyph => Some(glyph.wrapping_add(delta)),
        },
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn be(values: &[u16]) -> Vec<u8> {
        values.iter().flat_map(|v| v.to_be_bytes()).collect()
    }

    /// Un `cmap` con una sola tabla.
    fn cmap(platform: u16, encoding: u16, table: &[u8]) -> Cmap {
        let mut data = be(&[0, 1, platform, encoding, 0, 12]);
        data.extend_from_slice(table);
        Cmap::parse(Bytes::new(data))
    }

    /// `lookup` y `glyph` tienen que estar de acuerdo siempre.
    fn get(cmap: &Cmap, c: u32) -> Option<u16> {
        assert_eq!(cmap.lookup(c), cmap.glyph(c), "U+{c:04X}");
        cmap.lookup(c)
    }

    #[test]
    fn formato_4_con_diferencia_y_con_lista() {
        // Tramo A–C por diferencia, tramo a–c por lista (con la b vacía) y el tramo final obligatorio.
        let table =
            be(&[4, 0, 0, 6, 0, 0, 0, 0x43, 0x63, 0xffff, 0, 0x41, 0x61, 0xffff, 0xffc9, 5, 1, 0, 4, 0, 90, 0, 91]);
        let m = cmap(3, 1, &table);
        assert_eq!([0x41, 0x43, 0x44, 0x60].map(|c| get(&m, c)), [Some(10), Some(12), None, None]);
        assert_eq!([0x61, 0x62, 0x63, 0x64].map(|c| get(&m, c)), [Some(95), None, Some(96), None]);
        assert_eq!([0xffff, 0x10041].map(|c| get(&m, c)), [None, None]);
    }

    #[test]
    fn formatos_0_6_10_12_y_13() {
        let mut zero = be(&[0, 262, 0]);
        zero.extend((0..=255u8).map(|b| if b == 0x41 { 7 } else { 0 }));
        assert_eq!([0x41, 0x42, 0x141].map(|c| get(&cmap(0, 3, &zero), c)), [Some(7), None, None]);

        let six = be(&[6, 0, 0, 0x41, 2, 8, 9]);
        assert_eq!([0x40, 0x41, 0x42, 0x43].map(|c| get(&cmap(0, 3, &six), c)), [None, Some(8), Some(9), None]);

        let ten = be(&[10, 0, 0, 0, 0, 0, 1, 0xf600, 0, 2, 8, 9]);
        assert_eq!([0x1f600, 0x1f601, 0x1f602].map(|c| get(&cmap(0, 4, &ten), c)), [Some(8), Some(9), None]);

        let groups = |format| be(&[format, 0, 0, 0, 0, 0, 0, 2, 0, 0x41, 0, 0x43, 0, 5, 1, 0, 1, 9, 0, 20]);
        let twelve = cmap(3, 10, &groups(12));
        assert_eq!([0x41, 0x43, 0x44, 0x10009].map(|c| get(&twelve, c)), [Some(5), Some(7), None, Some(29)]);
        let thirteen = cmap(3, 10, &groups(13));
        assert_eq!([0x41, 0x43, 0x10009].map(|c| get(&thirteen, c)), [Some(5), Some(5), Some(20)]);
    }

    #[test]
    fn formato_2() {
        let mut table = be(&[2, 0, 0]);
        // El byte alto 0x81 usa la segunda cabecera; todos los demás, la primera.
        table.extend((0..256).flat_map(|i: u16| (if i == 0x81 { 8u16 } else { 0 }).to_be_bytes()));
        table.extend(be(&[0x41, 1, 0, 10, 0x40, 2, 1, 4]));
        table.extend(be(&[3, 30, 0]));
        let m = cmap(0, 3, &table);
        assert_eq!([0x41, 0x42, 0x8140, 0x8141, 0x8240].map(|c| get(&m, c)), [Some(3), None, Some(31), None, None]);
    }

    #[test]
    fn simbolos_y_mac_roman() {
        let six = be(&[6, 0, 0, 0xf041, 1, 8]);
        let symbol = cmap(3, 0, &six);
        assert_eq!([0x41, 0xf041, 0x42].map(|c| get(&symbol, c)), [Some(8), Some(8), None]);
        let mac = cmap(1, 0, &be(&[6, 0, 0, 0x8e, 1, 4]));
        assert_eq!(get(&mac, 'é'.into()), Some(4));
        assert_eq!(get(&mac, 0x8e), None);
    }

    #[test]
    fn selectores_de_variacion() {
        let mut data = be(&[0, 2, 0, 3, 0, 20, 0, 5, 0, 34]);
        data.extend(be(&[6, 0, 0, 0x41, 2, 8, 9]));
        // U+FE0F: por defecto en U+0041; U+0042 tiene un glifo propio.
        data.extend(be(&[14, 0, 0, 0, 1]));
        data.extend([0, 0xfe, 0x0f, 0, 0, 0, 21, 0, 0, 0, 29]);
        data.extend([0, 0, 0, 1, 0, 0, 0x41, 0, 0, 0, 0, 1, 0, 0, 0x42, 0, 77]);
        let m = Cmap::parse(Bytes::new(data));
        assert_eq!(m.variant(0x41, 0xfe0f), Some(Variant::Default));
        assert_eq!(m.variant(0x42, 0xfe0f), Some(Variant::Glyph(77)));
        assert_eq!((m.variant(0x43, 0xfe0f), m.variant(0x41, 0xfe0e)), (None, None));
    }

    #[test]
    fn tablas_estropeadas() {
        faro_base::rng::check("cmap", 3000, |rng| {
            let mut data = be(&[0, 2, *rng.pick(&[0, 1, 3]), *rng.pick(&[0, 1, 3, 4, 10]), 0, 20, 0, 5, 0, 20]);
            data.extend(be(&[*rng.pick(&[0, 2, 4, 6, 10, 12, 13, 14])]));
            let len = rng.below(80);
            data.extend((0..len).map(|_| if rng.chance(0.6) { 0 } else { rng.below(256) as u8 }));
            let m = Cmap::parse(Bytes::new(data));
            for c in [0, 0x41, 0xff, 0xffff, 0x10ffff] {
                get(&m, c);
                m.variant(c, 0xfe0f);
            }
        });
    }
}
