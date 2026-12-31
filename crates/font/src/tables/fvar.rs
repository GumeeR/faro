//! `fvar` y `avar`: los ejes de una fuente variable y cómo se traducen a coordenadas normalizadas.
//!
//! El diseñador piensa en `wght` de 100 a 900; el resto de la fuente, en un número de −1 a 1 donde el cero es el diseño
//! por defecto. `fvar` da los límites para pasar de uno a otro y `avar` tuerce la escala entre medias.

use super::varstore::{IndexMap, VariationStore};
use crate::Tag;
use crate::bytes::{Bytes, Read};

/// Un eje de una fuente variable.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Axis {
    /// Qué cambia: `wght`, `wdth`, `opsz`, `slnt`, `ital` o uno propio de la fuente, en mayúsculas.
    pub tag: Tag,
    /// El menor valor.
    pub min: f32,
    /// El del diseño por defecto.
    pub default: f32,
    /// El mayor valor.
    pub max: f32,
    /// Verdadero si la fuente pide no enseñarlo en los menús.
    pub hidden: bool,
}

/// Ejes que se admiten. Ninguna fuente conocida pasa de unos quince.
const MAX_AXES: usize = 64;

/// Una combinación de valores con nombre propio, como «Semibold».
#[derive(Debug, Clone, PartialEq)]
pub(crate) struct NamedInstance {
    /// Identificador del nombre del estilo en la tabla `name`.
    pub style_name: u16,
    /// Identificador del nombre PostScript, si lo tiene.
    pub postscript_name: Option<u16>,
    /// Un valor por eje, en unidades del diseñador.
    pub values: Vec<f32>,
}

#[derive(Default)]
pub(crate) struct Fvar {
    pub axes: Vec<Axis>,
    pub instances: Vec<NamedInstance>,
}

impl Fvar {
    pub fn parse(data: &[u8]) -> Option<Fvar> {
        let axes_at = data.offset16_at(4)?;
        let (axis_count, axis_size) = (data.offset16_at(8)?, data.offset16_at(10)?);
        let (instance_count, instance_size) = (data.offset16_at(12)?, data.offset16_at(14)?);
        let values_end = 4 + axis_count * 4;
        // Con unas medidas menores que las de la norma, los elementos de una lista se solaparían con los siguientes.
        if axis_size < 20 || axis_count > MAX_AXES || instance_count > 0 && instance_size < values_end {
            return None;
        }
        let axis = |r: &[u8]| {
            let (min, default, max) = (r.fixed_at(4)?, r.fixed_at(8)?, r.fixed_at(12)?);
            // Unos límites cruzados harían fallar cualquier `clamp`.
            let (min, max) = (min.min(default), max.max(default));
            Some(Axis { tag: Tag::from_u32(r.u32_at(0)?), min, default, max, hidden: r.u16_at(16)? & 1 != 0 })
        };
        let axes: Option<Vec<Axis>> =
            (0..axis_count).map(|i| axis(data.part(axes_at + i * axis_size, axis_size)?)).collect();
        let instance = |i: usize| {
            let r = data.part(axes_at + axis_count * axis_size + i * instance_size, instance_size)?;
            Some(NamedInstance {
                style_name: r.u16_at(0)?,
                postscript_name: r.u16_at(values_end).filter(|id| *id != 0xffff),
                values: (0..axis_count).map(|a| r.fixed_at(4 + a * 4)).collect::<Option<_>>()?,
            })
        };
        Some(Fvar { axes: axes?, instances: (0..instance_count).map_while(instance).collect() })
    }

    /// Coordenadas normalizadas de unos valores. Los ejes que no se nombran, o que se nombran con un NaN, se quedan en
    /// su valor por defecto, y los nombres que la fuente no tiene se ignoran.
    pub fn normalize(&self, avar: Option<&Avar>, values: &[(Tag, f32)]) -> Vec<f32> {
        let mut coords: Vec<f32> = self
            .axes
            .iter()
            .map(|axis| {
                // Si un eje se nombra varias veces, vale la última, como en `font-variation-settings`.
                let value = values.iter().rev().find(|(tag, _)| *tag == axis.tag).filter(|(_, v)| !v.is_nan());
                let value = value.map_or(axis.default, |(_, v)| v.clamp(axis.min, axis.max));
                let span = if value < axis.default { axis.default - axis.min } else { axis.max - axis.default };
                if span > 0.0 { round_2dot14((value - axis.default) / span) } else { 0.0 }
            })
            .collect();
        if let Some(avar) = avar {
            avar.apply(&mut coords);
        }
        coords
    }
}

/// Redondea a los 14 bits de decimales con que se guardan todas las coordenadas del archivo.
fn round_2dot14(value: f32) -> f32 {
    (value * 16384.0).round() / 16384.0
}

/// `avar`: un ajuste a trozos rectos de la escala de cada eje y, en su versión 2, correcciones que cruzan ejes.
pub(crate) struct Avar {
    maps: Vec<Vec<(f32, f32)>>,
    cross: Option<(IndexMap, VariationStore)>,
}

