//! El camino de algo que se mueve poco a poco porque lo ha pedido una muesca de la rueda o una tecla: sale y llega despacio y, si antes de llegar se le
//! pide más, sigue sin frenar.
//!
//! Las cuentas son las de Chromium, para que se sienta igual. Va todo contado desde donde estaba al empezar: así da lo mismo que, mientras, la página lo
//! lleve a otra parte.

use std::time::Duration;

use faro_base::{Lu, Point};
use faro_css::values::Easing;

/// Más cerca que esto, en píxeles o en segundos, es estar ya ahí.
const NEAR: f64 = 0.01;

/// Quién lo ha pedido, que decide lo que tarda.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Urge {
    /// Una rueda: cuanto más lejos, menos tarda, para no quedarse atrás.
    Wheel,
    /// Una tecla: siempre lo mismo.
    Key,
}

impl Urge {
    /// Lo que tarda en recorrer esos píxeles de la pantalla, en segundos.
    fn lasts(self, distance: f64) -> f64 {
        match self {
            Urge::Wheel => (12.0 - (distance.abs() - 120.0) / 60.0).clamp(6.0, 12.0) / 60.0,
            Urge::Key => 9.0 / 60.0,
        }
    }
}

/// Uno en marcha.
#[derive(Clone, Copy, Debug)]
pub struct Ramp {
    urge: Urge,
    /// Píxeles de la pantalla por cada uno de los que se le dan.
    density: f64,
    from: Point,
    to: Point,
    lasts: f64,
    /// Con cuánta pendiente sale. Parado, ninguna.
    slope: f64,
    /// A qué hora salió de `from`, y la del último paso. Aún ninguna si no ha dado ninguno.
    times: Option<(f64, f64)>,
    /// Lo que ya se ha dado, paso a paso.
    done: Point<Lu>,
}

impl Ramp {
    /// Empieza uno. `density` son los píxeles de la pantalla por cada uno de los que se le dan.
    pub fn new(urge: Urge, by: Point<Lu>, density: f32) -> Ramp {
        let (to, density) = (by.to_f32(), f64::from(density));
        let lasts = urge.lasts(longest(to) * density);
        Ramp { urge, density, from: Point::default(), to, lasts, slope: 0.0, times: None, done: Point::default() }
    }

    /// Hay que ir más allá, o volver.
    pub fn extend(&mut self, by: Point<Lu>) {
        let by = by.to_f32();
        let to = self.to + by;
        let Some((_, now)) = self.times else {
            *self = Ramp { to, lasts: self.urge.lasts(longest(to) * self.density), ..*self };
            return;
        };
        if longest(by).abs() < NEAR {
            self.to = to;
            return;
        }
        let (at, speed) = (self.at(now), self.speed(now));
        let left = longest(to - at);
        // A la velocidad que lleva, y con lo que tarda en frenar. Así no rebota si va deprisa y queda poco.
        let bound = if left * speed > 0.0 && speed.abs() > NEAR { left / speed * 2.5 } else { f64::INFINITY };
        let lasts = self.urge.lasts(left * self.density).min(bound);
        (self.from, self.to, self.times) = (at, to, Some((now, now)));
        if left.abs() < NEAR || lasts < NEAR {
            (self.from, self.lasts, self.slope) = (to, 0.0, 0.0);
            return;
        }
        (self.lasts, self.slope) = (lasts, (speed * lasts / left).clamp(-1000.0, 1000.0));
    }

    /// Da un paso, y dice cuánto hay que moverse para verlo a esa hora. `every` es lo que dura un fotograma, que es lo que ya lleva andado en el primero:
    /// si no, no se notaría nada hasta el segundo.
    pub fn step(&mut self, now: Duration, every: Duration) -> Point<Lu> {
        let now = now.as_secs_f64();
        let (start, last) = self.times.unwrap_or((now - every.as_secs_f64(), now));
        let now = now.max(last);
        self.times = Some((start, now));
        let at = whole(self.at(now));
        at - std::mem::replace(&mut self.done, at)
    }

    /// Lo que queda por dar.
    pub fn left(&self) -> Point<Lu> {
        whole(self.to) - self.done
    }

    /// El último paso ha llegado.
    pub fn is_over(&self) -> bool {
        self.times.is_some_and(|(start, last)| last - start >= self.lasts)
    }

    /// Qué parte del tiempo ha pasado.
    fn progress(&self, now: f64) -> f64 {
        let start = self.times.map_or(now, |(start, _)| start);
        if self.lasts > 0.0 { ((now - start) / self.lasts).clamp(0.0, 1.0) } else { 1.0 }
    }

    fn easing(&self) -> Easing {
        Easing::CubicBezier([0.42, (0.42 * self.slope) as f32, 0.58, 1.0])
    }

    fn at(&self, now: f64) -> Point {
        let progress = self.progress(now);
        if progress >= 1.0 {
            return self.to;
        }
        let part = self.easing().evaluate(progress, false) as f32;
        Point::new(self.from.x + (self.to.x - self.from.x) * part, self.from.y + (self.to.y - self.from.y) * part)
    }

    /// A cuánto va, en píxeles por segundo, en el eje en el que más se mueve.
    fn speed(&self, now: f64) -> f64 {
        let progress = self.progress(now);
        if self.lasts <= 0.0 || progress >= 1.0 {
            return 0.0;
        }
        let (easing, before, after) = (self.easing(), (progress - 1e-3).max(0.0), (progress + 1e-3).min(1.0));
        let rise = easing.evaluate(after, false) - easing.evaluate(before, false);
        rise / (after - before) * longest(self.to - self.from) / self.lasts
    }
}

