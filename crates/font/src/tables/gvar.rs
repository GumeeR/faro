//! `gvar`: cuánto se mueve cada punto de un contorno TrueType al cambiar los ejes.
//!
//! Los datos de un glifo son una lista de *tuplas*. Cada una vale en una región del espacio de diseño y trae las
//! diferencias de unos cuantos puntos; los demás se deducen de sus vecinos (*IUP*, el mismo nombre que la instrucción
//! de TrueType que hace lo mismo).

use faro_base::Point;

use super::fvar::f2dot14;
use super::varstore::region_scalar;
use crate::bytes::{Bytes, Read};
use crate::file::Table;

/// La tupla trae su propio máximo, en vez de usar uno de los compartidos.
const EMBEDDED_PEAK: u16 = 0x8000;
/// Trae también los límites de la región.
const INTERMEDIATE: u16 = 0x4000;
/// Trae su propia lista de puntos.
const PRIVATE_POINTS: u16 = 0x2000;

pub(crate) struct Gvar {
    table: Table,
    axis_count: usize,
    /// Máximos compartidos, un número por eje.
    shared: Vec<f32>,
    /// Dónde empiezan los datos de cada glifo, relativo a `data_start`.
    offsets: Bytes,
    long: bool,
    data_start: usize,
}

impl Gvar {
    pub fn parse(table: Table) -> Option<Gvar> {
        let head = table.read(0..20)?;
        let axis_count = head.offset16_at(4)?;
        let (shared_count, shared_at) = (head.offset16_at(6)?, head.offset32_at(8)?);
        let (glyph_count, long) = (head.offset16_at(12)?, head.u16_at(14)? & 1 != 0);
        let data_start = head.offset32_at(16)?;
        let size = (glyph_count + 1) * if long { 4 } else { 2 };
        let shared = table.read(shared_at..shared_at + shared_count * axis_count * 2)?;
        let shared = shared.as_chunks::<2>().0.iter().filter_map(|v| f2dot14(v, 0)).collect();
        let offsets = Bytes::new(table.read(20..20 + size)?.into_owned());
        Some(Gvar { axis_count, shared, offsets, long, data_start, table })
    }

    /// Mueve los puntos de un glifo. `ends` es el último punto de cada contorno; los que quedan fuera de todo contorno
    /// (desplazamientos de componentes y puntos fantasma) no se deducen de nadie.
    ///
    /// `moves_left` es cuántos movimientos de puntos se permiten todavía.
    pub fn apply(&self, glyph: u16, coords: &[f32], points: &mut [Point], ends: &[usize], moves_left: &mut usize) {
        // Unos datos cortados a la mitad dejan aplicadas las tuplas anteriores: mejor eso que perder el glifo.
        let _ = self.try_apply(glyph, coords, points, ends, moves_left);
    }

    fn try_apply(
        &self,
        glyph: u16,
        coords: &[f32],
        points: &mut [Point],
        ends: &[usize],
        moves_left: &mut usize,
    ) -> Option<()> {
        let offset = |i: usize| {
            if self.long { self.offsets.offset32_at(i * 4) } else { self.offsets.offset16_at(i * 2).map(|v| v * 2) }
        };
        let (start, end) = (offset(glyph.into())?, offset(usize::from(glyph) + 1)?);
        if start >= end {
            return None;
        }
        let data = self.table.read(self.data_start + start..self.data_start + end)?;
        let count = data.u16_at(0)?;
        let mut serialized = data.tail(data.offset16_at(2)?)?;
        let shared_points = if count & 0x8000 != 0 { read_points(&mut serialized)? } else { Points::All };

        let original = points.to_vec();
        let mut header = data.tail(4)?;
        for _ in 0..count & 0x0fff {
            *moves_left = moves_left.checked_sub(points.len() + self.axis_count)?;
            let (size, index) = (header.offset16_at(0)?, header.u16_at(2)?);
            let mut at = 4;
            let mut tuple = |bytes: &[u8]| {
                let values = bytes
                    .part(at, self.axis_count * 2)?
                    .as_chunks::<2>()
                    .0
                    .iter()
                    .filter_map(|v| f2dot14(v, 0))
                    .collect();
                at += self.axis_count * 2;
                Some(values)
            };
            let peak: Vec<f32> = if index & EMBEDDED_PEAK != 0 {
                tuple(header)?
            } else {
                self.shared.get(usize::from(index & 0x0fff) * self.axis_count..)?.get(..self.axis_count)?.to_vec()
            };
            let scalar = if index & INTERMEDIATE != 0 {
                let (from, to): (Vec<f32>, Vec<f32>) = (tuple(header)?, tuple(header)?);
                region_scalar((0..self.axis_count).map(|a| [from[a], peak[a], to[a]]), coords)
            } else {
                // Sin límites propios, la región va del cero al máximo y se corta ahí.
                region_scalar(peak.iter().map(|p| [p.min(0.0), *p, p.max(0.0)]), coords)
            };
            header = header.tail(at)?;
            let mut body = serialized.get(..size)?;
            serialized = serialized.tail(size)?;
            if scalar == 0.0 {
                continue;
            }
            let private;
            let chosen = if index & PRIVATE_POINTS != 0 {
                private = read_points(&mut body)?;
                &private
            } else {
                &shared_points
            };
            let total = match chosen {
                Points::All => points.len(),
                Points::Some(list) => list.len(),
            };
            // La lista puede nombrar miles de puntos que el glifo no tiene, y sus diferencias caben en unos pocos bytes.
            *moves_left = moves_left.checked_sub(total.saturating_sub(points.len()))?;
            let (dx, dy) = (read_deltas(&mut body, total)?, read_deltas(&mut body, total)?);
            match chosen {
                Points::All => {
                    for (point, (x, y)) in points.iter_mut().zip(dx.into_iter().zip(dy)) {
                        *point = *point + Point::new(x, y) * scalar;
                    }
                }
                Points::Some(list) => {
                    let mut moved = vec![None; points.len()];
                    for (i, (x, y)) in list.iter().zip(dx.into_iter().zip(dy)) {
                        if let Some(slot) = moved.get_mut(usize::from(*i)) {
                            *slot = Some(Point::new(x, y));
                        }
                    }
                    infer_untouched(&original, &mut moved, ends);
                    for (point, delta) in points.iter_mut().zip(moved) {
                        *point = *point + delta.unwrap_or_default() * scalar;
                    }
                }
            }
        }
        Some(())
    }
}