impl Avar {
    pub fn parse(data: &Bytes) -> Option<Avar> {
        let (major, axis_count) = (data.u16_at(0)?, data.offset16_at(6)?);
        let mut at = 8;
        let mut maps = Vec::new();
        for _ in 0..axis_count {
            let count = data.offset16_at(at)?;
            let pair = |p: &[u8; 4]| Some((f2dot14(p, 0)?, f2dot14(p, 2)?));
            maps.push(data.part(at + 2, count * 4)?.as_chunks::<4>().0.iter().filter_map(pair).collect());
            at += 2 + count * 4;
        }
        let cross = (major >= 2).then(|| {
            let (map, store) = (data.offset32_at(at)?, data.offset32_at(at + 4)?);
            let map = if map == 0 { IndexMap::identity() } else { IndexMap::parse(data.slice(map..data.len())?)? };
            Some((map, VariationStore::parse(data.slice(store..data.len())?)?))
        });
        Some(Avar { maps, cross: cross.flatten() })
    }

    fn apply(&self, coords: &mut [f32]) {
        for (coord, map) in coords.iter_mut().zip(&self.maps) {
            *coord = round_2dot14(remap(map, *coord));
        }
        if let Some((map, store)) = &self.cross {
            let scalars = store.scalars(coords);
            for (i, coord) in coords.iter_mut().enumerate() {
                let (outer, inner) = map.get(i as u32);
                // Estas diferencias ya vienen en 1/16384.
                *coord = (*coord + round_2dot14(store.delta(outer, inner, &scalars) / 16384.0)).clamp(-1.0, 1.0);
            }
        }
    }
}

/// Aplica un mapa a trozos rectos.
///
/// La norma exige que −1, 0 y 1 estén y no se repitan, pero la PingFang de macOS repite los tres para dar saltos. Con
/// valores repetidos se sigue lo que hace CoreText, que HarfBuzz averiguó probando.
fn remap(map: &[(f32, f32)], value: f32) -> f32 {
    let mut map = map;
    if let [(-1.0, -1.0), rest @ ..] = map
        && rest.first().is_some_and(|(from, _)| *from == -1.0)
    {
        map = rest;
    }
    if let [rest @ .., (1.0, 1.0)] = map
        && rest.last().is_some_and(|(from, _)| *from == 1.0)
    {
        map = rest;
    }
    let (Some(first), Some(last)) = (map.first(), map.last()) else { return value };
    let same: Vec<f32> = map.iter().filter(|(from, _)| *from == value).map(|(_, to)| *to).collect();
    match same[..] {
        [] => {}
        [to] | [_, to, _] => return to,
        [first, .., last] => {
            return if value < 0.0 || (value == 0.0 && last.abs() <= first.abs()) { last } else { first };
        }
    }
    match map.iter().position(|(from, _)| value < *from) {
        Some(0) => value - first.0 + first.1,
        None => value - last.0 + last.1,
        Some(i) => {
            let ((x0, y0), (x1, y1)) = (map[i - 1], map[i]);
            y0 + (y1 - y0) * (value - x0) / (x1 - x0)
        }
    }
}

/// Número con signo, 2 bits enteros y 14 de decimales.
pub(crate) fn f2dot14(data: &[u8], at: usize) -> Option<f32> {
    data.i16_at(at).map(|v| f32::from(v) / 16384.0)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn axis(tag: &[u8; 4], min: f32, default: f32, max: f32) -> Axis {
        Axis { tag: Tag::new(tag), min, default, max, hidden: false }
    }

    #[test]
    fn normaliza_a_cada_lado_del_valor_por_defecto() {
        let fvar =
            Fvar { axes: vec![axis(b"wght", 100.0, 400.0, 900.0), axis(b"slnt", -10.0, 0.0, 0.0)], instances: vec![] };
        let wght = Tag::new(b"wght");
        let of = |values: &[(Tag, f32)]| fvar.normalize(None, values);
        assert_eq!(of(&[]), [0.0, 0.0]);
        assert_eq!(of(&[(wght, 650.0)]), [0.5, 0.0]);
        assert_eq!(of(&[(wght, 250.0), (Tag::new(b"slnt"), -5.0)]), [-0.5, -0.5]);
        assert_eq!(of(&[(wght, 5000.0), (Tag::new(b"slnt"), 5.0)]), [1.0, 0.0]);
        assert_eq!(of(&[(wght, 900.0), (wght, 100.0)]), [-1.0, 0.0], "vale el último");
        assert_eq!(of(&[(wght, f32::NAN), (Tag::new(b"XXXX"), 3.0)]), [0.0, 0.0]);
    }

    #[test]
    fn avar_interpola_y_admite_saltos() {
        let plain = [(-1.0, -1.0), (0.0, 0.0), (0.5, 0.25), (1.0, 1.0)];
        assert_eq!([0.25, 0.5, 0.75, -0.5].map(|v| remap(&plain, v)), [0.125, 0.25, 0.625, -0.5]);
        assert_eq!(remap(&[], 0.3), 0.3);
        // El de PingFang: los extremos repetidos ganan al par obligatorio.
        let jumps = [(-1.0, -1.0), (-1.0, -0.99), (0.0, -0.07), (0.0, 0.0), (0.25, 0.04), (1.0, 0.7), (1.0, 1.0)];
        assert_eq!([-1.0, 0.0, 1.0].map(|v| remap(&jumps, v)), [-0.99, 0.0, 0.7]);
    }

    #[test]
    fn fvar_estropeado() {
        assert!(Fvar::parse(&[0; 15]).is_none());
        let mut data = vec![0, 1, 0, 0, 0, 16, 0, 2, 0xff, 0xff, 0, 20, 0xff, 0xff, 0xff, 0xff];
        assert!(Fvar::parse(&data).is_none(), "65535 ejes que no están");
        data[8..10].copy_from_slice(&[0, 0]);
        assert!(Fvar::parse(&data).unwrap().instances.is_empty());
    }
}
