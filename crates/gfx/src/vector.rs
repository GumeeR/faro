//! Puntos y transformaciones en `f64`.
//!
//! La API recibe los `f32` de `faro_base`, pero por dentro se calcula en doble precisión: en una página de 100 000 píxeles
//! de alto, un `f32` ya no distingue centésimas de píxel y los bordes temblarían al desplazarla.

use std::ops::{Add, Mul, Sub};

use faro_base::{Affine, Point, Rect};

/// Punto o vector.
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub(crate) struct Vec2 {
    pub x: f64,
    pub y: f64,
}

impl From<Point> for Vec2 {
    fn from(p: Point) -> Vec2 {
        Vec2::new(f64::from(p.x), f64::from(p.y))
    }
}

impl Add for Vec2 {
    type Output = Vec2;
    fn add(self, o: Vec2) -> Vec2 {
        Vec2::new(self.x + o.x, self.y + o.y)
    }
}

impl Sub for Vec2 {
    type Output = Vec2;
    fn sub(self, o: Vec2) -> Vec2 {
        Vec2::new(self.x - o.x, self.y - o.y)
    }
}

impl Mul<f64> for Vec2 {
    type Output = Vec2;
    fn mul(self, k: f64) -> Vec2 {
        Vec2::new(self.x * k, self.y * k)
    }
}

impl Vec2 {
    pub const fn new(x: f64, y: f64) -> Vec2 {
        Vec2 { x, y }
    }

    pub fn dot(self, o: Vec2) -> f64 {
        self.x * o.x + self.y * o.y
    }

    /// Positivo si `o` queda a la derecha de `self` mirando la pantalla, con la y hacia abajo.
    pub fn cross(self, o: Vec2) -> f64 {
        self.x * o.y - self.y * o.x
    }

    pub fn length(self) -> f64 {
        self.x.hypot(self.y)
    }

    pub fn is_finite(self) -> bool {
        self.x.is_finite() && self.y.is_finite()
    }

    pub fn lerp(self, o: Vec2, t: f64) -> Vec2 {
        self + (o - self) * t
    }

    /// Girado un ángulo en radianes, positivo hacia la derecha.
    pub fn rotate(self, angle: f64) -> Vec2 {
        let (sin, cos) = angle.sin_cos();
        Vec2::new(self.x * cos - self.y * sin, self.x * sin + self.y * cos)
    }

    /// Lo que hay que girar para apuntar hacia donde `o`, por el lado más corto.
    pub fn angle_to(self, o: Vec2) -> f64 {
        self.cross(o).atan2(self.dot(o))
    }

    /// En `f32`, para devolverlo por la API.
    pub fn to_point(self) -> Point {
        Point::new(self.x as f32, self.y as f32)
    }
}

/// Transformación afín con el convenio de [`Affine`].
#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) struct Matrix {
    pub a: f64,
    pub b: f64,
    pub c: f64,
    pub d: f64,
    pub e: f64,
    pub f: f64,
}

impl From<&Affine> for Matrix {
    fn from(m: &Affine) -> Matrix {
        let [a, b, c, d, e, f] = [m.a, m.b, m.c, m.d, m.e, m.f].map(f64::from);
        Matrix { a, b, c, d, e, f }
    }
}

impl Matrix {
    pub fn is_finite(&self) -> bool {
        [self.a, self.b, self.c, self.d, self.e, self.f].iter().all(|v| v.is_finite())
    }

    pub fn apply(&self, p: Vec2) -> Vec2 {
        Vec2::new(self.a * p.x + self.c * p.y + self.e, self.b * p.x + self.d * p.y + self.f)
    }

    /// Aplica primero `inner` y después `self`.
    pub fn then_inner(&self, inner: &Matrix) -> Matrix {
        let (x, y) = (Vec2::new(inner.a, inner.b), Vec2::new(inner.c, inner.d));
        let (x, y) = (self.apply_vector(x), self.apply_vector(y));
        let o = self.apply(Vec2::new(inner.e, inner.f));
        Matrix { a: x.x, b: x.y, c: y.x, d: y.y, e: o.x, f: o.y }
    }

    /// Imagen de un vector: sin la traslación.
    pub fn apply_vector(&self, p: Vec2) -> Vec2 {
        Vec2::new(self.a * p.x + self.c * p.y, self.b * p.x + self.d * p.y)
    }

    /// Rectángulo que envuelve la imagen de otro, como `(izquierda, arriba, derecha, abajo)`.
    pub fn apply_rect(&self, r: &Rect) -> [f64; 4] {
        let [l, t, w, h] = [r.x, r.y, r.width, r.height].map(f64::from);
        let corners = [(l, t), (l + w, t), (l + w, t + h), (l, t + h)].map(|(x, y)| self.apply(Vec2::new(x, y)));
        corners.iter().fold([f64::INFINITY, f64::INFINITY, f64::NEG_INFINITY, f64::NEG_INFINITY], |b, p| {
            [b[0].min(p.x), b[1].min(p.y), b[2].max(p.x), b[3].max(p.y)]
        })
    }

