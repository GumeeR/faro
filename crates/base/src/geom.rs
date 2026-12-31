//! Puntos, tamaños, rectángulos y transformaciones afines.

use std::ops::{Add, Mul, Neg, Sub};

use crate::Lu;

/// Coordenada: `f32` al pintar, [`Lu`] al maquetar, `i32` para píxeles del dispositivo.
pub trait Scalar:
    Copy + PartialOrd + Default + Add<Output = Self> + Sub<Output = Self> + Neg<Output = Self> + std::fmt::Debug
{
    /// El mayor de los dos.
    fn larger(self, other: Self) -> Self {
        if other > self { other } else { self }
    }
    /// El menor de los dos.
    fn smaller(self, other: Self) -> Self {
        if other < self { other } else { self }
    }
}
impl Scalar for f32 {}
impl Scalar for i32 {}
impl Scalar for Lu {}

/// Punto o desplazamiento.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
pub struct Point<T = f32> {
    /// Hacia la derecha.
    pub x: T,
    /// Hacia abajo.
    pub y: T,
}

impl<T: Scalar> Point<T> {
    /// Punto de coordenadas dadas.
    pub const fn new(x: T, y: T) -> Self {
        Point { x, y }
    }
}

impl<T: Scalar> Add for Point<T> {
    type Output = Self;
    fn add(self, o: Self) -> Self {
        Point::new(self.x + o.x, self.y + o.y)
    }
}

impl<T: Scalar> Sub for Point<T> {
    type Output = Self;
    fn sub(self, o: Self) -> Self {
        Point::new(self.x - o.x, self.y - o.y)
    }
}

impl<T: Scalar> Neg for Point<T> {
    type Output = Self;
    fn neg(self) -> Self {
        Point::new(-self.x, -self.y)
    }
}

impl Mul<f32> for Point {
    type Output = Point;
    fn mul(self, k: f32) -> Point {
        Point::new(self.x * k, self.y * k)
    }
}

impl Point {
    /// Distancia al origen.
    pub fn length(self) -> f32 {
        self.x.hypot(self.y)
    }

    /// Producto escalar.
    pub fn dot(self, o: Point) -> f32 {
        self.x * o.x + self.y * o.y
    }

    /// Componente z del producto vectorial: positiva si `o` queda en el sentido de las agujas del reloj (y hacia abajo).
    pub fn cross(self, o: Point) -> f32 {
        self.x * o.y - self.y * o.x
    }

    /// Interpola: `t = 0` da `self` y `t = 1` da `o`.
    pub fn lerp(self, o: Point, t: f32) -> Point {
        self + (o - self) * t
    }
}

impl Point<Lu> {
    /// En coma flotante.
    pub fn to_f32(self) -> Point {
        Point::new(self.x.to_f32(), self.y.to_f32())
    }
}

/// Ancho y alto.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
pub struct Size<T = f32> {
    /// Ancho.
    pub width: T,
    /// Alto.
    pub height: T,
}

impl<T> Size<T> {
    /// Tamaño de las medidas dadas. Vale para cualquier pareja: la maquetación usa `Size<Option<Lu>>` cuando una puede faltar.
    pub const fn new(width: T, height: T) -> Self {
        Size { width, height }
    }
}

impl<T: Scalar> Size<T> {
    /// Verdadero si no encierra ningún área.
    pub fn is_empty(self) -> bool {
        // Con esta forma, un `NaN` también cuenta como vacío.
        !(self.width > T::default() && self.height > T::default())
    }
}

impl Size<Lu> {
    /// En coma flotante.
    pub fn to_f32(self) -> Size {
        Size::new(self.width.to_f32(), self.height.to_f32())
    }
}

/// Rectángulo de lados paralelos a los ejes. Contiene sus bordes superior e izquierdo, pero no los otros dos.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
pub struct Rect<T = f32> {
    /// Borde izquierdo.
    pub x: T,
    /// Borde superior.
    pub y: T,
    /// Ancho.
    pub width: T,
    /// Alto.
    pub height: T,
}

impl<T: Scalar> Rect<T> {
    /// Rectángulo por su esquina superior izquierda y sus medidas.
    pub const fn new(x: T, y: T, width: T, height: T) -> Self {
        Rect { x, y, width, height }
    }

    /// Rectángulo por sus cuatro bordes.
    pub fn from_edges(left: T, top: T, right: T, bottom: T) -> Self {
        Rect::new(left, top, right - left, bottom - top)
    }

