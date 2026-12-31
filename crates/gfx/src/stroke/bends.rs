//! De curvas a las rectas de una línea gruesa.
//!
//! Una curva muy cerrada cabe en pocas rectas, pero los bordes de la línea la siguen desde lejos y amplían el error. Donde
//! la curva gira más deprisa de lo que deja el grosor hay que partirla más.

use std::cmp::Ordering;

use super::line::{Polyline, Segment};
use crate::raster::{Cubic, TOLERANCE, View};
use crate::vector::{Matrix, Vec2};

/// Cortes que se añaden por esto, como mucho, a las curvas de un trazo.
const MAX_BENDS: usize = 1 << 18;

/// Los que puede gastar una sola, para que una desmesurada no deje sin ninguno a las demás. En una pantalla no hacen falta
/// ni la mitad.
const MAX_BENDS_EACH: usize = 1 << 12;

/// Veces que se parte, como mucho, un trozo de curva. Para seguir el giro de una cúspide no bastaría ninguna, pero con
/// estas lo que queda por partir es ya demasiado corto para verse.
const MAX_DEPTH: u32 = 12;

/// Detalle que se busca en una curva, como mucho, en proporción a sus coordenadas: la cuatromilésima parte de lo que distingue
/// un `f32`, que es en lo que llegan. Con escalas de millones, una centésima de píxel es menos que eso, y unas cuerdas tan
/// cortas apuntarían a donde quisiera el redondeo.
const GRAIN: f64 = 1.0 / (1u64 << 36) as f64;

/// Reduce a rectas las curvas de un trazo.
pub(super) struct Bends {
    radius: f64,
    /// Lo que se amplía después el espacio del usuario.
    scale: f64,
    /// Lo que puede errarse la posición de un borde.
    tolerance: f64,
    /// Distancia por debajo de la cual dos puntos son el mismo.
    near: f64,
    /// Si hay que medir los trozos de curva, para repartir guiones.
    measured: bool,
    /// Cortes que se pueden añadir todavía.
    spare: usize,
}

/// Un punto de una curva.
struct Knot {
    t: f64,
    at: Vec2,
    heading: Vec2,
}

impl Knot {
    fn new(curve: &Cubic, t: f64) -> Knot {
        Knot { t, at: if t == 1.0 { curve.0[3] } else { curve.at(t) }, heading: curve.heading(t) }
    }
}

impl Bends {
    /// Para una línea con ese radio que se va a dibujar a esa escala. Dos puntos a menos de `near` son el mismo.
    pub fn new(radius: f64, scale: f64, near: f64, measured: bool) -> Bends {
        Bends { radius, scale, tolerance: 0.0, near, measured, spare: MAX_BENDS }
    }

    /// Añade una curva a la línea. En la vista se dibuja transformada por `m`, y ahí se puede separar `flatness` de sus
    /// rectas.
    pub fn add(&mut self, curve: &Cubic, m: &Matrix, flatness: f64, view: &View, line: &mut Polyline) {
        let size = curve.0.iter().map(|p| p.x.abs().max(p.y.abs())).fold(0.0, f64::max);
        self.tolerance = (TOLERANCE / self.scale).max(size * GRAIN);
        let flatness = flatness.max(self.tolerance * self.scale);
        let shown = curve.transform(m);
        let depth = if view.misses(&shown.0) { 0 } else { MAX_DEPTH };
        let inflections = curve.inflections();
        let mut from = Knot::new(curve, 0.0);
        let others = self.spare.saturating_sub(MAX_BENDS_EACH);
        self.spare -= others;
        shown.cuts(flatness, view, |t| {
            let to = Knot::new(curve, t);
            self.bend(curve, inflections, &from, &to, depth, line);
            from = to;
        });
        self.spare += others;
    }

    /// Añade un trozo de curva, partido donde gire demasiado.
    fn bend(&mut self, curve: &Cubic, inflections: [f64; 2], from: &Knot, to: &Knot, depth: u32, line: &mut Polyline) {
        if depth > 0
            && self.spare > 0
            && let Some(middle) = self.cut(curve, inflections, from, to)
        {
            self.spare -= 1;
            self.bend(curve, inflections, from, &middle, depth - 1, line);
            return self.bend(curve, inflections, &middle, to, depth - 1, line);
        }
        let turn = turning(curve, from, to, MAX_DEPTH);
        let mut segment = Segment { turn, smooth: from.t > 0.0, ..Segment::new(from.at, to.at) };
        segment.ends = [from.heading, to.heading];
        if segment.length <= self.tolerance {
            // El rumbo de una cuerda diminuta no dice nada, y puede que ni lo tenga: hay curvas que vuelven a su principio.
            segment.heading = from.heading.rotate(turn / 2.0);
        }
        if self.measured || segment.length <= self.near {
            segment.way = curve.length(from.t, to.t, self.near);
        }
        line.push(segment, self.near);
    }

