//! Tamaño de las pistas de un eje (CSS Grid 2 §12).
//!
//! Es un cálculo puro: recibe lo que pide cada elemento y devuelve lo que mide cada pista. Medir los elementos es cosa de quien llama.

use faro_base::Lu;
use faro_css::values::{TrackBreadth, TrackSize};

use crate::sizing;

/// Tamaño mínimo de una pista.
#[derive(Clone, Copy, PartialEq, Debug)]
pub(super) enum MinSize {
    Fixed(Lu),
    MinContent,
    MaxContent,
    Auto,
}

/// Tamaño máximo de una pista.
#[derive(Clone, Copy, PartialEq, Debug)]
pub(super) enum MaxSize {
    Fixed(Lu),
    MinContent,
    MaxContent,
    Auto,
    FitContent(Lu),
    Flex(f32),
}

/// Una pista mientras se calcula.
#[derive(Clone, Copy, PartialEq, Debug)]
pub(super) struct Track {
    pub min: MinSize,
    pub max: MaxSize,
    /// Tamaño que ya tiene garantizado y, al final, el definitivo.
    pub base: Lu,
    /// Hasta dónde puede crecer. [`Lu::MAX`] es sin límite.
    limit: Lu,
    /// Lo que mide como poco si depende del contenido: lo que rodea a las rejillas de dentro que la usan, estén vacías o no.
    pub floor: Lu,
    /// Su límite acaba de dejar de ser infinito: en el paso siguiente todavía puede crecer sin tope.
    grows_freely: bool,
}

/// Sitio que hay para todas las pistas.
#[derive(Clone, Copy, PartialEq, Debug)]
pub(super) enum Available {
    Definite(Lu),
    /// Se quiere el menor tamaño en el que cabe el contenido.
    MinContent,
    /// Se quiere el tamaño en el que el contenido no se apretuja. También vale para una altura que nadie ha fijado.
    MaxContent,
}

/// Lo que pide un elemento a las pistas que ocupa. Las medidas son de su caja de margen.
#[derive(Clone, Copy, PartialEq, Debug, Default)]
pub(super) struct Demand {
    /// Pistas que ocupa, con el final sin entrar.
    pub tracks: (usize, usize),
    /// Lo menos que puede medir: su `min-width`, casi siempre.
    pub minimum: Lu,
    pub min_content: Lu,
    pub max_content: Lu,
}

impl Track {
    /// Una pista a partir de su declaración. `base` es la medida a la que se refieren los porcentajes; sin ella valen `auto`.
    pub fn new(size: &TrackSize, base: Option<Lu>) -> Track {
        let length = |value: &faro_css::values::LengthOrPercentage| {
            (base.is_some() || !value.has_percentage()).then(|| sizing::length(value, base).non_negative())
        };
        let (min, max) = size.min_max();
        let min = match &min {
            TrackBreadth::Length(l) => length(l).map_or(MinSize::Auto, MinSize::Fixed),
            TrackBreadth::MinContent => MinSize::MinContent,
            TrackBreadth::MaxContent => MinSize::MaxContent,
            TrackBreadth::Auto | TrackBreadth::Flex(_) => MinSize::Auto,
        };
        let max = match (size, &max) {
            (TrackSize::FitContent(l), _) => length(l).map_or(MaxSize::MaxContent, MaxSize::FitContent),
            (_, TrackBreadth::Length(l)) => length(l).map_or(MaxSize::Auto, MaxSize::Fixed),
            (_, TrackBreadth::MinContent) => MaxSize::MinContent,
            (_, TrackBreadth::MaxContent) => MaxSize::MaxContent,
            (_, TrackBreadth::Auto) => MaxSize::Auto,
            (_, TrackBreadth::Flex(fr)) => MaxSize::Flex(*fr),
        };
        Track { min, max, base: Lu::ZERO, limit: Lu::MAX, floor: Lu::ZERO, grows_freely: false }
    }

    /// Una pista que no mide nada, como las vacías de `auto-fit`.
    pub const COLLAPSED: Track = Track {
        min: MinSize::Fixed(Lu::ZERO),
        max: MaxSize::Fixed(Lu::ZERO),
        base: Lu::ZERO,
        limit: Lu::ZERO,
        floor: Lu::ZERO,
        grows_freely: false,
    };

