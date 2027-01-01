//! Los fotogramas de una animación, puestos en fila por propiedad.

use std::sync::Arc;

use super::{Animated, AnimatedValue, AnimatedValues, Stirring};
use crate::cascade::{Keyframe, Keyframes, StyleRequest, Stylist};
use crate::context::ParseContext;
use crate::declarations::DeclarationBlock;
use crate::properties::{ComputedStyle, LonghandId};
use crate::selectors::Element;
use crate::values::{AnimationComposition, Easing};

/// Una parada en el recorrido de una propiedad.
#[derive(Debug, Clone, PartialEq)]
struct Stop {
    offset: f32,
    /// Ritmo desde aquí hasta la siguiente.
    easing: Easing,
    /// `None` es el valor que el elemento tendría sin la animación.
    value: Option<AnimatedValue>,
    /// Lo que valdría con la letra el doble de grande, si no es lo mismo.
    larger: Option<AnimatedValue>,
    /// Cómo se junta con lo que ya hubiera, si el fotograma lo dice.
    composition: Option<AnimationComposition>,
}

/// Una animación de fotogramas calculada para un elemento: qué paradas hace cada propiedad.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Timeline {
    tracks: Vec<(Animated, Vec<Stop>)>,
    /// Cuánto medía la letra del elemento al calcularla.
    font_size: f32,
}

impl Stylist {
    /// Calcula una animación de fotogramas para un elemento. `base` es su estilo sin animaciones, y `easing`, el ritmo de los
    /// fotogramas que no dicen el suyo: el de `animation-timing-function` que corresponda.
    pub fn timeline<E: Element>(
        &self,
        request: &StyleRequest<'_, E>,
        base: &ComputedStyle,
        keyframes: &Keyframes,
        easing: &Easing,
    ) -> Timeline {
        let own = base.natural().font_size().px;
        // Con la letra a cero todo lo que va en `em` es cero, y de ahí no se sabría cuánto crece.
        let font_size = if own > 0.0 { own } else { 16.0 };
        let mut timeline = Timeline { tracks: Vec::new(), font_size };
        let letters = |size: f32| {
            let block = DeclarationBlock::parse(&format!("font-size: {size}px"), &ParseContext::default());
            base.with(&block)
        };
        let (own_letters, larger_letters) = (letters(font_size), letters(font_size * 2.0));
        for frame in &keyframes.0 {
            let (touched, style) = self.keyframe_style(request, base, frame);
            // Los `em` de lo demás no son los de la letra de este fotograma, sino los de la que tenga el elemento cuando le toque.
            let mut others = (*frame.declarations).clone();
            others.remove_property("font-size");
            let others = Keyframe { offset: frame.offset, declarations: Arc::new(others) };
            let is_resized = own != font_size || touched.contains(LonghandId::FontSize);
            let steady = is_resized.then(|| self.keyframe_style(request, &own_letters, &others).1);
            let (_, larger) = self.keyframe_style(request, &larger_letters, &others);
            let own = touched.contains(LonghandId::AnimationTimingFunction);
            let easing = if own { style.animation_timing_function().cycled(0) } else { easing };
            let composition =
                touched.contains(LonghandId::AnimationComposition).then(|| *style.animation_composition().cycled(0));
            let longhands = touched.iter().filter_map(Animated::longhand);
            let variable = |name: &Arc<str>| Animated::Variable(name.clone(), self.registered_property(name).cloned());
            for property in longhands.chain(frame.declarations.variables().map(variable)) {
                let is_size = matches!(property, Animated::Longhand(LonghandId::FontSize));
                let at = if is_size { &style } else { steady.as_ref().unwrap_or(&style) };
                if let Some(value) = property.value_in(at) {
                    let (offset, easing) = (frame.offset, easing.clone());
                    let larger = property.value_in(&larger).filter(|larger| !is_size && *larger != value);
                    timeline.stop(property, Stop { offset, easing, value: Some(value), larger, composition });
                }
            }
        }
        timeline.close(easing);
        timeline
    }
}

impl Timeline {
    /// Apunta una parada. Si ya había una en ese momento, vale esta.
    fn stop(&mut self, property: Animated, new: Stop) {
        let track = match self.tracks.iter().position(|(own, _)| *own == property) {
            Some(i) => &mut self.tracks[i].1,
            None => {
                self.tracks.push((property, Vec::new()));
                &mut self.tracks.last_mut().expect("se acaba de añadir").1
            }
        };
        match track.iter_mut().find(|stop| stop.offset == new.offset) {
            Some(old) => *old = new,
            None => track.push(new),
        }
    }

