//! `hvgl`: los contornos por piezas de PingFang, la fuente china de macOS.
//!
//! Tiene cuarenta y siete mil caracteres que cambian de peso, de anchura y de altura. En vez de un contorno por
//! carácter guarda un árbol de piezas: los caracteres comparten radicales y los radicales, trazos. Las hojas son
//! *formas*, contornos con ejes de variación propios. Los demás nodos son *composiciones*, que no dibujan nada: dicen
//! qué valor toman los ejes de las piezas de dentro y dónde va cada una.
//!
//! Un nodo puede cambiar los valores y las posiciones de todas las piezas que cuelgan de él, no solo de las suyas. Por
//! eso cada árbol trabaja con dos listas, la de valores y la de transformaciones, en las que cada pieza tiene su sitio
//! según el orden en que se recorren: primero ella y detrás todas las de dentro.
//!
//! Los números van del byte bajo al alto, al revés que en el resto de la fuente. Las cuentas están comprobadas con los
//! contornos que da CoreText: coinciden en todos los pesos con un error de milésimas de unidad.

use std::borrow::Cow;

use faro_base::{Path, Point};

use crate::bytes::Read;
use crate::file::Table;

pub(crate) struct Hvgl {
    table: Table,
    part_count: usize,
    /// Dónde empieza el índice de piezas. De ahí se cuentan también sus desplazamientos.
    index: usize,
}

/// Composiciones dentro de composiciones. En PingFang hay doce.
const MAX_DEPTH: u32 = 32;
/// Bytes que se leen para dibujar un glifo, contando los de cada pieza las veces que salga. En PingFang, unos pocos
/// miles.
const MAX_WORK: usize = 4 << 20;
/// Lo que cuenta una pieza además de sus bytes: así, aunque sean mínimas, no pasan de unas cuatro mil.
const PART_WORK: usize = 1000;
/// La bandera de las composiciones.
const IS_COMPOSITE: usize = 1;

impl Hvgl {
    pub fn parse(table: Table) -> Option<Hvgl> {
        let head = table.read(0..20)?;
        let (version, part_count, index) = (u16_le(&head, 0)?, u32_le(&head, 8)?, u32_le(&head, 12)?);
        (version == 3).then_some(Hvgl { part_count, index, table })
    }

    /// Contorno de un glifo en unidades de la fuente, con la y hacia arriba. Las primeras piezas de la tabla son los
    /// glifos.
    pub fn outline(&self, glyph: u16, coords: &[f32]) -> Path {
        let mut drawing = Drawing { font: self, path: Path::new(), work_left: MAX_WORK };
        // Si algo está mal, se queda en lo que se haya podido dibujar.
        let _ = drawing.glyph(glyph.into(), coords);
        drawing.path
    }

    fn part(&self, index: usize) -> Option<Cow<'_, [u8]>> {
        let at = self.index + (index < self.part_count).then_some(index)? * 4;
        let ends = self.table.read(at..at + 8)?;
        self.table.read(self.index + u32_le(&ends, 0)?..self.index + u32_le(&ends, 4)?)
    }
}

struct Drawing<'a> {
    font: &'a Hvgl,
    path: Path,
    work_left: usize,
}