fn whole(at: Point) -> Point<Lu> {
    Point::new(Lu::from_f32_round(at.x), Lu::from_f32_round(at.y))
}

/// Lo que mide en el eje en el que es más largo, con su signo.
fn longest(by: Point) -> f64 {
    f64::from(if by.x.abs() > by.y.abs() { by.x } else { by.y })
}

#[cfg(test)]
mod tests {
    use super::*;

    const EVERY: Duration = Duration::from_nanos(16_666_667);

    fn down(y: f32) -> Point<Lu> {
        Point::new(Lu::ZERO, Lu::from_f32(y))
    }

    /// Los pasos que da hasta llegar, con otras muescas en los fotogramas que se digan.
    fn walk(first: f32, more: &[(u32, f32)]) -> Vec<f32> {
        let mut ramp = Ramp::new(Urge::Wheel, down(first), 1.0);
        let (mut out, mut at) = (Vec::new(), Lu::ZERO);
        for i in 0..60 {
            for (_, by) in more.iter().filter(|(at, _)| *at == i) {
                ramp.extend(down(*by));
            }
            at += ramp.step(Duration::from_secs(5) + EVERY * i, EVERY).y;
            out.push(at.to_f32());
            if ramp.is_over() {
                return out;
            }
        }
        panic!("no llega nunca: {out:?}");
    }

    #[test]
    fn tarda_menos_cuanto_mas_lejos_va() {
        let frames = |by: f32| walk(by, &[]).len();
        assert_eq!([4.0, 40.0, 120.0].map(frames), [12; 3], "200 ms");
        assert_eq!([300.0, 480.0, 5000.0].map(frames), [9, 6, 6]);
        assert_eq!(frames(-480.0), 6, "también hacia arriba");
        let mut key = Ramp::new(Urge::Key, down(900.0), 1.0);
        assert_eq!((0..).position(|i| (key.step(EVERY * i, EVERY), key.is_over()).1), Some(8), "una tecla, 150 ms");
        // Lo que cuenta es lo que recorre en la pantalla.
        let mut dense = Ramp::new(Urge::Wheel, down(240.0), 2.0);
        assert_eq!((0..).position(|i| (dense.step(EVERY * i, EVERY), dense.is_over()).1), Some(5));
    }

    #[test]
    fn sale_y_llega_despacio_y_nunca_se_pasa() {
        let path = walk(120.0, &[]);
        assert!(path[0] > 0.5, "el primer fotograma ya se nota: {path:?}");
        let steps: Vec<f32> = std::iter::once(path[0]).chain(path.windows(2).map(|pair| pair[1] - pair[0])).collect();
        let (first, last) = steps.split_at(6);
        assert!(first.is_sorted() && last.iter().rev().is_sorted(), "{steps:?}");
        assert_eq!(path.last(), Some(&120.0));
    }

    #[test]
    fn otra_muesca_no_frena_lo_que_ya_se_movia() {
        for (at, by) in [(1, 120.0), (4, 120.0), (6, 40.0), (9, 120.0), (11, 500.0)] {
            let path = walk(120.0, &[(at, by)]);
            let i = at as usize;
            let (before, after) = (path[i - 1] - if i > 1 { path[i - 2] } else { 0.0 }, path[i] - path[i - 1]);
            assert!(after > before * 0.75, "en el {at} iba a {before} y pasa a {after}: {path:?}");
            assert!(path.is_sorted(), "{path:?}");
            assert_eq!(path.last(), Some(&(120.0 + by)));
        }
    }

    #[test]
    fn hacia_atras_primero_frena() {
        let path = walk(120.0, &[(5, -120.0)]);
        assert!(path[5] > path[4], "le queda impulso: {path:?}");
        assert_eq!(path.last(), Some(&0.0));
        // Y si vuelve justo a donde está, se para ahí.
        let mut ramp = Ramp::new(Urge::Wheel, down(100.0), 1.0);
        (0..4).for_each(|i| _ = ramp.step(EVERY * i, EVERY));
        ramp.extend(Point::default() - ramp.left());
        assert!(ramp.is_over() && ramp.left() == Point::default());
    }

    #[test]
    fn antes_del_primer_paso_se_suman() {
        let mut ramp = Ramp::new(Urge::Wheel, down(40.0), 1.0);
        ramp.extend(down(440.0));
        assert_eq!(ramp.left(), down(480.0));
        assert_eq!((0..).position(|i| (ramp.step(EVERY * i, EVERY), ramp.is_over()).1), Some(5));
        assert_eq!(ramp.left(), Point::default());
    }

    #[test]
    fn va_como_en_chromium() {
        // Lo que da `cc::ScrollOffsetAnimationCurve` con una muesca de 120 píxeles, otra igual a los 100 ms y otra de vuelta a los 200.
        let path = walk(120.0, &[(6, 120.0), (12, -200.0)]);
        let expected = [
            1.633, 6.736, 15.499, 27.813, 43.059, 60.0, 78.344, 98.866, 121.309, 144.972, 168.595, 190.496, 206.661,
            213.485, 210.095, 196.358, 173.518, 144.584, 113.88, 85.747, 63.336, 48.248, 40.875, 40.0,
        ];
        assert_eq!(path.len(), expected.len(), "{path:?}");
        for (i, (own, theirs)) in path.iter().zip(expected).enumerate() {
            // Aquí se va de 64 en 64 partes de píxel.
            assert!((own - theirs).abs() < 0.02, "en el fotograma {i}: {own} y {theirs}");
        }
    }
}