    /// Dónde partir un trozo, si hace falta: en una inflexión, que es donde el rumbo llega más lejos, o por la mitad.
    fn cut(&self, curve: &Cubic, inflections: [f64; 2], from: &Knot, to: &Knot) -> Option<Knot> {
        let strays = |a: &Knot, b: &Knot| self.shift(a, b) > self.tolerance && self.folds(a, b);
        for t in inflections.into_iter().filter(|&t| from.t < t && t < to.t) {
            let knot = Knot::new(curve, t);
            if strays(from, &knot) || strays(&knot, to) {
                return Some(knot);
            }
        }
        // De un trozo diminuto solo importa cuánto gira.
        let chord = to.at - from.at;
        let long = chord.length() > self.tolerance;
        let sharp = long && (from.heading.dot(to.heading) < 0.0 || (self.is_uneven(from, to) && self.folds(from, to)));
        sharp.then(|| Knot::new(curve, (from.t + to.t) / 2.0))
    }

    /// Verdadero si gira bastante más en un extremo que en el otro: el contorno supone que gira por igual.
    fn is_uneven(&self, a: &Knot, b: &Knot) -> bool {
        let chord = b.at - a.at;
        let (first, last) = (a.heading.cross(chord).abs(), chord.cross(b.heading).abs());
        // Lo que se aparta del centro el punto en que la curva ya ha girado la mitad.
        chord.length() * (first - last).abs() / (first + last) > 8.0 * self.tolerance
    }

    /// Lo que mueve el giro al extremo de una perpendicular.
    fn shift(&self, a: &Knot, b: &Knot) -> f64 {
        (b.heading - a.heading).length() * self.radius
    }

    /// Verdadero si alguna perpendicular va hacia atrás, porque la curva tiene en algún sitio menos radio que la línea.
    fn folds(&self, a: &Knot, b: &Knot) -> bool {
        let chord = b.at - a.at;
        let (first, last) = (a.heading.cross(chord).abs(), chord.cross(b.heading).abs());
        // Si las velocidades de los dos extremos están en proporción 1:s, los ángulos con la cuerda también, y el radio en el
        // más lento es 2/(s·(1 + s)) veces el medio. Es exacto en una parábola.
        let uneven = first.max(last) / first.min(last);
        let backward = self.shift(a, b) * uneven * (1.0 + uneven) / 2.0;
        // Con un ángulo nulo no sale un número: gira todo en un extremo.
        !matches!(backward.partial_cmp(&chord.length()), Some(Ordering::Less | Ordering::Equal))
    }
}

