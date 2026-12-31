//! Las piezas comunes de las tablas propias de Apple: tablas de búsqueda por glifo y máquinas de estados.
//!
//! En vez de describir reglas, como OpenType, estas tablas traen autómatas que recorren el texto. Helvetica, Times,
//! Menlo o las fuentes árabes e índicas de macOS solo tienen esto.

use std::sync::OnceLock;

use crate::bytes::{Bytes, Read, binary_search, u16s};

/// Subtablas que se leen de cada tabla. La fuente del equipo que más tiene, Thonburi, llega a 138. De cada una se
/// guardan sus clases ya deshechas, que en una fuente hecha con mala idea podrían ser 128 KB por cada docena de bytes
/// del archivo.
pub(crate) const MAX_SUBTABLES: usize = 256;

/// Glifo que ha absorbido una ligadura. No se dibuja, pero las máquinas todavía lo ven. Es también el número con que
/// las tablas de búsqueda señalan el final de sus listas.
pub(crate) const DELETED: u32 = 0xffff;

/// Valor que una tabla Lookup asocia a un glifo: los `size` bytes que ocupa, o `None` si no aparece.
pub(crate) fn lookup(table: &[u8], glyph: u16, size: usize) -> Option<&[u8]> {
    // Lo que haya al final de una lista no es el valor de los glifos borrados.
    let g = usize::from(glyph);
    if u32::from(glyph) == DELETED {
        return None;
    }
    match table.u16_at(0)? {
        // Un valor por glifo.
        0 => table.part(2 + g * size, size),
        // Un valor por intervalo.
        2 => segment(table, glyph, 4 + size)?.part(4, size),
        // Una lista de valores por intervalo.
        4 => {
            let segment = segment(table, glyph, 6)?;
            table.part(segment.offset16_at(4)? + (g - segment.offset16_at(2)?) * size, size)
        }
        6 => {
            let (units, count) = (table.tail(12)?, table.offset16_at(4)?);
            binary_search(units, count, 2 + size, |u| Some(glyph.cmp(&u.u16_at(0)?)))?.1.part(2, size)
        }
        // Un valor por glifo, solo para los de un intervalo.
        8 => {
            let i = g.checked_sub(table.offset16_at(2)?)?;
            (i < table.offset16_at(4)?).then(|| table.part(6 + i * size, size)).flatten()
        }
        _ => None,
    }
}

/// El intervalo `[último, primero, …]` que contiene un glifo, en una lista ordenada de elementos de `size` bytes.
fn segment(table: &[u8], glyph: u16, size: usize) -> Option<&[u8]> {
    let (_, found) = binary_search(table.tail(12)?, table.offset16_at(4)?, size, |unit| {
        let (last, first) = (unit.u16_at(0)?, unit.u16_at(2)?);
        Some(if glyph > last {
            std::cmp::Ordering::Greater
        } else if glyph < first {
            std::cmp::Ordering::Less
        } else {
            std::cmp::Ordering::Equal
        })
    })?;
    Some(found)
}

pub(crate) fn lookup_u16(table: &[u8], glyph: u16) -> Option<u16> {
    lookup(table, glyph, 2)?.u16_at(0)
}

