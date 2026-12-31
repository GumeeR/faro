//! `animation` y `transition`.

use super::background::{join_words, split_columns};
use super::{Expansion, LonghandId, Parts};
use crate::context::ParseContext;
use crate::syntax::{Parser, Token};
use crate::values::numeric::Time;
use crate::values::{
    AnimationDirection, AnimationDuration, AnimationFillMode, AnimationName, AnimationPlayState, Layers, NamedEasing,
    NonNegative, Parse, SpecifiedEasing, SpecifiedIterationCount, TransitionBehavior, TransitionProperties,
    TransitionProperty,
};

/// Ejecuta `item` con cada capa y comprueba que ninguna queda vacía ni a medias.
fn layers(p: &mut Parser<'_>, mut component: impl FnMut(&mut Parser<'_>, usize) -> Option<()>) -> Option<usize> {
    let mut count = 0;
    loop {
        let mut empty = true;
        while !p.is_done() && !matches!(p.peek(), Some(Token::Comma)) {
            component(p, count)?;
            empty = false;
        }
        if empty {
            return None;
        }
        count += 1;
        if !p.comma() {
            return Some(count);
        }
    }
}

/// Guarda un componente de una capa si el sitio está libre y lo que viene encaja.
fn fill<T: Clone>(slots: &mut Vec<Option<T>>, layer: usize, read: impl FnOnce() -> Option<T>) -> Option<()> {
    if slots.len() <= layer {
        slots.resize(layer + 1, None);
    }
    if slots[layer].is_some() {
        return None;
    }
    slots[layer] = Some(read()?);
    Some(())
}

/// Completa una columna con el valor por defecto.
fn column<T: Clone>(mut slots: Vec<Option<T>>, count: usize, default: T) -> Layers<T> {
    slots.resize(count, None);
    Layers::from(slots.into_iter().map(|slot| slot.unwrap_or_else(|| default.clone())).collect::<Vec<T>>())
}

pub(super) fn parse_animation(
    p: &mut Parser<'_>,
    cx: &ParseContext,
    out: &mut Expansion,
    ids: &[LonghandId],
) -> Option<()> {
    let (mut durations, mut easings, mut delays, mut counts) = (Vec::new(), Vec::new(), Vec::new(), Vec::new());
    let (mut directions, mut fills, mut states, mut names) = (Vec::new(), Vec::new(), Vec::new(), Vec::new());
    // Cada palabra va a la primera propiedad que la entienda y no la tenga ya; el nombre es lo último que se prueba.
    let count = layers(p, |p, i| {
        fill(&mut durations, i, || p.attempt(|p| AnimationDuration::parse(p, cx)))
            .or_else(|| fill(&mut easings, i, || p.attempt(|p| SpecifiedEasing::parse(p, cx))))
            .or_else(|| fill(&mut delays, i, || p.attempt(|p| Time::parse(p, cx))))
            .or_else(|| fill(&mut counts, i, || p.attempt(|p| SpecifiedIterationCount::parse(p, cx))))
            .or_else(|| fill(&mut directions, i, || p.attempt(|p| AnimationDirection::parse(p, cx))))
            .or_else(|| fill(&mut fills, i, || p.attempt(|p| AnimationFillMode::parse(p, cx))))
            .or_else(|| fill(&mut states, i, || p.attempt(|p| AnimationPlayState::parse(p, cx))))
            .or_else(|| fill(&mut names, i, || p.attempt(|p| AnimationName::parse(p, cx))))
    })?;
    out.set(ids[0], column(durations, count, AnimationDuration(None)));
    out.set(ids[1], column(easings, count, SpecifiedEasing::EASE));
    out.set(ids[2], column(delays, count, Time::seconds(0.0)));
    out.set(ids[3], column(counts, count, SpecifiedIterationCount::once()));
    out.set(ids[4], column(directions, count, AnimationDirection::Normal));
    out.set(ids[5], column(fills, count, AnimationFillMode::None));
    out.set(ids[6], column(states, count, AnimationPlayState::Running));
    out.set(ids[7], column(names, count, AnimationName(None)));
    Some(())
}

const ANIMATION_DEFAULTS: [&str; 8] = ["auto", "ease", "0s", "1", "normal", "none", "running", "none"];

