//! `CFF ` y `CFF2`: el contenedor de los contornos PostScript.
//!
//! Dentro hay diccionarios de pares (valores, operador) y listas de trozos de datos (*INDEX*). El dibujo de cada glifo
//! es un pequeño programa que interpreta [`charstring`](super::charstring).

use faro_base::{Affine, Path};

use super::charstring::Machine;
use super::varstore::VariationStore;
use crate::bytes::{Bytes, Read};

/// Lista numerada de trozos de tamaño variable.
#[derive(Clone, Copy, Default)]
pub(crate) struct Index {
    pub count: u32,
    offset_size: usize,
    offsets: usize,
    /// Un byte antes del primer dato, porque los desplazamientos cuentan desde uno.
    base: usize,
}

impl Index {
    /// Lee una lista y dice dónde acaba. En CFF2 el número de elementos ocupa cuatro bytes en vez de dos.
    fn parse(data: &[u8], at: usize, version2: bool) -> Option<(Index, usize)> {
        let (count, at) = if version2 { (data.u32_at(at)?, at + 4) } else { (data.u16_at(at)?.into(), at + 2) };
        if count == 0 {
            return Some((Index::default(), at));
        }
        let offset_size = usize::from(data.u8_at(at)?);
        if !(1..=4).contains(&offset_size) {
            return None;
        }
        let offsets = at + 1;
        let index = Index { count, offset_size, offsets, base: offsets + (count as usize + 1) * offset_size - 1 };
        let end = index.base + index.offset(data, count)?;
        (end <= data.len()).then_some((index, end))
    }

    fn offset(&self, data: &[u8], i: u32) -> Option<usize> {
        let bytes = data.part(self.offsets + i as usize * self.offset_size, self.offset_size)?;
        Some(bytes.iter().fold(0, |v, b| v << 8 | usize::from(*b)))
    }

    pub fn get<'a>(&self, data: &'a [u8], i: u32) -> Option<&'a [u8]> {
        if i >= self.count {
            return None;
        }
        data.get(self.base + self.offset(data, i)?..self.base + self.offset(data, i + 1)?)
    }
}

/// Operadores de diccionario que hacen falta. Los de dos bytes empiezan por 12.
mod op {
    pub const CHARSET: u16 = 15;
    pub const CHAR_STRINGS: u16 = 17;
    pub const PRIVATE: u16 = 18;
    pub const SUBRS: u16 = 19;
    pub const VSINDEX: u16 = 22;
    pub const VSTORE: u16 = 24;
    pub const FONT_MATRIX: u16 = 12 << 8 | 7;
    pub const CHARSTRING_TYPE: u16 = 12 << 8 | 6;
    pub const ROS: u16 = 12 << 8 | 30;
    pub const FD_ARRAY: u16 = 12 << 8 | 36;
    pub const FD_SELECT: u16 = 12 << 8 | 37;
}

/// Recorre un diccionario llamando a `visit` con cada operador y sus valores.
fn read_dict(data: &[u8], mut visit: impl FnMut(u16, &[f64])) -> Option<()> {
    let mut values = Vec::new();
    let mut at = 0;
    while at < data.len() {
        let byte = data.u8_at(at)?;
        at += 1;
        match byte {
            // El 31 y el 255 están reservados: no hay manera de saber cuánto ocupan.
            31 | 255 => return None,
            28 => {
                values.push(data.i16_at(at)?.into());
                at += 2;
            }
            29 => {
                values.push(data.i32_at(at)?.into());
                at += 4;
            }
            30 => values.push(read_real(data, &mut at)?),
            32..=246 => values.push(f64::from(byte) - 139.0),
            247..=250 => {
                values.push((f64::from(byte) - 247.0) * 256.0 + f64::from(data.u8_at(at)?) + 108.0);
                at += 1;
            }
            251..=254 => {
                values.push(-(f64::from(byte) - 251.0) * 256.0 - f64::from(data.u8_at(at)?) - 108.0);
                at += 1;
            }
            // `blend` deja sus valores para el operador siguiente. Aquí solo se leen operadores que no se mezclan.
            23 => {}
            _ => {
                let operator = if byte == 12 { 12 << 8 | u16::from(data.u8_at(at)?) } else { byte.into() };
                at += usize::from(byte == 12);
                visit(operator, &values);
                values.clear();
            }
        }
        if values.len() > 513 {
            return None;
        }
    }
    Some(())
}

