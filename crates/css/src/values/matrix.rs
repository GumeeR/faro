//! Matrices de 4×4 para las transformaciones, y su descomposición para poder interpolarlas (CSS Transforms 2 §18).

use faro_base::{Affine, Point};

use super::measures::to_f32;
use super::{CssWriter, ToCss};

/// Transformación en tres dimensiones. Se guarda por columnas, en el mismo orden en que `matrix3d()` escribe sus números.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Matrix4(pub [f64; 16]);

impl Matrix4 {
    /// La que no hace nada.
    pub const IDENTITY: Matrix4 =
        Matrix4([1.0, 0.0, 0.0, 0.0, 0.0, 1.0, 0.0, 0.0, 0.0, 0.0, 1.0, 0.0, 0.0, 0.0, 0.0, 1.0]);

    /// La de `matrix(a, b, c, d, e, f)`.
    pub const fn from_2d([a, b, c, d, e, f]: [f64; 6]) -> Matrix4 {
        Matrix4([a, b, 0.0, 0.0, c, d, 0.0, 0.0, 0.0, 0.0, 1.0, 0.0, e, f, 0.0, 1.0])
    }

    /// Desplazamiento.
    pub const fn translate(x: f64, y: f64, z: f64) -> Matrix4 {
        Matrix4([1.0, 0.0, 0.0, 0.0, 0.0, 1.0, 0.0, 0.0, 0.0, 0.0, 1.0, 0.0, x, y, z, 1.0])
    }

    /// Escala.
    pub const fn scale(x: f64, y: f64, z: f64) -> Matrix4 {
        Matrix4([x, 0.0, 0.0, 0.0, 0.0, y, 0.0, 0.0, 0.0, 0.0, z, 0.0, 0.0, 0.0, 0.0, 1.0])
    }

    /// Giro de unos grados alrededor de un eje, que no hace falta que mida uno. Sin eje no gira.
    pub fn rotate(x: f64, y: f64, z: f64, degrees: f64) -> Matrix4 {
        let length = (x * x + y * y + z * z).sqrt();
        if length == 0.0 {
            return Matrix4::IDENTITY;
        }
        let (x, y, z) = (x / length, y / length, z / length);
        let (sin, cos) = sin_cos_degrees(degrees);
        let k = 1.0 - cos;
        Matrix4([
            cos + x * x * k,
            x * y * k + z * sin,
            x * z * k - y * sin,
            0.0,
            x * y * k - z * sin,
            cos + y * y * k,
            y * z * k + x * sin,
            0.0,
            x * z * k + y * sin,
            y * z * k - x * sin,
            cos + z * z * k,
            0.0,
            0.0,
            0.0,
            0.0,
            1.0,
        ])
    }

    /// Inclinación, en grados.
    pub fn skew(x: f64, y: f64) -> Matrix4 {
        Matrix4::from_2d([1.0, y.to_radians().tan(), x.to_radians().tan(), 1.0, 0.0, 0.0])
    }

    /// Perspectiva vista desde una distancia. Las menores de un píxel cuentan como uno.
    pub fn perspective(distance: f64) -> Matrix4 {
        let mut m = Matrix4::IDENTITY;
        m.0[11] = -1.0 / distance.max(1.0);
        m
    }

    /// `self · inner`: primero se aplica `inner`.
    #[must_use]
    pub fn then_inner(&self, inner: &Matrix4) -> Matrix4 {
        Matrix4(std::array::from_fn(|i| {
            let (column, row) = (i / 4, i % 4);
            (0..4).map(|k| self.0[k * 4 + row] * inner.0[column * 4 + k]).sum()
        }))
    }

    /// Verdadero si no se sale del plano: se puede escribir como `matrix()`.
    pub fn is_2d(&self) -> bool {
        let m = &self.0;
        [m[2], m[3], m[6], m[7], m[8], m[9], m[11], m[14]].iter().all(|v| *v == 0.0) && m[10] == 1.0 && m[15] == 1.0
    }

    /// Verdadero si lo mueve todo lo mismo en el plano, sin girarlo ni estirarlo.
    pub fn is_translation(&self) -> bool {
        let m = &self.0;
        self.is_2d() && m[0] == 1.0 && m[1] == 0.0 && m[4] == 0.0 && m[5] == 1.0
    }

    /// La transformación plana que resulta de mirar el plano `z = 0` sin perspectiva.
    pub fn to_affine(&self) -> Affine {
        let m = self.0.map(to_f32);
        Affine::new(m[0], m[1], m[4], m[5], m[12], m[13])
    }

