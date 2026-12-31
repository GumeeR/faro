//! `feTurbulence`: el ruido de Perlin, con el generador de la norma (Filter Effects 1 §9.21).

use crate::vector::Vec2;

/// Tamaño de la retícula de gradientes.
const SIZE: usize = 256;
/// Lo que se suma a las coordenadas para que no haya negativas.
const SHIFT: f64 = 4096.0;
/// Capas de ruido que se suman. A partir de la novena, lo que añaden no se nota con 8 bits.
const MAX_OCTAVES: u32 = 9;

/// Un ruido listo para usarse.
#[derive(Debug, Clone)]
pub struct Turbulence {
    /// La permutación, repetida para no tener que dar la vuelta.
    lattice: Box<[usize; 2 * SIZE + 2]>,
    gradients: Box<[[[f32; 2]; 2 * SIZE + 2]; 4]>,
    frequency: [f64; 2],
    octaves: u32,
    is_fractal: bool,
    /// Medidas y esquina de la baldosa en la que el ruido se repite sin costuras.
    stitch: Option<[f64; 4]>,
}

impl Turbulence {
    /// `frequency` es la de cada eje; `is_fractal` elige `fractalNoise` en vez de `turbulence`. Con `stitch` el ruido casa al repetirse en una zona
    /// de esa esquina y esas medidas.
    pub fn new(frequency: [f32; 2], octaves: u32, seed: f32, is_fractal: bool, stitch: Option<[f32; 4]>) -> Turbulence {
        let mut frequency = frequency.map(|f| if f.is_finite() { f64::from(f.max(0.0)) } else { 0.0 });
        let stitch = stitch
            .map(|s| s.map(f64::from))
            .filter(|[.., w, h]| *w > 0.0 && *h > 0.0 && w.is_finite() && h.is_finite());
        if let Some([.., width, height]) = stitch {
            // Se cambia la frecuencia lo justo para que quepa un número entero de veces.
            for (f, side) in frequency.iter_mut().zip([width, height]).filter(|(f, _)| **f != 0.0) {
                let (low, high) = ((side * *f).floor() / side, (side * *f).ceil() / side);
                *f = if low > 0.0 && *f / low < high / *f { low } else { high };
            }
        }
        let mut random = Random::new(seed);
        let mut lattice: Box<[usize; 2 * SIZE + 2]> = Box::new([0; 2 * SIZE + 2]);
        let mut gradients = Box::new([[[0.0; 2]; 2 * SIZE + 2]; 4]);
        for channel in gradients.iter_mut() {
            for (i, gradient) in channel[..SIZE].iter_mut().enumerate() {
                lattice[i] = i;
                let g: [f64; 2] =
                    std::array::from_fn(|_| ((random.next() % (2 * SIZE as i64)) as f64 - SIZE as f64) / SIZE as f64);
                let length = g[0].hypot(g[1]);
                *gradient = g.map(|v| if length > 0.0 { (v / length) as f32 } else { 0.0 });
            }
        }
        for i in (1..SIZE).rev() {
            lattice.swap(i, (random.next() % SIZE as i64) as usize);
        }
        for i in 0..SIZE + 2 {
            lattice[SIZE + i] = lattice[i];
            gradients.iter_mut().for_each(|channel| channel[SIZE + i] = channel[i]);
        }
        Turbulence { lattice, gradients, frequency, octaves: octaves.min(MAX_OCTAVES), is_fractal, stitch }
    }

    /// Las capas que se suman.
    pub(super) fn octaves(&self) -> u32 {
        self.octaves
    }

    /// El color de un punto, sin premultiplicar.
    pub(super) fn at(&self, point: Vec2) -> [f32; 4] {
        let mut p = [point.x * self.frequency[0], point.y * self.frequency[1]];
        // Dónde hay que dar la vuelta en cada eje, y cuánto.
        let mut wrap = self.stitch.map(|[x, y, width, height]| {
            let size = [width * self.frequency[0], height * self.frequency[1]].map(|v| (v + 0.5).floor());
            let edge = [x * self.frequency[0], y * self.frequency[1]].map(f64::trunc);
            (size, [0, 1].map(|i| edge[i] + SHIFT + size[i]))
        });
        let mut sum = [0.0f32; 4];
        let mut ratio = 1.0f32;
        for _ in 0..self.octaves {
            for (total, value) in sum.iter_mut().zip(self.noise(p, wrap)) {
                *total += if self.is_fractal { value } else { value.abs() } / ratio;
            }
            p = p.map(|v| v * 2.0);
            ratio *= 2.0;
            wrap = wrap.map(|(size, edge)| (size.map(|v| v * 2.0), edge.map(|v| v * 2.0 - SHIFT)));
        }
        sum.map(|v| if self.is_fractal { (v + 1.0) / 2.0 } else { v }.clamp(0.0, 1.0))
    }

