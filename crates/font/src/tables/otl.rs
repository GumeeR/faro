//! Lo que comparten `GSUB`, `GPOS` y `GDEF`: conjuntos de glifos, clases y el índice de escrituras, características y
//! reglas.
//!
//! Estas tablas dicen cómo se sustituyen y colocan los glifos. Una *regla* (lookup) es una lista de subtablas de las
//! que se aplica la primera que encaje. Cada regla pertenece a una o varias *características* (`liga`, `kern`…), y cada
//! escritura e idioma tiene las suyas.

use std::cmp::Ordering;
use std::ops::Range;
use std::sync::OnceLock;
use std::sync::atomic::{self, AtomicUsize};

use super::fvar::f2dot14;
use super::varstore::VariationStore;
use crate::Tag;
use crate::bytes::{Bytes, Read, binary_search, u16s};

/// Posición de un glifo en una tabla Coverage, que es una lista ordenada de glifos o de intervalos.
pub(crate) fn coverage(data: &[u8], glyph: u16) -> Option<u16> {
    let count = data.offset16_at(2)?;
    match data.u16_at(0)? {
        1 => binary_search(data.get(4..)?, count, 2, |g| Some(glyph.cmp(&g.u16_at(0)?))).map(|(i, _)| i as u16),
        2 => {
            let (_, range) = binary_search(data.get(4..)?, count, 6, |r| Some(in_range(glyph, r)))?;
            range.u16_at(4)?.checked_add(glyph - range.u16_at(0)?)
        }
        _ => None,
    }
}

/// Clase de un glifo en una tabla ClassDef. Los que no aparecen son de la clase cero.
pub(crate) fn class(data: &[u8], glyph: u16) -> u16 {
    let find = || match data.u16_at(0)? {
        1 => {
            let index = glyph.checked_sub(data.u16_at(2)?)?;
            (index < data.u16_at(4)?).then(|| data.u16_at(6 + usize::from(index) * 2)).flatten()
        }
        2 => binary_search(data.get(4..)?, data.offset16_at(2)?, 6, |r| Some(in_range(glyph, r)))?.1.u16_at(4),
        _ => None,
    };
    find().unwrap_or(0)
}

/// Dónde cae un glifo respecto a un intervalo `[primero, último, …]`.
fn in_range(glyph: u16, range: &[u8]) -> Ordering {
    match (range.u16_at(0), range.u16_at(2)) {
        (Some(first), _) if glyph < first => Ordering::Less,
        (_, Some(last)) if glyph <= last => Ordering::Equal,
        _ => Ordering::Greater,
    }
}

/// Llama a `add` con cada intervalo de glifos de una tabla Coverage.
fn coverage_ranges(data: &[u8], mut add: impl FnMut(Range<u32>)) {
    let count = data.offset16_at(2).unwrap_or(0);
    let list = data.get(4..).unwrap_or_default();
    match data.u16_at(0) {
        Some(1) => list.as_chunks::<2>().0.iter().take(count).for_each(|g| {
            let glyph = u32::from(u16::from_be_bytes(*g));
            add(glyph..glyph + 1);
        }),
        Some(2) => list.as_chunks::<6>().0.iter().take(count).for_each(|r| {
            let (first, last) = (u16::from_be_bytes([r[0], r[1]]), u16::from_be_bytes([r[2], r[3]]));
            add(first.into()..u32::from(last) + 1);
        }),
        _ => {}
    }
}

/// Resumen de un conjunto de glifos en tres palabras. Puede decir que sí de un glifo que no está, pero nunca lo
/// contrario.
///
/// Una fuente tiene decenas de reglas y casi ninguna afecta a una palabra dada. Comparar resúmenes las descarta sin
/// tocar sus tablas. Cada palabra marca el glifo por unos bits distintos de su número: los bajos separan los glifos
/// contiguos, y los altos, las zonas de la fuente.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub(crate) struct Digest([u64; 3]);