/// Número decimal escrito en medios bytes: cifras, punto, exponente y signo.
fn read_real(data: &[u8], at: &mut usize) -> Option<f64> {
    let mut text = String::new();
    loop {
        let byte = data.u8_at(*at)?;
        *at += 1;
        for nibble in [byte >> 4, byte & 15] {
            match nibble {
                0..=9 => text.push(char::from(b'0' + nibble)),
                10 => text.push('.'),
                11 => text.push('E'),
                12 => text.push_str("E-"),
                14 => text.push('-'),
                15 => return text.parse().ok(),
                _ => return None,
            }
        }
        if text.len() > 64 {
            return None;
        }
    }
}

/// Lo que comparten los glifos de una misma subfuente. Las fuentes corrientes tienen una; las CID, varias.
#[derive(Default)]
pub(crate) struct FontDict {
    pub subrs: Index,
    /// Subtabla de variaciones por defecto de `blend`.
    pub variation_index: u16,
    matrix: Option<Affine>,
}

/// A qué subfuente pertenece cada glifo.
enum FdSelect {
    /// Todos a la misma.
    Single,
    /// Un byte por glifo.
    Bytes(usize),
    /// Tramos: primer glifo y subfuente. El último solo marca el final. Los campos dicen dónde están, cuántos son y si
    /// usan números anchos.
    Ranges { at: usize, count: usize, wide: bool },
}

pub(crate) struct Cff {
    pub data: Bytes,
    pub global_subrs: Index,
    pub version2: bool,
    pub store: Option<VariationStore>,
    char_strings: Index,
    charset: usize,
    fonts: Vec<FontDict>,
    select: FdSelect,
    matrix: Option<Affine>,
}

impl Cff {
    pub fn parse(data: Bytes) -> Option<Cff> {
        let (major, header) = (data.u8_at(0)?, usize::from(data.u8_at(2)?));
        let version2 = major == 2;
        let (top, after) = if version2 {
            let size = data.offset16_at(3)?;
            (header..header + size, header + size)
        } else {
            let (_, names_end) = Index::parse(&data, header, false)?;
            let (tops, tops_end) = Index::parse(&data, names_end, false)?;
            let start = tops.base + tops.offset(&data, 0)?;
            let (_, strings_end) = Index::parse(&data, tops_end, false)?;
            (start..tops.base + tops.offset(&data, 1)?, strings_end)
        };
        let (global_subrs, _) = Index::parse(&data, after, version2)?;

        let mut root = TopDict { charstring_type: 2.0, ..TopDict::default() };
        read_dict(data.get(top)?, |op, values| root.set(op, values))?;
        if root.charstring_type != 2.0 {
            return None;
        }
        let (char_strings, _) = Index::parse(&data, root.char_strings, version2)?;
        let mut fonts = Vec::new();
        let mut select = FdSelect::Single;
        if root.is_cid || version2 {
            let (dicts, _) = Index::parse(&data, root.fd_array, version2)?;
            for i in 0..dicts.count.min(256) {
                let mut dict = TopDict::default();
                read_dict(dicts.get(&data, i)?, |op, values| dict.set(op, values))?;
                fonts.push(dict.font(&data, version2));
            }
            if root.fd_select != 0 {
                select = FdSelect::parse(&data, root.fd_select)?;
            }
        } else {
            fonts.push(FontDict { matrix: None, ..root.font(&data, false) });
        }
        // El almacén de CFF2 lleva delante su propia longitud.
        let store_at = root.store.saturating_add(2);
        let store = (root.store != 0).then(|| VariationStore::parse(data.slice(store_at..data.len())?)).flatten();
        Some(Cff {
            global_subrs,
            version2,
            store,
            char_strings,
            charset: root.charset,
            fonts,
            select,
            matrix: root.matrix,
            data,
        })
    }