    /// Dónde cae en pantalla un punto del plano `z = 0`. `None` si queda detrás del observador.
    pub fn project(&self, p: Point) -> Option<Point> {
        let (x, y) = (f64::from(p.x), f64::from(p.y));
        let m = &self.0;
        let w = m[3] * x + m[7] * y + m[15];
        let (x, y) = (m[0] * x + m[4] * y + m[12], m[1] * x + m[5] * y + m[13]);
        (w > 0.0).then(|| Point::new(to_f32(x / w), to_f32(y / w)))
    }

    /// Determinante.
    pub fn determinant(&self) -> f64 {
        (0..4).map(|column| self.0[column * 4] * self.cofactor(column, 0)).sum()
    }

    fn cofactor(&self, column: usize, row: usize) -> f64 {
        let mut minor = [0.0; 9];
        let cells = (0..16).filter(|i| i / 4 != column && i % 4 != row);
        for (slot, i) in minor.iter_mut().zip(cells) {
            *slot = self.0[i];
        }
        let [a, b, c, d, e, f, g, h, i] = minor;
        let det = a * (e * i - f * h) - b * (d * i - f * g) + c * (d * h - e * g);
        if (column + row).is_multiple_of(2) { det } else { -det }
    }

    /// Inversa, si la tiene.
    pub fn invert(&self) -> Option<Matrix4> {
        let det = self.determinant();
        if det == 0.0 || !det.is_finite() {
            return None;
        }
        Some(Matrix4(std::array::from_fn(|i| self.cofactor(i % 4, i / 4) / det)))
    }

    /// Punto intermedio entre dos transformaciones. `None` si alguna aplasta el espacio y no se puede descomponer.
    pub fn interpolate(&self, to: &Matrix4, t: f64) -> Option<Matrix4> {
        if self.is_2d() && to.is_2d() {
            return Some(Decomposed2d::interpolate(Decomposed2d::new(self)?, Decomposed2d::new(to)?, t).compose());
        }
        Some(Decomposed3d::new(self)?.interpolate(&Decomposed3d::new(to)?, t).compose())
    }
}

/// Seno y coseno de unos grados, exactos en los múltiplos de 90: `rotate(90deg)` no deja decimales sueltos.
fn sin_cos_degrees(degrees: f64) -> (f64, f64) {
    let turns = degrees.rem_euclid(360.0);
    if turns % 90.0 == 0.0 {
        return [(0.0, 1.0), (1.0, 0.0), (0.0, -1.0), (-1.0, 0.0)][(turns / 90.0) as usize % 4];
    }
    degrees.to_radians().sin_cos()
}

impl ToCss for Matrix4 {
    fn to_css(&self, w: &mut CssWriter) {
        let m = &self.0;
        let flat = [m[0], m[1], m[4], m[5], m[12], m[13]];
        let (name, values): (&str, &[f64]) = if self.is_2d() { ("matrix(", &flat) } else { ("matrix3d(", m) };
        w.raw(name);
        for (i, value) in values.iter().enumerate() {
            if i > 0 {
                w.raw(", ");
            }
            w.number(*value);
        }
        w.char(')');
    }
}

/// Partes de una transformación plana.
struct Decomposed2d {
    translate: [f64; 2],
    scale: [f64; 2],
    degrees: f64,
    matrix: [f64; 4],
}

impl Decomposed2d {
    fn new(m: &Matrix4) -> Option<Decomposed2d> {
        let m = &m.0;
        let [mut a, mut b, mut c, mut d] = [m[0], m[1], m[4], m[5]];
        let det = a * d - b * c;
        if det == 0.0 || !det.is_finite() {
            return None;
        }
        let mut scale = [a.hypot(b), c.hypot(d)];
        if det < 0.0 {
            // Una reflexión: se le echa al eje que menos obligue a girar.
            if a < d { scale[0] = -scale[0] } else { scale[1] = -scale[1] }
        }
        (a, b, c, d) = (a / scale[0], b / scale[0], c / scale[1], d / scale[1]);
        let degrees = b.atan2(a).to_degrees();
        // Se quita el giro para dejar solo la inclinación.
        let (sin, cos) = (-b, a);
        let matrix = [cos * a - sin * b, sin * a + cos * b, cos * c - sin * d, sin * c + cos * d];
        Some(Decomposed2d { translate: [m[12], m[13]], scale, degrees, matrix })
    }

