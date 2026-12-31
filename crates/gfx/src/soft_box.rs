//! Una caja de esquinas redondeadas desenfocada, sin dibujar la caja.
//!
//! Desenfocar un rectángulo con una gaussiana sale de multiplicar dos perfiles, uno por eje. Una caja redondeada se corta
//! en lonchas horizontales, que son casi rectángulos, y su sombra es la suma de las de todas. El coste depende de lo que se
//! ve y de los radios, no del tamaño de la caja ni del desenfoque, y no hay ninguna superficie intermedia.
//!
//! Las sumas son de enteros, así que dan lo mismo en cualquier orden y desde cualquier columna: cada baldosa calcula
//! exactamente el trozo que le toca.

use std::ops::Range;

use crate::coverage::{Row, Shape};
use crate::vector::{ceil_i32, floor_i32};

/// Desviaciones típicas a las que se corta la gaussiana. Más allá queda menos de una décima de nivel de 255.
const REACH: f64 = 3.5;

/// La mayor desviación típica. Con más, la sombra es un color liso en cualquier pantalla.
const MAX_SIGMA: f64 = 4096.0;

/// Lonchas de una esquina por cada desviación típica que mide su radio.
const DENSITY: f64 = 2.0;

/// Tope de lonchas de una esquina.
const MAX_STRIPS: f64 = 4096.0;

/// Tope de lonchas por columnas de su perfil, que es lo que ocupa una esquina y lo que cuesta cada fila. Solo se llega a él
/// con radios de más de dieciocho mil píxeles.
const MAX_CORNER: f64 = (1 << 18) as f64;

/// Más lejos que esto no hay superficies, y así las sumas de columnas no se desbordan.
const FAR: f64 = 1e9;

/// Peso de toda la gaussiana en vertical y en horizontal. El producto cabe en 31 bits.
const TALL: i32 = 1 << 16;
const WIDE: i32 = 1 << 14;

/// La parte de una gaussiana que queda a la izquierda de `x` desviaciones típicas, de 0 a 1.
fn cumulative(x: f64) -> f64 {
    if x.abs() >= REACH {
        return if x > 0.0 { 1.0 } else { 0.0 };
    }
    // Abramowitz y Stegun, 26.2.17: se equivoca en menos de una diezmillonésima.
    let t = 1.0 / (1.0 + 0.231_641_9 * x.abs());
    let poly =
        t * (0.319_381_530 + t * (-0.356_563_782 + t * (1.781_477_937 + t * (-1.821_255_978 + t * 1.330_274_429))));
    let tail = (-x * x / 2.0).exp() / std::f64::consts::TAU.sqrt() * poly;
    if x > 0.0 { 1.0 - tail } else { tail }
}

/// Un extremo de una loncha: a la derecha de `x` empieza (o acaba) la caja.
#[derive(Debug, Clone)]
struct Strip {
    bottom: f64,
    /// Primera columna en la que se nota, y cuánto en cada una desde ahí. Vacío si la loncha no influye en lo visible.
    first: i32,
    profile: Vec<i32>,
}

/// Los extremos izquierdos o derechos de todas las lonchas, de arriba abajo.
#[derive(Debug)]
struct Side {
    top: f64,
    strips: Vec<Strip>,
    /// Columnas en las que se nota alguno.
    columns: Range<i32>,
}

/// Columnas en las que se nota un borde vertical desenfocado.
fn profile_len(sigma: f64) -> i32 {
    ceil_i32(2.0 * REACH * sigma) + 2
}

/// Radios de una esquina, en píxeles.
pub(crate) type Radii = [f64; 2];

/// Lo que se necesita para calcular los extremos de las lonchas de un lado.
struct Outline {
    x: f64,
    /// Hacia dónde queda el interior: 1 en el lado izquierdo y −1 en el derecho.
    inward: f64,
    top: f64,
    bottom: f64,
    /// Radios de la esquina de arriba y de la de abajo.
    radii: [Radii; 2],
}

/// La cobertura de una caja desenfocada, o la de lo que la rodea.
#[derive(Debug)]
pub(crate) struct SoftBox {
    sides: [Side; 2],
    sigma: [f64; 2],
    rows: Range<i32>,
    /// Verdadero si lo que se cubre es lo de fuera.
    outside: bool,
    /// Lonchas que influyen en la fila que se está calculando, con su peso, y sumas de cada columna.
    active: Vec<(i32, usize, usize)>,
    line: Vec<i32>,
    steps: Vec<i32>,
}