impl Digest {
    const SHIFTS: [u32; 3] = [0, 4, 9];
    /// El que contiene todos los glifos.
    pub const FULL: Digest = Digest([u64::MAX; 3]);

    pub fn insert(&mut self, glyph: u32) {
        for (mask, shift) in self.0.iter_mut().zip(Digest::SHIFTS) {
            *mask |= 1 << (glyph >> shift & 63);
        }
    }

    pub fn insert_range(&mut self, range: Range<u32>) {
        if range.is_empty() {
            return;
        }
        for (mask, shift) in self.0.iter_mut().zip(Digest::SHIFTS) {
            let (first, last) = (range.start >> shift, (range.end - 1) >> shift);
            if last - first >= 63 {
                *mask = u64::MAX;
            } else {
                (first..=last).for_each(|v| *mask |= 1 << (v & 63));
            }
        }
    }

    pub fn may_contain(&self, glyph: u32) -> bool {
        self.0.iter().zip(Digest::SHIFTS).all(|(mask, shift)| mask >> (glyph >> shift & 63) & 1 != 0)
    }

    pub fn may_intersect(&self, other: &Digest) -> bool {
        self.0.iter().zip(other.0).all(|(a, b)| a & b != 0)
    }

    fn union(&mut self, other: &Digest) {
        self.0.iter_mut().zip(other.0).for_each(|(a, b)| *a |= b);
    }
}

/// Qué glifos se salta una regla, y si se recorre el texto al revés.
pub(crate) mod flag {
    pub const RIGHT_TO_LEFT: u16 = 0x0001;
    pub const IGNORE_BASES: u16 = 0x0002;
    pub const IGNORE_LIGATURES: u16 = 0x0004;
    pub const IGNORE_MARKS: u16 = 0x0008;
    pub const USE_MARK_SET: u16 = 0x0010;
    /// Los ocho bits altos, si no son cero, dejan solo las marcas de esa clase.
    pub const MARK_CLASS: u16 = 0xff00;
}

/// Una regla con lo necesario para aplicarla sin volver a leer su cabecera.
pub(crate) struct Lookup {
    pub kind: u16,
    /// Banderas en los 16 bits bajos y conjunto de marcas en los altos.
    pub props: u32,
    /// Resumen de los glifos en los que puede empezar.
    pub digest: Digest,
    pub subtables: Vec<Subtable>,
}

pub(crate) struct Subtable {
    /// Dónde está dentro de la tabla.
    pub offset: usize,
    pub digest: Digest,
}

/// Reglas que se admiten en una tabla. La fuente de un Mac que más tiene llega a 199.
const MAX_LOOKUPS: usize = 4096;
/// Subtablas e intervalos de glifos que se leen entre todas las reglas; en las de un Mac no llegan a 42 000. Hace falta
/// un tope porque las reglas pueden compartir sus datos: un archivo de unos cientos de kilobytes podría pedir gigas.
const MAX_WORK: usize = 4_000_000;
/// Lo que cuenta una subtabla, en intervalos: lo que ocupa en la memoria.
const SUBTABLE_WORK: usize = 40;

/// `GSUB` o `GPOS`.
pub(crate) struct LayoutTable {
    pub data: Bytes,
    scripts: usize,
    features: usize,
    variations: usize,
    lookups: Vec<LookupSlot>,
    /// Lo que queda de [`MAX_WORK`].
    work_left: AtomicUsize,
}

struct LookupSlot {
    offset: usize,
    parsed: OnceLock<Option<Lookup>>,
}

/// Escritura e idioma elegidos dentro de una tabla.
#[derive(Debug, Clone, Copy)]
pub(crate) struct LangSys {
    /// Dónde está la lista de características, o `None` si la fuente no tiene nada para esta escritura.
    offset: Option<usize>,
    /// Etiqueta de la escritura que se ha encontrado.
    pub script: Tag,
    /// Falso si se ha acabado usando otra escritura.
    pub exact_script: bool,
}