    /// Lo que mide, si es un tamaño fijo.
    pub fn known(&self) -> Option<Lu> {
        match (self.min, self.max) {
            (MinSize::Fixed(min), MaxSize::Fixed(max)) if max <= min => Some(min),
            _ => None,
        }
    }

    fn is_flexible(&self) -> bool {
        matches!(self.max, MaxSize::Flex(_))
    }

    fn has_intrinsic_min(&self) -> bool {
        !matches!(self.min, MinSize::Fixed(_))
    }

    fn has_intrinsic_max(&self) -> bool {
        matches!(self.max, MaxSize::MinContent | MaxSize::MaxContent | MaxSize::Auto | MaxSize::FitContent(_))
    }

    /// Su máximo es lo que pida el contenido sin partirse.
    fn has_max_content_max(&self) -> bool {
        matches!(self.max, MaxSize::MaxContent | MaxSize::Auto | MaxSize::FitContent(_))
    }

    /// Límite de crecimiento, que nunca queda por debajo de lo ya garantizado.
    fn limit(&self) -> Lu {
        self.limit.max(self.base)
    }
}

/// Lo que hace falta además de las pistas y de lo que piden los elementos.
#[derive(Clone, Copy)]
pub(super) struct Context {
    pub available: Available,
    pub gap: Lu,
    /// Las pistas `auto` se quedan con lo que sobre.
    pub stretches: bool,
    /// Tamaño mínimo y máximo del contenedor, por si el suyo no se sabe.
    pub min_size: Lu,
    pub max_size: Lu,
}

/// Calcula [`base`](Track::base) de cada pista.
pub(super) fn size(tracks: &mut [Track], items: &[Demand], cx: &Context) {
    for track in tracks.iter_mut() {
        track.base = if let MinSize::Fixed(size) = track.min { size } else { track.floor };
        if let MaxSize::Fixed(size) = track.max {
            track.limit = size.max(track.base);
        }
    }
    size_by_content(tracks, items, cx);
    maximize(tracks, cx);
    expand_flexible(tracks, items, cx);
    stretch(tracks, cx);
}

/// Lo que miden todas juntas, con sus huecos.
pub(super) fn total(tracks: &[Track], gap: Lu) -> Lu {
    tracks.iter().map(|t| t.base).sum::<Lu>() + gaps(tracks, gap)
}

/// Huecos que hay entre las pistas. Las vacías de `auto-fit` se quedan también sin el suyo.
fn gaps(tracks: &[Track], gap: Lu) -> Lu {
    let shown = tracks.iter().filter(|t| **t != Track::COLLAPSED).count();
    gap * i32::try_from(shown.saturating_sub(1)).unwrap_or(i32::MAX)
}

/// Qué parte de lo que pide un elemento se está acomodando.
#[derive(Clone, Copy, PartialEq)]
enum Ask {
    Minimum,
    MinContent,
    MaxContent,
}

/// Tamaños que salen del contenido (§12.5).
fn size_by_content(tracks: &mut [Track], items: &[Demand], cx: &Context) {
    let is_flexible =
        |tracks: &[Track], item: &Demand| tracks[item.tracks.0..item.tracks.1].iter().any(Track::is_flexible);
    let mut by_span: Vec<&Demand> = items.iter().filter(|i| !is_flexible(tracks, i)).collect();
    // De menos a más pistas: lo que ya han conseguido los pequeños no hay que volver a pedirlo.
    by_span.sort_by_key(|i| i.tracks.1 - i.tracks.0);
    for group in by_span.chunk_by(|a, b| a.tracks.1 - a.tracks.0 == b.tracks.1 - b.tracks.0) {
        grow_bases(tracks, group, cx, false);
        grow_limits(tracks, group, cx);
    }
    // Los que tocan alguna pista flexible van todos juntos, y solo crecen esas.
    let flexible: Vec<&Demand> = items.iter().filter(|i| is_flexible(tracks, i)).collect();
    grow_bases(tracks, &flexible, cx, true);
    for track in tracks.iter_mut() {
        track.limit = if track.limit == Lu::MAX { track.base } else { track.limit() };
    }
}

