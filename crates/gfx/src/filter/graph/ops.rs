//! Los efectos que miran más de un píxel o más de una entrada.

use faro_base::{Rect, Sides};

use super::super::zone::{Zone, ZoneRef};
use crate::blend::BlendMode;
use crate::pixel::{CLEAR, Pixel, unpremultiply};
use crate::rect::{FAR, outset};

/// Qué hay más allá del borde de la entrada de una convolución.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum EdgeMode {
    /// El color del borde.
    #[default]
    Duplicate,
    /// Lo del borde contrario.
    Wrap,
    /// Nada.
    None,
}

/// `feConvolveMatrix`: cada píxel es una suma de los de alrededor.
#[derive(Debug, Clone, PartialEq)]
pub struct Convolution {
    /// Columnas y filas de la matriz.
    pub order: [usize; 2],
    /// Los pesos, por filas. Como en la norma, se aplican dados la vuelta.
    pub kernel: Vec<f32>,
    /// Entre cuánto se divide la suma.
    pub divisor: f32,
    /// Lo que se suma al final.
    pub bias: f32,
    /// La casilla que cae sobre el píxel que se calcula.
    pub target: [usize; 2],
    /// Más allá del borde.
    pub edges: EdgeMode,
    /// El alfa se queda como está.
    pub keeps_alpha: bool,
}

impl Convolution {
    /// Verdadero si las medidas y los números cuadran.
    pub(super) fn is_valid(&self) -> bool {
        let [columns, rows] = self.order;
        columns.checked_mul(rows).is_some_and(|len| len > 0 && len == self.kernel.len())
            && self.target[0] < columns
            && self.target[1] < rows
            && self.kernel.iter().chain([&self.divisor, &self.bias]).all(|v| v.is_finite())
            && self.divisor != 0.0
    }

    /// A cuántos píxeles está una casilla en un eje.
    fn away(&self, i: usize, axis: usize, step: [f32; 2]) -> i32 {
        ((i as f32 - self.target[axis] as f32) * step[axis]).round().clamp(-(FAR as f32), FAR as f32) as i32
    }

    /// Lo que hace falta de la entrada para calcular `wanted`, que está en `whole`.
    pub(super) fn reach(&self, step: [f32; 2], whole: Rect<i32>, wanted: Rect<i32>) -> Rect<i32> {
        if self.edges == EdgeMode::Wrap {
            return whole;
        }
        let ends = |axis: usize| {
            let (a, b) = (self.away(0, axis, step), self.away(self.order[axis] - 1, axis, step));
            (a.min(b).min(0), a.max(b).max(0))
        };
        let ((left, right), (top, bottom)) = (ends(0), ends(1));
        outset(wanted, Sides::new(-top, right, bottom, -left)).intersect(&whole).unwrap_or_default()
    }

    /// `step` son los píxeles que hay entre una casilla y otra, y `whole`, la zona de la entrada.
    pub(super) fn run(&self, from: ZoneRef<'_, 4>, step: [f32; 2], whole: Rect<i32>, wanted: Rect<i32>) -> Zone<4> {
        let mut out = Zone::new(wanted);
        let wanted = out.rect();
        let source = from.rect();
        let edge = |v: i32, start: i32, len: i32| match self.edges {
            _ if len <= 0 => None,
            _ if v >= start && v < start + len => Some(v),
            EdgeMode::Duplicate => Some(v.clamp(start, start + len - 1)),
            EdgeMode::Wrap => Some(start + (v - start).rem_euclid(len)),
            EdgeMode::None => None,
        };
        let get = |x: Option<i32>, y: Option<i32>| -> Pixel {
            let (Some(x), Some(y)) = (x, y) else { return CLEAR };
            let is_inside = x >= source.x && x < source.right() && y >= source.y && y < source.bottom();
            if is_inside { from.row(y)[(x - source.x) as usize] } else { CLEAR }
        };
        let [columns, rows] = self.order;
        let away = |i: usize, axis: usize| self.away(i, axis, step);
        let taps: Vec<(i32, i32, f32)> = (0..rows)
            .flat_map(|j| (0..columns).map(move |i| (i, j)))
            .map(|(i, j)| {
                (away(i, 0), away(j, 1), self.kernel[(rows - 1 - j) * columns + columns - 1 - i] / self.divisor)
            })
            .filter(|(_, _, weight)| *weight != 0.0)
            .collect();
        for y in wanted.y..wanted.bottom() {
            for (x, p) in (wanted.x..).zip(out.span_mut(y, wanted.x, wanted.right())) {
                let mut sum = [0.0f32; 4];
                for (dx, dy, weight) in &taps {
                    let mut near = get(edge(x + dx, whole.x, whole.width), edge(y + dy, whole.y, whole.height));
                    if self.keeps_alpha {
                        near = unpremultiply(near);
                    }
                    (0..4).for_each(|c| sum[c] += f32::from(near[c]) * weight);
                }
                if self.keeps_alpha {
                    let own = get(Some(x), Some(y))[3];
                    let alpha = f32::from(own) / 255.0;
                    let color = |c: usize| ((sum[c] + self.bias * 255.0).clamp(0.0, 255.0) * alpha + 0.5) as u8;
                    *p = [color(0), color(1), color(2), own];
                } else {
                    let alpha = (sum[3] + self.bias * 255.0).clamp(0.0, 255.0);
                    let color = |c: usize| ((sum[c] + self.bias * 255.0).clamp(0.0, alpha) + 0.5) as u8;
                    *p = [color(0), color(1), color(2), (alpha + 0.5) as u8];
                }
            }
        }
        out
    }
}

