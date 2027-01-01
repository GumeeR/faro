//! Del instante de una animación a su avance: esperas, repeticiones, direcciones, extremos y ritmo (Web Animations 1 §4.4 a §4.11).
//!
//! `faro-css` tiene otra versión más corta, la justa para `@keyframes`. Con guiones hace falta entera: también se puede ir hacia atrás, empezar a mitad
//! de una repetición, esperar al final y dar un ritmo al conjunto. Todo va en milisegundos, como en JavaScript.

use faro_css::ComputedStyle;
use faro_css::values::{AnimationDirection, AnimationFillMode, Easing};

/// Cuándo pasa cada cosa.
#[derive(Clone, PartialEq, Debug)]
pub(crate) struct Timing {
    pub delay: f64,
    pub end_delay: f64,
    /// Repetición, con decimales, en la que empieza.
    pub iteration_start: f64,
    pub iterations: f64,
    /// Lo que dura cada repetición.
    pub duration: f64,
    pub direction: AnimationDirection,
    pub fill: AnimationFillMode,
    /// El ritmo de cada repetición entera, además del que lleve cada fotograma.
    pub easing: Easing,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(crate) enum Phase {
    /// No está en marcha.
    Idle,
    Before,
    Active,
    After,
}

/// Cómo va en un instante.
#[derive(Clone, Copy, PartialEq, Debug)]
pub(crate) struct Moment {
    pub phase: Phase,
    /// Repetición, contando desde cero. `None` si ahora no hace nada.
    pub iteration: Option<f64>,
    /// Punto de los fotogramas por el que pasa.
    pub progress: Option<f64>,
}

impl Default for Timing {
    fn default() -> Timing {
        Timing {
            delay: 0.0,
            end_delay: 0.0,
            iteration_start: 0.0,
            iterations: 1.0,
            duration: 0.0,
            direction: AnimationDirection::Normal,
            fill: AnimationFillMode::None,
            easing: Easing::LINEAR,
        }
    }
}

/// De los segundos de CSS, que son `f32`, a milisegundos sin el ruido de las últimas cifras.
pub(super) fn milliseconds(seconds: f64) -> f64 {
    (seconds * 1e6).round() / 1e3
}

impl Timing {
    /// El de la animación número `i` de las que nombra un estilo.
    pub fn of(style: &ComputedStyle, i: usize) -> Timing {
        Timing {
            delay: milliseconds(style.animation_delay().cycled(i).0.into()),
            duration: milliseconds(style.animation_duration().cycled(i).0.into()),
            iterations: style.animation_iteration_count().cycled(i).0.into(),
            direction: *style.animation_direction().cycled(i),
            fill: *style.animation_fill_mode().cycled(i),
            ..Timing::default()
        }
    }

    /// Lo que está en marcha, sin contar las esperas.
    pub fn active_duration(&self) -> f64 {
        // Cero veces infinito es cero.
        if self.duration == 0.0 || self.iterations == 0.0 { 0.0 } else { self.duration * self.iterations }
    }

    /// Cuándo acaba.
    pub fn end(&self) -> f64 {
        (self.delay + self.active_duration() + self.end_delay).max(0.0)
    }

    /// Los instantes en los que empieza y acaba de estar en marcha.
    pub(super) fn bounds(&self) -> (f64, f64) {
        let end = self.end();
        (self.delay.min(end).max(0.0), (self.delay + self.active_duration()).min(end).max(0.0))
    }

    /// En qué parte de su vida cae un instante. Los límites son de un lado o de otro según hacia dónde vaya.
    fn phase(&self, time: f64, is_backwards: bool) -> Phase {
        let (start, end) = self.bounds();
        if time < start || (is_backwards && time == start) {
            Phase::Before
        } else if time > end || (!is_backwards && time == end) {
            Phase::After
        } else {
            Phase::Active
        }
    }

    /// Cómo va en un instante. `None` es que no está en marcha.
    pub fn at(&self, time: Option<f64>, is_backwards: bool) -> Moment {
        let idle = Moment { phase: Phase::Idle, iteration: None, progress: None };
        let Some(time) = time else { return idle };
        let phase = self.phase(time, is_backwards);
        let duration = self.active_duration();
        let (fills_before, fills_after) = match self.fill {
            AnimationFillMode::None => (false, false),
            AnimationFillMode::Backwards => (true, false),
            AnimationFillMode::Forwards => (false, true),
            AnimationFillMode::Both => (true, true),
        };
        let active = match phase {
            Phase::Before if fills_before => (time - self.delay).max(0.0),
            Phase::Active => time - self.delay,
            Phase::After if fills_after => (time - self.delay).min(duration).max(0.0),
            _ => return Moment { phase, ..idle },
        };
        let overall = self.iteration_start
            + if self.duration == 0.0 {
                if phase == Phase::Before { 0.0 } else { self.iterations }
            } else {
                active / self.duration
            };
        let mut simple =
            if overall.is_finite() { overall.rem_euclid(1.0) } else { self.iteration_start.rem_euclid(1.0) };
        // El final justo de una repetición es su final, y no el principio de otra que ya no llega.
        if simple == 0.0 && phase != Phase::Before && active == duration && self.iterations != 0.0 {
            simple = 1.0;
        }
        let iteration = if phase == Phase::After && self.iterations.is_infinite() {
            f64::INFINITY
        } else if simple == 1.0 {
            overall.floor() - 1.0
        } else {
            overall.floor()
        };
        let is_odd = iteration.is_finite() && iteration.rem_euclid(2.0) == 1.0;
        let is_reversed = match self.direction {
            AnimationDirection::Normal => false,
            AnimationDirection::Reverse => true,
            AnimationDirection::Alternate => is_odd,
            AnimationDirection::AlternateReverse => !is_odd,
        };
        let directed = if is_reversed { 1.0 - simple } else { simple };
        let is_early = if is_reversed { phase == Phase::After } else { phase == Phase::Before };
        Moment { phase, iteration: Some(iteration), progress: Some(self.easing.evaluate(directed, is_early)) }
    }

    /// Lo que lleva en marcha cuando empieza a verse, que con una espera negativa no es cero, y cuando acaba.
    pub fn visible_interval(&self) -> (f64, f64) {
        let duration = self.active_duration();
        ((-self.delay).min(duration).max(0.0), (self.end() - self.delay).min(duration).max(0.0))
    }
}