impl SoftBox {
    /// Una caja de bordes `[izquierdo, superior, derecho, inferior]` y radios en el orden de CSS, que han de caber en ella.
    /// `sigma` es la desviación típica en cada eje y `visible` las filas que se van a pedir.
    pub fn new(edges: [f64; 4], radii: [Radii; 4], sigma: [f64; 2], outside: bool, visible: Range<i32>) -> SoftBox {
        let [left, top, right, bottom] = edges.map(|v| v.clamp(-FAR, FAR));
        // Un píxel no es un punto: mirar su centro después de promediarlo es desenfocar otro poco.
        let sigma = sigma.map(|s| (s.min(MAX_SIGMA).powi(2) + 1.0 / 12.0).sqrt());
        let [tl, tr, br, bl] = radii;
        let reach = REACH * sigma[1];
        let side = |x, inward, radii| {
            Side::new(&Outline { x, inward, top, bottom, radii }, sigma, |from, to| {
                to + reach > f64::from(visible.start) && from - reach < f64::from(visible.end)
            })
        };
        SoftBox {
            sides: [side(left, 1.0, [tl, bl]), side(right, -1.0, [tr, br])],
            sigma,
            rows: if outside { i32::MIN..i32::MAX } else { floor_i32(top - reach)..ceil_i32(bottom + reach) },
            outside,
            active: Vec::new(),
            line: Vec::new(),
            steps: Vec::new(),
        }
    }

    /// Busca las lonchas que influyen en una fila. Devuelve lo que pesan las de cada lado juntas.
    fn weigh(&mut self, y: i32) -> i32 {
        let center = f64::from(y) + 0.5;
        let above = |v: f64| (cumulative((v - center) / self.sigma[1]) * f64::from(TALL)).round() as i32;
        self.active.clear();
        let mut total = 0;
        for (s, side) in self.sides.iter().enumerate() {
            let first = side.strips.partition_point(|strip| strip.bottom <= center - REACH * self.sigma[1]);
            let mut before = above(if first == 0 { side.top } else { side.strips[first - 1].bottom });
            total = above(side.strips.last().map_or(side.top, |s| s.bottom)) - before;
            for (i, strip) in side.strips.iter().enumerate().skip(first) {
                let after = above(strip.bottom);
                if after != before {
                    // Entre el extremo izquierdo y el derecho se está dentro: uno suma y el otro resta.
                    self.active.push((if s == 0 { after - before } else { before - after }, s, i));
                }
                if after == TALL {
                    break;
                }
                before = after;
            }
        }
        total
    }

    /// Escribe la cobertura de unas columnas.
    fn fill(&mut self, columns: Range<i32>, out: &mut Row) {
        let len = (columns.end - columns.start) as usize;
        self.line.clear();
        self.line.resize(len, 0);
        self.steps.clear();
        self.steps.resize(len + 1, 0);
        for &(weight, side, strip) in &self.active {
            let Strip { first, profile, .. } = &self.sides[side].strips[strip];
            // Columnas entre las que cambia el perfil, contadas desde la primera que se pide.
            let from = i64::from(*first) - i64::from(columns.start);
            let to = from + profile.len() as i64;
            let (skip, start) = ((-from).clamp(0, profile.len() as i64) as usize, from.clamp(0, len as i64) as usize);
            for (sum, part) in self.line[start..].iter_mut().zip(&profile[skip..]) {
                *sum += weight * part;
            }
            self.steps[to.clamp(0, len as i64) as usize] += weight * WIDE;
        }
        let mut done = 0;
        for ((byte, sum), step) in out.push_bytes(columns.start, len).iter_mut().zip(&self.line).zip(&self.steps) {
            done += step;
            *byte = to_byte(done + sum, self.outside);
        }
    }
}

/// De un producto de pesos a cobertura.
fn to_byte(sum: i32, outside: bool) -> u8 {
    const HALF: i32 = 1 << 21;
    // Se quitan ocho bits antes de multiplicar para que quepa.
    let inside = (((sum.max(0) >> 8) * 255 + HALF) >> 22).min(255) as u8;
    if outside { 255 - inside } else { inside }
}