impl Drawing<'_> {
    fn glyph(&mut self, index: usize, coords: &[f32]) -> Option<()> {
        let part = self.font.part(index)?;
        let is_composite = u16_le(&part, 0)? & IS_COMPOSITE != 0;
        let (part_count, axis_count) =
            if is_composite { (u16_le(&part, 6)?, u16_le(&part, 8)?) } else { (1, u16_le(&part, 2)?) };
        let mut values = vec![0.0; axis_count.max(coords.len())];
        values.iter_mut().zip(coords).for_each(|(value, coord)| *value = f64::from(*coord));
        self.draw(&part, &mut values, &mut vec![Transform::IDENTITY; part_count.max(1)], 0)
    }

    /// Dibuja una pieza. Lo primero de las dos listas es suyo y lo demás, de las que tiene dentro.
    fn draw(&mut self, part: &[u8], values: &mut [f64], transforms: &mut [Transform], depth: u32) -> Option<()> {
        self.work_left = self.work_left.checked_sub(part.len() + PART_WORK)?;
        let (own, inner) = transforms.split_first_mut()?;
        if u16_le(part, 0)? & IS_COMPOSITE == 0 {
            return self.shape(part, values, own);
        }
        let part = Composite::parse(part)?;
        let (own_values, inner_values) = values.split_at_mut_checked(part.axis_count)?;
        part.spread_values(own_values, inner_values)?;
        part.place_parts(own_values, inner)?;
        for i in 0..part.child_count {
            let at = part.children + i * 8;
            let (index, tree, axis) = (u32_le(part.data, at)?, u16_le(part.data, at + 4)?, u16_le(part.data, at + 6)?);
            let transforms = inner.get_mut(tree..)?;
            let first = transforms.first_mut()?;
            *first = own.then_inner(first);
            if depth < MAX_DEPTH {
                self.draw(&self.font.part(index)?, inner_values.get_mut(axis..)?, transforms, depth + 1)?;
            }
        }
        Some(())
    }

    fn shape(&mut self, part: &[u8], values: &[f64], transform: &Transform) -> Option<()> {
        let (axis_count, path_count, segment_count) = (u16_le(part, 2)?, u16_le(part, 4)?, u16_le(part, 6)?);
        let blends = 8 + path_count * 2;
        let blend_types = part.part(blends, segment_count)?;
        // Detrás va una matriz: la columna de los puntos por defecto y dos por eje, lo que cambian al bajar y al subir
        // del todo.
        let (matrix, size) = ((blends + segment_count).next_multiple_of(8), segment_count * 32);
        let column = |i: usize| {
            Some(part.part(matrix + i * size, size)?.as_chunks::<8>().0.iter().map(|b| f64::from_le_bytes(*b)))
        };
        let mut numbers: Vec<f64> = column(0)?.collect();
        for (axis, value) in values.iter().enumerate().take(axis_count).filter(|(_, value)| **value != 0.0) {
            let deltas = column(1 + axis * 2 + usize::from(*value > 0.0))?;
            numbers.iter_mut().zip(deltas).for_each(|(number, delta)| *number += delta * value.abs());
        }
        let mut segments: Vec<Segment> =
            numbers.as_chunks::<4>().0.iter().map(|[a, b, c, d]| Segment { on: (*a, *b), off: (*c, *d) }).collect();
        let (mut segments, mut blend_types) = (&mut segments[..], blend_types);
        for i in 0..path_count {
            let count = u16_le(part, 8 + i * 2)?;
            let (path, rest) = segments.split_at_mut_checked(count)?;
            blend(path, &blend_types[..count]);
            self.add_path(path, transform);
            (segments, blend_types) = (rest, &blend_types[count..]);
        }
        Some(())
    }

    fn add_path(&mut self, segments: &[Segment], transform: &Transform) {
        let place = |(x, y)| {
            let (x, y) = transform.apply(x, y);
            Point::new(x as f32, y as f32)
        };
        let Some(first) = segments.first() else { return };
        self.path.move_to(place(first.on));
        for (i, segment) in segments.iter().enumerate() {
            let next = segments.get(i + 1).unwrap_or(first).on;
            // Con el punto de control en un extremo, la curva es una recta.
            if segment.off == segment.on || segment.off == next {
                self.path.line_to(place(next));
            } else {
                self.path.quad_to(place(segment.off), place(next));
            }
        }
        self.path.close();
    }
}

/// Un trozo de contorno: el punto donde empieza y el que tira de la curva hasta el siguiente.
struct Segment {
    on: (f64, f64),
    off: (f64, f64),
}

/// Recoloca los puntos por los que pasa el contorno. Al variar una forma, cada punto se mueve en línea recta por su
/// cuenta, y sin esto las curvas se quebrarían en las uniones.
fn blend(segments: &mut [Segment], types: &[u8]) {
    /// El punto está a una fracción del camino entre los dos de control que lo rodean. Esa fracción se guarda en el
    /// lugar de su x.
    const CURVE: u8 = 0;
    /// El punto se lleva al más cercano de la recta que une esos dos.
    const TANGENT: u8 = 2;
    // Hay una esquina (1), que se deja como está, y dos modos más que ninguna forma de PingFang usa: se tratan igual.
    for i in 0..segments.len() {
        let before = segments[i.checked_sub(1).unwrap_or(segments.len() - 1)].off;
        let Segment { on, off } = &mut segments[i];
        let (dx, dy) = (off.0 - before.0, off.1 - before.1);
        let fraction = match types[i] {
            CURVE => on.0,
            TANGENT if (dx, dy) == (0.0, 0.0) => 0.0,
            TANGENT => ((on.0 - before.0) * dx + (on.1 - before.1) * dy) / (dx * dx + dy * dy),
            _ => continue,
        };
        let fraction = fraction.clamp(0.0, 1.0);
        *on = (before.0 + dx * fraction, before.1 + dy * fraction);
    }
}