    fn interpolate(mut a: Decomposed2d, mut b: Decomposed2d, t: f64) -> Decomposed2d {
        // Dos ejes reflejados son media vuelta.
        if (a.scale[0] < 0.0 && b.scale[1] < 0.0) || (a.scale[1] < 0.0 && b.scale[0] < 0.0) {
            a.scale = a.scale.map(|v| -v);
            a.degrees += if a.degrees < 0.0 { 180.0 } else { -180.0 };
        }
        if a.degrees == 0.0 {
            a.degrees = 360.0;
        }
        if b.degrees == 0.0 {
            b.degrees = 360.0;
        }
        // Por el camino corto.
        if (a.degrees - b.degrees).abs() > 180.0 {
            if a.degrees > b.degrees { a.degrees -= 360.0 } else { b.degrees -= 360.0 }
        }
        Decomposed2d {
            translate: mix(&a.translate, &b.translate, t),
            scale: mix(&a.scale, &b.scale, t),
            degrees: a.degrees + (b.degrees - a.degrees) * t,
            matrix: mix(&a.matrix, &b.matrix, t),
        }
    }

    fn compose(&self) -> Matrix4 {
        let [a, b, c, d] = self.matrix;
        Matrix4::translate(self.translate[0], self.translate[1], 0.0)
            .then_inner(&Matrix4::rotate(0.0, 0.0, 1.0, self.degrees))
            .then_inner(&Matrix4::from_2d([a, b, c, d, 0.0, 0.0]))
            .then_inner(&Matrix4::scale(self.scale[0], self.scale[1], 1.0))
    }
}

fn mix<const N: usize>(a: &[f64; N], b: &[f64; N], t: f64) -> [f64; N] {
    std::array::from_fn(|i| a[i] + (b[i] - a[i]) * t)
}

/// Giro en el espacio, como cuaternión unitario: `[x, y, z, w]`.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(super) struct Quaternion([f64; 4]);

impl Quaternion {
    /// Giro de esos grados alrededor de un eje. Sin eje no hay giro.
    pub fn around(axis: [f64; 3], degrees: f64) -> Quaternion {
        let length = dot(axis, axis).sqrt();
        if length == 0.0 {
            return Quaternion([0.0, 0.0, 0.0, 1.0]);
        }
        let (sin, cos) = (degrees.to_radians() / 2.0).sin_cos();
        let [x, y, z] = axis.map(|v| v / length * sin);
        Quaternion([x, y, z, cos])
    }

    /// Eje de longitud uno y ángulo en grados. El giro nulo se da alrededor de `[0, 0, 1]`.
    pub fn axis_angle(self) -> ([f64; 3], f64) {
        let [x, y, z, w] = self.0;
        let sin = dot([x, y, z], [x, y, z]).sqrt();
        if sin < 1e-9 {
            return ([0.0, 0.0, 1.0], 0.0);
        }
        ([x / sin, y / sin, z / sin], (2.0 * sin.atan2(w)).to_degrees())
    }

    /// El mismo giro por el lado corto: de los dos cuaterniones que lo representan, el que no pasa de media vuelta.
    pub fn shortest(self) -> Quaternion {
        if self.0[3] < 0.0 { Quaternion(self.0.map(|v| -v)) } else { self }
    }

    /// Este giro después de `inner`.
    pub fn then_inner(self, inner: Quaternion) -> Quaternion {
        let ([x, y, z, w], [a, b, c, d]) = (self.0, inner.0);
        Quaternion([
            w * a + x * d + y * c - z * b,
            w * b - x * c + y * d + z * a,
            w * c + x * b - y * a + z * d,
            w * d - x * a - y * b - z * c,
        ])
    }

    /// Punto intermedio sobre el arco más corto (interpolación esférica).
    pub fn interpolate(self, to: Quaternion, t: f64) -> Quaternion {
        let (mut a, b) = (self.0, to.0);
        let mut product: f64 = a.iter().zip(&b).map(|(x, y)| x * y).sum();
        if product < 0.0 {
            // El cuaternión opuesto es el mismo giro, pero así se va por el camino corto.
            a = a.map(|v| -v);
            product = -product;
        }
        if product >= 1.0 - 1e-9 {
            return Quaternion(mix(&a, &b, t));
        }
        let theta = product.acos();
        let (wa, wb) = (((1.0 - t) * theta).sin() / theta.sin(), (t * theta).sin() / theta.sin());
        Quaternion(std::array::from_fn(|i| a[i] * wa + b[i] * wb))
    }
}