impl Side {
    fn new(outline: &Outline, sigma: [f64; 2], visible: impl Fn(f64, f64) -> bool) -> Side {
        let &Outline { x, inward, top, bottom, radii } = outline;
        // Una esquina que solo es redonda en un sentido es recta.
        let radii = radii.map(|r| if r[0] > 0.0 && r[1] > 0.0 { r } else { [0.0; 2] });
        let mut side = Side { top, strips: Vec::new(), columns: Range { start: i32::MAX, end: i32::MIN } };
        let mut from = top;
        let mut add = |to: f64, inset: f64| {
            let profile_at = |x: f64| {
                let x = x.clamp(-FAR, FAR);
                let first = floor_i32(x - REACH * sigma[0] - 0.5);
                let weight = |i: i32| cumulative((f64::from(first + i) + 0.5 - x) / sigma[0]) * f64::from(WIDE);
                (first, (0..profile_len(sigma[0])).map(|i| weight(i).round() as i32).collect::<Vec<_>>())
            };
            let (first, profile) = if visible(from, to) { profile_at(x + inset * inward) } else { (0, Vec::new()) };
            if !profile.is_empty() {
                side.columns.start = side.columns.start.min(first);
                side.columns.end = side.columns.end.max(first + profile.len() as i32);
            }
            side.strips.push(Strip { bottom: to, first, profile });
            from = to;
        };
        let [above, below] = radii;
        corner(above, sigma, |depth, inset| add(top + depth, inset));
        add(bottom - below[1], 0.0);
        // La de abajo es igual, empezando por el final.
        let mut strips = Vec::new();
        corner(below, sigma, |depth, inset| strips.push((depth, inset)));
        for (i, (_, inset)) in strips.iter().enumerate().rev() {
            let depth = if i == 0 { 0.0 } else { strips[i - 1].0 };
            add(bottom - depth, *inset);
        }
        side
    }
}

/// Corta una esquina en lonchas, de fuera adentro. De cada una da la profundidad a la que acaba y lo que se mete el borde
/// en ella, que es el que hace que tengan la misma área.
fn corner(radii: Radii, sigma: [f64; 2], mut strip: impl FnMut(f64, f64)) {
    let [rx, ry] = radii;
    if ry == 0.0 {
        return;
    }
    let most = (MAX_CORNER / f64::from(profile_len(sigma[0]))).min(MAX_STRIPS);
    let count = (DENSITY * (rx / sigma[0]).max(ry / sigma[1])).min(most).ceil().max(2.0);
    // Con ángulos iguales, las lonchas son más finas donde el borde es más plano.
    let point = |i: f64| {
        let angle = (1.0 - i / count) * std::f64::consts::FRAC_PI_2;
        let (sin, cos) = angle.sin_cos();
        // La integral de lo que se mete el borde desde el costado hasta este ángulo.
        (sin, sin - angle / 2.0 - sin * cos / 2.0)
    };
    let mut before = point(0.0);
    for i in 1..=count as u32 {
        let after = point(f64::from(i));
        let inset = (before.1 - after.1) / (before.0 - after.0);
        strip(ry * (1.0 - after.0), rx * inset);
        before = after;
    }
}

impl Shape for SoftBox {
    fn rows(&self) -> Range<i32> {
        self.rows.clone()
    }