/// Declarada se escribe entera; calculada, sin lo que es como siempre.
pub(super) fn write_animation(parts: &Parts) -> Option<String> {
    let columns = split_columns(parts, &ANIMATION_DEFAULTS, Some(7));
    if !parts.computed {
        return Some(columns.iter().map(|layer| join_words(layer)).collect::<Vec<_>>().join(", "));
    }
    let write = |layer: &Vec<&str>| {
        // Un nombre que es también otra palabra se leería como ella si no estuviera la suya.
        let shadowed = shadowed_by_name(layer[7]);
        let mut present: Vec<&str> = Vec::new();
        for (i, text) in layer.iter().enumerate() {
            let needed = if i == 0 { *text != "0s" } else { *text != ANIMATION_DEFAULTS[i] || shadowed == Some(i) };
            if needed && i == 2 && layer[0] == "0s" {
                // Y una espera sin duración delante, como duración.
                present.push(layer[0]);
            }
            present.extend(needed.then_some(*text));
        }
        if present.is_empty() { "none".to_owned() } else { present.join(" ") }
    };
    Some(columns.iter().map(write).collect::<Vec<_>>().join(", "))
}

/// Qué parte se llevaría el nombre de una animación si no apareciera la suya. Sin comillas, `none` no es un nombre.
fn shadowed_by_name(name: &str) -> Option<usize> {
    if name == "none" {
        return None;
    }
    let name = name.trim_matches('"');
    let is_step = ["step-start", "step-end"].iter().any(|word| name.eq_ignore_ascii_case(word));
    if is_step || NamedEasing::from_keyword(name).is_some() {
        Some(1)
    } else if AnimationDirection::from_keyword(name).is_some() {
        Some(4)
    } else if AnimationFillMode::from_keyword(name).is_some() {
        Some(5)
    } else if AnimationPlayState::from_keyword(name).is_some() {
        Some(6)
    } else {
        None
    }
}

pub(super) fn parse_transition(
    p: &mut Parser<'_>,
    cx: &ParseContext,
    out: &mut Expansion,
    ids: &[LonghandId],
) -> Option<()> {
    let (mut durations, mut easings, mut delays) = (Vec::new(), Vec::new(), Vec::new());
    let (mut behaviors, mut properties) = (Vec::new(), Vec::new());
    let count = layers(p, |p, i| {
        fill(&mut durations, i, || p.attempt(|p| NonNegative::<Time>::parse(p, cx)))
            .or_else(|| fill(&mut easings, i, || p.attempt(|p| SpecifiedEasing::parse(p, cx))))
            .or_else(|| fill(&mut delays, i, || p.attempt(|p| Time::parse(p, cx))))
            .or_else(|| fill(&mut behaviors, i, || p.attempt(|p| TransitionBehavior::parse(p, cx))))
            .or_else(|| fill(&mut properties, i, || p.attempt(|p| TransitionProperty::parse(p, cx))))
    })?;
    let properties = column(properties, count, TransitionProperty::all());
    if count > 1 && properties.iter().any(TransitionProperty::is_none) {
        return None;
    }
    out.set(ids[0], column(behaviors, count, TransitionBehavior::Normal));
    out.set(ids[1], column(durations, count, NonNegative(Time::seconds(0.0))));
    out.set(ids[2], column(easings, count, SpecifiedEasing::EASE));
    out.set(ids[3], column(delays, count, Time::seconds(0.0)));
    out.set(ids[4], TransitionProperties(properties));
    Some(())
}

const TRANSITION_DEFAULTS: [&str; 5] = ["normal", "0s", "ease", "0s", "all"];

pub(super) fn write_transition(parts: &Parts) -> Option<String> {
    let columns = split_columns(parts, &TRANSITION_DEFAULTS, Some(4));
    let write = |layer: &Vec<&str>| {
        let [behavior, duration, easing, delay, property] = layer[..] else { return String::new() };
        let is_zero = |time: &str| matches!(time, "0s" | "0ms");
        // Una espera negativa no se puede confundir con una duración, y entonces la duración sobra.
        let ambiguous = !delay.is_empty() && !is_zero(delay) && (parts.computed || !delay.starts_with('-'));
        let needed = [
            (property, property != "all"),
            (duration, !is_zero(duration) || ambiguous),
            (easing, easing != "ease"),
            (delay, !is_zero(delay)),
            (behavior, behavior != "normal"),
        ];
        let present = needed.iter().filter(|(text, needed)| *needed && !text.is_empty()).map(|(text, _)| *text);
        Some(present.collect::<Vec<_>>().join(" ")).filter(|text| !text.is_empty()).unwrap_or_else(|| "all".to_owned())
    };
    Some(columns.iter().map(write).collect::<Vec<_>>().join(", "))
}
