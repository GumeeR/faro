//! El almacén de variaciones de OpenType, y las tablas que solo son un índice sobre él: `HVAR` y `MVAR`.
//!
//! Guarda diferencias por regiones del espacio de diseño: «entre el 0 y el 1 de `wght`, con el máximo en 1, suma 40».
//! El mismo formato sirve para avances, métricas, kerning (`GDEF`) y contornos CFF2.

use super::fvar::f2dot14;
use crate::Tag;
use crate::bytes::{Bytes, Read, binary_search};

/// Diferencias agrupadas en subtablas; cada valor se busca por un par (subtabla, fila).
pub(crate) struct VariationStore {
    data: Bytes,
    axis_count: usize,
    /// Tres números por eje y región: donde empieza a notarse, el máximo y donde deja de notarse.
    regions: Vec<[f32; 3]>,
    /// Dónde está cada subtabla.
    tables: Vec<usize>,
}

impl VariationStore {
    pub fn parse(data: Bytes) -> Option<VariationStore> {
        if data.u16_at(0)? != 1 {
            return None;
        }
        let regions = data.tail(data.offset32_at(2)?)?;
        let (axis_count, region_count) = (regions.offset16_at(0)?, regions.offset16_at(2)?);
        let triple = |r: &[u8; 6]| Some([f2dot14(r, 0)?, f2dot14(r, 2)?, f2dot14(r, 4)?]);
        let regions: Vec<_> =
            regions.part(4, axis_count * region_count * 6)?.as_chunks::<6>().0.iter().filter_map(triple).collect();
        let tables = data
            .part(8, data.offset16_at(6)? * 4)?
            .as_chunks::<4>()
            .0
            .iter()
            .filter_map(|o| o.offset32_at(0))
            .collect();
        Some(VariationStore { data, axis_count, regions, tables })
    }

    /// Cuánto influye cada región con estas coordenadas. Se calcula una vez por fuente y sirve para todos los valores.
    pub fn scalars(&self, coords: &[f32]) -> Vec<f32> {
        self.regions
            .chunks_exact(self.axis_count.max(1))
            .map(|region| region_scalar(region.iter().copied(), coords))
            .collect()
    }

    /// La diferencia que toca. Cero si el índice no existe, como `0xFFFF, 0xFFFF`, que significa «no varía».
    pub fn delta(&self, outer: u16, inner: u16, scalars: &[f32]) -> f32 {
        self.find(outer, inner, scalars).unwrap_or(0.0)
    }

    fn find(&self, outer: u16, inner: u16, scalars: &[f32]) -> Option<f32> {
        let table = self.data.tail(*self.tables.get(usize::from(outer))?)?;
        let region_count = table.offset16_at(4)?;
        let (row, wide) = Row::read(table, inner, region_count)?;
        let mut sum = 0.0;
        for i in 0..region_count {
            let scalar = *scalars.get(table.offset16_at(6 + i * 2)?)?;
            if scalar != 0.0 {
                sum += scalar * row.delta(i, wide)?;
            }
        }
        Some(sum)
    }

    /// Las regiones que usa una subtabla. Es lo que necesita `blend` de CFF2, que trae las diferencias en el propio
    /// glifo.
    pub fn region_indices(&self, outer: u16) -> Option<Vec<usize>> {
        let table = self.data.tail(*self.tables.get(usize::from(outer))?)?;
        (0..table.offset16_at(4)?).map(|i| table.offset16_at(6 + i * 2)).collect()
    }
}

/// Una fila de diferencias: las primeras ocupan el doble que las demás.
struct Row<'a> {
    data: &'a [u8],
    /// Verdadero si las grandes son de 32 bits y las pequeñas de 16, en vez de 16 y 8.
    long: bool,
}

