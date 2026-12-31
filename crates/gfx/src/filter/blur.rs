//! Desenfoque gaussiano con tres cajas.
//!
//! La norma (Filter Effects 1 §12.1) permite sustituir la gaussiana por tres medias móviles seguidas, que es lo que hacen
//! los navegadores. La suma de una media móvil se actualiza sumando lo que entra y restando lo que sale, así que el tiempo
//! no depende del radio. Las tres van encadenadas en una sola pasada y se redondea una vez, al final: con enteros exactos en
//! medio, el resultado de un píxel solo depende de sus vecinos y no de dónde empieza la línea.

use std::ops::{AddAssign, SubAssign};

use faro_base::Rect;

use super::lines::{LineFilter, along_columns, along_rows};
use super::zone::{Zone, ZoneRef};
use crate::rect::grow;
use crate::vector::up_to;

/// La mayor desviación típica, en píxeles. Más allá, Chromium tampoco sigue.
const MAX_SIGMA: f64 = 532.0;

/// Las tres cajas que imitan una gaussiana.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct Boxes {
    sides: [usize; 3],
}

impl Boxes {
    /// Las de una desviación típica en píxeles, o `None` si es tan pequeña que no cambia nada.
    pub fn new(sigma: f64) -> Option<Boxes> {
        let sigma = up_to(MAX_SIGMA, sigma);
        Boxes::of_side((sigma * 3.0 * std::f64::consts::TAU.sqrt() / 4.0 + 0.5) as usize)
    }

    fn of_side(d: usize) -> Option<Boxes> {
        // Con un lado par, dos cajas se descentran medio píxel en sentidos contrarios y la tercera mide uno más.
        (d > 1).then_some(Boxes { sides: if d % 2 == 1 { [d; 3] } else { [d, d, d + 1] } })
    }

    /// Las de un desenfoque menor.
    pub fn smaller(self) -> Option<Boxes> {
        Boxes::of_side(self.sides[0] * 3 / 4)
    }

    /// A cuántos píxeles llega el desenfoque por cada lado: 1499 como mucho.
    pub fn reach(&self) -> i32 {
        ((self.sides.iter().sum::<usize>() - 3) / 2) as i32
    }

    /// Entre cuánto hay que dividir la suma de las tres.
    fn weight(&self) -> usize {
        self.sides.iter().product()
    }
}

/// A cuánto llega un desenfoque en cada eje.
pub(super) fn reach(boxes: &[Option<Boxes>; 2]) -> [i32; 2] {
    boxes.map(|b| b.map_or(0, |b| b.reach()))
}

/// Desenfoca los píxeles de una zona, con transparente alrededor, y da la parte del resultado que cae en `wanted`.
pub(super) fn blur<const C: usize>(from: ZoneRef<'_, C>, boxes: &[Option<Boxes>; 2], wanted: Rect<i32>) -> Zone<C> {
    let [across, down] = reach(boxes);
    let Some(to) = grow(from.rect(), [across, down]).intersect(&wanted) else { return Zone::default() };
    // Primero en horizontal, y solo en las filas que influyen en las que se piden.
    let rows = from.part(Rect::new(from.rect().x, to.y - down, from.rect().width, to.height + 2 * down));
    let middle = match &boxes[0] {
        Some(boxes) if !rows.rect().is_empty() => {
            along_rows(boxes, rows, Rect::new(to.x, rows.rect().y, to.width, rows.rect().height))
        }
        _ => rows.copy_to(Rect::new(to.x, rows.rect().y, to.width, rows.rect().height)),
    };
    match &boxes[1] {
        Some(boxes) => along_columns(boxes, middle.view(), to),
        None => middle.moved_to(to),
    }
}

/// Entero en el que cabe la suma de las tres cajas.
trait Sum: Copy + Default + AddAssign + SubAssign + From<u8> {
    fn to_f32(self) -> f32;
}

impl Sum for u32 {
    #[inline(always)]
    fn to_f32(self) -> f32 {
        self as f32
    }
}

impl Sum for u64 {
    #[inline(always)]
    fn to_f32(self) -> f32 {
        self as f32
    }
}

impl LineFilter for Boxes {
    fn apply<const N: usize>(&self, input: &[[u8; N]], output: &mut [[u8; N]], shift: isize) {
        // Hasta un lado de 256 basta con 32 bits, que caben el doble en cada registro.
        if self.weight() <= (u32::MAX / 255) as usize {
            slide::<u32, N>(self, input, output, shift);
        } else {
            slide::<u64, N>(self, input, output, shift);
        }
    }
}