/// Lo que pide un elemento. La especificación pide más a las pistas `auto` cuando se busca el ancho mínimo o el máximo del contenedor, pero ningún
/// navegador lo hace.
fn ask(item: &Demand, what: Ask) -> Lu {
    match what {
        Ask::Minimum => item.minimum,
        Ask::MinContent => item.min_content,
        Ask::MaxContent => item.max_content,
    }
}

/// Pasos 1 a 4 de §12.5.4: hace sitio en las bases.
fn grow_bases(tracks: &mut [Track], group: &[&Demand], cx: &Context, only_flexible: bool) {
    let steps: [(Ask, fn(&Track) -> bool); 3] = [
        (Ask::Minimum, Track::has_intrinsic_min),
        (Ask::MinContent, |t| matches!(t.min, MinSize::MinContent | MinSize::MaxContent)),
        (Ask::MaxContent, |t| t.min == MinSize::MaxContent),
    ];
    for (what, affects) in steps {
        let mut planned = vec![Lu::ZERO; tracks.len()];
        for item in group {
            let range = item.tracks.0..item.tracks.1;
            let own = &tracks[range.clone()];
            let taken: Lu = own.iter().map(|t| t.base).sum::<Lu>() + gaps(own, cx.gap);
            let extra = ask(item, what) - taken;
            if extra <= Lu::ZERO {
                continue;
            }
            let affected: Vec<usize> =
                range.filter(|i| affects(&tracks[*i]) && (!only_flexible || tracks[*i].is_flexible())).collect();
            let shares = if only_flexible {
                share_by_flex(tracks, &affected, extra)
            } else {
                // Primero hasta el límite de cada una; si no basta, más allá, pero a ser posible solo en las que crecen con el contenido.
                let grows: fn(&Track) -> bool =
                    if what == Ask::MaxContent { Track::has_max_content_max } else { Track::has_intrinsic_max };
                let any = affected.iter().any(|i| grows(&tracks[*i]));
                share(&affected, extra, |i| tracks[i].limit() - tracks[i].base, |i| !any || grows(&tracks[i]))
            };
            for (i, amount) in affected.iter().zip(shares) {
                planned[*i] = planned[*i].max(amount);
            }
        }
        for (track, amount) in tracks.iter_mut().zip(planned) {
            track.base += amount;
            if track.limit != Lu::MAX {
                track.limit = track.limit();
            }
        }
    }
}

/// Pasos 5 y 6: hace sitio en los límites de crecimiento.
fn grow_limits(tracks: &mut [Track], group: &[&Demand], cx: &Context) {
    let steps: [(Ask, fn(&Track) -> bool); 2] =
        [(Ask::MinContent, Track::has_intrinsic_max), (Ask::MaxContent, Track::has_max_content_max)];
    for (what, affects) in steps {
        let mut planned: Vec<Option<Lu>> = vec![None; tracks.len()];
        for item in group {
            let range = item.tracks.0..item.tracks.1;
            let size = |t: &Track| if t.limit == Lu::MAX { t.base } else { t.limit };
            let own = &tracks[range.clone()];
            let taken: Lu = own.iter().map(size).sum::<Lu>() + gaps(own, cx.gap);
            let extra = (ask(item, what) - taken).non_negative();
            let affected: Vec<usize> = range.filter(|i| affects(&tracks[*i])).collect();
            let room = |i: usize| {
                let t = &tracks[i];
                let free = t.limit == Lu::MAX || t.grows_freely;
                match t.max {
                    MaxSize::FitContent(top) if free => (top - size(t)).non_negative(),
                    _ if free => Lu::MAX,
                    _ => Lu::ZERO,
                }
            };
            // Al llegar a su tope, `fit-content()` pasa a ser una medida fija y ya no crece.
            let shares = share(&affected, extra, room, |i| !matches!(tracks[i].max, MaxSize::FitContent(_)));
            for (i, amount) in affected.iter().zip(shares) {
                planned[*i] = Some(planned[*i].unwrap_or(Lu::ZERO).max(amount));
            }
        }
        for (track, amount) in tracks.iter_mut().zip(planned) {
            let was_infinite = track.limit == Lu::MAX;
            if let Some(amount) = amount {
                track.limit = if was_infinite { track.base } else { track.limit } + amount;
            }
            track.grows_freely = what == Ask::MinContent && was_infinite && amount.is_some();
        }
    }
}