/// Llama a `visit` con cada glifo que aparece en una tabla de búsqueda de valores de 16 bits, por orden y una sola vez.
pub(crate) fn for_each(table: &[u8], mut visit: impl FnMut(u16, u16)) {
    let header = |i: usize| table.u16_at(i * 2).unwrap_or(0);
    let units = |size: usize| table.tail(12).unwrap_or_default().chunks_exact(size).take(header(2).into());
    let mut visit_run = |first: u16, last: u16, values: Option<&[u8]>| {
        for (glyph, value) in (first..=last).zip(u16s(values.unwrap_or_default())) {
            visit(glyph, value);
        }
    };
    match header(0) {
        0 => visit_run(0, u16::MAX - 1, table.tail(2)),
        2 | 4 => {
            let mut next = 0;
            for unit in units(6) {
                let mut fields = u16s(unit);
                let (last, first, value) = (fields.next(), fields.next(), fields.next());
                let (Some(last), Some(first), Some(value)) = (last, first, value) else { return };
                // El final de la lista se marca con un intervalo de 0xffff. Si los intervalos no van en orden la tabla
                // está mal, y podría tener miles que den la vuelta a todos los glifos.
                if first == u16::MAX || first < next || last < first {
                    return;
                }
                next = last.saturating_add(1);
                if header(0) == 4 {
                    visit_run(first, last, table.tail(value.into()));
                } else {
                    (first..=last).for_each(|glyph| visit_run(glyph, glyph, Some(&value.to_be_bytes())));
                }
            }
        }
        6 => {
            for unit in units(4) {
                visit_run(unit.u16_at(0).unwrap_or(u16::MAX), u16::MAX - 1, unit.tail(2));
            }
        }
        8 => {
            if let Some(last) = header(2).checked_sub(1).and_then(|n| header(1).checked_add(n)) {
                visit_run(header(1), last, table.tail(6));
            }
        }
        _ => {}
    }
}

/// Clases que las máquinas dan a lo que no está en su tabla.
pub(crate) mod class {
    pub const END_OF_TEXT: u16 = 0;
    pub const OUT_OF_BOUNDS: u16 = 1;
    pub const DELETED: u16 = 2;
}

/// Estado en el que empiezan todas.
pub(crate) const START_OF_TEXT: u16 = 0;

/// No avanzar al siguiente glifo: el mismo bit en todas las tablas.
pub(crate) const DONT_ADVANCE: u16 = 0x4000;

/// Lo que hace una máquina al ver un glifo.
#[derive(Debug, Clone, Copy, Default)]
pub(crate) struct Entry {
    pub next: u16,
    pub flags: u16,
    /// Uno o dos números cuyo significado depende de la tabla.
    pub data: [u16; 2],
}

/// Tabla de transiciones. Hay dos formatos: el de `kern`, con todo en 8 y 16 bits, y el de `kerx` y `morx`, en 16 y 32.
pub(crate) struct Machine {
    pub data: Bytes,
    extended: bool,
    class_count: usize,
    classes: usize,
    states: usize,
    entries: usize,
    /// Enteros de 16 bits de cada transición además del estado y las banderas.
    extra: usize,
    /// La clase de cada glifo. En la fuente están en una tabla pensada para ocupar poco, y buscar en ella es lo más
    /// lento de todo.
    class_of: OnceLock<Vec<u16>>,
}

/// Glifos que sacan a una máquina de su reposo.
#[derive(Default)]
pub(crate) struct Wakers {
    pub glyphs: GlyphSet,
    /// Verdadero si con todos los demás no pasa nada, y tampoco si el texto se acaba mientras reposa.
    pub others_do_nothing: bool,
}

impl Machine {
    /// `data` empieza en la cabecera de la máquina, que es de donde se cuentan sus desplazamientos.
    pub fn parse(data: Bytes, extended: bool, extra: usize) -> Option<Machine> {
        let field = |i: usize| if extended { data.offset32_at(i * 4) } else { data.offset16_at(i * 2) };
        let (class_count, classes, states, entries) = (field(0)?, field(1)?, field(2)?, field(3)?);
        let class_of = OnceLock::new();
        (class_count >= 4).then_some(Machine { extended, class_count, classes, states, entries, extra, class_of, data })
    }

    /// Longitud de la cabecera: detrás van los campos de cada tabla.
    pub fn header_len(&self) -> usize {
        if self.extended { 16 } else { 8 }
    }

    pub fn class(&self, glyph: u32) -> u16 {
        if glyph == DELETED {
            return class::DELETED;
        }
        let classes = self.class_of.get_or_init(|| {
            let mut list = Vec::new();
            self.for_each_class(|glyph, class| {
                let glyph = usize::from(glyph);
                if list.len() <= glyph {
                    list.resize(glyph + 1, class::OUT_OF_BOUNDS);
                }
                list[glyph] = class;
            });
            list
        });
        classes.get(glyph as usize).copied().unwrap_or(class::OUT_OF_BOUNDS)
    }

