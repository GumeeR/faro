//! Degradados: lineales, radiales entre dos círculos y cónicos.
//!
//! El color se calcula en cada píxel a partir de su posición, sin tablas intermedias: así un corte brusco cae donde debe
//! por largo que sea el degradado. Al pasar a 8 bits se suma un tramado de 8×8 que reparte el error de redondeo; sin él, un
//! degradado suave enseña bandas. Es el mismo que aplica Chromium.

use std::f32::consts::TAU;

use faro_base::{Affine, Color, Point};

use crate::pixel::{CLEAR, Pixel};
use crate::vector::{Matrix, Vec2};

/// Color en un punto del degradado.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Stop {
    /// Posición, de 0 (principio) a 1 (final).
    pub offset: f32,
    /// Color.
    pub color: Color,
}

impl Stop {
    /// Un color en una posición.
    pub const fn new(offset: f32, color: Color) -> Stop {
        Stop { offset, color }
    }
}

/// Qué hay más allá de los extremos de un degradado.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
pub enum Spread {
    /// El color del extremo.
    #[default]
    Pad,
    /// El degradado otra vez desde el principio.
    Repeat,
    /// El degradado de ida y de vuelta.
    Reflect,
}

/// Entre qué valores se interpola.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
pub enum Interpolation {
    /// Con el color multiplicado por el alfa, como los degradados de CSS.
    #[default]
    Premultiplied,
    /// Canal a canal, como los de canvas y SVG: de rojo a transparente pasa por un rojo cada vez más oscuro.
    Straight,
}

#[derive(Debug, Clone, Copy, PartialEq)]
enum Geometry {
    Linear { from: Point, to: Point },
    Radial { from: Point, r0: f32, to: Point, r1: f32 },
    Conic { center: Point, start: f32, sweep: f32 },
}

impl Geometry {
    fn is_finite(&self) -> bool {
        match *self {
            Geometry::Linear { from, to } => [from.x, from.y, to.x, to.y].iter().all(|v| v.is_finite()),
            Geometry::Radial { from, r0, to, r1 } => [from.x, from.y, r0, to.x, to.y, r1].iter().all(|v| v.is_finite()),
            Geometry::Conic { center, start, sweep } => {
                [center.x, center.y, start, sweep].iter().all(|v| v.is_finite())
            }
        }
    }
}

/// Un degradado, listo para usarse como [`Paint`](crate::Paint) en cualquier número de dibujos.
///
/// ```
/// use faro_base::{Color, Point, Rect};
/// use faro_gfx::{Canvas, Gradient, Stop, Surface};
/// let stops = [Stop::new(0.0, Color::BLACK), Stop::new(1.0, Color::WHITE)];
/// let gradient = Gradient::linear(Point::new(0.0, 0.0), Point::new(100.0, 0.0), &stops);
/// let mut surface = Surface::new(100, 1);
/// Canvas::new(&mut surface).fill_rect(Rect::new(0.0, 0.0, 100.0, 1.0), &gradient);
/// let middle = surface.pixel(50, 0).unwrap()[0];
/// assert!((127..=130).contains(&middle));
/// ```
#[derive(Debug, Clone, PartialEq)]
pub struct Gradient {
    geometry: Geometry,
    transform: Affine,
    spread: Spread,
    interpolation: Interpolation,
    stops: Vec<Stop>,
    segments: Vec<Segment>,
}

/// Trozo entre dos paradas. El primero y el último se extienden hasta el infinito con su color.
#[derive(Debug, Clone, Copy, PartialEq)]
struct Segment {
    start: f32,
    end: f32,
    /// Donde el color vale `base`, y hasta dónde cambia a partir de ahí.
    origin: f32,
    length: f32,
    base: [f32; 4],
    slope: [f32; 4],
}

impl Gradient {
    fn new(geometry: Geometry, stops: &[Stop]) -> Gradient {
        // Cada posición es, como poco, la de la parada anterior (SVG 2 §14.2.4.2 y CSS Images 3 §3.4.3). `max` descarta
        // además los `NaN`.
        let mut last = 0.0f32;
        let stops = stops.iter().map(|s| {
            last = last.max(s.offset);
            Stop { offset: last, color: s.color }
        });
        let mut gradient = Gradient {
            geometry,
            transform: Affine::IDENTITY,
            spread: Spread::Pad,
            interpolation: Interpolation::Premultiplied,
            stops: stops.collect(),
            segments: Vec::new(),
        };
        gradient.build_segments();
        gradient
    }

