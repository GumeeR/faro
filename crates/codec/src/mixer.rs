//! Lo que falta por sonar, y cambiar la velocidad sin cambiar el tono.
//!
//! Para ir más deprisa no se pueden dar las muestras más seguidas, porque sonaría más agudo. Se quitan trozos (o se repiten, para ir más despacio) y se funden
//! los bordes, buscando cada vez el trozo cercano que mejor continúa lo que estaba sonando: es el método WSOLA.

use faro_media::{SECOND, Time};

use crate::sound::{Pair, to_time};

/// Por debajo de esto, dos sonidos se consideran seguidos: las horas de WebM van redondeadas a milisegundos.
const SMALL_GAP: Time = 20_000;

/// El silencio más largo que se rellena. Un hueco mayor es un salto.
const LARGE_GAP: Time = 10 * SECOND;

/// Segundos de sonido que pueden estar esperando.
const MAX_WAITING: usize = 60;

/// De qué momento es lo que suena en un golpe.
#[derive(Clone, Copy, PartialEq, Debug)]
pub struct Span {
    /// El momento de la primera muestra.
    pub from: Time,
    /// El momento en el que acaba.
    pub to: Time,
    /// Muestras de salida que llevan sonido. Las demás son silencio, y mientras tanto el tiempo no pasa.
    pub frames: usize,
}

/// Sonido en espera.
pub struct Mixer {
    rate: u32,
    speed: f64,
    waiting: Vec<Pair>,
    /// Desde dónde se cuentan las posiciones: la de la primera muestra de `waiting`.
    base: u64,
    /// De qué momento son las muestras desde una posición en adelante.
    marks: Vec<(u64, Time)>,
    /// La muestra que sigue a la última que ha sonado.
    next: u64,
    /// Por dónde habría que ir a esta velocidad. Nunca se aleja mucho de `next`.
    ideal: f64,
    /// El momento hasta el que ha sonado.
    reached: Time,
}

impl Mixer {
    pub fn new(rate: u32) -> Mixer {
        let (waiting, marks) = (Vec::new(), Vec::new());
        Mixer { rate, speed: 1.0, waiting, base: 0, marks, next: 0, ideal: 0.0, reached: 0 }
    }

    /// Las muestras que se producen de una vez: una centésima de segundo.
    pub fn hop(&self) -> usize {
        (self.rate / 100).max(1) as usize
    }

    pub fn set_speed(&mut self, speed: f32) {
        self.speed = f64::from(speed);
    }

    /// Olvida lo que falta por sonar.
    pub fn clear(&mut self) {
        self.waiting.clear();
        self.marks.clear();
        (self.base, self.next, self.ideal) = (0, 0, 0.0);
    }

    fn end(&self) -> u64 {
        self.base + self.waiting.len() as u64
    }

    /// Si cabe un trozo más.
    pub fn has_room(&self) -> bool {
        self.waiting.len() < self.rate as usize * MAX_WAITING
    }

    /// Añade sonido de un momento. Si deja un hueco pequeño detrás del anterior, se rellena con silencio.
    pub fn push(&mut self, at: Time, sound: &[Pair]) {
        if sound.is_empty() {
            return;
        }
        if self.marks.is_empty() {
            self.reached = at;
        } else {
            let end = self.time_of(self.end() as f64);
            let gap = at.saturating_sub(end);
            if (SMALL_GAP..=LARGE_GAP).contains(&gap) {
                let silence = crate::sound::to_frames(gap, self.rate);
                self.marks.push((self.end(), end));
                self.waiting.resize(self.waiting.len() + silence, [0.0; 2]);
            }
        }
        self.marks.push((self.end(), at));
        self.waiting.extend_from_slice(sound);
    }

    /// El momento de una posición.
    fn time_of(&self, position: f64) -> Time {
        let mark = self.marks.iter().rev().find(|(start, _)| *start as f64 <= position).or(self.marks.first());
        let Some((start, at)) = mark else { return self.reached };
        at.saturating_add(((position - *start as f64) / f64::from(self.rate) * SECOND as f64) as Time)
    }

    /// El momento por el que va, sin contar con lo que tarda en oírse.
    pub fn position(&self) -> Time {
        if self.end() > self.next { self.time_of(self.ideal) } else { self.reached }
    }

    /// Dónde está mientras no se le dé nada.
    pub fn set_position(&mut self, at: Time) {
        self.reached = at;
    }

    /// Lo que dura lo que falta por sonar, a velocidad normal.
    pub fn queued(&self) -> Time {
        to_time(self.end().saturating_sub(self.next) as usize, self.rate)
    }

    /// Lo que falta por sonar a partir de una posición. Vacío si está fuera.
    fn from(&self, position: u64) -> &[Pair] {
        position.checked_sub(self.base).and_then(|skip| self.waiting.get(skip as usize..)).unwrap_or_default()
    }