    fn for_each_class(&self, mut visit: impl FnMut(u16, u16)) {
        let table = self.data.tail(self.classes).unwrap_or_default();
        if self.extended {
            return for_each(table, visit);
        }
        let first = table.u16_at(0).unwrap_or(0);
        let classes = table.part(4, table.offset16_at(2).unwrap_or(0)).or(table.tail(4)).unwrap_or_default();
        (first..u16::MAX).zip(classes).for_each(|(glyph, class)| visit(glyph, (*class).into()));
    }

    pub fn entry(&self, state: u16, class: u16) -> Entry {
        self.find_entry(state, class).unwrap_or_default()
    }

    fn find_entry(&self, state: u16, class: u16) -> Option<Entry> {
        let class = if usize::from(class) < self.class_count { class } else { class::OUT_OF_BOUNDS };
        let cell = usize::from(state) * self.class_count + usize::from(class);
        let index = if self.extended {
            self.data.offset16_at(self.states + cell * 2)?
        } else {
            self.data.u8_at(self.states + cell)?.into()
        };
        let entry = self.data.part(self.entries + index * (4 + self.extra * 2), 4 + self.extra * 2)?;
        let mut fields = u16s(entry);
        let (next, flags) = (fields.next()?, fields.next()?);
        // En el formato antiguo el estado es la posición de su fila, no su número.
        let next =
            if self.extended { next } else { (usize::from(next).checked_sub(self.states)? / self.class_count) as u16 };
        Some(Entry { next, flags, data: [fields.next().unwrap_or(0), fields.next().unwrap_or(0)] })
    }

    /// Busca qué glifos sacan a la máquina de su reposo. Si en una palabra no hay ninguno, no hace falta ejecutarla.
    ///
    /// Como en HarfBuzz, solo cuentan los que están en la tabla de clases, aunque la fuente haga algo con los que
    /// faltan.
    pub fn wakers(&self, acts: impl Fn(&Entry) -> bool) -> Wakers {
        let is_idle = |class| {
            let entry = self.entry(START_OF_TEXT, class);
            entry.next == START_OF_TEXT && !acts(&entry)
        };
        let idle: Vec<bool> = (0..self.class_count.min(1 << 16)).map(|c| is_idle(c as u16)).collect();
        let is_idle = |class: u16| *idle.get(usize::from(class)).unwrap_or(&idle[usize::from(class::OUT_OF_BOUNDS)]);
        let mut glyphs = GlyphSet::default();
        self.for_each_class(|glyph, class| {
            if !is_idle(class) {
                glyphs.insert(glyph);
            }
        });
        if !is_idle(class::DELETED) {
            glyphs.insert(DELETED as u16);
        }
        let others_do_nothing = is_idle(class::OUT_OF_BOUNDS) && !acts(&self.entry(START_OF_TEXT, class::END_OF_TEXT));
        Wakers { glyphs, others_do_nothing }
    }
}

impl Machine {
    /// Verdadero si después de `glyph` la máquina siempre reposa, de modo que lo que venga detrás no depende de lo que
    /// haya delante. Con `quietly`, además, ni ese glifo ni el final del texto hacen nada, y entonces tampoco importa
    /// por qué lado se empiece.
    pub fn rests_after(&self, glyph: u32, quietly: bool, acts: impl Fn(&Entry) -> bool) -> bool {
        /// Ninguna fuente tiene tantos estados. Si los tiene, se contesta que no.
        const MAX_STATES: usize = 4096;
        const MAX_ENTRIES: usize = 1 << 20;
        let glyph_class = self.class(glyph);
        let acts_at_end = |state| acts(&self.entry(state, class::END_OF_TEXT));
        if acts_at_end(START_OF_TEXT) {
            return false;
        }
        let mut states = vec![START_OF_TEXT];
        let mut is_known = vec![true];
        let mut visited = 0;
        while let Some(state) = states.get(visited).copied() {
            visited += 1;
            let entry = self.entry(state, glyph_class);
            // Si no avanza, el glifo se vuelve a mirar en reposo, y ahí tiene que avanzar.
            let is_stuck = state == START_OF_TEXT && entry.flags & DONT_ADVANCE != 0;
            if entry.next != START_OF_TEXT || is_stuck || quietly && (acts(&entry) || acts_at_end(state)) {
                return false;
            }
            for class in 0..self.class_count.min(1 << 16) {
                let next = usize::from(self.entry(state, class as u16).next);
                if is_known.len() <= next {
                    is_known.resize(next + 1, false);
                }
                if !std::mem::replace(&mut is_known[next], true) {
                    states.push(next as u16);
                }
            }
            if states.len() > MAX_STATES || visited * self.class_count > MAX_ENTRIES {
                return false;
            }
        }
        true
    }
}