    /// De un punto a otro. Las rectas perpendiculares a las que los une son de un solo color.
    pub fn linear(from: Point, to: Point, stops: &[Stop]) -> Gradient {
        Gradient::new(Geometry::Linear { from, to }, stops)
    }

    /// De un círculo a otro, como `createRadialGradient` de canvas. En CSS y SVG el primero es el foco, de radio cero.
    pub fn radial(from: Point, r0: f32, to: Point, r1: f32, stops: &[Stop]) -> Gradient {
        // `max` convertiría un `NaN` en un radio válido, y lo que no son números no se dibuja.
        let [r0, r1] = [r0, r1].map(|r| if r.is_finite() { r.max(0.0) } else { r });
        Gradient::new(Geometry::Radial { from, r0, to, r1 }, stops)
    }

    /// Alrededor de un punto. Empieza en el ángulo `start`, contado en radianes desde la derecha y en el sentido del reloj,
    /// y abarca `sweep`: una vuelta entera ([`TAU`]) salvo que se vaya a repetir con [`Spread::Repeat`].
    pub fn conic(center: Point, start: f32, sweep: f32, stops: &[Stop]) -> Gradient {
        Gradient::new(Geometry::Conic { center, start, sweep }, stops)
    }

    /// Con otro comportamiento más allá de los extremos.
    #[must_use]
    pub fn with_spread(mut self, spread: Spread) -> Gradient {
        self.spread = spread;
        self
    }

    /// Con una transformación propia, que se aplica antes que la del lienzo: el `gradientTransform` de SVG.
    #[must_use]
    pub fn with_transform(mut self, transform: Affine) -> Gradient {
        self.transform = transform;
        self
    }

    /// El mismo, llevado a otro sitio o estirado: `through` se aplica después de la que ya tenga.
    #[must_use]
    pub fn moved(mut self, through: &Affine) -> Gradient {
        self.transform = through.then_inner(&self.transform);
        self
    }

    /// Con otra forma de interpolar.
    #[must_use]
    pub fn with_interpolation(mut self, interpolation: Interpolation) -> Gradient {
        self.interpolation = interpolation;
        self.build_segments();
        self
    }

    /// Verdadero si los dos extremos coinciden. En canvas no se dibuja nada; en SVG, todo es del último color, y eso es lo
    /// que hace el lienzo si se pinta con él.
    pub fn is_degenerate(&self) -> bool {
        match self.geometry {
            Geometry::Linear { from, to } => from == to,
            Geometry::Radial { from, r0, to, r1 } => from == to && r0 == r1,
            Geometry::Conic { sweep, .. } => sweep == 0.0,
        }
    }

    fn build_segments(&mut self) {
        let value = |color: Color| {
            let [r, g, b, a] = [color.r, color.g, color.b, color.a].map(|v| v.clamp(0.0, 1.0));
            match self.interpolation {
                Interpolation::Premultiplied => [r * a, g * a, b * a, a],
                Interpolation::Straight => [r, g, b, a],
            }
        };
        self.segments.clear();
        let (Some(first), Some(last)) = (self.stops.first(), self.stops.last()) else { return };
        let flat = |start, end, origin, color| Segment {
            start,
            end,
            origin,
            length: 0.0,
            base: value(color),
            slope: [0.0; 4],
        };
        self.segments.push(flat(f32::NEG_INFINITY, first.offset, first.offset, first.color));
        for pair in self.stops.windows(2) {
            let length = pair[1].offset - pair[0].offset;
            // Dos paradas en el mismo sitio son un corte: no hay nada entre ellas.
            if length > 0.0 {
                let (a, b) = (value(pair[0].color), value(pair[1].color));
                let slope = std::array::from_fn(|c| (b[c] - a[c]) / length);
                let (start, end) = (pair[0].offset, pair[1].offset);
                self.segments.push(Segment { start, end, origin: start, length, base: a, slope });
            }
        }
        self.segments.push(flat(last.offset, f32::INFINITY, last.offset, last.color));
    }
}

/// Un degradado preparado para una transformación.
#[derive(Debug)]
pub(crate) struct GradientShader<'a> {
    segments: &'a [Segment],
    position: Position,
    spread: Spread,
    straight: bool,
    opacity: f32,
}