/// Una fila entera de `wanted`, con transparente donde la zona no llega.
fn full_row(from: ZoneRef<'_, 4>, y: i32, wanted: Rect<i32>, row: &mut [Pixel]) {
    row.fill(CLEAR);
    let r = from.rect();
    let (left, right) = (r.x.max(wanted.x), r.right().min(wanted.right()));
    if y >= r.y && y < r.bottom() && left < right {
        let part = &from.row(y)[(left - r.x) as usize..(right - r.x) as usize];
        row[(left - wanted.x) as usize..][..part.len()].copy_from_slice(part);
    }
}

/// Pone una zona sobre otra.
pub(super) fn blend(above: ZoneRef<'_, 4>, below: Zone<4>, mode: BlendMode, wanted: Rect<i32>) -> Zone<4> {
    combine(above, below, wanted, |below, above| mode.blend(below, above))
}

/// `k1·a·b + k2·a + k3·b + k4`, con el color premultiplicado.
pub(super) fn arithmetic(a: ZoneRef<'_, 4>, b: Zone<4>, [k1, k2, k3, k4]: [f32; 4], wanted: Rect<i32>) -> Zone<4> {
    combine(a, b, wanted, |b, a| {
        for (b, a) in b.iter_mut().zip(a) {
            let mix = |c: usize| {
                let (a, b) = (f32::from(a[c]), f32::from(b[c]));
                (k1 * a * b / 255.0 + k2 * a + k3 * b + k4 * 255.0).clamp(0.0, 255.0)
            };
            let alpha = mix(3);
            // Ningún canal puede pasar del alfa.
            *b = [mix(0).min(alpha), mix(1).min(alpha), mix(2).min(alpha), alpha].map(|v| (v + 0.5) as u8);
        }
    })
}

fn combine(a: ZoneRef<'_, 4>, b: Zone<4>, wanted: Rect<i32>, mix: impl Fn(&mut [Pixel], &[Pixel])) -> Zone<4> {
    let mut out = b.moved_to(wanted);
    let wanted = out.rect();
    let mut row = vec![CLEAR; wanted.width as usize];
    for y in wanted.y..wanted.bottom() {
        full_row(a, y, wanted, &mut row);
        mix(out.span_mut(y, wanted.x, wanted.right()), &row);
    }
    out
}

/// Llena `wanted` con copias de una zona.
pub(super) fn tile(from: ZoneRef<'_, 4>, tile: Rect<i32>, wanted: Rect<i32>) -> Zone<4> {
    let mut out = Zone::new(wanted);
    let wanted = out.rect();
    if tile.is_empty() {
        return out;
    }
    let mut row = vec![CLEAR; tile.width as usize];
    for y in wanted.y..wanted.bottom() {
        full_row(from, tile.y + (y - tile.y).rem_euclid(tile.height), tile, &mut row);
        for (x, p) in (wanted.x..).zip(out.span_mut(y, wanted.x, wanted.right())) {
            *p = row[(x - tile.x).rem_euclid(tile.width) as usize];
        }
    }
    out
}

/// Mueve los píxeles de `from` según los colores de `map`. `by` es lo que se mueven, en píxeles, entre un color y el contrario.
pub(super) fn displace(
    from: ZoneRef<'_, 4>,
    map: ZoneRef<'_, 4>,
    by: [f32; 2],
    channels: [usize; 2],
    wanted: Rect<i32>,
) -> Zone<4> {
    let mut out = Zone::new(wanted);
    let wanted = out.rect();
    let source = from.rect();
    let mut row = vec![CLEAR; wanted.width as usize];
    for y in wanted.y..wanted.bottom() {
        full_row(map, y, wanted, &mut row);
        for ((x, p), color) in (wanted.x..).zip(out.span_mut(y, wanted.x, wanted.right())).zip(&row) {
            let color = unpremultiply(*color);
            let away =
                |axis: usize| (by[axis] * (f32::from(color[channels[axis].min(3)]) / 255.0 - 0.5) + 0.5).floor() as i32;
            let (x, y) = (x.saturating_add(away(0)), y.saturating_add(away(1)));
            if x >= source.x && x < source.right() && y >= source.y && y < source.bottom() {
                *p = from.row(y)[(x - source.x) as usize];
            }
        }
    }
    out
}
