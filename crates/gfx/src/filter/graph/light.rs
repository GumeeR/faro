//! Luces: `feDiffuseLighting` y `feSpecularLighting` (Filter Effects 1 §9.10 a §9.13).
//!
//! El alfa de la entrada es la altura de un relieve, y lo que se dibuja, cómo lo ilumina una luz.

use faro_base::{Color, Rect};

use super::super::zone::{Zone, ZoneRef};
use super::color;
use crate::pixel::Pixel;

/// De dónde viene la luz, en el espacio del usuario.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Light {
    /// Desde muy lejos: el ángulo en el plano y la altura, en radianes.
    Distant {
        /// Desde qué lado.
        azimuth: f32,
        /// A qué altura sobre el plano.
        elevation: f32,
    },
    /// Desde un punto.
    Point([f32; 3]),
    /// Desde un foco.
    Spot {
        /// Dónde está.
        at: [f32; 3],
        /// Hacia dónde apunta.
        toward: [f32; 3],
        /// Lo que se concentra la luz.
        exponent: f32,
        /// El coseno del ángulo del cono, si tiene límite.
        limit: Option<f32>,
    },
}

/// Cómo devuelve la luz el relieve.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Reflection {
    /// Mate. El resultado es opaco.
    Diffuse(f32),
    /// Con brillo: cuánto, y lo concentrado que está. El resultado es transparente donde no brilla.
    Specular(f32, f32),
}

/// Un relieve iluminado.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Lighting {
    /// La luz.
    pub light: Light,
    /// Su color.
    pub color: Color,
    /// La altura de lo que es opaco del todo.
    pub height: f32,
    /// El material.
    pub reflection: Reflection,
}

fn dot(a: [f32; 3], b: [f32; 3]) -> f32 {
    a[0] * b[0] + a[1] * b[1] + a[2] * b[2]
}

fn unit(v: [f32; 3]) -> [f32; 3] {
    let length = dot(v, v).sqrt();
    if length > 0.0 { v.map(|c| c / length) } else { v }
}

fn between(from: [f32; 3], to: [f32; 3]) -> [f32; 3] {
    unit(std::array::from_fn(|i| to[i] - from[i]))
}

impl Lighting {
    /// Lo mismo con las medidas en píxeles.
    pub(super) fn in_pixels(mut self, place: impl Fn([f32; 3]) -> [f32; 3], scale: f32) -> Lighting {
        self.height *= scale;
        match &mut self.light {
            Light::Distant { .. } => {}
            Light::Point(at) => *at = place(*at),
            Light::Spot { at, toward, .. } => (*at, *toward) = (place(*at), place(*toward)),
        }
        self
    }

    /// Ilumina lo que cae en `wanted`. `from` es el relieve, y `whole` la zona en la que lo hay: en su borde no se mira lo de fuera.
    pub(super) fn run(&self, from: ZoneRef<'_, 4>, whole: Rect<i32>, is_linear: bool, wanted: Rect<i32>) -> Zone<4> {
        let mut out = Zone::new(wanted);
        let light = [self.color.r, self.color.g, self.color.b].map(|v| if is_linear { color::linear(v) } else { v });
        let source = from.rect();
        let height = |x: i32, y: i32| {
            let is_inside = x >= source.x && x < source.right() && y >= source.y && y < source.bottom();
            if is_inside { f32::from(from.row(y)[(x - source.x) as usize][3]) / 255.0 } else { 0.0 }
        };
        let wanted = out.rect();
        for y in wanted.y..wanted.bottom() {
            // Las tres filas y las tres columnas, menos las que no existen.
            let rows = (y - 1).max(whole.y)..(y + 2).min(whole.bottom());
            for (x, p) in (wanted.x..).zip(out.span_mut(y, wanted.x, wanted.right())) {
                let columns = (x - 1).max(whole.x)..(x + 2).min(whole.right());
                let weight = |a: i32, b: i32| if a == b { 2.0 } else { 1.0 };
                let slope = |lines: &std::ops::Range<i32>,
                             across: &std::ops::Range<i32>,
                             at: i32,
                             get: &dyn Fn(i32, i32) -> f32| {
                    let (mut sum, mut total) = (0.0, 0.0);
                    for line in lines.clone() {
                        let w = weight(line, at);
                        sum += w * (get(across.end - 1, line) - get(across.start, line));
                        total += w;
                    }
                    let step = (across.end - 1 - across.start).max(1) as f32;
                    if total > 0.0 { 2.0 * sum / (total * step) } else { 0.0 }
                };
                let dx = slope(&rows, &columns, y, &|a, b| height(a, b));
                let dy = slope(&columns, &rows, x, &|a, b| height(b, a));
                let normal = unit([-self.height * dx, -self.height * dy, 1.0]);
                let at = [x as f32 + 0.5, y as f32 + 0.5, self.height * height(x, y)];
                *p = self.shade(normal, at, light);
            }
        }
        out
    }

    fn shade(&self, normal: [f32; 3], at: [f32; 3], color: [f32; 3]) -> Pixel {
        let (toward_light, strength) = match self.light {
            Light::Distant { azimuth, elevation } => {
                let (sin, cos) = elevation.sin_cos();
                ([azimuth.cos() * cos, azimuth.sin() * cos, sin], 1.0)
            }
            Light::Point(from) => (between(at, from), 1.0),
            Light::Spot { at: from, toward, exponent, limit } => {
                let ray = between(at, from);
                let aligned = -dot(ray, between(from, toward));
                // El borde del cono se difumina un poco para que no salgan dientes.
                const SOFT: f32 = 0.016;
                let inside = limit.map_or(1.0, |limit| ((aligned - limit) / SOFT).clamp(0.0, 1.0));
                (ray, if aligned > 0.0 { aligned.powf(exponent) * inside } else { 0.0 })
            }
        };
        let amount = match self.reflection {
            Reflection::Diffuse(k) => k * dot(normal, toward_light),
            Reflection::Specular(k, exponent) => {
                let half = unit([toward_light[0], toward_light[1], toward_light[2] + 1.0]);
                k * dot(normal, half).max(0.0).powf(exponent)
            }
        };
        let [r, g, b] = color.map(|c| ((c * amount * strength).clamp(0.0, 1.0) * 255.0 + 0.5) as u8);
        match self.reflection {
            Reflection::Diffuse(_) => [r, g, b, 255],
            Reflection::Specular(..) => [r, g, b, r.max(g).max(b)],
        }
    }
}