/// Cómo se pasa de un píxel a su posición en el degradado.
#[derive(Debug)]
enum Position {
    /// `x·v[0] + y·v[1] + v[2]`.
    Linear([f64; 3]),
    /// Distancia al centro, desplazada y escalada. La matriz lleva el centro al origen.
    Concentric { local: Matrix, offset: f64, scale: f64 },
    /// El caso general de dos círculos. La matriz lleva el centro del primero al origen.
    Cone { local: Matrix, shift: Vec2, r0: f64, dr: f64 },
    /// Ángulo en vueltas.
    Conic { local: Matrix, start: f64, scale: f64 },
}

/// Píxeles que se calculan de una vez; múltiplo de 8 para que el tramado de todos los bloques de una fila sea el mismo.
const BLOCK: usize = 16;

impl GradientShader<'_> {
    /// `None` si no hay nada que pintar: sin paradas, con medidas que no son números o con una transformación que aplasta el
    /// plano.
    pub fn new<'a>(gradient: &'a Gradient, m: &Matrix, opacity: f32) -> Option<GradientShader<'a>> {
        if gradient.segments.is_empty() || !gradient.geometry.is_finite() {
            return None;
        }
        let (mut segments, mut spread) = (&gradient.segments[..], gradient.spread);
        let inverse = m.then_inner(&Matrix::from(&gradient.transform)).invert()?;
        let recenter = |c: Point| {
            let c = Vec2::from(c);
            Matrix { e: inverse.e - c.x, f: inverse.f - c.y, ..inverse }
        };
        let position = match gradient.geometry {
            _ if gradient.is_degenerate() => {
                (segments, spread) = (&segments[segments.len() - 1..], Spread::Pad);
                Position::Linear([0.0; 3])
            }
            Geometry::Linear { from, to } => {
                let (from, to) = (Vec2::from(from), Vec2::from(to));
                let axis = (to - from) * (1.0 / (to - from).dot(to - from));
                let (dx, dy) = (Vec2::new(inverse.a, inverse.b), Vec2::new(inverse.c, inverse.d));
                Position::Linear([axis.dot(dx), axis.dot(dy), axis.dot(Vec2::new(inverse.e, inverse.f) - from)])
            }
            Geometry::Radial { from, r0, to, r1 } => {
                let (local, r0, dr) = (recenter(from), f64::from(r0), f64::from(r1) - f64::from(r0));
                if from == to {
                    Position::Concentric { local, offset: r0, scale: 1.0 / dr }
                } else {
                    Position::Cone { local, shift: Vec2::from(to) - Vec2::from(from), r0, dr }
                }
            }
            Geometry::Conic { center, start, sweep } => Position::Conic {
                local: recenter(center),
                start: f64::from(start) / std::f64::consts::TAU,
                scale: f64::from(TAU / sweep),
            },
        };
        let straight = gradient.interpolation == Interpolation::Straight;
        Some(GradientShader { segments, position, spread, straight, opacity })
    }

    /// Calcula los píxeles de la fila `y` a partir de la columna `x`.
    pub fn shade(&self, x: i32, y: i32, out: &mut [Pixel]) {
        let dither: [f32; BLOCK] = std::array::from_fn(|i| dither(x.wrapping_add(i as i32), y));
        let mut t = [0.0; BLOCK];
        let mut segment = 0;
        for (n, out) in out.chunks_mut(BLOCK).enumerate() {
            self.positions(x.wrapping_add((n * BLOCK) as i32), y, &mut t);
            self.spread(&mut t);
            let t = &t[..out.len()];
            segment = self.find(segment, t[0]);
            let s = &self.segments[segment];
            // Casi siempre el bloque entero cae entre las mismas dos paradas, y entonces no hay decisiones que tomar.
            if t.iter().all(|&t| t >= s.start && t < s.end) {
                for ((o, &t), &d) in out.iter_mut().zip(t).zip(&dither) {
                    *o = self.color(s, t, d);
                }
            } else {
                for ((o, &t), &d) in out.iter_mut().zip(t).zip(&dither) {
                    segment = self.find(segment, t);
                    // Fuera del cono de un degradado radial no hay color.
                    *o = if t.is_nan() { CLEAR } else { self.color(&self.segments[segment], t, d) };
                }
            }
        }
    }

    /// El trozo que contiene `t`, buscando desde el último usado. Con `NaN` se queda donde estaba.
    fn find(&self, mut at: usize, t: f32) -> usize {
        while t >= self.segments[at].end && at + 1 < self.segments.len() {
            at += 1;
        }
        while t < self.segments[at].start && at > 0 {
            at -= 1;
        }
        at
    }

    #[inline(always)]
    fn color(&self, s: &Segment, t: f32, dither: f32) -> Pixel {
        let dt = (t - s.origin).max(0.0).min(s.length);
        let [r, g, b, a]: [f32; 4] = std::array::from_fn(|c| s.base[c] + s.slope[c] * dt);
        let alpha = a * self.opacity * 255.0;
        let k = if self.straight { alpha } else { self.opacity * 255.0 };
        // El color de un píxel premultiplicado no puede pasar de su alfa.
        let c = |v: f32| ((v * k + dither).clamp(0.0, alpha.max(0.0)) + 0.5) as u8;
        [c(r), c(g), c(b), (alpha + 0.5) as u8]
    }

    fn spread(&self, t: &mut [f32; BLOCK]) {
        match self.spread {
            Spread::Pad => {}
            Spread::Repeat => t.iter_mut().for_each(|t| *t = fract(*t)),
            Spread::Reflect => t.iter_mut().for_each(|t| *t = 1.0 - (fract(*t * 0.5) * 2.0 - 1.0).abs()),
        }
    }

    /// Posición en el degradado de los centros de un bloque de píxeles. Cada una sale de las coordenadas del píxel y no de
    /// la anterior, para que no dependa de dónde empieza el tramo.
    fn positions(&self, x: i32, y: i32, out: &mut [f32; BLOCK]) {
        let column = |i: usize| f64::from(x) + i as f64 + 0.5;
        let row = f64::from(y) + 0.5;
        // Coordenadas locales del píxel `i`.
        let local = |m: &Matrix, i: usize| (m.a * column(i) + (m.c * row + m.e), m.b * column(i) + (m.d * row + m.f));
        match &self.position {
            Position::Linear([dx, dy, base]) => {
                let base = dy * row + base;
                for (i, t) in out.iter_mut().enumerate() {
                    *t = (base + dx * column(i)) as f32;
                }
            }
            Position::Concentric { local: m, offset, scale } => {
                for (i, t) in out.iter_mut().enumerate() {
                    let (u, v) = local(m, i);
                    *t = (((u * u + v * v).sqrt() - offset) * scale) as f32;
                }
            }
            Position::Cone { local: m, shift, r0, dr } => {
                for (i, t) in out.iter_mut().enumerate() {
                    let (u, v) = local(m, i);
                    *t = cone(Vec2::new(u, v), *shift, *r0, *dr) as f32;
                }
            }
            Position::Conic { local: m, start, scale } => {
                for (i, t) in out.iter_mut().enumerate() {
                    let (u, v) = local(m, i);
                    let turn = turns(u as f32, v as f32) - *start as f32;
                    *t = fract(turn) * *scale as f32;
                }
            }
        }
    }
}