    /// Contorno en unidades de la fuente, con la y hacia arriba. Vacío si el glifo no dibuja nada o está roto.
    pub fn outline(&self, glyph: u16, coords: &[f32], units_per_em: u16) -> Path {
        let scalars = self.store.as_ref().map(|s| s.scalars(coords)).unwrap_or_default();
        let Some(path) = self.font(glyph).and_then(|font| Machine::new(self, font, &scalars).draw(glyph)) else {
            return Path::new();
        };
        // La matriz pasa del diseño a un em de lado uno. Casi siempre es justo la inversa de las unidades por em, y
        // entonces no hay nada que hacer.
        let matrix = match (self.matrix, self.font(glyph).and_then(|f| f.matrix)) {
            (Some(outer), Some(inner)) => outer.then_inner(&inner),
            (Some(only), None) | (None, Some(only)) => only,
            (None, None) => return path,
        };
        let em = f32::from(units_per_em);
        let to_units = Affine::scale(em, em).then_inner(&matrix);
        let is_identity = (to_units.a - 1.0).abs() < 1e-3
            && (to_units.d - 1.0).abs() < 1e-3
            && [to_units.b, to_units.c, to_units.e, to_units.f].iter().all(|v| v.abs() < 1e-3);
        if is_identity || to_units.determinant() == 0.0 { path } else { path.transform(&to_units) }
    }

    pub fn char_string(&self, glyph: u16) -> Option<&[u8]> {
        self.char_strings.get(&self.data, glyph.into())
    }

    fn font(&self, glyph: u16) -> Option<&FontDict> {
        let index = match self.select {
            FdSelect::Single => 0,
            FdSelect::Bytes(at) => self.data.u8_at(at + usize::from(glyph))?.into(),
            FdSelect::Ranges { at, count, wide } => {
                let size = if wide { 6 } else { 3 };
                let first = |i: usize| {
                    if wide { self.data.u32_at(at + i * size) } else { self.data.u16_at(at + i * size).map(u32::from) }
                };
                // El tramo buscado es el último que no empieza después del glifo.
                let (mut lo, mut hi) = (0, count);
                while lo + 1 < hi {
                    let mid = (lo + hi) / 2;
                    if first(mid)? <= u32::from(glyph) { lo = mid } else { hi = mid }
                }
                let font = at + lo * size;
                if wide { self.data.offset16_at(font + 4)? } else { self.data.u8_at(font + 2)?.into() }
            }
        };
        self.fonts.get(index)
    }

    /// El glifo de un carácter de la codificación estándar de Adobe, para los acentos compuestos de las fuentes
    /// antiguas.
    pub fn standard_glyph(&self, code: u8) -> Option<u16> {
        let name = u16::from(
            STANDARD_NAMES
                .iter()
                .find(|(first, last, _)| (*first..=*last).contains(&code))
                .map(|(first, _, name)| name + (code - first))?,
        );
        // Los juegos predefinidos 1 y 2 no tienen letras acentuables.
        match self.charset {
            0 => return (name < 229).then_some(name),
            1 | 2 => return None,
            _ => {}
        }
        let format = self.data.u8_at(self.charset)?;
        let mut at = self.charset + 1;
        let mut glyph = 1u32;
        while glyph < self.char_strings.count {
            let first = self.data.u16_at(at)?;
            let (left, size) = match format {
                0 => (0, 2),
                1 => (self.data.u8_at(at + 2)?.into(), 3),
                2 => (self.data.u16_at(at + 2)?, 4),
                _ => return None,
            };
            if let Some(step) = name.checked_sub(first).filter(|step| *step <= left) {
                return u16::try_from(glyph + u32::from(step)).ok();
            }
            glyph += u32::from(left) + 1;
            at += size;
        }
        None
    }
}

/// Codificación estándar de Adobe por tramos: primer código, último y número de nombre del primero.
const STANDARD_NAMES: [(u8, u8, u8); 14] = [
    (32, 126, 1),
    (161, 175, 96),
    (177, 180, 111),
    (182, 189, 115),
    (191, 191, 123),
    (193, 200, 124),
    (202, 203, 132),
    (205, 208, 134),
    (225, 225, 138),
    (227, 227, 139),
    (232, 235, 140),
    (241, 241, 144),
    (245, 245, 145),
    (248, 251, 146),
];