/// Conjunto de números de glifo, con un bit para cada uno.
///
/// Puede incluir algunos que la fuente no tiene: hay subtablas que los usan de paso para decirle algo a la siguiente.
#[derive(Default)]
pub(crate) struct GlyphSet(Vec<u64>);

impl GlyphSet {
    pub fn insert(&mut self, glyph: u16) {
        let word = usize::from(glyph / 64);
        if word >= self.0.len() {
            self.0.resize(word + 1, 0);
        }
        self.0[word] |= 1 << (glyph % 64);
    }

    pub fn contains(&self, glyph: u32) -> bool {
        self.0.get(glyph as usize / 64).is_some_and(|word| word >> (glyph % 64) & 1 != 0)
    }
}

/// `feat`: qué características propias de Apple tiene la fuente.
pub(crate) struct Feat(pub Bytes);

impl Feat {
    /// Si un tipo de característica existe y, en ese caso, si sus opciones se excluyen entre sí.
    pub fn is_exclusive(&self, kind: u16) -> Option<bool> {
        let name = self.name(kind)?;
        (name.u16_at(2)? != 0).then_some(name.u16_at(8)? & 0x8000 != 0)
    }

    /// Si un tipo tiene una opción.
    pub fn offers(&self, kind: u16, option: u16) -> bool {
        let options = || self.0.tail(self.name(kind)?.offset32_at(4)?);
        let count = self.name(kind).and_then(|name| name.u16_at(2)).unwrap_or(0);
        options().is_some_and(|options| (0..usize::from(count)).any(|i| options.u16_at(i * 4) == Some(option)))
    }

    fn name(&self, kind: u16) -> Option<&[u8]> {
        binary_search(self.0.tail(12)?, self.0.offset16_at(4)?, 12, |f| Some(kind.cmp(&f.u16_at(0)?)))
            .map(|(_, name)| name)
    }
}

/// `ankr`: puntos de los glifos a los que se enganchan las marcas.
pub(crate) struct Ankr(pub Bytes);

impl Ankr {
    pub fn anchor(&self, glyph: u32, index: u16) -> Option<(f32, f32)> {
        let offset = lookup_u16(self.0.tail(self.0.offset32_at(4)?)?, glyph as u16)?;
        let points = self.0.tail(self.0.offset32_at(8)? + usize::from(offset))?;
        let at = 4 + usize::from(index) * 4;
        (u32::from(index) < points.u32_at(0)?)
            .then(|| Some((points.i16_at(at)?.into(), points.i16_at(at + 2)?.into())))
            .flatten()
    }
}

/// `trak`: cuánto se separan o se juntan las letras según el tamaño.
pub(crate) struct Trak(pub Bytes);

impl Trak {
    /// Unidades que se suman a cada letra a un tamaño, en el espaciado normal de la fuente.
    pub fn tracking(&self, size: f32) -> f32 {
        self.find(size).unwrap_or(0.0)
    }

