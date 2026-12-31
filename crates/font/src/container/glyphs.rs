//! Las tablas que WOFF2 escribe de otra manera: `glyf`, `loca` y `hmtx` (WOFF2 §5).
//!
//! Los datos de todos los glifos se reparten en siete flujos, uno por clase de dato, porque así se parecen más entre sí y
//! se comprimen mejor. Aquí se vuelven a juntar.

use super::{Cursor, DAMAGED, TOO_LARGE};
use crate::Error;

/// Los contornos de una fuente, como los guarda TrueType.
pub(super) struct Outlines {
    pub glyf: Vec<u8>,
    /// Dónde empieza cada glifo, con 32 bits.
    pub loca: Vec<u8>,
    /// El borde izquierdo de cada glifo.
    pub left: Vec<i16>,
}

/// Los flujos en los que vienen repartidos.
struct Streams<'a> {
    contours: Cursor<'a>,
    points: Cursor<'a>,
    flags: Cursor<'a>,
    glyphs: Cursor<'a>,
    composites: Cursor<'a>,
    boxes: Cursor<'a>,
    instructions: Cursor<'a>,
}

/// Un punto, y si está en la curva o es de control.
#[derive(Clone, Copy)]
struct Vertex {
    x: i16,
    y: i16,
    is_on: bool,
}

impl Outlines {
    /// Rehace las tablas. Fallan si pasan de `limit` bytes.
    pub fn rebuild(data: &[u8], limit: usize) -> Result<Outlines, Error> {
        let mut head = Cursor::new(data);
        head.take(2)?;
        let has_overlaps = head.u16()? & 1 != 0;
        let count = usize::from(head.u16()?);
        head.take(2)?;
        let mut sizes = [0; 7];
        for size in &mut sizes {
            *size = head.u32()? as usize;
        }
        let mut next = |i: usize| head.take(sizes[i]).map(Cursor::new);
        let mut streams = Streams {
            contours: next(0)?,
            points: next(1)?,
            flags: next(2)?,
            glyphs: next(3)?,
            composites: next(4)?,
            boxes: next(5)?,
            instructions: next(6)?,
        };
        let has_box = streams.boxes.take(count.div_ceil(32) * 4)?;
        let overlaps = if has_overlaps { head.take(count.div_ceil(8))? } else { &[] };
        let bit = |bits: &[u8], i: usize| bits.get(i / 8).is_some_and(|byte| byte & 0x80 >> (i % 8) != 0);

        let mut made = Outlines { glyf: Vec::new(), loca: vec![0; 4], left: Vec::with_capacity(count) };
        let mut vertices = Vec::new();
        for i in 0..count {
            let start = made.glyf.len();
            let has_box = bit(has_box, i);
            match streams.contours.u16()? as i16 {
                0 if has_box => return Err(DAMAGED),
                0 => {}
                -1 if has_box => streams.composite(&mut made.glyf)?,
                contours @ 1.. => streams.simple(contours, has_box, bit(overlaps, i), &mut vertices, &mut made.glyf)?,
                _ => return Err(DAMAGED),
            }
            made.glyf.resize(made.glyf.len().next_multiple_of(4), 0);
            if made.glyf.len() + 4 * count > limit {
                return Err(TOO_LARGE);
            }
            made.loca.extend((made.glyf.len() as u32).to_be_bytes());
            let left = made.glyf.get(start + 2..start + 4).map_or(0, |b| i16::from_be_bytes([b[0], b[1]]));
            made.left.push(left);
        }
        Ok(made)
    }
}