fn slide<S: Sum, const N: usize>(boxes: &Boxes, input: &[[u8; N]], output: &mut [[u8; N]], shift: isize) {
    let (reach, scale) = (boxes.reach() as isize, 1.0 / boxes.weight() as f32);
    // Lo que ha entrado en cada caja y todavía no ha salido, sin contar lo último.
    let mut inside = boxes.sides.map(|side| vec![[S::default(); N]; side - 1]);
    let [inside0, inside1, inside2] = &mut inside;
    let (mut i0, mut i1, mut i2) = (0, 0, 0);
    let (mut sum0, mut sum1, mut sum2) = ([S::default(); N], [S::default(); N], [S::default(); N]);
    // La salida va `reach` posiciones por detrás de la entrada. Lo que está más atrás no llega a la primera que se pide, y
    // no hace falta ni mirarlo.
    for step in (shift - reach).max(0)..shift + output.len() as isize + reach {
        let entering = input.get(step as usize).copied().unwrap_or([0; N]);
        let mut out = [0; N];
        let (old0, old1, old2) = (&mut inside0[i0], &mut inside1[i1], &mut inside2[i2]);
        for l in 0..N {
            let entering = S::from(entering[l]);
            sum0[l] += entering;
            sum1[l] += sum0[l];
            sum2[l] += sum1[l];
            out[l] = (sum2[l].to_f32() * scale + 0.5) as u8;
            sum2[l] -= old2[l];
            old2[l] = sum1[l];
            sum1[l] -= old1[l];
            old1[l] = sum0[l];
            sum0[l] -= old0[l];
            old0[l] = entering;
        }
        i0 = if i0 + 1 == inside0.len() { 0 } else { i0 + 1 };
        i1 = if i1 + 1 == inside1.len() { 0 } else { i1 + 1 };
        i2 = if i2 + 1 == inside2.len() { 0 } else { i2 + 1 };
        if let Ok(at) = usize::try_from(step - reach - shift) {
            output[at] = out;
        }
    }
    // Hasta donde no llega ninguna entrada no se ha escrito nada, y la memoria viene de la línea anterior.
    let untouched = (-reach - shift).clamp(0, output.len() as isize) as usize;
    output[..untouched].fill([0; N]);
}

#[cfg(test)]
mod tests {
    use super::*;

    /// La definición: tres medias, una detrás de otra, en coma flotante.
    fn reference(line: &[f64], boxes: Boxes) -> Vec<f64> {
        let [a, b, c] = boxes.sides;
        let average = |line: Vec<f64>, before: usize, after: usize| -> Vec<f64> {
            let at = |i: usize, k: usize| (i + k).checked_sub(before).and_then(|j| line.get(j)).copied().unwrap_or(0.0);
            let side = before + after + 1;
            (0..line.len()).map(|i| (0..side).map(|k| at(i, k)).sum::<f64>() / side as f64).collect()
        };
        // Las cajas pares se descentran una hacia cada lado.
        let line = average(line.to_vec(), a / 2, a - 1 - a / 2);
        let line = average(line, b - 1 - b / 2, b / 2);
        average(line, c / 2, c / 2)
    }

    #[test]
    fn coincide_con_tres_medias() {
        faro_base::rng::check("tres cajas", 60, |rng| {
            let sigma = [0.9, 1.0, 1.6, 2.2, 3.0, 4.7][rng.below(6)];
            let boxes = Boxes::new(sigma).expect("hay desenfoque");
            // Margen para que las medias intermedias de la referencia no se corten en los bordes.
            let (width, margin) = (40, boxes.reach());
            let line: Vec<[u8; 1]> = (0..width).map(|_| [if rng.chance(0.3) { rng.u64() as u8 } else { 0 }]).collect();
            let mut padded = vec![0.0; (width + 2 * margin) as usize];
            line.iter().enumerate().for_each(|(i, &[v])| padded[i + margin as usize] = f64::from(v));
            let expected = reference(&padded, boxes);
            let row = Zone::from_pixels(Rect::new(0, 0, width, 1), line.clone());
            let reached = Rect::new(-margin, 0, width + 2 * margin, 1);
            let row = blur(row.view(), &[Some(boxes), None], reached);
            let column = Zone::from_pixels(Rect::new(0, 0, 1, width), line);
            let reached = Rect::new(0, -margin, 1, width + 2 * margin);
            let column = blur(column.view(), &[None, Some(boxes)], reached);
            let row = row.pixels();
            assert_eq!(row, column.pixels(), "en horizontal y en vertical es lo mismo");
            for (i, e) in expected.iter().enumerate() {
                assert!((f64::from(row[i][0]) - e).abs() <= 0.51, "sigma {sigma}, {i}: {e} y {}", row[i][0]);
            }
        });
    }

    #[test]
    fn da_lo_mismo_pedir_solo_una_parte() {
        faro_base::rng::check("desenfoque a trozos", 200, |rng| {
            let rect = Rect::new(rng.between(-9, 9) as i32, 3, 1 + rng.below(30) as i32, 1 + rng.below(30) as i32);
            let pixels =
                (0..rect.width * rect.height).map(|_| [rng.u64() as u8, rng.u64() as u8, 0, rng.u64() as u8]).collect();
            let zone = Zone::from_pixels(rect, pixels);
            let boxes = [Boxes::new(rng.f64() * 9.0), Boxes::new(rng.f64() * 9.0)];
            let far = Rect::new(-100, -100, 300, 300);
            let whole = blur(zone.view(), &boxes, far).moved_to(far);
            let part = Rect::new(rng.between(-60, 60) as i32, rng.between(-60, 60) as i32, 1 + rng.below(50) as i32, 7);
            let got = blur(zone.view(), &boxes, part).moved_to(part);
            assert_eq!(got.pixels(), whole.part(part).copy_to(part).pixels(), "{rect:?} {part:?} {boxes:?}");
        });
    }

    #[test]
    fn un_radio_enorme_no_se_desborda() {
        let boxes = [Boxes::new(400.0), None];
        let rect = Rect::new(0, 0, 4000, 1);
        let line = blur(Zone::from_pixels(rect, vec![[255u8]; 4000]).view(), &boxes, rect);
        assert_eq!(line.pixels()[2000], [255]);
        let edge = line.pixels()[0][0];
        assert!((120..=135).contains(&edge), "en el borde, la mitad: {edge}");
        assert_eq!(Boxes::new(1e9), Boxes::new(MAX_SIGMA));
        assert_eq!(Boxes::new(MAX_SIGMA).unwrap().reach(), 1499);
        assert_eq!(Boxes::new(f64::NAN), None);
        assert_eq!(Boxes::new(0.6), None);
    }
}