    /// Produce las [`hop`](Self::hop) muestras siguientes. Si falta sonido, acaban en silencio.
    pub fn run(&mut self, out: &mut [Pair]) -> Span {
        let reach = out.len() as f64;
        let is_changed = self.speed != 1.0 && self.ideal + 2.0 * reach <= self.end() as f64;
        let span = if is_changed { self.stretch(out) } else { self.copy(out) };
        self.reached = span.to;
        // Se quita de vez en cuando lo que ya no hace falta, para no mover la memoria a cada momento.
        let keep = self.next.min((self.ideal - reach).max(0.0) as u64);
        let used = keep.saturating_sub(self.base) as usize;
        if used >= self.rate as usize || used == self.waiting.len() {
            self.waiting.drain(..used);
            self.base += used as u64;
            let old = self.marks.iter().rposition(|(start, _)| *start <= self.base).unwrap_or(0);
            self.marks.drain(..old);
        }
        span
    }

    fn copy(&mut self, out: &mut [Pair]) -> Span {
        let ready = self.from(self.next);
        let frames = ready.len().min(out.len());
        out[..frames].copy_from_slice(&ready[..frames]);
        out[frames..].fill([0.0; 2]);
        let from = if frames == 0 { self.reached } else { self.time_of(self.next as f64) };
        self.next += frames as u64;
        self.ideal = self.next as f64;
        Span { from, to: from.saturating_add(to_time(frames, self.rate)), frames }
    }

    /// Un golpe a otra velocidad: funde lo que seguiría con el trozo parecido más cercano a donde habría que ir.
    fn stretch(&mut self, out: &mut [Pair]) -> Span {
        let len = out.len();
        let natural = self.from(self.next);
        let best = self.similar(&natural[..len.min(natural.len())]);
        let (natural, chosen) = (self.from(self.next), self.from(best));
        for (i, out) in out.iter_mut().enumerate() {
            let turn = (i as f32 + 0.5) / len as f32 * std::f32::consts::PI;
            let mix = 0.5 - 0.5 * turn.cos();
            let old = natural.get(i).copied().unwrap_or_default();
            let new = chosen.get(i).copied().unwrap_or_default();
            *out = [0, 1].map(|side| old[side] + (new[side] - old[side]) * mix);
        }
        let from = self.time_of(self.ideal);
        let advance = len as f64 * self.speed;
        self.next = best + len as u64;
        self.ideal += advance;
        let lasts = (advance / f64::from(self.rate) * SECOND as f64) as Time;
        Span { from, to: from.saturating_add(lasts), frames: len }
    }