impl LangSys {
    /// La fuente no tiene la tabla.
    pub fn missing() -> LangSys {
        LangSys { offset: None, script: Tag::default(), exact_script: false }
    }
}

impl LayoutTable {
    /// `extension` es el tipo de regla que solo envuelve a otra con desplazamientos de 32 bits.
    pub fn parse(data: Bytes) -> Option<LayoutTable> {
        let (major, minor) = (data.u16_at(0)?, data.u16_at(2)?);
        if major != 1 {
            return None;
        }
        let list = data.offset16_at(8)?;
        let count = if list == 0 { 0 } else { data.offset16_at(list).unwrap_or(0).min(MAX_LOOKUPS) };
        let lookups = (0..count)
            .map_while(|i| data.offset16_at(list + 2 + i * 2))
            .map(|offset| LookupSlot { offset: list + offset, parsed: OnceLock::new() })
            .collect();
        Some(LayoutTable {
            scripts: data.offset16_at(4)?,
            features: data.offset16_at(6)?,
            variations: if minor >= 1 { data.offset32_at(10).unwrap_or(0) } else { 0 },
            lookups,
            work_left: AtomicUsize::new(MAX_WORK),
            data,
        })
    }

    /// Busca la escritura por orden de preferencia y, dentro, el idioma. Si no está ninguna, prueba con las etiquetas
    /// por defecto y con `latn`, donde algunas fuentes antiguas ponen reglas que son para todo.
    pub fn select(&self, scripts: &[Tag], languages: &[Tag]) -> LangSys {
        let list = self.data.tail(self.scripts).unwrap_or_default();
        let fallback = [Tag::new(b"DFLT"), Tag::new(b"dflt"), Tag::new(b"latn")];
        let found = scripts
            .iter()
            .map(|t| (*t, true))
            .chain(fallback.map(|t| (t, false)))
            .find_map(|(tag, exact)| Some((find_tag(list, tag)?, tag, exact)));
        let Some((script, tag, exact_script)) = found else {
            return LangSys::missing();
        };
        let script = self.scripts + script;
        let systems = self.data.tail(script + 2).unwrap_or_default();
        let language = languages
            .iter()
            .chain([&Tag::new(b"dflt")])
            .find_map(|tag| find_tag(systems, *tag))
            .or_else(|| self.data.offset16_at(script).filter(|offset| *offset != 0));
        LangSys { offset: language.map(|offset| script + offset), script: tag, exact_script }
    }

    /// La característica obligatoria de un idioma, que se aplica aunque nadie la pida.
    pub fn required_feature(&self, system: LangSys) -> Option<(u16, Tag)> {
        let index = self.data.u16_at(system.offset? + 2).filter(|i| *i != 0xffff)?;
        Some((index, self.feature_tag(index)?))
    }

    /// Índice de una característica dentro de un idioma.
    pub fn find_feature(&self, system: LangSys, tag: Tag) -> Option<u16> {
        let at = system.offset?;
        let count = self.data.offset16_at(at + 4)?;
        (0..count).filter_map(|i| self.data.u16_at(at + 6 + i * 2)).find(|i| self.feature_tag(*i) == Some(tag))
    }

    fn feature_tag(&self, index: u16) -> Option<Tag> {
        let count = self.data.u16_at(self.features)?;
        (index < count)
            .then(|| self.data.u32_at(self.features + 2 + usize::from(index) * 6))
            .flatten()
            .map(Tag::from_u32)
    }