/// El mayor `ω` para el que el círculo de centro `ω·shift` y radio `r0 + ω·dr`, no negativo, pasa por `p`; `NaN` si no hay
/// ninguno. Es la definición de canvas: de los círculos que pasan por un punto se ve el último.
fn cone(p: Vec2, shift: Vec2, r0: f64, dr: f64) -> f64 {
    let a = shift.dot(shift) - dr * dr;
    let b = p.dot(shift) + r0 * dr;
    let c = p.dot(p) - r0 * r0;
    let valid = |w: f64| r0 + w * dr >= 0.0;
    if a.abs() < 1e-9 * dr * dr {
        // Los círculos son tangentes por dentro a una misma recta: la ecuación es de primer grado.
        let w = c / (2.0 * b);
        return if valid(w) { w } else { f64::NAN };
    }
    let root = (b * b - a * c).sqrt();
    let (x, y) = ((b + root) / a, (b - root) / a);
    let (high, low) = (x.max(y), x.min(y));
    if valid(high) {
        high
    } else if valid(low) {
        low
    } else {
        f64::NAN
    }
}

/// Ángulo de un vector en vueltas, de 0 a 1, con un polinomio que yerra menos de 1/35 000 de vuelta.
fn turns(x: f32, y: f32) -> f32 {
    let (ax, ay) = (x.abs(), y.abs());
    let slope = ax.min(ay) / ax.max(ay);
    let s = slope * slope;
    let phi = slope * (0.159_121_17 + s * (-0.051_853_97 + s * (0.024_761_02 + s * -0.007_054_738)));
    let phi = if ax < ay { 0.25 - phi } else { phi };
    let phi = if x < 0.0 { 0.5 - phi } else { phi };
    let phi = if y < 0.0 { 1.0 - phi } else { phi };
    // En el centro no hay ángulo.
    if phi.is_nan() { 0.0 } else { phi }
}