    /// Una capa de ruido en los cuatro canales.
    fn noise(&self, p: [f64; 2], wrap: Option<([f64; 2], [f64; 2])>) -> [f32; 4] {
        // De cada eje, la casilla, la siguiente y lo que se ha entrado en ella.
        let axis = |i: usize| {
            let t = p[i] + SHIFT;
            let whole = t.floor();
            let (mut a, mut b) = (whole, whole + 1.0);
            if let Some((size, edge)) = wrap {
                a = if a >= edge[i] { a - size[i] } else { a };
                b = if b >= edge[i] { b - size[i] } else { b };
            }
            let cell = |v: f64| v.rem_euclid(SIZE as f64) as usize;
            (cell(a), cell(b), (t - whole) as f32)
        };
        let ((x0, x1, rx), (y0, y1, ry)) = (axis(0), axis(1));
        let (i, j) = (self.lattice[x0], self.lattice[x1]);
        let corners = [i + y0, j + y0, i + y1, j + y1].map(|k| self.lattice[k]);
        let curve = |t: f32| t * t * (3.0 - 2.0 * t);
        let (sx, sy) = (curve(rx), curve(ry));
        let mix = |t: f32, a: f32, b: f32| a + t * (b - a);
        std::array::from_fn(|channel| {
            let dot = |corner: usize, x: f32, y: f32| {
                let g = self.gradients[channel][corners[corner]];
                x * g[0] + y * g[1]
            };
            let top = mix(sx, dot(0, rx, ry), dot(1, rx - 1.0, ry));
            let bottom = mix(sx, dot(2, rx, ry - 1.0), dot(3, rx - 1.0, ry - 1.0));
            mix(sy, top, bottom)
        })
    }
}

/// El generador de la norma: Park y Miller, 1988.
struct Random(i64);

impl Random {
    const MODULUS: i64 = 2_147_483_647;

    fn new(seed: f32) -> Random {
        // La semilla se trunca y se deja entre 1 y el módulo.
        let seed = seed as i64;
        let seed = if seed <= 0 { -(seed % (Random::MODULUS - 1)) + 1 } else { seed };
        Random(seed.min(Random::MODULUS - 1))
    }

    fn next(&mut self) -> i64 {
        self.0 = self.0 * 16_807 % Random::MODULUS;
        self.0
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn el_generador_es_el_de_la_norma() {
        // La comprobación que da el artículo original: la décima milésima vez.
        let mut random = Random::new(1.0);
        assert_eq!((0..10_000).map(|_| random.next()).last(), Some(1_043_618_065));
        assert_eq!([Random::new(0.0).0, Random::new(-5.7).0, Random::new(3.9).0], [1, 6, 3]);
        assert_eq!(Random::new(f32::INFINITY).0, Random::MODULUS - 1);
    }

    #[test]
    fn el_ruido_casa_al_repetirse() {
        let noise = Turbulence::new([0.07, 0.06], 3, 2.0, true, Some([10.0, 20.0, 50.0, 40.0]));
        for i in 0..40 {
            let v = f64::from(i);
            for (a, b) in [((10.0, 20.0 + v), (60.0 - 1e-9, 20.0 + v)), ((10.0 + v, 20.0), (10.0 + v, 60.0 - 1e-9))] {
                let (a, b) = (noise.at(Vec2::new(a.0, a.1)), noise.at(Vec2::new(b.0, b.1)));
                assert!(a.iter().zip(b).all(|(a, b)| (a - b).abs() < 1e-4), "{i}: {a:?} y {b:?}");
            }
        }
    }

    #[test]
    fn sin_frecuencia_no_hay_ruido() {
        let still = |is_fractal| Turbulence::new([0.0, f32::NAN], 4, 0.0, is_fractal, None).at(Vec2::new(5.0, 9.0));
        assert_eq!([still(true), still(false)], [[0.5; 4], [0.0; 4]]);
    }
}