    /// Las reglas de una característica, por orden de número y sin repetir. En una fuente variable, `variation` puede
    /// cambiarlas por otras: así un `$` pierde la barra central cuando es muy negro.
    pub fn feature_lookups(&self, index: u16, variation: Option<usize>) -> Vec<u16> {
        let read = |at: usize| -> Option<Vec<u16>> {
            let indices = (0..self.data.offset16_at(at + 2)?).map_while(|i| self.data.u16_at(at + 4 + i * 2));
            let mut lookups: Vec<u16> = indices.filter(|index| usize::from(*index) < self.lookups.len()).collect();
            lookups.sort_unstable();
            lookups.dedup();
            Some(lookups)
        };
        let replaced = variation.and_then(|record| {
            let table = self.variations + self.data.offset32_at(record + 4).filter(|o| *o != 0)?;
            let count = self.data.offset16_at(table + 4)?;
            let (_, found) = binary_search(self.data.tail(table + 6)?, count, 6, |r| Some(index.cmp(&r.u16_at(0)?)))?;
            read(table + found.offset32_at(2)?)
        });
        replaced
            .or_else(|| read(self.features + self.data.offset16_at(self.features + 6 + usize::from(index) * 6)?))
            .unwrap_or_default()
    }

    /// Qué juego de características alternativas toca con estas coordenadas de variación, si toca alguno.
    pub fn feature_variation(&self, coords: &[f32]) -> Option<usize> {
        if self.variations == 0 || coords.is_empty() {
            return None;
        }
        let count = self.data.offset32_at(self.variations + 4)?;
        let holds = |record: usize| -> Option<bool> {
            let set = self.variations + self.data.offset32_at(record).filter(|o| *o != 0)?;
            for i in 0..self.data.offset16_at(set)? {
                let condition = set + self.data.offset32_at(set + 2 + i * 4)?;
                if self.data.u16_at(condition)? != 1 {
                    return Some(false);
                }
                let coord = coords.get(self.data.offset16_at(condition + 2)?).copied().unwrap_or(0.0);
                if coord < f2dot14(&self.data, condition + 4)? || coord > f2dot14(&self.data, condition + 6)? {
                    return Some(false);
                }
            }
            Some(true)
        };
        // El número de registros no es de fiar, pero cada uno se lee del archivo: al acabarse los datos se acaba la
        // búsqueda.
        (0..count)
            .map(|i| self.variations + 8 + i * 8)
            .take_while(|record| record + 8 <= self.data.len())
            // Sin condiciones, vale siempre.
            .find(|record| holds(*record).unwrap_or(self.data.offset32_at(*record) == Some(0)))
    }

    /// Una regla por su número. La primera vez la lee y resume los glifos que cubre.
    pub fn lookup(&self, index: u16, extension: u16) -> Option<&Lookup> {
        let slot = self.lookups.get(usize::from(index))?;
        slot.parsed.get_or_init(|| self.parse_lookup(slot.offset, extension)).as_ref()
    }

    fn parse_lookup(&self, at: usize, extension: u16) -> Option<Lookup> {
        let (mut kind, flags, count) =
            (self.data.u16_at(at)?, self.data.u16_at(at + 2)?, self.data.offset16_at(at + 4)?);
        let mark_set = if flags & flag::USE_MARK_SET != 0 { self.data.u16_at(at + 6 + count * 2)? } else { 0 };
        let mut lookup = Lookup {
            kind,
            props: u32::from(flags) | u32::from(mark_set) << 16,
            digest: Digest::default(),
            subtables: Vec::with_capacity(count.min(256)),
        };
        for i in 0..count {
            let Some(mut offset) = self.data.offset16_at(at + 6 + i * 2).map(|o| at + o) else { break };
            if lookup.kind == extension {
                let Some((inner, jump)) = self.data.u16_at(offset + 2).zip(self.data.offset32_at(offset + 4)) else {
                    continue;
                };
                // Todas las subtablas envueltas tienen que ser del mismo tipo: manda la primera.
                if i == 0 {
                    kind = inner;
                }
                if inner != kind || inner == extension {
                    continue;
                }
                offset += jump;
            }
            let Some(digest) = self.subtable_digest(offset, kind, extension) else { continue };
            lookup.digest.union(&digest);
            lookup.subtables.push(Subtable { offset, digest });
        }
        lookup.kind = kind;
        Some(lookup)
    }

    /// Gasta parte del trabajo que se permite a esta tabla. Devuelve falso si ya no queda.
    fn spend(&self, work: usize) -> bool {
        let spend = |left: usize| left.checked_sub(work);
        self.work_left.try_update(atomic::Ordering::Relaxed, atomic::Ordering::Relaxed, spend).is_ok()
    }