    fn find(&self, size: f32) -> Option<f32> {
        let horizontal = self.0.tail(self.0.offset16_at(6).filter(|o| *o != 0)?)?;
        let (count, size_count) = (horizontal.offset16_at(0)?, horizontal.offset16_at(2)?);
        let sizes = self.0.tail(horizontal.offset32_at(4)?)?;
        // Cada fila es un espaciado: apretado, normal o suelto. El normal es el cero.
        let track = |i: usize| horizontal.fixed_at(8 + i * 8);
        let row = |i: usize| -> Option<f32> {
            let values = self.0.tail(horizontal.offset16_at(8 + i * 8 + 6)?)?;
            let value = |i: usize| values.i16_at(i * 2).map(f32::from);
            // Entre dos tamaños de la lista se interpola; fuera de ella vale el del extremo.
            let after = (0..size_count).find(|i| sizes.fixed_at(i * 4).is_some_and(|s| s >= size));
            let Some(after) = after else { return value(size_count.checked_sub(1)?) };
            if after == 0 {
                return value(0);
            }
            let (s0, s1) = (sizes.fixed_at((after - 1) * 4)?, sizes.fixed_at(after * 4)?);
            let (v0, v1) = (value(after - 1)?, value(after)?);
            Some(if s1 > s0 { v0 + (v1 - v0) * (size - s0) / (s1 - s0) } else { v1 })
        };
        let above = (0..count).find(|i| track(*i).is_some_and(|t| t >= 0.0)).unwrap_or(count.checked_sub(1)?);
        let t1 = track(above)?;
        if t1 <= 0.0 || above == 0 {
            return row(above);
        }
        let t0 = track(above - 1)?;
        let (v0, v1) = (row(above - 1)?, row(above)?);
        Some(v0 + (v1 - v0) * -t0 / (t1 - t0))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn words(values: &[u16]) -> Vec<u8> {
        values.iter().flat_map(|v| v.to_be_bytes()).collect()
    }

    #[test]
    fn los_formatos_de_busqueda_dicen_lo_mismo() {
        // Glifos 3, 4 y 5 con valor 7, 8 y 9 (o 7 los tres en el formato 2).
        let header = |size: u16, count: u16| [size, count, 0, 0, 0];
        let array = words(&[0, 0, 0, 0, 7, 8, 9]);
        let segments = words(&[&[2][..], &header(6, 2), &[5, 3, 7], &[0xffff, 0xffff, 6]].concat());
        let lists = words(&[&[4][..], &header(6, 1), &[5, 3, 18], &[7, 8, 9]].concat());
        let singles = words(&[&[6][..], &header(4, 4), &[3, 7, 4, 8, 5, 9, 0xffff, 6]].concat());
        let trimmed = words(&[8, 3, 3, 7, 8, 9]);
        for table in [&array, &lists, &singles, &trimmed] {
            let found: Vec<_> = (2..7).map(|g| lookup_u16(table, g).filter(|v| *v != 0)).collect();
            assert_eq!(found, [None, Some(7), Some(8), Some(9), None], "formato {}", table[1]);
        }
        assert_eq!(
            (2..7).map(|g| lookup_u16(&segments, g)).collect::<Vec<_>>(),
            [None, Some(7), Some(7), Some(7), None]
        );
        for table in [&array, &lists, &singles, &trimmed, &segments] {
            for_each(table, |g, v| assert_eq!(lookup_u16(table, g), Some(v), "formato {}, glifo {g}", table[1]));
            let mut count = 0;
            for_each(table, |_, v| count += u32::from(v != 0));
            assert_eq!(count, 3, "formato {}", table[1]);
            assert_eq!(lookup_u16(table, 0xffff), None, "el final de la lista no es un glifo");
        }
    }

    #[test]
    fn espaciado_por_tamano() {
        // Dos espaciados, −1 y 1, y dos tamaños, 10 y 20. El cero está a medio camino.
        let mut data = words(&[1, 0, 0, 12, 0, 0]);
        data.extend(words(&[2, 2, 0, 36]));
        data.extend((-65536i32).to_be_bytes());
        data.extend(words(&[256, 44]));
        data.extend(65536i32.to_be_bytes());
        data.extend(words(&[257, 48]));
        assert_eq!(data.len(), 36);
        data.extend([10i32 << 16, 20 << 16].iter().flat_map(|v| v.to_be_bytes()));
        data.extend([0i16, 10, 20, 50].iter().flat_map(|v| v.to_be_bytes()));
        let trak = Trak(Bytes::new(data));
        assert_eq!(trak.tracking(5.0), 10.0);
        assert_eq!(trak.tracking(15.0), 20.0);
        assert_eq!(trak.tracking(99.0), 30.0);
    }
}