    fn row(&mut self, y: i32, left: i32, right: i32, out: &mut Row) {
        let total = self.weigh(y);
        let [a, b] = [&self.sides[0].columns, &self.sides[1].columns].map(|c| c.clone());
        // Si los dos lados se tocan, se calculan juntos.
        let zones = if a.end >= b.start { [a.start.min(b.start)..a.end.max(b.end), 0..0] } else { [a, b] };
        let (mut x, mut between) = (left, to_byte(0, self.outside));
        for zone in zones {
            let start = zone.start.clamp(x, right);
            let end = zone.end.clamp(start, right);
            out.push_solid(x, start, between);
            if start < end {
                self.fill(start..end, out);
            }
            x = end;
            between = to_byte(total * WIDE, self.outside);
        }
        out.push_solid(x, right, to_byte(0, self.outside));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// La parte de una gaussiana a la izquierda de cada milésima entre −8 y 8, sumando la densidad.
    fn table() -> Vec<f64> {
        let mut sum = 0.0;
        let density = |i: i32| (-(f64::from(i) / 1000.0 - 7.9995).powi(2) / 2.0).exp() / std::f64::consts::TAU.sqrt();
        (0..16_000)
            .map(|i| {
                sum += density(i) / 1000.0;
                sum
            })
            .collect()
    }

    /// La cobertura en el centro de un píxel, integrando la gaussiana sobre la figura en miles de lonchas.
    fn exact(phi: &[f64], edges: [f64; 4], radii: [Radii; 4], sigma: [f64; 2], x: f64, y: f64) -> f64 {
        let [left, top, right, bottom] = edges;
        let sigma = sigma.map(|s| (s * s + 1.0 / 12.0).sqrt());
        let phi = |v: f64| phi[((v + 8.0) * 1000.0).clamp(0.0, 15_999.0) as usize];
        let inset = |[rx, ry]: Radii, depth: f64| {
            let k = 1.0 - depth / ry;
            if ry > 0.0 && k > 0.0 { rx * (1.0 - (1.0 - k * k).sqrt()) } else { 0.0 }
        };
        let count = ((bottom - top) / sigma[1] * 40.0).ceil().max(400.0);
        let step = (bottom - top) / count;
        let mut sum = 0.0;
        for i in 0..count as u32 {
            let v = top + (f64::from(i) + 0.5) * step;
            let l = left + inset(radii[0], v - top) + inset(radii[3], bottom - v);
            let r = right - inset(radii[1], v - top) - inset(radii[2], bottom - v);
            let weight = phi((v + step / 2.0 - y) / sigma[1]) - phi((v - step / 2.0 - y) / sigma[1]);
            sum += weight * (phi((r - x) / sigma[0]) - phi((l - x) / sigma[0]));
        }
        sum
    }

    fn pixels(shape: &mut SoftBox, y: i32, columns: Range<i32>) -> Vec<u8> {
        let (mut row, mut out) = (Row::default(), Vec::new());
        shape.row(y, columns.start, columns.end, &mut row);
        row.view().expand(columns.start, columns.end, &mut out);
        out
    }

    #[test]
    fn coincide_con_integrar_la_gaussiana() {
        let phi = table();
        faro_base::rng::check("caja desenfocada", 60, |rng| {
            let (w, h) = (4.0 + rng.f64() * 90.0, 4.0 + rng.f64() * 90.0);
            let (left, top) = (100.0 + rng.f64(), 100.0 + rng.f64());
            let half = w.min(h) / 2.0;
            let mut radius = || if rng.chance(0.2) { 0.0 } else { rng.f64() * half };
            let radii = std::array::from_fn(|_| [radius(), radius()]);
            let sigma = [0.2 + rng.f64() * 12.0, 0.2 + rng.f64() * 12.0];
            let edges = [left, top, left + w, top + h];
            let mut soft = SoftBox::new(edges, radii, sigma, false, 0..1000);
            let mut around = SoftBox::new(edges, radii, sigma, true, 0..1000);
            for _ in 0..12 {
                let x = 100 + rng.between(-30, w as i64 + 30) as i32;
                let y = 100 + rng.between(-30, h as i64 + 30) as i32;
                let expected = 255.0 * exact(&phi, edges, radii, sigma, f64::from(x) + 0.5, f64::from(y) + 0.5);
                let got = pixels(&mut soft, y, x..x + 1)[0];
                assert!((f64::from(got) - expected).abs() < 0.85, "({x}, {y}): {got} y no {expected}");
                assert_eq!(pixels(&mut around, y, x..x + 1), [255 - got], "lo de fuera es lo que falta");
            }
        });
    }

    #[test]
    fn cada_columna_vale_lo_mismo_se_pida_como_se_pida() {
        faro_base::rng::check("caja desenfocada a trozos", 60, |rng| {
            let edges = [20.3, 30.6, 20.3 + 60.0 * rng.f64(), 30.6 + 60.0 * rng.f64()];
            let half = (edges[2] - edges[0]).min(edges[3] - edges[1]) / 2.0;
            let radii = std::array::from_fn(|_| [rng.f64() * half, rng.f64() * half]);
            let sigma = [rng.f64() * 9.0, rng.f64() * 9.0];
            let y = rng.below(120) as i32;
            let whole = pixels(&mut SoftBox::new(edges, radii, sigma, false, 0..120), y, 0..120);
            let cut = rng.below(121) as i32;
            let mut part = SoftBox::new(edges, radii, sigma, false, y..y + 1);
            let halves = [pixels(&mut part, y, 0..cut), pixels(&mut part, y, cut..120)].concat();
            assert_eq!(whole, halves, "partida en la columna {cut}");
        });
    }

    #[test]
    fn las_lonchas_tienen_tope() {
        let edges = [0.0, 0.0, 4e6, 4e6];
        for sigma in [[0.3, 0.3], [50.0, 1.0], [1.0, 3000.0], [4096.0, 4096.0], [4096.0, 0.1]] {
            let soft = SoftBox::new(edges, [[1e6; 2]; 4], sigma, false, 0..1080);
            for side in &soft.sides {
                let columns: usize = side.strips.iter().map(|s| s.profile.len()).sum();
                assert!(side.strips.len() <= 2 * MAX_STRIPS as usize + 1, "{sigma:?}: {} lonchas", side.strips.len());
                assert!(columns as f64 <= 2.2 * MAX_CORNER, "{sigma:?}: {columns} columnas");
            }
        }
    }

    #[test]
    fn las_cajas_gigantescas_no_cuestan_mas() {
        let edges = [-1e30, -1e30, 50.0, 1e30];
        let mut soft = SoftBox::new(edges, [[1e20; 2]; 4], [1e9; 2], false, 0..4);
        pixels(&mut soft, 2, 0..100);
        let mut soft = SoftBox::new(edges, [[0.0; 2]; 4], [2.0; 2], false, 0..4);
        let row = pixels(&mut soft, 2, 0..100);
        assert_eq!((row[0], row[99]), (255, 0));
        assert!((126..=129).contains(&(row[49] / 2 + row[50] / 2)), "la mitad en el borde");
    }
}