/// Reparte `extra` a partes iguales entre unas pistas (§12.5.1): cada una hasta donde diga `room` y, si aún queda, sin tope entre las que
/// acepte `beyond`.
fn share(affected: &[usize], extra: Lu, room: impl Fn(usize) -> Lu, beyond: impl Fn(usize) -> bool) -> Vec<Lu> {
    let mut shares = vec![Lu::ZERO; affected.len()];
    let mut left = extra;
    // Las de menos sitio primero: lo que no les cabe pasa a las demás, y basta una vuelta.
    let mut order: Vec<usize> = (0..affected.len()).collect();
    order.sort_by_key(|k| room(affected[*k]));
    for (done, k) in order.iter().enumerate() {
        let each = left / i32::try_from(affected.len() - done).unwrap_or(i32::MAX);
        shares[*k] = each.min(room(affected[*k]).non_negative());
        left -= shares[*k];
    }
    if left > Lu::ZERO {
        let targets: Vec<usize> = (0..affected.len()).filter(|k| beyond(affected[*k])).collect();
        for (done, k) in targets.iter().enumerate() {
            let each = left / i32::try_from(targets.len() - done).unwrap_or(i32::MAX);
            shares[*k] += each;
            left -= each;
        }
    }
    shares
}

/// Reparte en proporción a los `fr` (§12.5.4). Si todos valen cero, a partes iguales.
fn share_by_flex(tracks: &[Track], affected: &[usize], extra: Lu) -> Vec<Lu> {
    let factor = |i: usize| if let MaxSize::Flex(fr) = tracks[i].max { f64::from(fr) } else { 0.0 };
    let sum: f64 = affected.iter().map(|i| factor(*i)).sum();
    if sum <= 0.0 || !sum.is_finite() {
        return share(affected, extra, |_| Lu::MAX, |_| true);
    }
    let mut shares: Vec<Lu> =
        affected.iter().map(|i| Lu::from_raw((f64::from(extra.raw()) * factor(*i) / sum) as i32)).collect();
    // Lo que se pierde al truncar va a la última que crece, o el elemento se saldría por un sesentaicuatroavo.
    let missing = extra - shares.iter().copied().sum();
    if let Some(k) = affected.iter().rposition(|i| factor(*i) > 0.0) {
        shares[k] += missing;
    }
    shares
}

/// Reparte lo que sobra entre las pistas que todavía pueden crecer (§12.6).
fn maximize(tracks: &mut [Track], cx: &Context) {
    let room = match cx.available {
        Available::MinContent => return,
        Available::Definite(size) => size,
        // Sin tamaño que repartir todas llegan a su límite. Si así se pasan del máximo del contenedor habría que volver a empezar con él, pero
        // Chromium no lo hace.
        Available::MaxContent => Lu::MAX,
    };
    let free = if room == Lu::MAX { Lu::MAX } else { room - total(tracks, cx.gap) };
    if free <= Lu::ZERO {
        return;
    }
    let all: Vec<usize> = (0..tracks.len()).collect();
    let mut order = all.clone();
    order.sort_by_key(|i| tracks[*i].limit() - tracks[*i].base);
    let mut left = free;
    for (done, i) in order.into_iter().enumerate() {
        let track = &mut tracks[i];
        let wanted = track.limit() - track.base;
        let each = if free == Lu::MAX { wanted } else { left / i32::try_from(all.len() - done).unwrap_or(i32::MAX) };
        let amount = each.min(wanted);
        track.base += amount;
        left -= amount;
    }
}

/// Da su tamaño a las pistas en `fr` (§12.7).
fn expand_flexible(tracks: &mut [Track], items: &[Demand], cx: &Context) {
    if !tracks.iter().any(Track::is_flexible) || cx.available == Available::MinContent {
        return;
    }
    let fraction = match cx.available {
        Available::Definite(size) => fraction(tracks, size, cx.gap),
        _ => {
            // Nadie ha dicho cuánto hay: lo justo para que a nadie le falte.
            let own = tracks.iter().filter_map(|t| match t.max {
                MaxSize::Flex(fr) => Some(t.base.raw() as f32 / fr.max(1.0)),
                _ => None,
            });
            let asked = items.iter().filter_map(|item| {
                let own = &tracks[item.tracks.0..item.tracks.1];
                own.iter().any(Track::is_flexible).then(|| fraction(own, item.max_content, cx.gap))
            });
            let wanted = own.chain(asked).fold(0.0, f32::max);
            // Sin salirse de los límites del contenedor (§12.7, último párrafo).
            let mut grown = tracks.to_vec();
            apply_fraction(&mut grown, wanted);
            let grown = total(&grown, cx.gap);
            if grown < cx.min_size {
                fraction(tracks, cx.min_size, cx.gap)
            } else if grown > cx.max_size {
                fraction(tracks, cx.max_size, cx.gap)
            } else {
                wanted
            }
        }
    };
    apply_fraction(tracks, fraction);
}