    /// Añade el principio y el final si los fotogramas no los dicen, y ordena.
    fn close(&mut self, easing: &Easing) {
        for (_, track) in &mut self.tracks {
            for offset in [0.0, 1.0] {
                if !track.iter().any(|stop| stop.offset == offset) {
                    track.push(Stop { offset, easing: easing.clone(), value: None, larger: None, composition: None });
                }
            }
            track.sort_by(|a, b| a.offset.total_cmp(&b.offset));
        }
    }

    /// Verdadero si no cambia nada.
    pub fn is_empty(&self) -> bool {
        self.tracks.is_empty()
    }

    /// Los nombres de lo que cambia: largas físicas y variables.
    pub fn names(&self) -> impl Iterator<Item = &str> {
        self.tracks.iter().map(|(property, _)| property.name())
    }

    /// Lo que le hace al elemento mientras está en marcha o a punto de empezar.
    pub fn stirring(&self) -> Stirring {
        self.tracks.iter().fold(Stirring::NONE, |all, (property, _)| all.and(property.stirring()))
    }

    /// Verdadero si algo de lo que pone se mide en letras del elemento.
    pub fn depends_on_letters(&self) -> bool {
        self.tracks.iter().flat_map(|(_, track)| track).any(|stop| stop.larger.is_some())
    }

    /// Por dónde pasa: el progreso de cada parada, sin repetir.
    pub fn stops(&self) -> Vec<f32> {
        let mut out: Vec<f32> = self.tracks.iter().flat_map(|(_, track)| track).map(|stop| stop.offset).collect();
        out.sort_by(f32::total_cmp);
        out.dedup();
        out
    }

    /// Añade a `out` los valores en un progreso, que da [`AnimationTiming`](super::AnimationTiming). `base` es el estilo del elemento sin
    /// animaciones, y lo que ya haya en `out`, lo que le han puesto las que están por debajo de esta. `composition` es el modo de los
    /// fotogramas que no dicen el suyo, el que pide `animation-composition`: lo que no se puede sumar se sustituye.
    pub fn sample(
        &self,
        progress: f64,
        base: &ComputedStyle,
        composition: AnimationComposition,
        out: &mut AnimatedValues,
    ) {
        for (property, track) in &self.tracks {
            let Some((from, to, t)) = segment(track, progress) else { continue };
            let under = property.value_among(out).or_else(|| property.value_in(base));
            let value = |stop: &Stop, value: Option<&AnimatedValue>, under: &Option<AnimatedValue>| match (value, under)
            {
                (None, under) => under.clone(),
                (Some(value), Some(under)) => {
                    Some(property.compose(under, value, stop.composition.unwrap_or(composition)))
                }
                (Some(value), None) => Some(value.clone()),
            };
            let normal = |stop: &Stop| value(stop, stop.value.as_ref(), &under);
            let larger_under = property.larger_among(out);
            let depends = larger_under.is_some() || from.larger.is_some() || to.larger.is_some();
            let larger_under = larger_under.or_else(|| under.clone());
            let larger = |stop: &Stop| value(stop, stop.larger.as_ref().or(stop.value.as_ref()), &larger_under);
            let (Some(a), Some(b)) = (normal(from), normal(to)) else { continue };
            property.store(property.between(&a, &b, t), out);
            if depends && let (Some(a), Some(b)) = (larger(from), larger(to)) {
                property.store_larger(property.between(&a, &b, t), self.font_size, out);
            }
        }
    }
}

/// Las dos paradas entre las que está un progreso, y lo avanzado entre ellas con el ritmo de la primera.
fn segment(track: &[Stop], progress: f64) -> Option<(&Stop, &Stop, f64)> {
    let last = track.len().checked_sub(2)?;
    let next = track.iter().position(|stop| f64::from(stop.offset) > progress).unwrap_or(track.len());
    let i = next.saturating_sub(1).min(last);
    let (from, to) = (&track[i], &track[i + 1]);
    let (start, end) = (f64::from(from.offset), f64::from(to.offset));
    Some((from, to, from.easing.evaluate((progress - start) / (end - start), false)))
}