/// Lo que gira una curva entre dos puntos, aunque pase de media vuelta.
fn turning(curve: &Cubic, from: &Knot, to: &Knot, depth: u32) -> f64 {
    if depth > 0 && from.heading.dot(to.heading) < 0.0 {
        let middle = Knot::new(curve, (from.t + to.t) / 2.0);
        return turning(curve, from, &middle, depth - 1) + turning(curve, &middle, to, depth - 1);
    }
    from.heading.angle_to(to.heading)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn cubic(points: [(f64, f64); 4]) -> Cubic {
        Cubic(points.map(|(x, y)| Vec2::new(x, y)))
    }

    /// Las rectas de una curva dibujada con un radio.
    fn bend(curve: &Cubic, radius: f64) -> Vec<Segment> {
        let m = Matrix { a: 1.0, b: 0.0, c: 0.0, d: 1.0, e: 0.0, f: 0.0 };
        let mut line = Polyline::default();
        Bends::new(radius, 1.0, 1e-4, false).add(curve, &m, TOLERANCE, &View::unlimited(), &mut line);
        line.segments
    }

    #[test]
    fn una_linea_fina_no_pide_mas_cortes() {
        let arch = cubic([(0.0, 0.0), (10.0, 30.0), (40.0, 30.0), (50.0, 0.0)]);
        assert_eq!(bend(&arch, 0.5).len(), bend(&arch, 1e-6).len());
    }

    #[test]
    fn lo_que_gira_mucho_es_diminuto() {
        let sharp = |segments: &[Segment]| segments.iter().any(|s| s.turn.abs() > 1.6 && s.length > TOLERANCE);
        faro_base::rng::check("giros", 300, |rng| {
            let size = 10f64.powi(rng.below(5) as i32 - 2);
            let mut p = || Vec2::new(rng.f64() * size, rng.f64() * size);
            let segments = bend(&Cubic([p(), p(), p(), p()]), 8.0);
            assert!(!sharp(&segments) && segments.len() < 500, "{} rectas", segments.len());
        });
        let hairpin = cubic([(0.0, 0.0), (0.02, 3.0), (0.04, 3.0), (0.06, 0.0)]);
        assert!(!sharp(&bend(&hairpin, 8.0)));
    }

    #[test]
    fn una_curva_desmesurada_no_gasta_los_cortes_de_las_demas() {
        let m = Matrix { a: 1.0, b: 0.0, c: 0.0, d: 1.0, e: 0.0, f: 0.0 };
        let count = |bends: &mut Bends, curve: &Cubic| {
            let mut line = Polyline::default();
            bends.add(curve, &m, 1.0, &View::unlimited(), &mut line);
            line.segments.len()
        };
        let line = |radius: f64| Bends::new(radius, 1.0, 1e-4, false);
        // Un cuarto de una elipse larguísima y una horquilla corriente, con una línea tan gruesa que el redondeo del rumbo ya
        // mueve sus bordes miles de píxeles: por más que se corten, nunca parecen bastante rectas.
        let (x, y) = (2_591_545.5, 583_784_000.0);
        let huge = cubic([(x + 17.8, y), (x + 17.8, y + 9.3e6), (x + 9.8, y + 1.7e7), (x, y + 1.7e7)]);
        let hairpin = cubic([(0.0, 0.0), (0.02, 3.0), (0.04, 3.0), (0.06, 0.0)]);
        let (thin, alone) = (count(&mut line(1e-9), &huge), count(&mut line(1e20), &hairpin));
        let mut thick = line(1e20);
        for _ in 0..20 {
            let added = count(&mut thick, &huge) - thin;
            assert!((1..=MAX_BENDS_EACH).contains(&added), "{added} cortes");
        }
        assert_eq!(count(&mut thick, &hairpin), alone, "a la última también le tocan los suyos");
    }

    #[test]
    fn los_giros_suman_el_de_la_curva() {
        faro_base::rng::check("suma de giros", 300, |rng| {
            let mut p = || Vec2::new(rng.f64() * 50.0, rng.f64() * 50.0);
            let curve = Cubic([p(), p(), p(), p()]);
            const PARTS: usize = 4000;
            let heading = |i: usize| curve.heading(i as f64 / PARTS as f64);
            let steps: Vec<f64> = (0..PARTS).map(|i| heading(i).angle_to(heading(i + 1))).collect();
            let sum: f64 = bend(&curve, 8.0).iter().map(|s| s.turn).sum();
            // Con pasos grandes, la referencia no sabría por qué lado ha girado.
            if steps.iter().all(|step| step.abs() < 1.0) {
                assert!((sum - steps.iter().sum::<f64>()).abs() < 1e-6, "{sum} en {curve:?}");
            }
        });
        // Un bucle gira más de media vuelta aunque sea demasiado pequeño para partirlo.
        let knot = Cubic([(0.0, 0.0), (0.03, 0.03), (-0.02, 0.03), (0.01, 0.0)].map(|(x, y)| Vec2::new(x, y)));
        let sum: f64 = bend(&knot, 8.0).iter().map(|s| s.turn).sum();
        assert!((sum - 1.5 * std::f64::consts::PI).abs() < 1e-9, "{sum}");
    }

    #[test]
    fn llega_hasta_donde_mas_gira_el_rumbo() {
        // Una S diminuta: el rumbo empieza y acaba en horizontal, y en medio está el punto en que más se inclina.
        let wave = cubic([(0.0, 0.0), (0.4, 0.0), (0.0, 0.3), (0.4, 0.3)]);
        let steepest = bend(&wave, 5.0).iter().map(|s| s.ends[1].x).fold(1.0, f64::min);
        assert!((steepest - wave.heading(0.5).x).abs() < 1e-9);
    }

    #[test]
    fn una_cuspide_da_media_vuelta_sin_moverse() {
        let cusp = bend(&cubic([(0.0, 0.0), (100.0, 100.0), (0.0, 100.0), (100.0, 0.0)]), 5.0);
        let flips: Vec<&Segment> = cusp.iter().filter(|s| s.turn.abs() > 1.6).collect();
        assert_eq!(flips.len(), 1, "{} rectas", cusp.len());
        assert!(
            (flips[0].turn.abs() - std::f64::consts::PI).abs() < 0.2 && flips[0].length < TOLERANCE,
            "{:?}",
            flips[0]
        );
    }
}