    /// Glifos en los que puede empezar una subtabla. Casi todas llevan la cobertura en el mismo sitio.
    fn subtable_digest(&self, at: usize, kind: u16, extension: u16) -> Option<Digest> {
        let is_gsub = extension == GSUB_EXTENSION;
        let format = self.data.u16_at(at)?;
        let chained = kind == if is_gsub { 6 } else { 8 };
        let context = kind == if is_gsub { 5 } else { 7 };
        let offset = match (context, chained, format) {
            // En el formato 3 no hay cobertura general: vale la del primer glifo de la entrada.
            (true, _, 3) => self.data.offset16_at(at + 6)?,
            (_, true, 3) => {
                let before = self.data.offset16_at(at + 2)?;
                self.data.offset16_at(at + 4 + before * 2 + 2)?
            }
            _ => self.data.offset16_at(at + 2)?,
        };
        let glyphs = self.data.tail(at + offset)?;
        if !self.spend(SUBTABLE_WORK + glyphs.offset16_at(2)?) {
            return None;
        }
        let mut digest = Digest::default();
        coverage_ranges(glyphs, |range| digest.insert_range(range));
        Some(digest)
    }
}

/// Lo que se puede esperar de una regla que trata un glifo.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub(crate) enum Interest {
    /// No depende de los vecinos.
    None,
    /// Ajusta su distancia con el siguiente.
    Pair,
    /// Puede cambiar según lo que tenga alrededor, o hacer que cambie lo de alrededor.
    Context,
}

impl LayoutTable {
    /// Qué tiene que ver un glifo con sus vecinos en una regla. Ante la duda, contesta que mucho.
    pub fn interest(&self, lookup: &Lookup, glyph: u16, extension: u16) -> Interest {
        /// Secuencias que se miran antes de darse por vencido.
        const MAX_SEQUENCES: usize = 50_000;
        let mut left = MAX_SEQUENCES;
        let is_gsub = extension == GSUB_EXTENSION;
        let interest = |subtable: &Subtable| {
            let table = self.data.tail(subtable.offset)?;
            let starts = || Some(coverage(table.tail(table.offset16_at(2)?)?, glyph).is_some());
            let sees = match (is_gsub, lookup.kind) {
                (true, 1..=3) | (false, 3) => starts()?,
                (true, 4) => starts()? || has_component(table, glyph, &mut left)?,
                (true, 5) | (false, 7) => sees_in_context(table, 1, glyph, &mut left)?,
                (true, 6) | (false, 8) => sees_in_context(table, 3, glyph, &mut left)?,
                (true, _) => true,
                (false, 2) => return Some(if starts()? { Interest::Pair } else { Interest::None }),
                // Mover un glifo por su cuenta, y las marcas, que van siempre con su letra.
                (false, _) => false,
            };
            Some(if sees { Interest::Context } else { Interest::None })
        };
        lookup.subtables.iter().map(interest).map(|i| i.unwrap_or(Interest::Context)).max().unwrap_or(Interest::None)
    }
}

/// Las tablas de una lista de desplazamientos precedida por cuántos hay.
fn listed(table: &[u8], at: usize) -> impl Iterator<Item = &[u8]> {
    let count = table.offset16_at(at).unwrap_or(0);
    let offset = move |i| table.offset16_at(at + 2 + i * 2).filter(|offset| *offset != 0);
    (0..count).filter_map(move |i| table.tail(offset(i)?))
}

/// Verdadero si un glifo es parte de alguna ligadura, sin contar el primero.
fn has_component(table: &[u8], glyph: u16, left: &mut usize) -> Option<bool> {
    for ligature in listed(table, 4).flat_map(|set| listed(set, 0)) {
        *left = left.checked_sub(1)?;
        let count = ligature.offset16_at(2)?.saturating_sub(1);
        if u16s(ligature.tail(4)?).take(count).any(|g| g == glyph) {
            return Some(true);
        }
    }
    Some(false)
}