impl Streams<'_> {
    /// Un glifo hecho con otros.
    fn composite(&mut self, out: &mut Vec<u8>) -> Result<(), Error> {
        const WORDS: u16 = 1;
        const SCALE: u16 = 1 << 3;
        const MORE: u16 = 1 << 5;
        const TWO_SCALES: u16 = 1 << 6;
        const MATRIX: u16 = 1 << 7;
        const INSTRUCTIONS: u16 = 1 << 8;
        out.extend((-1i16).to_be_bytes());
        out.extend_from_slice(self.boxes.take(8)?);
        let mut has_instructions = false;
        loop {
            let flags = self.composites.u16()?;
            has_instructions |= flags & INSTRUCTIONS != 0;
            let scales = [(SCALE, 2), (TWO_SCALES, 4), (MATRIX, 8)];
            let scale = scales.iter().find(|(flag, _)| flags & flag != 0).map_or(0, |(_, len)| *len);
            let len = 2 + if flags & WORDS != 0 { 4 } else { 2 } + scale;
            out.extend(flags.to_be_bytes());
            out.extend_from_slice(self.composites.take(len)?);
            if flags & MORE == 0 {
                break;
            }
        }
        if has_instructions {
            self.instructions(out)?;
        }
        Ok(())
    }

    /// Un glifo con sus propios contornos.
    fn simple(
        &mut self,
        contours: i16,
        has_box: bool,
        overlaps: bool,
        vertices: &mut Vec<Vertex>,
        out: &mut Vec<u8>,
    ) -> Result<(), Error> {
        let start = out.len();
        out.extend(contours.to_be_bytes());
        out.extend([0; 8]);
        let mut count = 0usize;
        for _ in 0..contours {
            count += self.points.short()?;
            // El último punto de cada contorno va en 16 bits.
            let last = count.checked_sub(1).and_then(|last| u16::try_from(last).ok()).ok_or(DAMAGED)?;
            out.extend(last.to_be_bytes());
        }
        vertices.clear();
        let mut at = (0i16, 0i16);
        for flag in self.flags.take(count)? {
            let (dx, dy) = step(*flag & 0x7f, &mut self.glyphs)?;
            at = (at.0.wrapping_add(dx), at.1.wrapping_add(dy));
            vertices.push(Vertex { x: at.0, y: at.1, is_on: flag & 0x80 == 0 });
        }
        if has_box {
            out[start + 2..start + 10].copy_from_slice(self.boxes.take(8)?);
        } else {
            let range = |of: fn(&Vertex) -> i16| {
                let values = || vertices.iter().map(of);
                (values().min().unwrap_or(0), values().max().unwrap_or(0))
            };
            let ((left, right), (bottom, top)) = (range(|v| v.x), range(|v| v.y));
            for (i, value) in [left, bottom, right, top].into_iter().enumerate() {
                out[start + 2 + 2 * i..][..2].copy_from_slice(&value.to_be_bytes());
            }
        }
        self.instructions(out)?;
        write_points(vertices, overlaps, out);
        Ok(())
    }

    fn instructions(&mut self, out: &mut Vec<u8>) -> Result<(), Error> {
        let len = self.glyphs.short()?;
        out.extend((len as u16).to_be_bytes());
        out.extend_from_slice(self.instructions.take(len)?);
        Ok(())
    }
}

/// Lo que se avanza hasta un punto. Lo que ocupa cada coordenada, su signo y parte de su valor van en siete bits.
fn step(kind: u8, data: &mut Cursor<'_>) -> Result<(i16, i16), Error> {
    let kind = i32::from(kind);
    let mut byte = || data.u8().map(i32::from);
    let signed = |is_positive: i32, value: i32| if is_positive & 1 != 0 { value } else { -value };
    let (x, y) = match kind {
        0..10 => (0, ((kind & 14) << 7) + byte()?),
        10..20 => ((((kind - 10) & 14) << 7) + byte()?, 0),
        20..84 => {
            let (kind, both) = (kind - 20, byte()?);
            (1 + (kind & 0x30) + (both >> 4), 1 + ((kind & 0x0c) << 2) + (both & 0x0f))
        }
        84..120 => {
            let kind = kind - 84;
            (1 + ((kind / 12) << 8) + byte()?, 1 + (((kind % 12) >> 2) << 8) + byte()?)
        }
        120..124 => {
            let (high, both, low) = (byte()?, byte()?, byte()?);
            ((high << 4) + (both >> 4), ((both & 0x0f) << 8) + low)
        }
        _ => ((byte()? << 8) + byte()?, (byte()? << 8) + byte()?),
    };
    // Si solo hay una coordenada, el primer bit es su signo, sea la que sea.
    let sign_y = if kind < 10 { kind } else { kind >> 1 };
    Ok((signed(kind, x) as i16, signed(sign_y, y) as i16))
}

