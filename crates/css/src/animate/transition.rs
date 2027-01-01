//! Transiciones: cuándo empieza una, desde dónde y qué pasa si el estilo cambia a mitad de camino (CSS Transitions 1 §3).

use super::{Animated, AnimatedValue, AnimatedValues, Stirring};
use crate::cascade::Stylist;
use crate::properties::{ComputedStyle, LonghandId, PropertyName};
use crate::values::{Blend, Easing, TransitionBehavior};

/// Una transición en marcha. Los tiempos van en segundos, en el reloj de quien las actualiza.
#[derive(Debug, Clone, PartialEq)]
pub struct Transition {
    property: Animated,
    from: AnimatedValue,
    to: AnimatedValue,
    requested: f64,
    start: f64,
    duration: f64,
    easing: Easing,
    /// Valor al que se vuelve si se da marcha atrás. Es `from` salvo si esta ya es una vuelta.
    reversing_start: AnimatedValue,
    /// Parte del camino que recorre: menos de uno en una vuelta que empieza antes de haber llegado.
    shortening: f64,
}

impl Transition {
    /// Nombre de la propiedad, que es siempre una física o una variable.
    pub fn name(&self) -> &str {
        self.property.name()
    }

    /// Lo que le hace al elemento mientras está en marcha o a punto de empezar.
    pub fn stirring(&self) -> Stirring {
        self.property.stirring()
    }

    /// Instante en que cambió el estilo.
    pub fn requested(&self) -> f64 {
        self.requested
    }

    /// Instante en que empieza a moverse, ya pasada la espera. Con una espera negativa es anterior a [`requested`](Self::requested).
    pub fn start(&self) -> f64 {
        self.start
    }

    /// Lo que tarda en llegar desde que empieza a moverse.
    pub fn duration(&self) -> f64 {
        self.duration
    }

    /// Verdadero si en ese instante ya ha llegado.
    pub fn is_finished(&self, now: f64) -> bool {
        now >= self.start + self.duration
    }

    /// Lo avanzado en un instante, con su ritmo aplicado.
    fn progress(&self, now: f64) -> f64 {
        self.progress_after(now - self.start)
    }

    /// Lo mismo con lo que hace que empezó a moverse.
    fn progress_after(&self, elapsed: f64) -> f64 {
        let progress = if self.duration > 0.0 { (elapsed / self.duration).clamp(0.0, 1.0) } else { 1.0 };
        self.easing.evaluate(progress, elapsed < 0.0)
    }

    /// La mueve en el tiempo para que en `now` hayan pasado `elapsed` segundos desde que cambió el estilo. Es lo que hace falta si
    /// alguien la para, la adelanta o la retrasa.
    pub fn set_elapsed(&mut self, now: f64, elapsed: f64) {
        let delay = self.start - self.requested;
        self.requested = now - elapsed;
        self.start = self.requested + delay;
    }

    /// Añade a `out` lo que vale en `now` si han pasado `elapsed` segundos desde que cambió el estilo. Es lo mismo que moverla y preguntar después.
    pub fn sample_at(&self, now: f64, elapsed: f64, out: &mut AnimatedValues) {
        let delay = self.start - self.requested;
        let elapsed = now - (now - elapsed + delay);
        self.property.store(self.property.between(&self.from, &self.to, self.progress_after(elapsed)), out);
    }

    /// Su ritmo.
    pub fn easing(&self) -> &Easing {
        &self.easing
    }

    /// De dónde sale y adónde va, como texto.
    pub fn ends(&self) -> [String; 2] {
        [&self.from, &self.to].map(AnimatedValue::text)
    }

    fn value_at(&self, now: f64) -> AnimatedValue {
        self.property.between(&self.from, &self.to, self.progress(now))
    }
}

/// Lo que `transition-*` dice para una propiedad.
struct Instructions<'a> {
    property: Animated,
    duration: f64,
    delay: f64,
    easing: &'a Easing,
    discrete: bool,
}

impl Instructions<'_> {
    fn moves(&self) -> bool {
        self.duration + self.delay > 0.0
    }

    /// Verdadero si se puede ir de un valor a otro: hay término medio, o se aceptan cambios de golpe.
    fn connects(&self, from: &AnimatedValue, to: &AnimatedValue) -> bool {
        self.discrete || self.property.blend(from, to, Blend::Between(0.5)).is_some()
    }

    fn begin(&self, from: AnimatedValue, to: AnimatedValue, now: f64) -> Transition {
        Transition {
            property: self.property.clone(),
            reversing_start: from.clone(),
            from,
            to,
            requested: now,
            start: now + self.delay,
            duration: self.duration,
            easing: self.easing.clone(),
            shortening: 1.0,
        }
    }

    /// Vuelta al punto de partida de una transición que no ha llegado. Tarda en proporción a lo que ya había avanzado, para que apartar
    /// el ratón nada más ponerlo no deje el botón encendiéndose y apagándose el tiempo entero.
    fn reverse(&self, old: &Transition, from: AnimatedValue, to: AnimatedValue, now: f64) -> Transition {
        let shortening = (old.progress(now) * old.shortening + (1.0 - old.shortening)).abs().clamp(0.0, 1.0);
        Transition {
            reversing_start: old.to.clone(),
            start: now + if self.delay < 0.0 { self.delay * shortening } else { self.delay },
            duration: self.duration * shortening,
            shortening,
            ..self.begin(from, to, now)
        }
    }
}