    /// Rectángulo por esquina y tamaño.
    pub fn from_parts(origin: Point<T>, size: Size<T>) -> Self {
        Rect::new(origin.x, origin.y, size.width, size.height)
    }

    /// Esquina superior izquierda.
    pub fn origin(&self) -> Point<T> {
        Point::new(self.x, self.y)
    }

    /// Medidas.
    pub fn size(&self) -> Size<T> {
        Size::new(self.width, self.height)
    }

    /// Borde derecho.
    pub fn right(&self) -> T {
        self.x + self.width
    }

    /// Borde inferior.
    pub fn bottom(&self) -> T {
        self.y + self.height
    }

    /// Verdadero si no encierra ningún área.
    pub fn is_empty(&self) -> bool {
        self.size().is_empty()
    }

    /// Verdadero si contiene el punto.
    pub fn contains(&self, p: Point<T>) -> bool {
        p.x >= self.x && p.y >= self.y && p.x < self.right() && p.y < self.bottom()
    }

    /// Verdadero si contiene el otro rectángulo entero.
    pub fn contains_rect(&self, o: &Self) -> bool {
        o.x >= self.x && o.y >= self.y && o.right() <= self.right() && o.bottom() <= self.bottom()
    }

    /// Parte común, o `None` si no comparten área.
    pub fn intersect(&self, o: &Self) -> Option<Self> {
        let r = Rect::from_edges(
            self.x.larger(o.x),
            self.y.larger(o.y),
            self.right().smaller(o.right()),
            self.bottom().smaller(o.bottom()),
        );
        (!r.is_empty()).then_some(r)
    }

    /// El menor rectángulo que contiene a los dos. Uno vacío no aporta nada.
    pub fn union(&self, o: &Self) -> Self {
        if self.is_empty() {
            return *o;
        }
        if o.is_empty() {
            return *self;
        }
        Rect::from_edges(
            self.x.smaller(o.x),
            self.y.smaller(o.y),
            self.right().larger(o.right()),
            self.bottom().larger(o.bottom()),
        )
    }

    /// Desplazado.
    pub fn translate(&self, d: Point<T>) -> Self {
        Rect::new(self.x + d.x, self.y + d.y, self.width, self.height)
    }

    /// Agrandado por fuera en la medida de cada lado.
    pub fn outset(&self, s: Sides<T>) -> Self {
        Rect::from_edges(self.x - s.left, self.y - s.top, self.right() + s.right, self.bottom() + s.bottom)
    }

    /// Encogido por dentro en la medida de cada lado, sin llegar a medidas negativas.
    pub fn inset(&self, s: Sides<T>) -> Self {
        let zero = T::default();
        Rect::new(
            self.x + s.left,
            self.y + s.top,
            (self.width - s.left - s.right).larger(zero),
            (self.height - s.top - s.bottom).larger(zero),
        )
    }
}

impl Rect {
    /// Centro.
    pub fn center(&self) -> Point {
        Point::new(self.x + self.width / 2.0, self.y + self.height / 2.0)
    }

    /// El menor rectángulo de píxeles enteros que lo cubre.
    pub fn round_out(&self) -> Rect<i32> {
        let (l, t) = (self.x.floor() as i32, self.y.floor() as i32);
        let (r, b) = (self.right().ceil() as i32, self.bottom().ceil() as i32);
        Rect::new(l, t, r.saturating_sub(l), b.saturating_sub(t))
    }

    /// Ajustado a píxeles enteros moviendo cada borde al más cercano. Dos cajas que se tocan siguen tocándose.
    pub fn snap(&self) -> Rect {
        let (l, t) = ((self.x + 0.5).floor(), (self.y + 0.5).floor());
        Rect::from_edges(l, t, (self.right() + 0.5).floor(), (self.bottom() + 0.5).floor())
    }
}

impl Rect<Lu> {
    /// En coma flotante.
    pub fn to_f32(&self) -> Rect {
        Rect::new(self.x.to_f32(), self.y.to_f32(), self.width.to_f32(), self.height.to_f32())
    }
}

impl Rect<i32> {
    /// En coma flotante.
    pub fn to_f32(&self) -> Rect {
        Rect::new(self.x as f32, self.y as f32, self.width as f32, self.height as f32)
    }
}

/// Un valor por cada lado de una caja, en el orden de CSS.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
pub struct Sides<T = f32> {
    /// Arriba.
    pub top: T,
    /// Derecha.
    pub right: T,
    /// Abajo.
    pub bottom: T,
    /// Izquierda.
    pub left: T,
}