    /// Dónde empieza el trozo que más se parece a `wanted`, a no más de un golpe de donde habría que ir.
    fn similar(&self, wanted: &[Pair]) -> u64 {
        let (center, reach) = (self.ideal as u64, wanted.len() as u64);
        let start = center.saturating_sub(reach).max(self.base);
        let last = (center + reach).min(self.end().saturating_sub(reach)).max(start);
        // Se compara la suma de los dos canales, y el parecido se divide por la fuerza del trozo para que no gane el más alto.
        let sum = |pairs: &[Pair]| pairs.iter().map(|[left, right]| left + right).collect::<Vec<f32>>();
        let (wanted, around) = (sum(wanted), sum(self.from(start)));
        let score = |shift: usize, step: usize| {
            let Some(piece) = around.get(shift..shift + wanted.len()) else { return f32::NEG_INFINITY };
            let pairs = piece.iter().step_by(step).zip(wanted.iter().step_by(step));
            let (dot, power) = pairs.fold((0.0, 1e-9), |(dot, power), (a, b)| (dot + a * b, power + a * a));
            dot / power.sqrt()
        };
        let best_of = |shifts: &mut dyn Iterator<Item = usize>, step: usize| {
            shifts.map(|shift| (score(shift, step), shift)).max_by(|a, b| a.0.total_cmp(&b.0)).map_or(0, |best| best.1)
        };
        // Primero a grandes rasgos y luego afinando alrededor de lo mejor.
        let count = (last - start) as usize + 1;
        let rough = best_of(&mut (0..count).step_by(8), 4);
        let fine = best_of(&mut (rough.saturating_sub(8)..(rough + 9).min(count)), 1);
        start + fine as u64
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const RATE: u32 = 48_000;

    fn tone(hz: f32, frames: usize) -> Vec<Pair> {
        (0..frames).map(|i| [(i as f32 * hz * std::f32::consts::TAU / RATE as f32).sin() * 0.5; 2]).collect()
    }

    /// Cuántas veces por segundo pasa de negativo a positivo.
    fn pitch(sound: &[Pair]) -> f32 {
        let ups = sound.windows(2).filter(|two| two[0][0] < 0.0 && two[1][0] >= 0.0).count();
        ups as f32 * RATE as f32 / sound.len() as f32
    }

    /// Todo lo que suena hasta que se acaba, y los momentos de cada golpe.
    fn play(mixer: &mut Mixer) -> (Vec<Pair>, Vec<Span>) {
        let (mut sound, mut spans) = (Vec::new(), Vec::new());
        loop {
            let mut out = vec![[9.0; 2]; mixer.hop()];
            let span = mixer.run(&mut out);
            assert!(out[span.frames..].iter().all(|pair| *pair == [0.0; 2]));
            if span.frames == 0 {
                return (sound, spans);
            }
            sound.extend(&out[..span.frames]);
            spans.push(span);
        }
    }

    #[test]
    fn a_velocidad_normal_no_se_toca_nada() {
        let (mut mixer, sound) = (Mixer::new(RATE), tone(440.0, 10_001));
        for (i, part) in sound.chunks(1024).enumerate() {
            mixer.push(to_time(i * 1024, RATE), part);
        }
        assert_eq!(mixer.queued(), to_time(10_001, RATE));
        let (out, spans) = play(&mut mixer);
        assert_eq!(out, sound);
        assert!(spans.windows(2).all(|two| (two[0].to - two[1].from).abs() <= 2), "{spans:?}");
        assert_eq!(mixer.queued(), 0);
    }

    #[test]
    fn otra_velocidad_cambia_lo_que_dura_pero_no_el_tono() {
        for speed in [0.25, 0.5, 0.75, 1.25, 1.5, 2.0, 3.0, 4.0] {
            for hz in [110.0, 440.0, 3000.0] {
                let mut mixer = Mixer::new(RATE);
                mixer.set_speed(speed);
                mixer.push(5 * SECOND, &tone(hz, 4 * RATE as usize));
                let (out, spans) = play(&mut mixer);
                let wanted = 4.0 / speed;
                let lasts = out.len() as f32 / RATE as f32;
                // Los últimos golpes van a velocidad normal, porque ya no hay con qué comparar.
                assert!(
                    (lasts - wanted).abs() < 0.01 * (2.0 + speed) * (1.0 / speed - 1.0).abs() + 0.02,
                    "a {speed} dura {lasts} y no {wanted}"
                );
                assert!((pitch(&out) - hz).abs() < hz * 0.01 + 1.0, "a {speed}, {hz} Hz suenan a {}", pitch(&out));
                // Sin chasquidos: ninguna muestra salta más de lo que saltaría el tono.
                let steepest = hz * std::f32::consts::TAU / RATE as f32 * 0.5 * 1.3 + 0.01;
                let jump = out.windows(2).map(|two| (two[1][0] - two[0][0]).abs()).fold(0.0, f32::max);
                assert!(jump < steepest, "a {speed}, {hz} Hz hay un salto de {jump}");
                assert_eq!(spans[0].from, 5 * SECOND);
                assert!(spans.is_sorted_by_key(|span| span.from));
                assert!((spans.last().unwrap().to - 9 * SECOND).abs() < 30_000, "{:?}", spans.last());
            }
        }
    }

    #[test]
    fn los_huecos_se_rellenan_y_los_saltos_no() {
        let mut mixer = Mixer::new(RATE);
        let part = tone(440.0, 4800);
        mixer.push(0, &part);
        // Medio milisegundo de más: es un redondeo.
        mixer.push(100_500, &part);
        assert_eq!(mixer.queued(), 200_000);
        mixer.push(400_500, &part);
        assert_eq!(mixer.queued(), 500_000);
        mixer.push(1000 * SECOND, &part);
        assert_eq!(mixer.queued(), 600_000);
        let (_, spans) = play(&mut mixer);
        assert_eq!(spans.last().unwrap().to, 1000 * SECOND + 100_000);
        assert!(spans.iter().any(|span| (span.from - 300_500).abs() < 10));
    }

    #[test]
    fn si_falta_sonido_el_tiempo_se_para() {
        let mut mixer = Mixer::new(RATE);
        mixer.push(SECOND, &tone(440.0, 500));
        let mut out = vec![[0.0; 2]; mixer.hop()];
        assert_eq!(mixer.run(&mut out).frames, 480);
        let short = mixer.run(&mut out);
        assert_eq!((short.frames, short.to), (20, SECOND + to_time(480, RATE) + to_time(20, RATE)));
        assert_eq!(mixer.run(&mut out), Span { from: short.to, to: short.to, frames: 0 });
        mixer.clear();
        mixer.push(7 * SECOND, &tone(440.0, 500));
        assert_eq!(mixer.run(&mut out).from, 7 * SECOND);
    }
}