/// Da a cada pista flexible lo suyo cuando un `fr` vale `fraction`. Lo que se pierde al truncar pasa a la siguiente.
///
/// Las cuentas van en `f32` a propósito: así sale lo mismo que en Chromium hasta el último sesentaicuatroavo de píxel.
fn apply_fraction(tracks: &mut [Track], fraction: f32) {
    let mut rest = 0.0;
    for track in tracks {
        let MaxSize::Flex(fr) = track.max else { continue };
        let share = fraction * fr + rest;
        let size = Lu::from_raw(share as i32);
        if size >= track.base {
            track.base = size;
            rest = (share - size.raw() as f32).max(0.0);
        }
    }
}

/// Cuánto vale un `fr` para que las pistas llenen `space`, en 1/64 de píxel (§12.7.1).
fn fraction(tracks: &[Track], space: Lu, gap: Lu) -> f32 {
    let mut stuck = vec![false; tracks.len()];
    loop {
        let mut left = space - gaps(tracks, gap);
        let mut sum = 0.0f32;
        for (track, stuck) in tracks.iter().zip(&stuck) {
            match track.max {
                MaxSize::Flex(fr) if !stuck => sum += fr,
                _ => left -= track.base,
            }
        }
        let fraction = left.non_negative().raw() as f32 / sum.max(1.0);
        // Una pista cuyo contenido ya mide más de lo que le tocaría deja de ser flexible, y las demás se reparten lo que quede.
        let mut again = false;
        for (track, stuck) in tracks.iter().zip(&mut stuck) {
            if let MaxSize::Flex(fr) = track.max
                && !*stuck
                && fr * fraction < track.base.raw() as f32
            {
                (*stuck, again) = (true, true);
            }
        }
        if !again {
            return fraction;
        }
    }
}