/// Escribe los puntos como `glyf`: primero las señales de todos, después las x y después las y.
fn write_points(vertices: &[Vertex], overlaps: bool, out: &mut Vec<u8>) {
    const ON: u8 = 1;
    const OVERLAPS: u8 = 1 << 6;
    let flags = out.len();
    out.resize(flags + vertices.len(), 0);
    // Por cada eje: la señal de que cabe en un byte y la de que ese byte es positivo o, si no cabe, de que no cambia.
    for (axis, is_short, is_same) in [(0, 1 << 1, 1 << 4), (1, 1 << 2, 1 << 5)] {
        let mut last = 0i16;
        for (i, vertex) in vertices.iter().enumerate() {
            let value = if axis == 0 { vertex.x } else { vertex.y };
            let step = value.wrapping_sub(last);
            last = value;
            let flag = match step {
                0 => is_same,
                -255..=255 => {
                    out.push(step.unsigned_abs() as u8);
                    if step > 0 { is_short | is_same } else { is_short }
                }
                _ => {
                    out.extend(step.to_be_bytes());
                    0
                }
            };
            out[flags + i] |= flag | if vertex.is_on { ON } else { 0 };
        }
    }
    if overlaps && let Some(first) = out.get_mut(flags).filter(|_| !vertices.is_empty()) {
        *first |= OVERLAPS;
    }
}

/// Rehace `hmtx`. Los márgenes izquierdos que faltan son los bordes de los glifos. `long` es cuántos tienen avance propio.
pub(super) fn metrics(data: &[u8], long: usize, left: &[i16]) -> Result<Vec<u8>, Error> {
    let mut data = Cursor::new(data);
    let flags = data.u8()?;
    if flags & !3 != 0 || flags == 0 || long == 0 || long > left.len() {
        return Err(DAMAGED);
    }
    let mut advances = Cursor::new(data.take(2 * long)?);
    let mut out = Vec::with_capacity(2 * long + 2 * left.len());
    for (i, edge) in left.iter().enumerate() {
        if i < long {
            out.extend(advances.u16()?.to_be_bytes());
        }
        let is_missing = flags & if i < long { 1 } else { 2 } != 0;
        out.extend(if is_missing { *edge } else { data.u16()? as i16 }.to_be_bytes());
    }
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Los valores salen de la tabla de la norma (WOFF2 §5.2).
    #[test]
    fn pasos_de_todas_las_formas() {
        let at = |kind: u8, bytes: &[u8]| {
            let mut data = Cursor::new(bytes);
            let step = step(kind, &mut data).unwrap();
            assert!(data.rest.is_empty(), "la forma {kind} gasta todos sus bytes");
            step
        };
        assert_eq!([at(0, &[5]), at(1, &[5]), at(9, &[255])], [(0, -5), (0, 5), (0, 1279)]);
        assert_eq!([at(10, &[7]), at(11, &[7]), at(19, &[255])], [(-7, 0), (7, 0), (1279, 0)]);
        assert_eq!([at(20, &[0x00]), at(23, &[0xff]), at(83, &[0xff])], [(-1, -1), (16, 16), (64, 64)]);
        assert_eq!([at(84, &[0, 0]), at(119, &[255, 255])], [(-1, -1), (768, 768)]);
        assert_eq!([at(120, &[0xff, 0xf1, 0x02]), at(123, &[0x80, 0x0f, 0xff])], [(-4095, -258), (2048, 4095)]);
        assert_eq!([at(124, &[1, 0, 2, 0]), at(127, &[1, 0, 2, 0])], [(-256, -512), (256, 512)]);
        assert_eq!(step(127, &mut Cursor::new(&[1, 2, 3])).err(), Some(DAMAGED));
    }

    #[test]
    fn los_margenes_que_faltan_son_los_bordes() {
        let numbers = |bytes: &[u8]| bytes.chunks(2).map(|b| i16::from_be_bytes([b[0], b[1]])).collect::<Vec<_>>();
        let left = [10, -20, 30];
        assert_eq!(numbers(&metrics(&[3, 0, 100, 0, 200], 2, &left).unwrap()), [100, 10, 200, -20, 30]);
        assert_eq!(numbers(&metrics(&[1, 0, 100, 0, 200, 0, 9], 2, &left).unwrap()), [100, 10, 200, -20, 9]);
        assert_eq!(metrics(&[3, 0, 100], 2, &left).err(), Some(DAMAGED));
        assert_eq!(metrics(&[3, 0, 100], 0, &left).err(), Some(DAMAGED));
    }
}
