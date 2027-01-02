//! Lo que contesta el motor cuando se recalcula el estilo de un elemento que se mueve: qué empieza, qué deja de estar y cuánto vale cada cosa.

use faro_base::hash::HashMap;
use std::sync::Arc;

use faro_css::values::{AnimationFillMode, AnimationPlayState, Display, Easing};
use faro_css::{AnimatedValues, ComputedStyle};
use faro_style::{Cause, Imposed, Moment, Mover};

use super::score::MOVES;
use super::timing::milliseconds;
use super::{Animation, Animations, Frames, Owner, Place, Timing};

impl Mover for Animations {
    fn settle(&mut self, moment: &Moment<'_>) -> Option<Imposed> {
        let place = (moment.node, moment.pseudo.cloned());
        let is_hidden = *moment.plain.display() == Display::None;
        let is_change = moment.cause == Cause::Change;
        let is_known = !self.tracks.is_empty() && self.tracks.contains_key(&place);
        // El caso de casi todos los elementos.
        if !is_known
            && (!is_change
                || (is_hidden && moment.before.is_none())
                || !(names_animations(moment.base) || transitions_move(moment.plain)))
        {
            return None;
        }
        if is_change {
            if moment.before.is_none() && !self.moved_along.contains(&moment.node) {
                // Acaba de aparecer: lo que hubiera era de antes de desaparecer.
                self.forget_rules(&place);
            }
            self.follow_rules(moment, &place);
        }
        if self.can_share {
            self.note_sharing(moment, &place);
        }
        let mut animations = self.sample(moment, &place);
        if is_change {
            self.follow_transitions(moment, &place, &animations);
        }
        let mut transitions = self.sample_transitions(&place);
        if is_hidden && !transitions.sets("display") {
            self.forget_rules(&place);
            animations = self.sample(moment, &place);
            transitions = AnimatedValues::new();
        }
        transitions.yield_to(&animations);
        (!animations.is_empty() || !transitions.is_empty()).then_some(Imposed { animations, transitions })
    }
}

fn names_animations(style: &ComputedStyle) -> bool {
    style.animation_name().iter().any(|name| name.0.is_some())
}

fn transitions_move(style: &ComputedStyle) -> bool {
    let (durations, delays) = (style.transition_duration(), style.transition_delay());
    durations.iter().any(|d| d.0 > 0.0) || delays.iter().any(|d| d.0 > 0.0)
}

impl Animations {
    /// Pone las animaciones de las reglas como dice `animation-*` (CSS Animations 2 §2.1): las que siguen nombradas continúan por donde iban.
    fn follow_rules(&mut self, moment: &Moment<'_>, place: &Place) {
        let style = moment.base;
        let old = self.tracks.get_mut(place).map(|track| std::mem::take(&mut track.rules)).unwrap_or_default();
        if old.is_empty() && !names_animations(style) {
            return;
        }
        let mut known: HashMap<Arc<str>, Vec<u32>> = HashMap::default();
        for id in old {
            if let Some(Owner::Rule(name)) = self.all.get(&id).map(|animation| &animation.owner) {
                known.entry(name.clone()).or_default().push(id);
            }
        }
        let mut wanted = Vec::new();
        // Del final al principio: si un nombre sale dos veces y antes salía una, la que sigue es la última.
        for (i, name) in style.animation_name().iter().enumerate().rev() {
            let Some(name) = name.0.as_ref().map(|name| &name.0) else { continue };
            let Some(list) = moment.keyframes(name) else { continue };
            wanted.push((i, name, list, known.get_mut(name).and_then(Vec::pop)));
        }
        let mut rules = Vec::with_capacity(wanted.len());
        for (i, name, list, old) in wanted.into_iter().rev() {
            let id = old.unwrap_or_else(|| {
                let mut animation = Animation::new(Owner::Rule(name.clone()));
                animation.place = Some(place.clone());
                // Hacia delante y con reloj siempre se puede empezar.
                let _ = animation.playback.play(self.now, f64::INFINITY, true);
                self.insert(animation)
            });
            let Some(animation) = self.all.get_mut(&id) else { continue };
            if !animation.has_own_timing {
                let timing = Timing::of(style, i);
                if animation.timing != timing {
                    animation.timing = timing;
                    animation.playback.update_finished(self.now, animation.timing.end(), false, false);
                }
            }
            if !animation.has_own_frames {
                let easing = style.animation_timing_function().cycled(i);
                let is_same =
                    animation.frames.as_ref().is_some_and(|own| own.list.is_same(list) && own.easing == *easing);
                if !is_same {
                    animation.frames = Some(Frames { list: list.clone(), easing: easing.clone() });
                    animation.timeline = None;
                }
                animation.composition = *style.animation_composition().cycled(i);
            }
            let declared = *style.animation_play_state().cycled(i);
            if animation.declared != declared {
                animation.declared = declared;
                if !animation.has_own_state {
                    let end = animation.timing.end();
                    let _ = match declared {
                        AnimationPlayState::Paused => animation.playback.pause(self.now, end),
                        AnimationPlayState::Running => animation.playback.play(self.now, end, false),
                    };
                }
            }
            rules.push(id);
        }
        let mut gone: Vec<u32> = known.into_values().flatten().collect();
        gone.sort_unstable();
        for id in gone {
            self.cancel(id, false);
        }
        if !rules.is_empty() {
            self.tracks.entry(place.clone()).or_default().rules = rules;
        }
    }