/// Las transiciones en marcha de un elemento.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Transitions(Vec<Transition>);

impl Transitions {
    /// Las pone al día cuando el elemento pasa de un estilo a otro: empieza las que hagan falta, cambia de rumbo las que ya no van
    /// adonde deben y quita las que sobran. Devuelve las que se han interrumpido, para sus `transitioncancel`; las nuevas se reconocen
    /// porque su [`requested`](Transition::requested) es `now`.
    ///
    /// Los dos estilos se calculan **sin transiciones**, y con las animaciones en su instante. Lo mismo el del padre del que heredan: si
    /// no, un hijo que hereda un color que está cambiando empezaría una transición nueva en cada fotograma.
    pub fn update(
        &mut self,
        stylist: &Stylist,
        before: &ComputedStyle,
        after: &ComputedStyle,
        now: f64,
    ) -> Vec<Transition> {
        // El caso de casi todos los elementos.
        let still = after
            .transition_duration()
            .iter()
            .zip(after.transition_delay().iter())
            .all(|(a, b)| a.0 + b.0.max(0.0) <= 0.0);
        if self.0.is_empty() && still {
            return Vec::new();
        }
        self.0.retain(|transition| !transition.is_finished(now));
        let instructions = instructions(stylist, after);
        let (kept, mut interrupted): (Vec<_>, Vec<_>) = std::mem::take(&mut self.0)
            .into_iter()
            .partition(|transition| instructions.iter().any(|own| own.property == transition.property));
        self.0 = kept;
        for own in &instructions {
            let running = self.0.iter().position(|transition| transition.property == own.property);
            // Con `transition: all` son cientos y no cambia casi ninguna.
            if running.is_none() && own.property.is_same(before, after) {
                continue;
            }
            let (Some(from), Some(to)) = (own.property.value_in(before), own.property.value_in(after)) else {
                continue;
            };
            let new = match running {
                None => (own.moves() && own.connects(&from, &to)).then(|| own.begin(from, to, now)),
                Some(i) if self.0[i].to == to => continue,
                Some(i) => {
                    let old = self.0.swap_remove(i);
                    let current = old.value_at(now);
                    let new = (current != to && own.moves() && own.connects(&current, &to)).then(|| {
                        if old.reversing_start == to {
                            own.reverse(&old, current, to, now)
                        } else {
                            own.begin(current, to, now)
                        }
                    });
                    interrupted.push(old);
                    new
                }
            };
            self.0.extend(new);
        }
        interrupted
    }

    /// Añade a `out` lo que valen en un instante.
    pub fn sample(&self, now: f64, out: &mut AnimatedValues) {
        for transition in &self.0 {
            transition.property.store(transition.value_at(now), out);
        }
    }

    /// Quita las que han llegado y las devuelve, para sus `transitionend`.
    pub fn take_finished(&mut self, now: f64) -> Vec<Transition> {
        let (finished, running) =
            std::mem::take(&mut self.0).into_iter().partition(|transition| transition.is_finished(now));
        self.0 = running;
        finished
    }

    /// Quita una, si está.
    pub fn remove(&mut self, name: &str) {
        self.0.retain(|transition| transition.name() != name);
    }

    /// La de una propiedad, para moverla en el tiempo.
    pub fn get_mut(&mut self, name: &str) -> Option<&mut Transition> {
        self.0.iter_mut().find(|transition| transition.name() == name)
    }

    /// Las que hay.
    pub fn iter(&self) -> impl Iterator<Item = &Transition> {
        self.0.iter()
    }

    /// Verdadero si no hay ninguna.
    pub fn is_empty(&self) -> bool {
        self.0.is_empty()
    }
}

/// Lo que dice el estilo nuevo para cada propiedad que nombra. Si nombra dos veces la misma, vale la última.
fn instructions<'a>(stylist: &Stylist, after: &'a ComputedStyle) -> Vec<Instructions<'a>> {
    let mut out: Vec<Instructions<'a>> = Vec::new();
    for (i, name) in after.transition_property().iter().enumerate() {
        let properties = named(name.name(), stylist, after);
        out.retain(|old| !properties.contains(&old.property));
        out.extend(properties.into_iter().map(|property| Instructions {
            property,
            duration: f64::from(after.transition_duration().cycled(i).0).max(0.0),
            delay: after.transition_delay().cycled(i).0.into(),
            easing: after.transition_timing_function().cycled(i),
            discrete: *after.transition_behavior().cycled(i) == TransitionBehavior::AllowDiscrete,
        }));
    }
    out
}

/// Las propiedades a las que se refiere un nombre de `transition-property`. `all` no incluye las variables.
fn named(name: &str, stylist: &Stylist, style: &ComputedStyle) -> Vec<Animated> {
    if name.starts_with("--") {
        return vec![Animated::Variable(name.into(), stylist.registered_property(name).cloned())];
    }
    let ids: &[LonghandId] = match PropertyName::from_name(name) {
        Some(PropertyName::All) => &LonghandId::ALL[..LonghandId::PHYSICAL_COUNT],
        Some(PropertyName::Longhand(id)) => &[id],
        Some(PropertyName::Shorthand(id)) => id.longhands(),
        None => &[],
    };
    ids.iter().filter_map(|id| Animated::longhand(id.to_physical(style.axes()))).collect()
}