impl<'a> Row<'a> {
    /// La fila `inner` y cuántas de sus diferencias son grandes.
    fn read(table: &'a [u8], inner: u16, region_count: usize) -> Option<(Row<'a>, usize)> {
        if inner >= table.u16_at(0)? {
            return None;
        }
        let words = table.u16_at(2)?;
        let (long, wide) = (words & 0x8000 != 0, usize::from(words & 0x7fff).min(region_count));
        let size = (region_count + wide) << usize::from(long);
        let start = 6 + region_count * 2 + size * usize::from(inner);
        Some((Row { data: table.part(start, size)?, long }, wide))
    }

    fn delta(&self, i: usize, wide: usize) -> Option<f32> {
        let (is_wide, unit) = (i < wide, if self.long { 2 } else { 1 });
        let at = if is_wide { i * 2 } else { wide + i } * unit;
        match (is_wide, self.long) {
            (true, true) => self.data.i32_at(at).map(|v| v as f32),
            (true, false) | (false, true) => self.data.i16_at(at).map(f32::from),
            (false, false) => self.data.i8_at(at).map(f32::from),
        }
    }
}

/// Producto, eje a eje, de cuánto se acerca la coordenada al máximo de la región.
pub(crate) fn region_scalar(region: impl Iterator<Item = [f32; 3]>, coords: &[f32]) -> f32 {
    let mut scalar = 1.0;
    for (axis, [start, peak, end]) in region.enumerate() {
        let coord = coords.get(axis).copied().unwrap_or(0.0);
        // Un máximo en cero significa que la región no depende de este eje. Los límites imposibles se ignoran, según la
        // norma.
        if peak == 0.0 || coord == peak || start > peak || peak > end || (start < 0.0 && end > 0.0) {
            continue;
        }
        if coord <= start || coord >= end {
            return 0.0;
        }
        scalar *= if coord < peak { (coord - start) / (peak - start) } else { (end - coord) / (end - peak) };
    }
    scalar
}

/// De un número de glifo (o de valor) al par de índices del almacén.
pub(crate) struct IndexMap {
    data: Bytes,
    count: u32,
    entry_size: usize,
    inner_bits: u32,
    start: usize,
}

impl IndexMap {
    pub fn parse(data: Bytes) -> Option<IndexMap> {
        let (format, entry) = (data.u8_at(0)?, data.u8_at(1)?);
        let (count, start) = if format == 0 { (data.u16_at(2)?.into(), 4) } else { (data.u32_at(2)?, 6) };
        Some(IndexMap {
            data,
            count,
            start,
            entry_size: usize::from(entry >> 4 & 3) + 1,
            inner_bits: u32::from(entry & 15) + 1,
        })
    }

    /// Sin mapa, el índice es el propio número partido en dos mitades. Lo que pasa del final repite el último valor.
    pub fn get(&self, index: u32) -> (u16, u16) {
        if self.count == 0 {
            return ((index >> 16) as u16, index as u16);
        }
        let at = self.start + index.min(self.count - 1) as usize * self.entry_size;
        let Some(bytes) = self.data.part(at, self.entry_size) else { return (0xffff, 0xffff) };
        let entry = bytes.iter().fold(0u32, |v, b| v << 8 | u32::from(*b));
        ((entry >> self.inner_bits) as u16, (entry & ((1 << self.inner_bits) - 1)) as u16)
    }

    pub fn identity() -> IndexMap {
        IndexMap { data: Bytes::empty(), count: 0, entry_size: 1, inner_bits: 1, start: 0 }
    }
}

/// `HVAR`: cómo cambia el avance de cada glifo.
pub(crate) struct Hvar {
    pub store: VariationStore,
    advances: IndexMap,
}

impl Hvar {
    pub fn parse(data: &Bytes) -> Option<Hvar> {
        let map = match data.offset32_at(8)? {
            0 => IndexMap::identity(),
            at => IndexMap::parse(data.slice(at..data.len())?)?,
        };
        Some(Hvar { store: VariationStore::parse(data.slice(data.offset32_at(4)?..data.len())?)?, advances: map })
    }