    /// Mira lo que cambia para quien mueva un elemento sin la página.
    fn note_sharing(&mut self, moment: &Moment<'_>, place: &Place) {
        let Some(track) = self.tracks.get_mut(place) else { return };
        if moment.is_base_new {
            track.is_overruled = None;
            self.is_outdated |= self.carried.get(place).is_some_and(|score| !score.suits(moment.base));
        }
        // Las transiciones mandan más que cualquier regla.
        if track.is_overruled.is_none() && !(track.rules.is_empty() && track.scripts.is_empty()) {
            track.is_overruled = Some(moment.insists_on(&MOVES));
        }
    }

    /// Los valores de las animaciones de un elemento, de la que menos manda a la que más.
    fn sample(&mut self, moment: &Moment<'_>, place: &Place) -> AnimatedValues {
        let mut out = AnimatedValues::new();
        let Some(track) = self.tracks.get(place) else { return out };
        for id in track.rules.iter().chain(&track.scripts) {
            let Some(animation) = self.all.get_mut(id) else { continue };
            let progress = animation.moment(self.now).progress;
            (animation.applied, animation.stirs) = (progress, animation.is_relevant(self.now));
            let Some(frames) = &animation.frames else { continue };
            if moment.is_base_new || animation.timeline.is_none() {
                let new = moment.timeline(&frames.list, &frames.easing);
                // Si sale la misma, quien la esté moviendo no se tiene que enterar.
                if animation.timeline.as_ref().is_none_or(|old| **old != new) {
                    animation.timeline = Some(Arc::new(new));
                }
            }
            let Some(timeline) = animation.timeline.as_ref().filter(|_| !animation.is_replaced) else { continue };
            if let Some(progress) = progress {
                timeline.sample(progress, moment.base, animation.composition, &mut out);
            }
            if animation.stirs {
                out.stir(timeline.stirring());
            }
        }
        out
    }

    /// Empieza las transiciones que hagan falta, da la vuelta a las que vuelven atrás y quita las que sobran. No empiezan las de lo que ya está
    /// moviendo una animación.
    fn follow_transitions(&mut self, moment: &Moment<'_>, place: &Place, animations: &AnimatedValues) {
        let is_moving = self.tracks.get(place).is_some_and(|track| !track.moving.is_empty());
        if !is_moving && !transitions_move(moment.plain) {
            return;
        }
        let starting;
        let before = match moment.before {
            Some(before) => before,
            None => {
                let Some(style) = moment.starting_style() else { return };
                starting = style;
                &starting
            }
        };
        self.set_clocks(place);
        let now = self.now / 1000.0;
        let track = self.tracks.entry(place.clone()).or_default();
        let gone = track.transitions.update(moment.stylist(), before, moment.plain, now);
        let mut known = std::mem::take(&mut track.moving);
        let gone: Vec<u32> = gone.iter().filter_map(|transition| known.remove(transition.name())).collect();
        let (mut fresh, mut blocked) = (Vec::<(Arc<str>, Animation)>::new(), Vec::new());
        for transition in track.transitions.iter() {
            let name = transition.name();
            if let Some((name, id)) = known.remove_entry(name) {
                track.moving.insert(name, id);
            } else if animations.sets(name) {
                blocked.push(name.to_owned());
            } else {
                let mut animation = Animation::new(Owner::Transition(name.into()));
                animation.place = Some(place.clone());
                animation.timing = Timing {
                    delay: milliseconds(transition.start() - transition.requested()),
                    duration: milliseconds(transition.duration()),
                    fill: AnimationFillMode::Backwards,
                    easing: transition.easing().clone(),
                    ..Timing::default()
                };
                let _ = animation.playback.play(self.now, f64::INFINITY, true);
                fresh.push((name.into(), animation));
            }
        }
        blocked.iter().for_each(|name| track.transitions.remove(name));
        fresh.sort_by(|a, b| a.0.cmp(&b.0));
        let batch = self.last_id + 1;
        for (name, mut animation) in fresh {
            animation.batch = batch;
            let id = self.insert(animation);
            if let Some(track) = self.tracks.get_mut(place) {
                track.moving.insert(name, id);
            }
        }
        for id in gone {
            self.cancel(id, false);
        }
    }

    /// Pone cada transición en el instante por el que va su animación, que un guion puede haber parado o adelantado.
    fn set_clocks(&mut self, place: &Place) {
        let Some(track) = self.tracks.get_mut(place) else { return };
        for (name, id) in &track.moving {
            if let (Some(animation), Some(transition)) = (self.all.get(id), track.transitions.get_mut(name)) {
                let elapsed = animation.playback.time(self.now).unwrap_or(0.0);
                transition.set_elapsed(self.now / 1000.0, elapsed / 1000.0);
            }
        }
    }

    fn sample_transitions(&mut self, place: &Place) -> AnimatedValues {
        let mut out = AnimatedValues::new();
        self.set_clocks(place);
        let Some(track) = self.tracks.get(place) else { return out };
        track.transitions.sample(self.now / 1000.0, &mut out);
        for transition in track.transitions.iter() {
            let id = track.moving.get(transition.name());
            let Some(animation) = id.and_then(|id| self.all.get_mut(id)) else { continue };
            (animation.applied, animation.stirs) =
                (animation.moment(self.now).progress, animation.is_relevant(self.now));
            if animation.stirs {
                out.stir(transition.stirring());
            }
        }
        out
    }
}

impl Frames {
    /// Los de un guion, que si no dicen nada van siempre a la misma velocidad.
    pub fn of_script(list: faro_css::Keyframes) -> Frames {
        Frames { list, easing: Easing::LINEAR }
    }
}
