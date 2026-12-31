//! Cambios sencillos en el sonido ya descodificado: mezclar canales y cambiar la frecuencia.

use std::f32::consts::FRAC_1_SQRT_2 as HALF_POWER;
use std::ops::RangeInclusive;

use faro_media::{SECOND, Time};

/// Las frecuencias que se admiten. Con una mucho más baja, un sonido corto ocuparía muchísimo al pasarlo a la del altavoz.
pub const RATES: RangeInclusive<u32> = 4000..=384_000;

/// Izquierda y derecha.
pub type Pair = [f32; 2];

/// Lo que duran unas muestras.
pub fn to_time(frames: usize, rate: u32) -> Time {
    (frames as u128 * SECOND as u128 / u128::from(rate.max(1))).min(1 << 60) as Time
}

/// Las muestras que caben en un tiempo, redondeando. Cero si es negativo.
pub fn to_frames(time: Time, rate: u32) -> usize {
    let frames = (time.max(0) as u128 * u128::from(rate) + SECOND as u128 / 2) / SECOND as u128;
    usize::try_from(frames).unwrap_or(usize::MAX)
}

/// Lo que se oye de cada canal a la izquierda y a la derecha, según cuántos hay, en el orden de WAV. Los graves aparte (LFE) no se oyen.
fn weights(channels: usize) -> &'static [Pair] {
    const L: Pair = [1.0, 0.0];
    const R: Pair = [0.0, 1.0];
    const CENTER: Pair = [HALF_POWER; 2];
    const LEFT: Pair = [HALF_POWER, 0.0];
    const RIGHT: Pair = [0.0, HALF_POWER];
    const LOW: Pair = [0.0; 2];
    const BACK: Pair = [0.5; 2];
    match channels {
        3 => &[L, R, CENTER],
        4 => &[L, R, LEFT, RIGHT],
        5 => &[L, R, CENTER, LEFT, RIGHT],
        6 => &[L, R, CENTER, LOW, LEFT, RIGHT],
        7 => &[L, R, CENTER, LOW, BACK, LEFT, RIGHT],
        _ => &[L, R, CENTER, LOW, LEFT, RIGHT, LEFT, RIGHT],
    }
}

/// Mezcla en dos canales, como manda la norma de audio de la web. Lo que se pase de volumen se recorta.
pub fn to_stereo(samples: &[f32], channels: usize) -> Vec<Pair> {
    // Un descodificador al que le dan basura puede devolver cualquier cosa.
    let safe = |value: f32| if value.is_finite() { value.clamp(-1.0, 1.0) } else { 0.0 };
    match channels {
        0 => Vec::new(),
        1 => samples.iter().map(|value| [safe(*value); 2]).collect(),
        2 => samples.as_chunks().0.iter().map(|[left, right]| [safe(*left), safe(*right)]).collect(),
        _ => {
            let weights = weights(channels);
            let mix = |frame: &[f32]| {
                let sum =
                    |side: usize| frame.iter().zip(weights).map(|(value, weight)| safe(*value) * weight[side]).sum();
                [safe(sum(0)), safe(sum(1))]
            };
            samples.chunks_exact(channels).map(mix).collect()
        }
    }
}

/// Cambia la frecuencia de un sonido que llega a trozos, uniendo las muestras con rectas.
///
/// Solo hace falta si la frecuencia de una pista cambia a la mitad, así que se ha preferido lo sencillo.
#[derive(Default)]
pub struct Resampler {
    from: u32,
    last: Pair,
    /// Dónde va la siguiente muestra: 0 es la última del trozo anterior y 1 es la primera de este.
    at: f64,
}

impl Resampler {
    pub fn run(&mut self, input: Vec<Pair>, from: u32, to: u32) -> Vec<Pair> {
        if from == to || from == 0 || to == 0 {
            self.from = to;
            self.last = input.last().copied().unwrap_or(self.last);
            return input;
        }
        if self.from != from {
            (self.from, self.at) = (from, 1.0);
        }
        let step = f64::from(from) / f64::from(to);
        let mut out = Vec::with_capacity((input.len() as f64 / step) as usize + 1);
        while (self.at as usize) < input.len() {
            let (whole, part) = (self.at as usize, self.at.fract() as f32);
            let before = if whole == 0 { self.last } else { input[whole - 1] };
            let after = input[whole];
            out.push([0, 1].map(|side| before[side] + (after[side] - before[side]) * part));
            self.at += step;
        }
        self.at -= input.len() as f64;
        self.last = input.last().copied().unwrap_or(self.last);
        out
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn mezcla_los_canales() {
        assert_eq!(to_stereo(&[0.5, -0.25], 1), [[0.5, 0.5], [-0.25, -0.25]]);
        assert_eq!(to_stereo(&[0.5, -0.25], 2), [[0.5, -0.25]]);
        assert_eq!(to_stereo(&[0.5, 0.25, 0.0, 1.0, 0.0, 0.0], 6), [[0.5, 0.25]]);
        assert_eq!(to_stereo(&[0.0, 0.0, 1.0, 0.0, 0.0, 0.0], 6), [[HALF_POWER, HALF_POWER]]);
        assert_eq!(to_stereo(&[f32::NAN, f32::INFINITY], 2), [[0.0, 0.0]]);
        assert_eq!(to_stereo(&[1.0], 0), [[0.0; 2]; 0]);
    }

    #[test]
    fn cambiar_la_frecuencia_a_trozos_da_lo_mismo_que_de_una_vez() {
        let ramp: Vec<Pair> = (0..1000).map(|i| [i as f32; 2]).collect();
        let whole = Resampler::default().run(ramp.clone(), 44_100, 48_000);
        let mut resampler = Resampler::default();
        let parts: Vec<Pair> = ramp.chunks(7).flat_map(|part| resampler.run(part.to_vec(), 44_100, 48_000)).collect();
        assert_eq!(whole.len(), parts.len());
        assert!((1086..=1089).contains(&whole.len()), "{}", whole.len());
        for (i, (a, b)) in whole.iter().zip(&parts).enumerate() {
            let exact = (i as f64 * 44_100.0 / 48_000.0) as f32;
            assert!((a[0] - exact).abs() < 0.01 && (b[0] - exact).abs() < 0.01, "{i}: {a:?} {b:?} {exact}");
        }
    }

    #[test]
    fn pasa_de_tiempo_a_muestras_y_al_reves() {
        assert_eq!((to_time(48_000, 48_000), to_frames(SECOND / 2, 44_100)), (SECOND, 22_050));
        assert_eq!((to_frames(-1, 48_000), to_time(5, 0)), (0, 5 * SECOND));
        assert_eq!(to_time(usize::MAX, 1), 1 << 60);
    }
}