/// Las pistas `auto` se quedan con lo que sobre (§12.8).
fn stretch(tracks: &mut [Track], cx: &Context) {
    if !cx.stretches {
        return;
    }
    let size = if let Available::Definite(size) = cx.available { size } else { cx.min_size };
    let mut free = size - total(tracks, cx.gap);
    let mut count = tracks.iter().filter(|t| t.max == MaxSize::Auto).count() as i32;
    for track in tracks.iter_mut().filter(|t| t.max == MaxSize::Auto) {
        if free <= Lu::ZERO {
            break;
        }
        let share = free / count;
        track.base += share;
        free -= share;
        count -= 1;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn track(min: MinSize, max: MaxSize) -> Track {
        Track { min, max, base: Lu::ZERO, limit: Lu::MAX, floor: Lu::ZERO, grows_freely: false }
    }

    fn fixed(px: i32) -> Track {
        track(MinSize::Fixed(Lu::px(px)), MaxSize::Fixed(Lu::px(px)))
    }

    fn fr(n: f32) -> Track {
        track(MinSize::Auto, MaxSize::Flex(n))
    }

    const AUTO: Track = Track {
        min: MinSize::Auto,
        max: MaxSize::Auto,
        base: Lu::ZERO,
        limit: Lu::MAX,
        floor: Lu::ZERO,
        grows_freely: false,
    };

    /// Un elemento que se puede encoger hasta `min` y se siente a gusto con `max`.
    fn item(from: usize, to: usize, min: i32, max: i32) -> Demand {
        Demand { tracks: (from, to), minimum: Lu::px(min), min_content: Lu::px(min), max_content: Lu::px(max) }
    }

    fn cx(available: Available) -> Context {
        Context { available, gap: Lu::ZERO, stretches: true, min_size: Lu::ZERO, max_size: Lu::MAX }
    }

    fn run(tracks: &[Track], items: &[Demand], cx: Context) -> Vec<i32> {
        let mut tracks = tracks.to_vec();
        size(&mut tracks, items, &cx);
        tracks.iter().map(|t| t.base.round()).collect()
    }

    fn definite(px: i32) -> Context {
        cx(Available::Definite(Lu::px(px)))
    }

    #[test]
    fn fijas_y_fracciones() {
        assert_eq!(run(&[fixed(100), fr(1.0), fr(3.0)], &[], definite(500)), [100, 100, 300]);
        assert_eq!(run(&[fr(1.0), fr(1.0)], &[], Context { gap: Lu::px(20), ..definite(120) }), [50, 50]);
        assert_eq!(run(&[fr(0.5)], &[], definite(100)), [50], "menos de un fr no lo llena todo");
    }

    #[test]
    fn un_fr_no_baja_de_lo_que_necesita_su_contenido() {
        assert_eq!(run(&[fr(1.0), fr(1.0)], &[item(0, 1, 150, 150)], definite(200)), [150, 50]);
        assert_eq!(run(&[fr(1.0), fr(1.0)], &[item(0, 1, 250, 250)], definite(200)), [250, 0]);
    }

    #[test]
    fn lo_que_se_pierde_al_repartir_pasa_a_la_siguiente() {
        // En Chromium, tres columnas de un `fr` en cien píxeles miden 33,328: lo que no llega a un sesentaicuatroavo se pierde.
        let run = |tracks: &[Track]| {
            let mut tracks = tracks.to_vec();
            size(&mut tracks, &[], &definite(100));
            tracks.iter().map(|t| t.base.raw()).collect::<Vec<_>>()
        };
        assert_eq!(run(&[fr(1.0), fr(1.0), fr(1.0)]), [2133, 2133, 2133]);
        assert_eq!(run(&[fr(1.0), fr(2.0)]), [2133, 4267]);
    }

    #[test]
    fn las_auto_toman_lo_del_contenido_y_se_reparten_lo_que_sobra() {
        assert_eq!(run(&[AUTO, AUTO], &[item(0, 1, 50, 50), item(1, 2, 100, 100)], definite(300)), [125, 175]);
        let tight = Context { stretches: false, ..definite(300) };
        assert_eq!(run(&[AUTO, AUTO], &[item(0, 1, 50, 50), item(1, 2, 100, 100)], tight), [50, 100]);
        // Si no caben a gusto, crecen por igual desde su mínimo.
        assert_eq!(run(&[AUTO, AUTO], &[item(0, 1, 20, 200), item(1, 2, 20, 200)], definite(100)), [50, 50]);
    }

    #[test]
    fn un_elemento_que_ocupa_varias_reparte_lo_que_le_falta() {
        let tight = Context { stretches: false, ..definite(1000) };
        assert_eq!(run(&[AUTO, AUTO], &[item(0, 2, 100, 100)], tight), [50, 50]);
        // La primera ya mide lo que pide su contenido, y la segunda no tiene nada que la limite.
        assert_eq!(run(&[AUTO, AUTO], &[item(0, 1, 80, 80), item(0, 2, 100, 100)], tight), [80, 20]);
        assert_eq!(run(&[fixed(30), AUTO], &[item(0, 2, 100, 100)], tight), [30, 70], "las fijas no crecen");
        let gap = Context { gap: Lu::px(10), ..tight };
        assert_eq!(run(&[AUTO, AUTO], &[item(0, 2, 100, 100)], gap), [45, 45], "el hueco también es suyo");
    }

    #[test]
    fn minmax_y_fit_content() {
        let bounded = track(MinSize::Fixed(Lu::px(100)), MaxSize::Fixed(Lu::px(200)));
        assert_eq!(run(&[bounded, bounded], &[], definite(300)), [150, 150]);
        assert_eq!(run(&[bounded, bounded], &[], definite(1000)), [200, 200]);
        assert_eq!(run(&[bounded], &[], definite(50)), [100]);
        let fit = track(MinSize::Auto, MaxSize::FitContent(Lu::px(120)));
        assert_eq!(run(&[fit], &[item(0, 1, 50, 80)], definite(500)), [80]);
        assert_eq!(run(&[fit], &[item(0, 1, 50, 300)], definite(500)), [120]);
        assert_eq!(run(&[fit], &[item(0, 1, 150, 300)], definite(500)), [150], "el contenido manda sobre el tope");
    }

    #[test]
    fn tamanos_segun_el_contenido() {
        let items = [item(0, 1, 40, 100), item(1, 2, 30, 60)];
        assert_eq!(run(&[AUTO, AUTO], &items, cx(Available::MinContent)), [40, 30]);
        assert_eq!(run(&[AUTO, AUTO], &items, cx(Available::MaxContent)), [100, 60]);
        // Con fracciones, el que más pide decide cuánto vale un `fr`.
        assert_eq!(run(&[fr(1.0), fr(1.0)], &items, cx(Available::MaxContent)), [100, 100]);
        assert_eq!(run(&[fr(1.0), fr(1.0)], &items, cx(Available::MinContent)), [40, 30]);
        let min_content = track(MinSize::MinContent, MaxSize::MinContent);
        let max_content = track(MinSize::MaxContent, MaxSize::MaxContent);
        assert_eq!(run(&[min_content, max_content], &items, definite(500)), [40, 60]);
    }

    #[test]
    fn sin_altura_propia_el_minimo_del_contenedor_se_llena() {
        let context = Context { min_size: Lu::px(200), ..cx(Available::MaxContent) };
        assert_eq!(run(&[AUTO, AUTO], &[item(0, 1, 50, 50)], context), [125, 75]);
        assert_eq!(run(&[fr(1.0), fr(1.0)], &[item(0, 1, 50, 50)], context), [100, 100]);
    }

    #[test]
    fn entradas_al_azar_no_se_pasan_ni_se_cuelgan() {
        faro_base::rng::check("pistas", 3000, |rng| {
            let any = |rng: &mut faro_base::Rng| Lu::from_raw(rng.below(40_000) as i32);
            let tracks: Vec<Track> = (0..1 + rng.below(6))
                .map(|_| {
                    let min = match rng.below(4) {
                        0 => MinSize::MinContent,
                        1 => MinSize::MaxContent,
                        2 => MinSize::Auto,
                        _ => MinSize::Fixed(any(rng)),
                    };
                    let max = match rng.below(6) {
                        0 => MaxSize::MinContent,
                        1 => MaxSize::MaxContent,
                        2 => MaxSize::Auto,
                        3 => MaxSize::FitContent(any(rng)),
                        4 => MaxSize::Flex(rng.below(4) as f32 / 2.0),
                        _ => MaxSize::Fixed(any(rng)),
                    };
                    track(min, max)
                })
                .collect();
            let items: Vec<Demand> = (0..rng.below(8))
                .map(|_| {
                    let from = rng.below(tracks.len());
                    let to = from + 1 + rng.below(tracks.len() - from);
                    let mut sizes = [any(rng), any(rng), any(rng)];
                    sizes.sort();
                    Demand { tracks: (from, to), minimum: sizes[0], min_content: sizes[1], max_content: sizes[2] }
                })
                .collect();
            let available = match rng.below(3) {
                0 => Available::MinContent,
                1 => Available::MaxContent,
                _ => Available::Definite(any(rng)),
            };
            let context = Context { gap: Lu::from_raw(rng.below(500) as i32), ..cx(available) };
            let mut sized = tracks.clone();
            size(&mut sized, &items, &context);
            for item in &items {
                let own = &sized[item.tracks.0..item.tracks.1];
                // Si alguna pista puede crecer con el contenido, el mínimo de cada elemento siempre cabe.
                let grows = tracks[item.tracks.0..item.tracks.1].iter().all(|t| t.has_intrinsic_min());
                assert!(!grows || total(own, context.gap) >= item.minimum, "{tracks:?} {item:?} {sized:?}");
            }
            if let Available::Definite(space) = available {
                let floor: Lu = tracks.iter().map(|t| if let MinSize::Fixed(s) = t.min { s } else { Lu::ZERO }).sum();
                let asked: Lu = items.iter().map(|i| i.max_content).sum();
                let ceiling = space.max(floor + asked + context.gap * tracks.len() as i32);
                assert!(total(&sized, context.gap) <= ceiling, "{tracks:?} {items:?} {sized:?}");
            }
        });
    }
}
