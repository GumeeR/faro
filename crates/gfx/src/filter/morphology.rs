//! Engordar y adelgazar: el máximo o el mínimo de cada canal en un rectángulo alrededor de cada píxel.

use faro_base::Rect;

use super::lines::{LineFilter, along_columns, along_rows};
use super::zone::{Zone, ZoneRef};
use crate::rect::grow;

/// Aplica el máximo (con distancias positivas) o el mínimo (negativas) en horizontal y luego en vertical, con transparente
/// alrededor, y da la parte del resultado que cae en `wanted`.
pub(super) fn spread<const C: usize>(from: ZoneRef<'_, C>, [x, y]: [i32; 2], wanted: Rect<i32>) -> Zone<C> {
    // Al adelgazar, el resultado cabe en lo que había.
    let (across, down) = (x.max(0), y.max(0));
    let Some(to) = grow(from.rect(), [across, down]).intersect(&wanted) else { return Zone::default() };
    let around = y.abs();
    let rows = from.part(Rect::new(from.rect().x, to.y - around, from.rect().width, to.height + 2 * around));
    let middle = Rect::new(to.x, rows.rect().y, to.width, rows.rect().height);
    let middle = if x == 0 || rows.rect().is_empty() {
        rows.copy_to(middle)
    } else {
        along_rows(&Extreme::new(x), rows, middle)
    };
    if y == 0 { middle.moved_to(to) } else { along_columns(&Extreme::new(y), middle.view(), to) }
}

/// El valor extremo de una ventana centrada en cada posición.
struct Extreme {
    reach: usize,
    highest: bool,
}

impl Extreme {
    fn new(by: i32) -> Extreme {
        Extreme { reach: by.unsigned_abs() as usize, highest: by > 0 }
    }

    #[inline(always)]
    fn pick<const N: usize>(&self, a: [u8; N], b: [u8; N]) -> [u8; N] {
        std::array::from_fn(|l| if self.highest { a[l].max(b[l]) } else { a[l].min(b[l]) })
    }
}

impl LineFilter for Extreme {
    /// El algoritmo de van Herk: con la línea partida en bloques del tamaño de la ventana, el máximo de cualquier ventana es
    /// el de un final de bloque y el principio del siguiente. Tres comparaciones por píxel, sea cual sea la distancia.
    fn apply<const N: usize>(&self, input: &[[u8; N]], output: &mut [[u8; N]], shift: isize) {
        let side = 2 * self.reach + 1;
        // Desde la primera ventana hasta la última, redondeado a bloques enteros.
        let first = shift - self.reach as isize;
        let total = (output.len() + 2 * self.reach).next_multiple_of(side);
        let at = |i: usize| usize::try_from(first + i as isize).ok().and_then(|i| input.get(i)).copied();
        let mut forward: Vec<[u8; N]> = (0..total).map(|i| at(i).unwrap_or([0; N])).collect();
        let mut backward = forward.clone();
        for i in 0..total {
            if i % side != 0 {
                forward[i] = self.pick(forward[i], forward[i - 1]);
            }
            let j = total - 1 - i;
            if j % side != side - 1 {
                backward[j] = self.pick(backward[j], backward[j + 1]);
            }
        }
        for (i, out) in output.iter_mut().enumerate() {
            *out = self.pick(backward[i], forward[i + 2 * self.reach]);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn coincide_con_mirar_toda_la_ventana() {
        faro_base::rng::check("morfología", 80, |rng| {
            let (w, h) = (1 + rng.below(20) as i32, 1 + rng.below(20) as i32);
            let by = [rng.between(-4, 4) as i32, rng.between(-4, 4) as i32];
            let rect = Rect::new(rng.between(-5, 5) as i32, rng.between(-5, 5) as i32, w, h);
            let pixels: Vec<[u8; 1]> =
                (0..w * h).map(|_| [if rng.chance(0.7) { rng.u64() as u8 } else { 0 }]).collect();
            let zone = Zone::from_pixels(rect, pixels);
            let wanted = Rect::new(rng.between(-9, 9) as i32, rng.between(-9, 9) as i32, 12, 13);
            // Primero en horizontal y después en vertical, como en el código: con signos distintos el orden importa.
            let slow = |zone: &Zone<1>, by: i32, dx: i32, dy: i32| -> Zone<1> {
                let r = grow(rect, [8, 8]);
                let all = zone.clone().moved_to(grow(rect, [16, 16]));
                let at = |x: i32, y: i32| all.view().row(y)[(x - all.rect().x) as usize][0];
                let window = |x: i32, y: i32| (-by.abs()..=by.abs()).map(move |k| at(x + k * dx, y + k * dy));
                let each = (r.y..r.bottom()).flat_map(|y| (r.x..r.right()).map(move |x| (x, y)));
                let pick = |(x, y)| [if by >= 0 { window(x, y).max() } else { window(x, y).min() }.unwrap()];
                Zone::from_pixels(r, each.map(pick).collect())
            };
            let expected = slow(&slow(&zone, by[0], 1, 0), by[1], 0, 1).moved_to(wanted);
            let got = spread(zone.view(), by, wanted).moved_to(wanted);
            assert_eq!(got.pixels(), expected.pixels(), "{rect:?}, {by:?}, {wanted:?}");
        });
    }
}