/// Partes de una transformación en el espacio.
struct Decomposed3d {
    translate: [f64; 3],
    scale: [f64; 3],
    /// Inclinaciones xy, xz e yz.
    skew: [f64; 3],
    perspective: [f64; 4],
    rotation: Quaternion,
}

fn dot(a: [f64; 3], b: [f64; 3]) -> f64 {
    a[0] * b[0] + a[1] * b[1] + a[2] * b[2]
}

fn cross(a: [f64; 3], b: [f64; 3]) -> [f64; 3] {
    [a[1] * b[2] - a[2] * b[1], a[2] * b[0] - a[0] * b[2], a[0] * b[1] - a[1] * b[0]]
}

/// `a + b·k`.
fn combine(a: [f64; 3], b: [f64; 3], k: f64) -> [f64; 3] {
    std::array::from_fn(|i| a[i] + b[i] * k)
}

impl Decomposed3d {
    fn new(m: &Matrix4) -> Option<Decomposed3d> {
        if m.0[15] == 0.0 {
            return None;
        }
        let m = Matrix4(m.0.map(|v| v / m.0[15]));
        let mut without_perspective = m;
        for i in [3, 7, 11] {
            without_perspective.0[i] = 0.0;
        }
        without_perspective.0[15] = 1.0;
        let inverse = without_perspective.invert()?;
        let right = [m.0[3], m.0[7], m.0[11], m.0[15]];
        let perspective = if right[..3] == [0.0; 3] {
            [0.0, 0.0, 0.0, 1.0]
        } else {
            std::array::from_fn(|i| (0..4).map(|k| right[k] * inverse.0[i * 4 + k]).sum())
        };
        let translate = [m.0[12], m.0[13], m.0[14]];
        let mut rows: [[f64; 3]; 3] = std::array::from_fn(|i| [m.0[i * 4], m.0[i * 4 + 1], m.0[i * 4 + 2]]);
        let (mut scale, mut skew) = ([0.0; 3], [0.0; 3]);
        // Gram-Schmidt: cada eje se deja perpendicular a los anteriores y lo que sobra es inclinación.
        let normalize = |v: [f64; 3]| {
            let length = dot(v, v).sqrt();
            (length, v.map(|c| c / length))
        };
        (scale[0], rows[0]) = normalize(rows[0]);
        skew[0] = dot(rows[0], rows[1]);
        rows[1] = combine(rows[1], rows[0], -skew[0]);
        (scale[1], rows[1]) = normalize(rows[1]);
        skew[0] /= scale[1];
        skew[1] = dot(rows[0], rows[2]);
        rows[2] = combine(rows[2], rows[0], -skew[1]);
        skew[2] = dot(rows[1], rows[2]);
        rows[2] = combine(rows[2], rows[1], -skew[2]);
        (scale[2], rows[2]) = normalize(rows[2]);
        skew[1] /= scale[2];
        skew[2] /= scale[2];
        if dot(rows[0], cross(rows[1], rows[2])) < 0.0 {
            scale = scale.map(|v| -v);
            rows = rows.map(|r| r.map(|v| -v));
        }
        let r = &rows;
        let mut quaternion = [
            0.5 * (1.0 + r[0][0] - r[1][1] - r[2][2]).max(0.0).sqrt(),
            0.5 * (1.0 - r[0][0] + r[1][1] - r[2][2]).max(0.0).sqrt(),
            0.5 * (1.0 - r[0][0] - r[1][1] + r[2][2]).max(0.0).sqrt(),
            0.5 * (1.0 + r[0][0] + r[1][1] + r[2][2]).max(0.0).sqrt(),
        ];
        for (i, flip) in [r[2][1] > r[1][2], r[0][2] > r[2][0], r[1][0] > r[0][1]].into_iter().enumerate() {
            if flip {
                quaternion[i] = -quaternion[i];
            }
        }
        Some(Decomposed3d { translate, scale, skew, perspective, rotation: Quaternion(quaternion) })
    }

    fn interpolate(&self, to: &Decomposed3d, t: f64) -> Decomposed3d {
        Decomposed3d {
            translate: mix(&self.translate, &to.translate, t),
            scale: mix(&self.scale, &to.scale, t),
            skew: mix(&self.skew, &to.skew, t),
            perspective: mix(&self.perspective, &to.perspective, t),
            rotation: self.rotation.interpolate(to.rotation, t),
        }
    }