/// La cabecera de una composición.
struct Composite<'a> {
    data: &'a [u8],
    axis_count: usize,
    child_count: usize,
    children: usize,
    values: Deltas,
    columns: usize,
    translations: Deltas,
    rotations: Deltas,
}

/// Una lista de cambios: los que se aplican siempre y los que dependen del valor de un eje.
struct Deltas {
    fixed_count: usize,
    varying_count: usize,
    fixed: usize,
    varying: usize,
}

impl Composite<'_> {
    fn parse(data: &[u8]) -> Option<Composite<'_>> {
        let field = |i: usize| u16_le(data, i * 2);
        // Las posiciones se cuentan de cuatro en cuatro bytes.
        let place = |i: usize| Some(field(i)? * 4);
        let moves = |fixed: usize, varying: usize, at: usize, size: usize| {
            let (fixed_count, varying_count, fixed) = (field(fixed)?, field(varying)?, place(at)?);
            Some(Deltas { fixed_count, varying_count, fixed, varying: fixed + fixed_count * size })
        };
        Some(Composite {
            data,
            axis_count: field(1)?,
            child_count: field(2)?,
            children: place(12)?,
            columns: place(13)?,
            values: Deltas { fixed_count: field(6)?, varying_count: field(7)?, fixed: place(14)?, varying: place(15)? },
            translations: moves(8, 10, 16, 8)?,
            rotations: moves(9, 11, 17, 4)?,
        })
    }

    /// Suma a los valores de las piezas de dentro lo que les toca según los propios.
    fn spread_values(&self, own: &[f64], inner: &mut [f64]) -> Option<()> {
        let mut add = |row: usize, at: usize, amount: f64| -> Option<()> {
            *inner.get_mut(row)? += f64::from(f32_le(self.data, at)?) * amount;
            Some(())
        };
        // La matriz de cambios es casi toda ceros. De cada columna, que son dos por eje, se guarda dónde empieza y las
        // filas que no lo son.
        let rows = self.columns + (own.len() * 2 + 1) * 2;
        for i in 0..self.values.fixed_count {
            add(u16_le(self.data, rows + i * 2)?, self.values.fixed + i * 4, 1.0)?;
        }
        let rows = rows + self.values.fixed_count * 2;
        for (axis, value) in own.iter().enumerate().filter(|(_, value)| **value != 0.0) {
            let column = self.columns + (axis * 2 + usize::from(*value > 0.0)) * 2;
            for i in u16_le(self.data, column)?..u16_le(self.data, column + 2)? {
                add(u16_le(self.data, rows + i * 2)?, self.values.varying + i * 4, value.abs())?;
            }
        }
        Some(())
    }

    /// Mueve y gira las piezas de dentro.
    fn place_parts(&self, own: &[f64], inner: &mut [Transform]) -> Option<()> {
        let (translations, rotations) = (&self.translations, &self.rotations);
        let translation = |list: usize, i: usize| {
            Some((f64::from(f32_le(self.data, list + i * 8)?), f64::from(f32_le(self.data, list + i * 8 + 4)?)))
        };
        let rotation = |list: usize, i: usize| f32_le(self.data, list + i * 4).map(f64::from);
        // Detrás de las cantidades va a qué se aplican: fila (la pieza) y columna (el eje y su signo) las que varían, y
        // solo fila las fijas.
        let translation_cells = translations.varying + translations.varying_count * 8;
        let rotation_cells = rotations.varying + rotations.varying_count * 4;
        let cell =
            |list: usize, i: usize| Some((u16_le(self.data, list + i * 4)?, u16_le(self.data, list + i * 4 + 2)?));

        // Cada cambio se aplica por fuera de los de la lista que van detrás. Por eso se recorre al revés, y los fijos
        // quedan para el final.
        let (mut t, mut r) = (translations.varying_count, rotations.varying_count);
        while t > 0 || r > 0 {
            let next_translation = if t > 0 { Some(cell(translation_cells, t - 1)?) } else { None };
            let next_rotation = if r > 0 { Some(cell(rotation_cells, r - 1)?) } else { None };
            let (row, column) = next_translation.max(next_rotation)?;
            let (mut shift, mut angle) = ((0.0, 0.0), 0.0);
            if next_translation == Some((row, column)) {
                t -= 1;
                shift = translation(translations.varying, t)?;
            }
            if next_rotation == Some((row, column)) {
                r -= 1;
                angle = rotation(rotations.varying, r)?;
            }
            let value = *own.get(column / 2)?;
            if value != 0.0 && (value > 0.0) == (column % 2 == 1) {
                let transform = inner.get_mut(row)?;
                *transform = Transform::part_way(shift, angle, value.abs()).then_inner(transform);
            }
        }
        for i in 0..rotations.fixed_count {
            let transform = inner.get_mut(u16_le(self.data, rotation_cells + rotations.varying_count * 4 + i * 2)?)?;
            *transform = Transform::rotation(rotation(rotations.fixed, i)?).then_inner(transform);
        }
        for i in 0..translations.fixed_count {
            let row = u16_le(self.data, translation_cells + translations.varying_count * 4 + i * 2)?;
            let transform = inner.get_mut(row)?;
            *transform = Transform::translation(translation(translations.fixed, i)?).then_inner(transform);
        }
        Some(())
    }
}