/// De qué puntos habla una tupla.
enum Points {
    All,
    Some(Vec<u16>),
}

/// Lee una lista de puntos comprimida y deja `data` justo detrás.
fn read_points(data: &mut &[u8]) -> Option<Points> {
    let mut count = usize::from(take(data)?);
    if count == 0 {
        return Some(Points::All);
    }
    if count & 0x80 != 0 {
        count = (count & 0x7f) << 8 | usize::from(take(data)?);
    }
    let mut list = Vec::with_capacity(count);
    let mut point = 0u16;
    while list.len() < count {
        let control = take(data)?;
        for _ in 0..=control & 0x7f {
            let step =
                if control & 0x80 != 0 { u16::from_be_bytes([take(data)?, take(data)?]) } else { take(data)?.into() };
            point = point.wrapping_add(step);
            list.push(point);
        }
    }
    list.truncate(count);
    Some(Points::Some(list))
}

/// Lee `count` diferencias comprimidas y deja `data` justo detrás.
fn read_deltas(data: &mut &[u8], count: usize) -> Option<Vec<f32>> {
    let mut list = Vec::with_capacity(count);
    while list.len() < count {
        let control = take(data)?;
        let run = usize::from(control & 0x3f) + 1;
        match control & 0xc0 {
            0x80 => list.resize(list.len() + run, 0.0),
            0x40 => {
                for _ in 0..run {
                    list.push(i16::from_be_bytes([take(data)?, take(data)?]).into());
                }
            }
            0x00 => {
                for _ in 0..run {
                    list.push((take(data)? as i8).into());
                }
            }
            _ => {
                for _ in 0..run {
                    list.push(i32::from_be_bytes([take(data)?, take(data)?, take(data)?, take(data)?]) as f32);
                }
            }
        }
    }
    list.truncate(count);
    Some(list)
}

fn take(data: &mut &[u8]) -> Option<u8> {
    let (first, rest) = data.split_first()?;
    *data = rest;
    Some(*first)
}

/// Deduce el movimiento de los puntos que la tupla no nombra a partir de los dos vecinos nombrados del mismo contorno.
fn infer_untouched(original: &[Point], moved: &mut [Option<Point>], ends: &[usize]) {
    let mut start = 0;
    for &end in ends {
        let contour = start..(end + 1).min(original.len());
        start = contour.end;
        let touched: Vec<usize> = contour.clone().filter(|i| moved[*i].is_some()).collect();
        if touched.is_empty() || touched.len() == contour.len() {
            continue;
        }
        for (k, &prev) in touched.iter().enumerate() {
            let next = touched[(k + 1) % touched.len()];
            let (from, to) = (moved[prev].unwrap_or_default(), moved[next].unwrap_or_default());
            let mut i = prev;
            loop {
                i = if i + 1 == contour.end { contour.start } else { i + 1 };
                if i == next || moved[i].is_some() {
                    break;
                }
                let infer = |axis: fn(Point) -> f32| {
                    interpolate(axis(original[i]), (axis(original[prev]), axis(from)), (axis(original[next]), axis(to)))
                };
                moved[i] = Some(Point::new(infer(|p| p.x), infer(|p| p.y)));
            }
        }
    }
}