impl<T> Sides<T> {
    /// Los cuatro lados, en el orden de CSS.
    pub const fn new(top: T, right: T, bottom: T, left: T) -> Self {
        Sides { top, right, bottom, left }
    }

    /// Aplica una función a cada lado.
    pub fn map<U>(self, mut f: impl FnMut(T) -> U) -> Sides<U> {
        Sides { top: f(self.top), right: f(self.right), bottom: f(self.bottom), left: f(self.left) }
    }
}

impl<T: Copy> Sides<T> {
    /// El mismo valor en los cuatro lados.
    pub const fn all(v: T) -> Self {
        Sides { top: v, right: v, bottom: v, left: v }
    }
}

impl<T: Scalar> Sides<T> {
    /// Izquierda más derecha.
    pub fn horizontal(&self) -> T {
        self.left + self.right
    }

    /// Arriba más abajo.
    pub fn vertical(&self) -> T {
        self.top + self.bottom
    }
}

impl<T: Scalar> Add for Sides<T> {
    type Output = Self;
    fn add(self, o: Self) -> Self {
        Sides::new(self.top + o.top, self.right + o.right, self.bottom + o.bottom, self.left + o.left)
    }
}

/// Transformación afín, con el convenio de `matrix(a, b, c, d, e, f)` de CSS, SVG y canvas:
/// `x' = a·x + c·y + e`, `y' = b·x + d·y + f`.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Affine {
    /// Escala horizontal.
    pub a: f32,
    /// Inclinación vertical.
    pub b: f32,
    /// Inclinación horizontal.
    pub c: f32,
    /// Escala vertical.
    pub d: f32,
    /// Traslación horizontal.
    pub e: f32,
    /// Traslación vertical.
    pub f: f32,
}

impl Default for Affine {
    fn default() -> Self {
        Affine::IDENTITY
    }
}

impl Affine {
    /// La que no cambia nada.
    pub const IDENTITY: Affine = Affine::new(1.0, 0.0, 0.0, 1.0, 0.0, 0.0);

    /// Por sus seis coeficientes.
    pub const fn new(a: f32, b: f32, c: f32, d: f32, e: f32, f: f32) -> Affine {
        Affine { a, b, c, d, e, f }
    }

    /// Traslación.
    pub const fn translate(x: f32, y: f32) -> Affine {
        Affine::new(1.0, 0.0, 0.0, 1.0, x, y)
    }

    /// Escala.
    pub const fn scale(x: f32, y: f32) -> Affine {
        Affine::new(x, 0.0, 0.0, y, 0.0, 0.0)
    }

    /// Giro en radianes. Como la y crece hacia abajo, los ángulos positivos giran a la derecha.
    pub fn rotate(radians: f32) -> Affine {
        let (sin, cos) = radians.sin_cos();
        Affine::new(cos, sin, -sin, cos, 0.0, 0.0)
    }

    /// Inclinación por dos ángulos en radianes.
    pub fn skew(x: f32, y: f32) -> Affine {
        Affine::new(1.0, y.tan(), x.tan(), 1.0, 0.0, 0.0)
    }

    /// Composición: aplica **primero** `inner` y después `self`. Es el producto `self × inner`, así que
    /// `ctm = ctm.then_inner(t)` es lo que hace `transform()` en canvas.
    pub fn then_inner(&self, inner: &Affine) -> Affine {
        Affine::new(
            self.a * inner.a + self.c * inner.b,
            self.b * inner.a + self.d * inner.b,
            self.a * inner.c + self.c * inner.d,
            self.b * inner.c + self.d * inner.d,
            self.a * inner.e + self.c * inner.f + self.e,
            self.b * inner.e + self.d * inner.f + self.f,
        )
    }

    /// Imagen de un punto.
    pub fn apply(&self, p: Point) -> Point {
        Point::new(self.a * p.x + self.c * p.y + self.e, self.b * p.x + self.d * p.y + self.f)
    }

    /// Imagen de un vector: sin la traslación.
    pub fn apply_vector(&self, p: Point) -> Point {
        Point::new(self.a * p.x + self.c * p.y, self.b * p.x + self.d * p.y)
    }