/// Verdadero si una regla de contexto empieza en un glifo o lo espera en alguna de sus secuencias: solo la entrada
/// (`parts` es 1), o lo de delante, la entrada y lo de detrás (3).
fn sees_in_context(table: &[u8], parts: usize, glyph: u16, left: &mut usize) -> Option<bool> {
    let covers = |offset: u16| table.tail(offset.into()).is_some_and(|t| coverage(t, glyph).is_some());
    // En las que no tienen contexto, entre la longitud y la secuencia va cuántas reglas llaman.
    let header = if parts == 1 { 4 } else { 2 };
    let format = table.u16_at(0)?;
    if format == 3 {
        let mut at = 2;
        for _ in 0..parts {
            let count = table.offset16_at(at)?;
            if u16s(table.part(at + header, count * 2)?).any(covers) {
                return Some(true);
            }
            at += header + count * 2;
        }
        return Some(false);
    }
    if covers(table.u16_at(2)?) {
        return Some(true);
    }
    // Las secuencias son de glifos o de clases, y en ese caso cada parte tiene las suyas.
    let mut wanted = [glyph; 3];
    let mut sets = 4;
    if format == 2 {
        for (part, wanted) in wanted.iter_mut().enumerate().take(parts) {
            *wanted = class(table.tail(table.offset16_at(4 + part * 2)?)?, glyph);
        }
        sets += parts * 2;
    }
    for rule in listed(table, sets).flat_map(|set| listed(set, 0)) {
        *left = left.checked_sub(1)?;
        let mut at = 0;
        for (part, wanted) in wanted.iter().enumerate().take(parts) {
            // El primero de la entrada no se repite: ya está en la cobertura.
            let is_input = parts == 1 || part == 1;
            let count = rule.offset16_at(at)?.saturating_sub(is_input.into());
            if u16s(rule.part(at + header, count * 2)?).any(|value| value == *wanted) {
                return Some(true);
            }
            at += header + count * 2;
        }
    }
    Some(false)
}

/// Tipo de regla que envuelve a otra en `GSUB`.
pub(crate) const GSUB_EXTENSION: u16 = 7;
/// Tipo de regla que envuelve a otra en `GPOS`.
pub(crate) const GPOS_EXTENSION: u16 = 9;

/// Busca en una lista `cuántos, (etiqueta, desplazamiento)…`.
fn find_tag(list: &[u8], tag: Tag) -> Option<usize> {
    let count = list.offset16_at(0)?;
    // Deberían estar ordenadas, pero son pocas y no todas las fuentes lo cumplen.
    list.get(2..)?
        .as_chunks::<6>()
        .0
        .iter()
        .take(count)
        .find(|r| r.u32_at(0) == Some(tag.to_u32()))
        .and_then(|r| r.offset16_at(4))
}

/// `GDEF`: qué es cada glifo.
pub(crate) struct Gdef {
    data: Bytes,
    classes: usize,
    mark_classes: usize,
    mark_sets: usize,
    pub store: Option<VariationStore>,
}

/// Clases de glifo de `GDEF`.
pub(crate) mod glyph_class {
    pub const BASE: u16 = 1;
    pub const LIGATURE: u16 = 2;
    pub const MARK: u16 = 3;
}

/// Tamaños de `GDEF`, `GSUB` y `GPOS` de unas fuentes que Microsoft hizo mal: su `GDEF` llama marcas a letras y
/// comillas, y hacerle caso las dejaría sin ancho. Son las versiones de Courier New, Tahoma y Times New Roman que trae
/// macOS. HarfBuzz las descarta por estos mismos tamaños.
const BROKEN_GDEF: [[usize; 3]; 6] = [
    [588, 5078, 14418],
    [588, 5078, 14238],
    [832, 7324, 47162],
    [844, 7302, 45474],
    [490, 3046, 41638],
    [478, 3046, 41902],
];