/// Parte fraccionaria, contando hacia menos infinito. Pasar por entero se vectoriza en cualquier procesador; `floor`, no.
#[inline(always)]
fn fract(v: f32) -> f32 {
    let i = v as i32 as f32;
    let i = if i > v { i - 1.0 } else { i };
    (v - i).clamp(0.0, 1.0)
}

/// Tramado ordenado de 8×8: entre −0,5 y 0,5 sin llegar, para que un color que ya es entero no cambie.
fn dither(x: i32, y: i32) -> f32 {
    // Intercalar los bits de x y de x⊕y, del menos al más significativo, da la matriz de Bayer.
    let (x, y) = (x as u32, (x ^ y) as u32);
    let m = (y & 1) << 5 | (x & 1) << 4 | (y & 2) << 2 | (x & 2) << 1 | (y & 4) >> 1 | (x & 4) >> 2;
    m as f32 * (2.0 / 128.0) - 63.0 / 128.0
}

#[cfg(test)]
mod tests {
    use super::*;
    use faro_base::Rng;

    const FLAT: Matrix = Matrix { a: 1.0, b: 0.0, c: 0.0, d: 1.0, e: 0.0, f: 0.0 };

    /// De negro a blanco.
    fn ramp() -> [Stop; 2] {
        [Stop::new(0.0, Color::BLACK), Stop::new(1.0, Color::WHITE)]
    }

    /// Las posiciones de los `BLOCK` primeros píxeles de una fila, antes de repetir o reflejar.
    fn positions(gradient: &Gradient, y: i32) -> [f32; BLOCK] {
        let mut t = [0.0; BLOCK];
        GradientShader::new(gradient, &FLAT, 1.0).expect("se ve").positions(0, y, &mut t);
        t
    }

    fn reds<const N: usize>(gradient: &Gradient, x: i32) -> [u8; N] {
        let mut out = [CLEAR; N];
        GradientShader::new(gradient, &FLAT, 1.0).expect("se ve").shade(x, 0, &mut out);
        out.map(|p| p[0])
    }

    /// Comprueba unos niveles, con lo que el tramado puede subir o bajar.
    fn assert_near<const N: usize>(got: [u8; N], expected: [f32; N]) {
        let near = got.iter().zip(expected).all(|(g, e)| (f32::from(*g) - e).abs() <= 1.0);
        assert!(near, "{got:?} y no {expected:?}");
    }

    #[test]
    fn mas_alla_de_los_extremos_se_prolonga_se_repite_o_se_refleja() {
        let gradient = Gradient::linear(Point::new(10.0, 0.0), Point::new(14.0, 0.0), &ramp());
        let cycle = [31.9, 95.6, 159.4, 223.1];
        let [a, b, c, d] = cycle;
        assert_near(reds(&gradient, 6), [0.0, 0.0, 0.0, 0.0, a, b, c, d, 255.0, 255.0]);
        let repeated = gradient.clone().with_spread(Spread::Repeat);
        assert_near(reds(&repeated, 6), [a, b, c, d, a, b, c, d, a, b]);
        let reflected = gradient.with_spread(Spread::Reflect);
        assert_near(reds(&reflected, 6), [d, c, b, a, a, b, c, d, d, c]);
    }

    #[test]
    fn un_corte_no_mezcla_los_colores() {
        let stops = [Stop::new(0.5, Color::BLACK), Stop::new(0.5, Color::WHITE), Stop::new(0.2, Color::WHITE)];
        let gradient = Gradient::linear(Point::new(0.0, 0.0), Point::new(8.0, 0.0), &stops);
        assert_eq!(reds(&gradient, 0), [0, 0, 0, 0, 255, 255, 255, 255], "una parada nunca va antes que la anterior");
    }