    /// Rectángulo que envuelve la imagen de otro.
    pub fn apply_rect(&self, r: &Rect) -> Rect {
        let corners = [(r.x, r.y), (r.right(), r.y), (r.right(), r.bottom()), (r.x, r.bottom())]
            .map(|(x, y)| self.apply(Point::new(x, y)));
        let (mut lo, mut hi) = (corners[0], corners[0]);
        for p in &corners[1..] {
            lo = Point::new(lo.x.min(p.x), lo.y.min(p.y));
            hi = Point::new(hi.x.max(p.x), hi.y.max(p.y));
        }
        Rect::from_edges(lo.x, lo.y, hi.x, hi.y)
    }

    /// Cuánto multiplica las áreas; negativo si refleja.
    pub fn determinant(&self) -> f32 {
        self.a * self.d - self.b * self.c
    }

    /// La que la deshace, o `None` si aplasta el plano.
    pub fn invert(&self) -> Option<Affine> {
        let det = f64::from(self.a) * f64::from(self.d) - f64::from(self.b) * f64::from(self.c);
        if !det.is_normal() {
            return None;
        }
        let [a, b, c, d, e, f] = [self.a, self.b, self.c, self.d, self.e, self.f].map(f64::from);
        let k = 1.0 / det;
        let out = [d * k, -b * k, -c * k, a * k, (c * f - d * e) * k, (b * e - a * f) * k].map(|v| v as f32);
        out.iter().all(|v| v.is_finite()).then(|| Affine::new(out[0], out[1], out[2], out[3], out[4], out[5]))
    }

    /// Verdadero si solo traslada.
    pub fn is_translation(&self) -> bool {
        self.a == 1.0 && self.b == 0.0 && self.c == 0.0 && self.d == 1.0
    }

    /// Verdadero si los rectángulos siguen siendo rectángulos paralelos a los ejes.
    pub fn is_axis_aligned(&self) -> bool {
        (self.b == 0.0 && self.c == 0.0) || (self.a == 0.0 && self.d == 0.0)
    }

    /// Factor de escala medio: la raíz de cuánto multiplica las áreas.
    pub fn mean_scale(&self) -> f32 {
        self.determinant().abs().sqrt()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn interseccion_y_union() {
        let a = Rect::new(0.0, 0.0, 10.0, 10.0);
        let b = Rect::new(5.0, 5.0, 10.0, 10.0);
        assert_eq!(a.intersect(&b), Some(Rect::new(5.0, 5.0, 5.0, 5.0)));
        assert_eq!(a.union(&b), Rect::new(0.0, 0.0, 15.0, 15.0));
        assert_eq!(a.intersect(&Rect::new(10.0, 0.0, 5.0, 5.0)), None, "tocarse no es solaparse");
        assert_eq!(a.union(&Rect::new(99.0, 99.0, 0.0, 5.0)), a);
        assert!(Size::new(f32::NAN, 1.0).is_empty());
    }

    #[test]
    fn inset_no_da_medidas_negativas() {
        let r = Rect::new(Lu::px(0), Lu::px(0), Lu::px(10), Lu::px(10));
        assert_eq!(r.inset(Sides::all(Lu::px(8))).width, Lu::ZERO);
    }

    #[test]
    fn snap_conserva_las_juntas() {
        let (a, b) = (Rect::new(0.0, 0.0, 10.4, 5.0), Rect::new(10.4, 0.0, 10.4, 5.0));
        assert_eq!(a.snap().right(), b.snap().x);
    }

    #[test]
    fn componer_equivale_a_aplicar_en_orden() {
        crate::rng::check("componer", 200, |rng| {
            let mut m = || Affine::new(rng.f32() + 0.5, rng.f32(), -rng.f32(), rng.f32() + 0.5, rng.f32(), rng.f32());
            let (outer, inner) = (m(), m());
            let p = Point::new(3.0, -2.0);
            let (one, two) = (outer.then_inner(&inner).apply(p), outer.apply(inner.apply(p)));
            assert!((one - two).length() < 1e-4, "{one:?} {two:?}");
            let back = outer.invert().unwrap().apply(outer.apply(p));
            assert!((back - p).length() < 1e-3, "{back:?}");
        });
    }

    #[test]
    fn una_transformacion_plana_no_tiene_inversa() {
        assert_eq!(Affine::scale(0.0, 1.0).invert(), None);
        assert_eq!(Affine::new(f32::NAN, 0.0, 0.0, 1.0, 0.0, 0.0).invert(), None);
    }

    #[test]
    fn girar_un_cuarto_lleva_x_a_y() {
        let p = Affine::rotate(std::f32::consts::FRAC_PI_2).apply(Point::new(1.0, 0.0));
        assert!((p - Point::new(0.0, 1.0)).length() < 1e-6);
    }
}