impl Gdef {
    /// Verdadero si los tamaños de `GDEF`, `GSUB` y `GPOS` son los de una fuente cuyas clases están mal.
    pub fn is_broken(sizes: [usize; 3]) -> bool {
        BROKEN_GDEF.contains(&sizes)
    }

    pub fn parse(data: Bytes) -> Option<Gdef> {
        if data.u16_at(0)? != 1 {
            return None;
        }
        let minor = data.u16_at(2)?;
        let store = if minor >= 3 { data.offset32_at(14).filter(|o| *o != 0) } else { None };
        Some(Gdef {
            classes: data.offset16_at(4)?,
            mark_classes: data.offset16_at(10)?,
            mark_sets: if minor >= 2 { data.offset16_at(12)? } else { 0 },
            store: store.and_then(|at| VariationStore::parse(data.slice(at..data.len())?)),
            data,
        })
    }

    pub fn has_classes(&self) -> bool {
        self.classes != 0
    }

    pub fn glyph_class(&self, glyph: u16) -> u16 {
        if self.classes == 0 { 0 } else { self.data.tail(self.classes).map_or(0, |t| class(t, glyph)) }
    }

    /// Clase de una marca, para las reglas que solo miran las de encima o las de debajo.
    pub fn mark_class(&self, glyph: u16) -> u16 {
        if self.mark_classes == 0 { 0 } else { self.data.tail(self.mark_classes).map_or(0, |t| class(t, glyph)) }
    }

    pub fn mark_set_contains(&self, set: u16, glyph: u16) -> bool {
        let find = || {
            let table = self.data.tail(self.mark_sets)?;
            if self.mark_sets == 0 || set >= table.u16_at(2)? {
                return None;
            }
            coverage(table.tail(table.offset32_at(4 + usize::from(set) * 4)?)?, glyph)
        };
        find().is_some()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    pub(crate) fn be(values: &[u16]) -> Vec<u8> {
        values.iter().flat_map(|v| v.to_be_bytes()).collect()
    }

    #[test]
    fn coberturas_y_clases() {
        let list = be(&[1, 3, 5, 9, 12]);
        assert_eq!([5, 9, 12, 6].map(|g| coverage(&list, g)), [Some(0), Some(1), Some(2), None]);
        let ranges = be(&[2, 2, 5, 9, 0, 20, 21, 5]);
        assert_eq!([4, 5, 9, 10, 21].map(|g| coverage(&ranges, g)), [None, Some(0), Some(4), None, Some(6)]);
        let array = be(&[1, 10, 3, 7, 0, 8]);
        assert_eq!([9, 10, 11, 12, 13].map(|g| class(&array, g)), [0, 7, 0, 8, 0]);
        let ranges = be(&[2, 2, 5, 9, 1, 20, 21, 5]);
        assert_eq!([4, 5, 9, 10, 21].map(|g| class(&ranges, g)), [0, 1, 1, 0, 5]);
        assert_eq!(coverage(&be(&[1, 9]), 3), None, "lista cortada");
        assert_eq!(class(&[], 3), 0);
    }

    #[test]
    fn el_resumen_nunca_niega_lo_que_contiene() {
        faro_base::rng::check("resumen", 500, |rng| {
            let mut digest = Digest::default();
            let mut single = Digest::default();
            let start = rng.below(65536) as u32;
            let range = start..(start + rng.below(200) as u32).min(65536);
            digest.insert_range(range.clone());
            for glyph in range {
                assert!(digest.may_contain(glyph));
                single.insert(glyph);
            }
            assert_eq!(digest, single, "un intervalo es lo mismo que sus glifos uno a uno");
        });
        let mut one = Digest::default();
        one.insert(100);
        let hits = (0..3000).filter(|g| one.may_contain(*g)).count();
        assert!(hits < 10, "{hits} de 3000 pasan el filtro de un solo glifo");
        assert!(Digest::FULL.may_intersect(&one) && !Digest::default().may_intersect(&one));
    }
}
