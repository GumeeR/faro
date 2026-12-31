//! Del instante al progreso: esperas, repeticiones, direcciones y extremos (Web Animations 1 §4.8 a §4.10).

use crate::properties::ComputedStyle;
use crate::values::{AnimationDirection, AnimationFillMode};

/// Cuándo empieza una animación, cuánto dura y cómo se repite. Los tiempos van en segundos.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct AnimationTiming {
    /// Lo que tarda en empezar. Si es negativo, empieza ya avanzada.
    pub delay: f64,
    /// Lo que dura cada repetición.
    pub duration: f64,
    /// Cuántas veces se repite. Puede ser infinito y puede tener decimales.
    pub iterations: f64,
    /// Hacia dónde va cada repetición.
    pub direction: AnimationDirection,
    /// Qué vale antes de empezar y después de acabar.
    pub fill: AnimationFillMode,
}

/// Parte de la vida de una animación en la que cae un instante.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AnimationPhase {
    /// Esperando a que pase `animation-delay`.
    Before,
    /// En marcha.
    Active,
    /// Terminada.
    After,
}

/// Cómo va una animación en un instante.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct AnimationMoment {
    /// En qué parte está.
    pub phase: AnimationPhase,
    /// Punto de los fotogramas por el que pasa, de 0 a 1. `None` si en este momento no tiene efecto.
    pub progress: Option<f64>,
    /// Repetición en la que está, contando desde cero. Cuando cambia toca un `animationiteration`.
    pub iteration: f64,
}

impl AnimationTiming {
    /// El de la animación número `i` de un elemento, contando como `animation-name`.
    pub fn of(style: &ComputedStyle, i: usize) -> AnimationTiming {
        AnimationTiming {
            delay: style.animation_delay().cycled(i).0.into(),
            duration: style.animation_duration().cycled(i).0.into(),
            iterations: style.animation_iteration_count().cycled(i).0.into(),
            direction: *style.animation_direction().cycled(i),
            fill: *style.animation_fill_mode().cycled(i),
        }
    }

    /// Lo que está en marcha, sin contar la espera.
    fn active_duration(&self) -> f64 {
        // Cero veces infinito es cero.
        if self.duration <= 0.0 || self.iterations <= 0.0 { 0.0 } else { self.duration * self.iterations }
    }

    /// Instante en el que acaba, desde que se creó. Infinito si no acaba nunca.
    pub fn end(&self) -> f64 {
        (self.delay + self.active_duration()).max(0.0)
    }

    /// Cómo va cuando han pasado `time` segundos desde que se creó, sin contar los que haya estado parada.
    pub fn at(&self, time: f64) -> AnimationMoment {
        let active = self.active_duration();
        let (start, end) = (self.delay.max(0.0).min(self.end()), self.end());
        let phase = if time < start {
            AnimationPhase::Before
        } else if time >= end {
            AnimationPhase::After
        } else {
            AnimationPhase::Active
        };
        let (backwards, forwards) = match self.fill {
            AnimationFillMode::None => (false, false),
            AnimationFillMode::Backwards => (true, false),
            AnimationFillMode::Forwards => (false, true),
            AnimationFillMode::Both => (true, true),
        };
        let (elapsed, visible) = match phase {
            AnimationPhase::Before => (0.0, backwards),
            AnimationPhase::Active => (time - self.delay, true),
            AnimationPhase::After => ((time - self.delay).clamp(0.0, active), forwards),
        };
        // Repeticiones que lleva, con su parte decimal.
        let overall = match phase {
            AnimationPhase::Before => 0.0,
            _ if self.duration <= 0.0 => self.iterations,
            _ => elapsed / self.duration,
        };
        // El final justo de una repetición es su final, y no el principio de la siguiente que ya no llega.
        let at_end = phase != AnimationPhase::Before && elapsed == active && self.iterations > 0.0;
        let fraction = if overall.is_finite() { overall.fract() } else { 0.0 };
        let fraction = if at_end && fraction == 0.0 { 1.0 } else { fraction };
        let iteration = if fraction == 1.0 { overall.floor() - 1.0 } else { overall.floor() };
        let odd = iteration.is_finite() && iteration % 2.0 != 0.0;
        let reversed = match self.direction {
            AnimationDirection::Normal => false,
            AnimationDirection::Reverse => true,
            AnimationDirection::Alternate => odd,
            AnimationDirection::AlternateReverse => !odd,
        };
        let progress = visible.then_some(if reversed { 1.0 - fraction } else { fraction });
        AnimationMoment { phase, progress, iteration }
    }
}