    /// La que la deshace, o `None` si aplasta el plano o tiene coeficientes que no son números.
    pub fn invert(&self) -> Option<Matrix> {
        let det = self.a * self.d - self.b * self.c;
        // El tamaño de los coeficientes dice qué determinante es cero: con uno escrito en `f32`, por debajo de esto
        // solo queda el error de redondeo.
        let scale = self.a.abs().max(self.b.abs()).max(self.c.abs()).max(self.d.abs());
        let flat = det.abs() <= scale * scale * 1e-12;
        if flat || !self.is_finite() {
            return None;
        }
        let k = 1.0 / det;
        let m = Matrix {
            a: self.d * k,
            b: -self.b * k,
            c: -self.c * k,
            d: self.a * k,
            e: (self.c * self.f - self.d * self.e) * k,
            f: (self.b * self.e - self.a * self.f) * k,
        };
        m.is_finite().then_some(m)
    }

    /// Cuánto alarga, como mucho, un vector: el mayor de sus valores singulares.
    pub fn max_scale(&self) -> f64 {
        let (x, y) = (Vec2::new(self.a, self.b), Vec2::new(self.c, self.d));
        let (p, q) = (x.dot(x) + y.dot(y), x.dot(x) - y.dot(y));
        ((p + q.hypot(2.0 * x.dot(y))) / 2.0).sqrt()
    }

    /// Verdadero si los rectángulos siguen siendo rectángulos paralelos a los ejes.
    pub fn is_axis_aligned(&self) -> bool {
        (self.b == 0.0 && self.c == 0.0) || (self.a == 0.0 && self.d == 0.0)
    }
}

/// Un número entre cero y `most`. Un `NaN` es cero; `clamp` lo dejaría pasar.
pub(crate) fn up_to(most: f64, v: f64) -> f64 {
    if v > 0.0 { v.min(most) } else { 0.0 }
}

/// `floor` a entero que satura. Sin SSE4.1, `f64::floor` es una llamada a función; esto no.
#[inline(always)]
pub(crate) fn floor_i32(v: f64) -> i32 {
    let i = v as i32;
    i.saturating_sub(i32::from(v < f64::from(i)))
}

/// `ceil` a entero que satura.
#[inline(always)]
pub(crate) fn ceil_i32(v: f64) -> i32 {
    let i = v as i32;
    i.saturating_add(i32::from(v > f64::from(i)))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn suelo_y_techo_coinciden_con_los_de_la_biblioteca() {
        for v in [-2.5, -2.0, -0.1, -0.0, 0.0, 0.9, 1.0, 7.25, 1e9, -1e9] {
            assert_eq!(f64::from(floor_i32(v)), v.floor(), "suelo de {v}");
            assert_eq!(f64::from(ceil_i32(v)), v.ceil(), "techo de {v}");
        }
        assert_eq!((floor_i32(1e300), floor_i32(-1e300)), (i32::MAX, i32::MIN));
        assert_eq!((ceil_i32(1e300), ceil_i32(-1e300)), (i32::MAX, i32::MIN));
    }

    #[test]
    fn la_escala_maxima_es_la_del_vector_que_mas_crece() {
        faro_base::rng::check("max_scale", 200, |rng| {
            let mut v = || f64::from(rng.f32()) * 4.0 - 2.0;
            let m = Matrix { a: v(), b: v(), c: v(), d: v(), e: 0.0, f: 0.0 };
            let brute = (0..2000).map(|i| f64::from(i) * std::f64::consts::PI / 2000.0);
            let brute = brute.map(|a| m.apply_vector(Vec2::new(a.cos(), a.sin())).length()).fold(0.0, f64::max);
            assert!((m.max_scale() - brute).abs() < 1e-4 * brute.max(1.0), "{} {brute}", m.max_scale());
        });
    }

    #[test]
    fn invertir_deshace() {
        let m = Matrix { a: 2.0, b: 1.0, c: -1.0, d: 3.0, e: 100.0, f: -7.0 };
        let p = m.invert().unwrap().apply(m.apply(Vec2::new(5.0, 6.0)));
        assert!((p - Vec2::new(5.0, 6.0)).length() < 1e-12);
        assert!(Matrix { a: 1.0, b: 2.0, c: 2.0, d: 4.0, e: 0.0, f: 0.0 }.invert().is_none());
        assert!(Matrix { a: f64::NAN, ..m }.invert().is_none());
        assert!(Matrix { a: 1e-9, b: 0.0, c: 0.0, d: 1e-9, e: 0.0, f: 0.0 }.invert().is_some(), "pequeña no es plana");
    }
}