    #[test]
    fn el_circulo_que_pasa_por_cada_punto_es_el_ultimo() {
        faro_base::rng::check("dos círculos", 2000, |rng| {
            let mut v = |low: f64, high: f64| low + rng.f64() * (high - low);
            let (p, shift) = (Vec2::new(v(-9.0, 9.0), v(-9.0, 9.0)), Vec2::new(v(-5.0, 5.0), v(-5.0, 5.0)));
            let (r0, dr) = (v(0.0, 6.0), v(-6.0, 6.0));
            let off = |w: f64| (p - shift * w).length() - (r0 + w * dr);
            let found = cone(p, shift, r0, dr);
            assert!(found.is_nan() || off(found).abs() < 1e-6, "{found}");
            // No hay ninguno mayor: a partir de ahí, el punto queda siempre del mismo lado.
            let start = if found.is_nan() { -50.0 } else { found + 1e-6 };
            let after: Vec<f64> = (0..400).map(|i| start + f64::from(i) * 0.25).filter(|w| r0 + w * dr > 0.0).collect();
            let sides = |positive: bool| after.iter().all(|w| (off(*w) > 0.0) == positive);
            assert!(sides(true) || sides(false), "hay otro círculo después de {found}");
        });
    }

    #[test]
    fn la_forma_corta_de_los_concentricos_es_la_general() {
        let center = Point::new(8.0, 3.0);
        let gradient = Gradient::radial(center, 2.0, center, 7.0, &ramp());
        for (x, t) in positions(&gradient, 5).into_iter().enumerate() {
            let p = Vec2::new(x as f64 + 0.5, 5.5) - Vec2::from(center);
            let general = cone(p, Vec2::new(1e-9, 0.0), 2.0, 5.0);
            assert!((f64::from(t) - general).abs() < 1e-5, "{t} y {general}");
        }
    }

    #[test]
    fn el_angulo_aproximado_es_el_de_la_biblioteca() {
        let mut rng = Rng::new(2);
        for _ in 0..20_000 {
            let (x, y) = (rng.f32() * 2.0 - 1.0, rng.f32() * 2.0 - 1.0);
            let exact = y.atan2(x).rem_euclid(TAU) / TAU;
            assert!((turns(x, y) - exact).abs() < 1.0 / 35_000.0, "{x}, {y}");
        }
        assert_eq!([turns(1.0, 0.0), turns(0.0, 1.0), turns(-1.0, 0.0), turns(0.0, -1.0)], [0.0, 0.25, 0.5, 0.75]);
        assert_eq!(turns(0.0, 0.0), 0.0);
    }

    #[test]
    fn el_tramado_reparte_los_niveles_por_igual() {
        let mut cell: Vec<f32> = (0..64).map(|i| dither(i % 8 - 3, i / 8 + 11)).collect();
        cell.sort_unstable_by(f32::total_cmp);
        assert!(cell.iter().enumerate().all(|(i, d)| *d == (i as f32 - 31.5) / 64.0), "{cell:?}");
    }

    #[test]
    fn interpolar_premultiplicado_no_ensucia_de_negro() {
        // De rojo a transparente. `transparent` es negro sin alfa: si se interpola sin premultiplicar, el rojo se apaga.
        let stops = [Stop::new(0.0, Color::rgb(1.0, 0.0, 0.0)), Stop::new(1.0, Color::TRANSPARENT)];
        let gradient = Gradient::linear(Point::new(0.0, 0.0), Point::new(1.0, 0.0), &stops);
        let middle = |gradient: &Gradient| {
            let mut out = [CLEAR];
            GradientShader::new(gradient, &FLAT, 1.0).expect("se ve").shade(0, 0, &mut out);
            out[0]
        };
        let [red, _, _, alpha] = middle(&gradient);
        assert!(red.abs_diff(128) <= 1 && alpha == 128, "{red} {alpha}");
        let [red, _, _, alpha] = middle(&gradient.with_interpolation(Interpolation::Straight));
        assert!(red.abs_diff(64) <= 1 && alpha == 128, "{red} {alpha}");
    }

    #[test]
    fn sin_medidas_o_sin_paradas_no_hay_pintura() {
        let (a, b) = (Point::new(0.0, 0.0), Point::new(9.0, 0.0));
        let none = |gradient: Gradient| assert!(GradientShader::new(&gradient, &FLAT, 1.0).is_none(), "{gradient:?}");
        none(Gradient::linear(a, b, &[]));
        none(Gradient::linear(a, Point::new(f32::INFINITY, 0.0), &ramp()));
        none(Gradient::radial(a, f32::NAN, b, 3.0, &ramp()));
        none(Gradient::conic(a, f32::NAN, TAU, &ramp()));
        none(Gradient::linear(a, b, &ramp()).with_transform(Affine::scale(0.0, 1.0)));
        // Con los extremos juntos, todo es del último color, como en SVG.
        assert_eq!(reds(&Gradient::linear(a, a, &ramp()), 0), [255; 5]);
    }
}