    pub fn advance_delta(&self, glyph: u16, scalars: &[f32]) -> f32 {
        let (outer, inner) = self.advances.get(glyph.into());
        self.store.delta(outer, inner, scalars)
    }
}

/// `MVAR`: cómo cambian las métricas generales, cada una con su etiqueta: `xhgt`, `undo`…
pub(crate) struct Mvar {
    data: Bytes,
    store: VariationStore,
}

impl Mvar {
    pub fn parse(data: Bytes) -> Option<Mvar> {
        let store = VariationStore::parse(data.slice(data.offset16_at(10)?..data.len())?)?;
        Some(Mvar { data, store })
    }

    pub fn delta(&self, tag: &[u8; 4], coords: &[f32]) -> f32 {
        let find = || {
            let (size, count) = (self.data.offset16_at(6)?, self.data.offset16_at(8)?);
            let tag = Tag::new(tag).to_u32();
            let (_, record) = binary_search(self.data.tail(12)?, count, size, |r| Some(tag.cmp(&r.u32_at(0)?)))?;
            Some((record.u16_at(4)?, record.u16_at(6)?))
        };
        find().map_or(0.0, |(outer, inner)| self.store.delta(outer, inner, &self.store.scalars(coords)))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn be(values: &[i32]) -> Vec<u8> {
        values.iter().flat_map(|v| (*v as u16).to_be_bytes()).collect()
    }

    /// Un eje, dos regiones (0→1→1 y 0→0,5→1) y una subtabla con una diferencia de 16 bits y otra de 8.
    fn store() -> VariationStore {
        let one = 16384;
        let mut data = be(&[1, 0, 12, 1, 0, 28]);
        data.extend(be(&[1, 2, 0, one, one, 0, one / 2, one]));
        data.extend(be(&[2, 1, 2, 0, 1]));
        data.extend([0x01, 0x2c, 10, 0xff, 0x9c, 0xf6]);
        VariationStore::parse(Bytes::new(data)).unwrap()
    }

    #[test]
    fn diferencias_por_region() {
        let store = store();
        let at = |coord: f32, inner| store.delta(0, inner, &store.scalars(&[coord]));
        assert_eq!(at(0.0, 0), 0.0);
        assert_eq!(at(1.0, 0), 300.0);
        assert_eq!(at(0.5, 0), 160.0, "media primera región y entera la segunda");
        assert_eq!(at(0.25, 1), -30.0);
        assert_eq!(at(-1.0, 1), 0.0);
        assert_eq!(at(1.0, 2), 0.0, "fila que no existe");
        assert_eq!(store.delta(0xffff, 0xffff, &[1.0, 1.0]), 0.0);
        assert_eq!(store.region_indices(0), Some(vec![0, 1]));
    }

    #[test]
    fn mapa_de_indices() {
        // Entradas de dos bytes con 4 bits para la fila.
        let map = IndexMap::parse(Bytes::new(vec![0, 0x13, 0, 2, 0x01, 0x23, 0x04, 0x56])).unwrap();
        assert_eq!([0, 1, 9].map(|i| map.get(i)), [(0x12, 3), (0x45, 6), (0x45, 6)]);
        assert_eq!(IndexMap::identity().get(0x1_0002), (1, 2));
    }

    #[test]
    fn estropeado() {
        faro_base::rng::check("varstore", 2000, |rng| {
            let len = rng.below(64);
            let mut data = be(&[1, 0, 12, 1, 0, rng.below(40) as i32, 1, 2]);
            data.extend((0..len).map(|_| if rng.chance(0.7) { rng.below(4) as u8 } else { rng.below(256) as u8 }));
            if let Some(store) = VariationStore::parse(Bytes::new(data)) {
                store.delta(0, 1, &store.scalars(&[0.5]));
                store.region_indices(0);
            }
        });
    }
}