    fn compose(&self) -> Matrix4 {
        let mut m = Matrix4::IDENTITY;
        for (i, value) in self.perspective.into_iter().enumerate() {
            m.0[i * 4 + 3] = value;
        }
        let [tx, ty, tz] = self.translate;
        m = m.then_inner(&Matrix4::translate(tx, ty, tz));
        let [x, y, z, w] = self.rotation.0;
        m = m.then_inner(&Matrix4([
            1.0 - 2.0 * (y * y + z * z),
            2.0 * (x * y + z * w),
            2.0 * (x * z - y * w),
            0.0,
            2.0 * (x * y - z * w),
            1.0 - 2.0 * (x * x + z * z),
            2.0 * (y * z + x * w),
            0.0,
            2.0 * (x * z + y * w),
            2.0 * (y * z - x * w),
            1.0 - 2.0 * (x * x + y * y),
            0.0,
            0.0,
            0.0,
            0.0,
            1.0,
        ]));
        for (cell, amount) in [(9, self.skew[2]), (8, self.skew[1]), (4, self.skew[0])] {
            if amount != 0.0 {
                let mut skew = Matrix4::IDENTITY;
                skew.0[cell] = amount;
                m = m.then_inner(&skew);
            }
        }
        m.then_inner(&Matrix4::scale(self.scale[0], self.scale[1], self.scale[2]))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Iguales salvo por un factor, que en coordenadas homogéneas no cambia nada: descomponer deja la última casilla en uno.
    fn close(a: &Matrix4, b: &Matrix4) {
        for (x, y) in a.0.iter().zip(&b.0) {
            assert!((x / a.0[15] - y / b.0[15]).abs() < 1e-6, "{a:?}\n{b:?}");
        }
    }

    fn random(rng: &mut faro_base::Rng) -> Matrix4 {
        let mut f = |lo: f64, hi: f64| lo + rng.f64() * (hi - lo);
        Matrix4::perspective(f(200.0, 900.0))
            .then_inner(&Matrix4::translate(f(-50.0, 50.0), f(-50.0, 50.0), f(-50.0, 50.0)))
            .then_inner(&Matrix4::rotate(f(-1.0, 1.0), f(-1.0, 1.0), f(0.1, 1.0), f(-170.0, 170.0)))
            .then_inner(&Matrix4::skew(f(-40.0, 40.0), 0.0))
            .then_inner(&Matrix4::scale(f(0.2, 3.0), f(0.2, 3.0), f(0.2, 3.0)))
    }

    #[test]
    fn la_inversa_deshace_y_descomponer_se_recompone() {
        faro_base::rng::check("matrices", 300, |rng| {
            let m = random(rng);
            close(&m.then_inner(&m.invert().unwrap()), &Matrix4::IDENTITY);
            close(&Decomposed3d::new(&m).unwrap().compose(), &m);
        });
    }

    #[test]
    fn interpolar_en_los_extremos() {
        faro_base::rng::check("interpolar matrices", 200, |rng| {
            let (a, b) = (random(rng), random(rng));
            close(&a.interpolate(&b, 0.0).unwrap(), &a);
            close(&a.interpolate(&b, 1.0).unwrap(), &b);
            let flat = |m: &Matrix4| Matrix4::from_2d([m.0[0], m.0[1], m.0[4], m.0[5], m.0[12], m.0[13]]);
            let (a, b) = (flat(&a), flat(&b));
            if a.determinant().abs() > 1e-3 && b.determinant().abs() > 1e-3 {
                close(&a.interpolate(&b, 0.0).unwrap(), &a);
                close(&a.interpolate(&b, 1.0).unwrap(), &b);
            }
        });
        assert_eq!(Matrix4::scale(0.0, 0.0, 1.0).interpolate(&Matrix4::IDENTITY, 0.5), None);
    }

    #[test]
    fn detras_del_observador_no_hay_punto() {
        let m = Matrix4::perspective(100.0).then_inner(&Matrix4::translate(0.0, 0.0, 150.0));
        assert_eq!(m.project(Point::new(1.0, 1.0)), None);
        let m = Matrix4::perspective(100.0).then_inner(&Matrix4::translate(0.0, 0.0, 50.0));
        assert_eq!(m.project(Point::new(1.0, 1.0)), Some(Point::new(2.0, 2.0)));
    }
}