/// Valores de un diccionario de fuente, sea el principal o el de una subfuente.
#[derive(Default)]
struct TopDict {
    char_strings: usize,
    charset: usize,
    charstring_type: f64,
    private: Option<(usize, usize)>,
    fd_array: usize,
    fd_select: usize,
    store: usize,
    is_cid: bool,
    matrix: Option<Affine>,
}

impl TopDict {
    fn set(&mut self, op: u16, values: &[f64]) {
        let last = values.last().copied().unwrap_or(0.0);
        match op {
            op::CHAR_STRINGS => self.char_strings = last as usize,
            op::CHARSET => self.charset = last as usize,
            op::CHARSTRING_TYPE => self.charstring_type = last,
            op::FD_ARRAY => self.fd_array = last as usize,
            op::FD_SELECT => self.fd_select = last as usize,
            op::VSTORE => self.store = last as usize,
            op::ROS => self.is_cid = true,
            op::PRIVATE => {
                if let [size, offset] = *values {
                    self.private = Some((size as usize, offset as usize));
                }
            }
            op::FONT_MATRIX => {
                if let [a, b, c, d, e, f] = *values {
                    let [a, b, c, d, e, f] = [a, b, c, d, e, f].map(|v| v as f32);
                    self.matrix = Some(Affine::new(a, b, c, d, e, f));
                }
            }
            _ => {}
        }
    }

    /// Lee el diccionario privado. Si está roto, la subfuente se queda sin subrutinas y fallarán solo los glifos que
    /// las usen.
    fn font(&self, data: &[u8], version2: bool) -> FontDict {
        let mut font = FontDict { matrix: self.matrix, ..FontDict::default() };
        let read = || {
            let (size, offset) = self.private?;
            let (mut subrs, mut index) = (0, 0);
            read_dict(data.part(offset, size)?, |op, values| match op {
                op::SUBRS => subrs = values.last().copied().unwrap_or(0.0) as usize,
                op::VSINDEX => index = values.last().copied().unwrap_or(0.0) as u16,
                _ => {}
            })?;
            let subrs = if subrs == 0 {
                Index::default()
            } else {
                Index::parse(data, offset.saturating_add(subrs), version2)?.0
            };
            Some((subrs, index))
        };
        if let Some((subrs, index)) = read() {
            font.subrs = subrs;
            font.variation_index = index;
        }
        font
    }
}

impl FdSelect {
    fn parse(data: &[u8], at: usize) -> Option<FdSelect> {
        match data.u8_at(at)? {
            0 => Some(FdSelect::Bytes(at + 1)),
            3 => Some(FdSelect::Ranges { count: data.offset16_at(at + 1)?, at: at + 3, wide: false }),
            4 => Some(FdSelect::Ranges { count: data.offset32_at(at + 1)?, at: at + 5, wide: true }),
            _ => None,
        }
    }
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;

    /// Una lista con desplazamientos de un byte.
    pub(crate) fn index(items: &[&[u8]]) -> Vec<u8> {
        let mut out = (items.len() as u16).to_be_bytes().to_vec();
        if items.is_empty() {
            return out;
        }
        out.push(1);
        let mut at = 1u8;
        out.push(at);
        for item in items {
            at += item.len() as u8;
            out.push(at);
        }
        out.extend(items.concat());
        out
    }

    /// Una fuente CFF con los glifos y subrutinas dados. Los desplazamientos se escriben siempre con tres bytes.
    pub(crate) fn font(glyphs: &[&[u8]], global: &[&[u8]], local: &[&[u8]]) -> Bytes {
        let number = |v: usize| [&[28][..], &(v as i16).to_be_bytes()].concat();
        let build = |chars: usize, private: usize| {
            let top = [number(chars), vec![17], number(4), number(private), vec![18]].concat();
            let head = [vec![1, 0, 4, 1], index(&[b"F"]), index(&[&top]), index(&[]), index(global)].concat();
            let chars = head.len();
            let body = [head, index(glyphs)].concat();
            let private = body.len();
            (chars, private, [body, number(4), vec![19], index(local)].concat())
        };
        let (chars, private, _) = build(0, 0);
        Bytes::new(build(chars, private).2)
    }