/// Giro y traslación, con el convenio de [`faro_base::Affine`]. Se calcula con más precisión porque en un árbol se
/// encadenan muchos.
#[derive(Clone, Copy)]
struct Transform {
    cos: f64,
    sin: f64,
    x: f64,
    y: f64,
}

impl Transform {
    const IDENTITY: Transform = Transform { cos: 1.0, sin: 0.0, x: 0.0, y: 0.0 };

    fn translation((x, y): (f64, f64)) -> Transform {
        Transform { x, y, ..Transform::IDENTITY }
    }

    fn rotation(angle: f64) -> Transform {
        let (sin, cos) = angle.sin_cos();
        Transform { cos, sin, x: 0.0, y: 0.0 }
    }

    /// Una parte del movimiento que consiste en girar `angle` y trasladar `shift`. Un giro con traslación es un giro
    /// sin ella alrededor de otro punto, así que la pieza recorre un arco.
    fn part_way(shift: (f64, f64), angle: f64, amount: f64) -> Transform {
        let whole = Transform::rotation(angle);
        // Si el giro no se nota, el centro se va al infinito.
        if whole.cos == 1.0 {
            return Transform::translation((shift.0 * amount, shift.1 * amount));
        }
        let ratio = whole.sin / (1.0 - whole.cos);
        let center = ((shift.0 - shift.1 * ratio) / 2.0, (shift.1 + shift.0 * ratio) / 2.0);
        let (to_origin, back) = (Transform::translation((-center.0, -center.1)), Transform::translation(center));
        back.then_inner(&Transform::rotation(angle * amount).then_inner(&to_origin))
    }

    fn then_inner(&self, inner: &Transform) -> Transform {
        let (x, y) = self.apply(inner.x, inner.y);
        Transform {
            cos: self.cos * inner.cos - self.sin * inner.sin,
            sin: self.sin * inner.cos + self.cos * inner.sin,
            x,
            y,
        }
    }

    fn apply(&self, x: f64, y: f64) -> (f64, f64) {
        (self.cos * x - self.sin * y + self.x, self.sin * x + self.cos * y + self.y)
    }
}

fn u16_le(data: &[u8], at: usize) -> Option<usize> {
    data.array_at(at).map(|bytes| u16::from_le_bytes(bytes).into())
}

fn u32_le(data: &[u8], at: usize) -> Option<usize> {
    data.array_at(at).map(|bytes| u32::from_le_bytes(bytes) as usize)
}

fn f32_le(data: &[u8], at: usize) -> Option<f32> {
    data.array_at(at).map(f32::from_le_bytes)
}