/// Movimiento de una coordenada entre otras dos: proporcional si cae entre ellas y el de la más cercana si se sale.
fn interpolate(value: f32, (a, da): (f32, f32), (b, db): (f32, f32)) -> f32 {
    if a == b {
        return if da == db { da } else { 0.0 };
    }
    let ((lo, dlo), (hi, dhi)) = if a < b { ((a, da), (b, db)) } else { ((b, db), (a, da)) };
    if value <= lo {
        dlo
    } else if value >= hi {
        dhi
    } else {
        dlo + (dhi - dlo) * (value - lo) / (hi - lo)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn puntos_y_diferencias_comprimidos() {
        // Tres puntos: 2, 5 (bytes) y 261 (palabra).
        let mut data: &[u8] = &[3, 0x01, 2, 3, 0x80, 1, 0, 9];
        let Some(Points::Some(list)) = read_points(&mut data) else { panic!() };
        assert_eq!((list, data), (vec![2, 5, 261], &[9u8][..]));
        let mut data: &[u8] = &[0x01, 0xff, 2, 0x81, 0x40, 1, 0, 7];
        assert_eq!(read_deltas(&mut data, 5), Some(vec![-1.0, 2.0, 0.0, 0.0, 256.0]));
        assert_eq!(data, [7]);
        assert!(read_deltas(&mut &[0x3f, 1][..], 3).is_none());
        assert!(matches!(read_points(&mut &[0][..]), Some(Points::All)));
    }

    /// Un glifo de cuatro puntos cuyas tuplas nombran tres mil doscientos: lo que cuenta es lo que hay que leer, no lo que se mueve.
    #[test]
    fn los_puntos_que_no_existen_tambien_cuentan() {
        const NAMED: usize = 3200;
        const TUPLES: usize = 50;
        let mut points = vec![0x80 | (NAMED >> 8) as u8, NAMED as u8];
        (0..NAMED / 128).for_each(|_| points.extend([&[0x7f][..], &[1; 128]].concat()));
        let deltas = [0xbf; 2 * NAMED / 64];
        let mut data = (0x8000 | TUPLES as u16).to_be_bytes().to_vec();
        data.extend((4 + 4 * TUPLES as u16).to_be_bytes());
        (0..TUPLES).for_each(|_| data.extend([0, deltas.len() as u8, 0, 0]));
        data.extend(points);
        (0..TUPLES).for_each(|_| data.extend(deltas));

        let mut table = [1u16, 0, 1, 1, 0, 28, 1, 1, 0, 30].map(u16::to_be_bytes).concat();
        table.extend([0u32, data.len() as u32].map(u32::to_be_bytes).concat());
        table.extend([0x40, 0]);
        table.extend(data);
        let gvar = Gvar::parse(Table::Loaded(Bytes::new(table))).unwrap();
        let apply = |mut left: usize| {
            let whole = gvar.try_apply(0, &[1.0], &mut [Point::default(); 4], &[], &mut left).is_some();
            (whole, left)
        };
        assert_eq!(apply(TUPLES * (NAMED + 1)), (true, 0));
        assert!(!apply(3 * NAMED).0, "no llega ni a la tercera");
    }

    #[test]
    fn los_puntos_sin_nombrar_siguen_a_sus_vecinos() {
        let p = Point::new;
        let square = [p(0.0, 0.0), p(5.0, 0.0), p(10.0, 0.0), p(10.0, 10.0), p(0.0, 10.0), p(99.0, 0.0)];
        let mut moved = [Some(p(0.0, 0.0)), None, Some(p(4.0, 0.0)), None, None, None];
        infer_untouched(&square, &mut moved, &[4]);
        assert_eq!(moved[1], Some(p(2.0, 0.0)), "a medio camino, la mitad");
        assert_eq!(moved[3], Some(p(4.0, 0.0)));
        assert_eq!(moved[4], Some(p(0.0, 0.0)));
        assert_eq!(moved[5], None, "fuera de los contornos no se deduce nada");
        let mut one = [None, Some(p(3.0, 1.0)), None, None, None, None];
        infer_untouched(&square, &mut one, &[4]);
        assert_eq!(one[..5], [Some(p(3.0, 1.0)); 5], "con un solo punto se mueve todo el contorno");
    }
}