    #[test]
    fn numeros_de_diccionario() {
        let mut seen = Vec::new();
        // 0, 108, −108, −300, 100000, −2,25 y 0,140541E−3, los ejemplos de la norma.
        let data = [
            0x8b, 0xf7, 0, 0xfb, 0, 28, 0xfe, 0xd4, 29, 0, 1, 0x86, 0xa0, 30, 0xe2, 0xa2, 0x5f, 30, 0x0a, 0x14, 0x05,
            0x41, 0xc3, 0xff, 17, 1, 12, 7,
        ];
        read_dict(&data, |op, values| seen.push((op, values.to_vec()))).unwrap();
        assert_eq!(seen[0], (17, vec![0.0, 108.0, -108.0, -300.0, 100_000.0, -2.25, 0.000_140_541]));
        assert_eq!(seen[1..], [(1, vec![]), (op::FONT_MATRIX, vec![])]);
        assert!(read_dict(&[30, 0x12], |_, _| ()).is_none(), "decimal sin acabar");
        assert!(read_dict(&[0x8b; 600], |_, _| ()).is_none(), "demasiados valores");
    }

    #[test]
    fn listas() {
        let data = index(&[b"ab", b"", b"c"]);
        let (list, end) = Index::parse(&data, 0, false).unwrap();
        assert_eq!(end, data.len());
        assert_eq!([0, 1, 2, 3].map(|i| list.get(&data, i)), [Some(&b"ab"[..]), Some(b""), Some(b"c"), None]);
        assert!(Index::parse(&data[..data.len() - 1], 0, false).is_none());
        assert_eq!(Index::parse(&[0, 0, 9], 0, false).unwrap().1, 2);
    }

    #[test]
    fn nombres_estandar() {
        let cff = Cff::parse(font(&[&[14], &[14]], &[], &[])).unwrap();
        assert_eq!([b' ', b'A', 0xc2, 0xfb].map(|c| cff.standard_glyph(c)), [Some(1), Some(34), Some(125), Some(149)]);
        assert_eq!(cff.standard_glyph(0x80), None);
    }

    /// Los desplazamientos de un diccionario pueden ser decimales, y entonces no hay límite a lo grandes que son.
    #[test]
    fn desplazamientos_astronomicos() {
        // 9E99 como `vstore` y como `Subrs`.
        let huge = [30, 0x9b, 0x99, 0xff];
        let top = |private: u8| [&[139 + 29, 17, 139 + 4, 139 + private, 18][..], &huge, &[24]].concat();
        let head =
            |private| [vec![1, 0, 4, 1], index(&[b"F"]), index(&[&top(private)]), index(&[]), index(&[])].concat();
        let glyphs = [head(0), index(&[&[14]])].concat();
        let private = glyphs.len() as u8;
        let data = [head(private), index(&[&[14]]), huge.to_vec(), vec![19]].concat();
        assert_eq!(head(0).len(), 29, "es donde el diccionario dice que están los glifos");
        let cff = Cff::parse(Bytes::new(data)).unwrap();
        assert!(cff.store.is_none() && cff.fonts[0].subrs.count == 0);
    }

    #[test]
    fn fuentes_estropeadas() {
        let sample = font(&[&[14], &[0x8b, 0x8b, 21, 0x8c, 0x8c, 5, 14]], &[&[11]], &[&[11]]).to_vec();
        faro_base::rng::check("cff", 3000, |rng| {
            let mut data = sample.clone();
            for _ in 0..rng.below(5) {
                let i = rng.below(data.len());
                data[i] = rng.below(256) as u8;
            }
            data.truncate(rng.below(data.len() * 2));
            if let Some(cff) = Cff::parse(Bytes::new(data)) {
                (0..4).for_each(|g| drop(cff.outline(g, &[], 1000)));
                cff.standard_glyph(b'A');
            }
        });
    }
}
