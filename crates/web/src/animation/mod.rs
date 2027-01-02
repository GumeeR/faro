//! Lo que se mueve en una página: animaciones de `@keyframes`, transiciones y las que crean los guiones.
//!
//! Hay un solo reloj, el de `document.timeline`, que da un paso por fotograma ([`Animations::tick`]). Cada paso avanza todas las animaciones, apunta
//! los sucesos que toquen y dice de qué elementos hay que recalcular el estilo. Los valores no se ponen aquí: los pide la crate `style` al recalcular
//! cada elemento, y de contestarle se encarga [`mover`]. Entre fotogramas el tiempo no pasa.
//!
//! Lo que solo se transforma o cambia de opacidad lo puede mover quien enseña la página ([`score`]). De eso aquí solo se cuentan los sucesos, y cómo está
//! se averigua cuando alguien lo pregunta: entonces el reloj sí se adelanta ([`Animations::set_hour`]).
//!
//! Una animación está en un [`Track`], el de su elemento o pseudoelemento, mientras le haga algo. Las que ya no hacen nada solo se conservan si JavaScript
//! las tiene cogidas.

mod mover;
mod playback;
mod score;
mod timing;

pub(crate) use playback::{PlayState, Playback, Refusal};
pub(crate) use score::{Score, Stage};
pub(crate) use timing::{Moment, Phase, Timing};

use faro_base::hash::{HashMap, HashSet};
use std::cell::RefCell;
use std::collections::BTreeMap;
use std::rc::Rc;
use std::sync::Arc;

use faro_css::values::{AnimationComposition, AnimationPlayState, Easing};
use faro_css::{Keyframes, PseudoElement, Timeline, Transitions};
use faro_dom::{Document, NodeId};

/// Un elemento, o uno de sus pseudoelementos.
pub(crate) type Place = (NodeId, Option<PseudoElement>);

/// De quién es una animación.
#[derive(Clone, PartialEq, Debug)]
pub(crate) enum Owner {
    Script,
    /// De `animation-name`.
    Rule(Arc<str>),
    /// De `transition-property`, siempre una propiedad física o una variable.
    Transition(Arc<str>),
}

/// Por dónde pasa una animación.
#[derive(Clone, Debug)]
pub(crate) struct Frames {
    pub list: Keyframes,
    /// El ritmo de los fotogramas que no dicen el suyo.
    pub easing: Easing,
}

pub(crate) struct Animation {
    pub owner: Owner,
    pub place: Option<Place>,
    pub timing: Timing,
    /// `None` en las transiciones, que llevan sus dos valores en [`Transitions`], y en los efectos vacíos.
    pub frames: Option<Frames>,
    pub composition: AnimationComposition,
    pub playback: Playback,
    /// Otra posterior hace lo mismo y ya no hace falta.
    pub is_replaced: bool,
    /// Un guion ha pedido que no se quite aunque sobre.
    pub persists: bool,
    /// Un guion ha cambiado los tiempos, los fotogramas o la marcha, y lo que digan después las reglas ya no cuenta.
    pub has_own_timing: bool,
    pub has_own_frames: bool,
    pub has_own_state: bool,
    /// Lo último que dijo `animation-play-state`.
    declared: AnimationPlayState,
    /// Los fotogramas calculados para su elemento. `None` si no se han necesitado o si ya no valen.
    timeline: Option<Arc<Timeline>>,
    /// El avance del que salen los valores que tiene puestos su elemento.
    applied: Option<f64>,
    /// Su elemento está como si anunciara en `will-change` lo que cambia ella.
    stirs: bool,
    /// Dónde estaba cuando se miró qué sucesos tocaban.
    last: (Phase, f64),
    /// Cuántos objetos de JavaScript la nombran.
    handles: u32,
    /// Las que empiezan a la vez van por orden de nombre: es el número de la primera.
    batch: u32,
}

/// Lo que le pasa a un elemento o a un pseudoelemento.
#[derive(Default)]
struct Track {
    /// Las de `animation-name`, en su orden.
    rules: Vec<u32>,
    /// Las de los guiones, de la más antigua a la más nueva.
    scripts: Vec<u32>,
    transitions: Transitions,
    /// La animación de cada transición en marcha.
    moving: HashMap<Arc<str>, u32>,
    /// Alguna regla `!important` manda más que ellas. `None` si no se ha mirado.
    is_overruled: Option<bool>,
}

/// Algo que contarle a la página.
pub(crate) struct Notice {
    /// La hora a la que ha pasado; lo que no tiene hora va delante.
    at: Option<f64>,
    pub kind: NoticeKind,
}

pub(crate) enum NoticeKind {
    /// `animationstart` y los demás, para un elemento.
    Event { event: &'static str, place: Place, name: Arc<str>, elapsed: f64 },
    /// `finish`, `cancel` y `remove`, para el objeto de una animación.
    Playback { event: &'static str, id: u32, time: Option<f64> },
}

/// Las animaciones de una página.
#[derive(Default)]
pub(crate) struct Animations {
    /// La hora de `document.timeline`, en milisegundos.
    pub now: f64,
    last_id: u32,
    all: BTreeMap<u32, Animation>,
    tracks: HashMap<Place, Track>,
    /// Elementos cuyos valores han dejado de valer.
    touched: Vec<NodeId>,
    /// Lo que está cambiando de sitio sin desmontarse, hasta que se recalculen los estilos.
    moved_along: faro_base::hash::HashSet<NodeId>,
    notices: Vec<Notice>,
    /// Lo que otro puede mover se le puede dar.
    pub can_share: bool,
    /// Lo que mueve otro, y cómo se le ha dicho que va.
    carried: HashMap<Place, Arc<Score>>,
    /// Algo de eso se calculó con un estilo que ya no es el suyo.
    is_outdated: bool,
    /// Las que hay que devolver en el próximo paso por lo que ha pasado entre fotogramas.
    late: Vec<u32>,
    /// Las que ha soltado JavaScript.
    dropped: Rc<RefCell<Vec<u32>>>,
}

/// Lo que guarda JavaScript de una animación. Al soltarlo, la animación deja de tener que conservarse por él.
pub(crate) struct Handle {
    pub id: u32,
    dropped: Rc<RefCell<Vec<u32>>>,
}

impl Drop for Handle {
    fn drop(&mut self) {
        self.dropped.borrow_mut().push(self.id);
    }
}

impl Animation {
    fn new(owner: Owner) -> Animation {
        Animation {
            owner,
            place: None,
            timing: Timing::default(),
            frames: None,
            composition: AnimationComposition::Replace,
            playback: Playback::default(),
            is_replaced: false,
            persists: false,
            has_own_timing: false,
            has_own_frames: false,
            has_own_state: false,
            declared: AnimationPlayState::Running,
            timeline: None,
            applied: None,
            stirs: false,
            last: (Phase::Idle, 0.0),
            handles: 0,
            batch: 0,
        }
    }

    pub fn moment(&self, now: f64) -> Moment {
        self.timing.at(self.playback.time(now), self.playback.rate() < 0.0)
    }

    pub fn state(&self, now: f64) -> PlayState {
        self.playback.state(now, self.timing.end())
    }

    /// No hace nada en ningún elemento.
    fn is_empty(&self) -> bool {
        self.frames.is_none() && !matches!(self.owner, Owner::Transition(_))
    }

    /// Verdadero si todavía hace algo o lo va a hacer: son las que da `getAnimations()`.
    fn is_relevant(&self, now: f64) -> bool {
        let moment = self.moment(now);
        let is_ahead = match moment.phase {
            Phase::Idle => false,
            Phase::Before => self.playback.rate() > 0.0 || moment.progress.is_some(),
            Phase::Active => true,
            Phase::After => self.playback.rate() < 0.0 || moment.progress.is_some(),
        };
        is_ahead && !self.is_replaced
    }

    /// Su elemento no está como le toca ahora.
    fn is_behind(&self, now: f64) -> bool {
        self.moment(now).progress != self.applied || self.is_relevant(now) != self.stirs
    }
}

impl Animations {
    pub fn is_empty(&self) -> bool {
        self.all.is_empty()
    }

    fn insert(&mut self, animation: Animation) -> u32 {
        self.last_id += 1;
        self.all.insert(self.last_id, animation);
        self.last_id
    }

    pub fn get(&self, id: u32) -> Option<&Animation> {
        self.all.get(&id)
    }

    /// Crea una para un guion, sin efecto y parada.
    pub fn create(&mut self) -> u32 {
        self.insert(Animation::new(Owner::Script))
    }

    /// Lo que tiene que guardar un objeto de JavaScript para que la animación siga existiendo.
    pub fn hold(&mut self, id: u32) -> Option<Handle> {
        self.all.get_mut(&id)?.handles += 1;
        Some(Handle { id, dropped: self.dropped.clone() })
    }

    /// Hace algo con una animación y apunta que sus valores pueden ser otros.
    pub fn change<T>(&mut self, id: u32, change: impl FnOnce(&mut Animation, f64) -> T) -> Option<T> {
        let now = self.now;
        let animation = self.all.get_mut(&id)?;
        let result = change(animation, now);
        self.touched.extend(animation.place.as_ref().map(|(node, _)| *node));
        Some(result)
    }

    /// Le da a una animación de un guion otro elemento, o ninguno.
    pub fn set_place(&mut self, id: u32, place: Option<Place>) {
        let Some(animation) = self.all.get_mut(&id).filter(|a| a.place != place) else { return };
        let old = std::mem::replace(&mut animation.place, place.clone());
        (animation.timeline, animation.applied, animation.stirs) = (None, None, false);
        for place in [&old, &place].into_iter().flatten() {
            self.touched.push(place.0);
        }
        if let Some(track) = old.and_then(|place| self.tracks.get_mut(&place)) {
            track.scripts.retain(|own| *own != id);
            track.rules.retain(|own| *own != id);
        }
        if let Some(place) = place {
            let scripts = &mut self.tracks.entry(place).or_default().scripts;
            // Manda más la última que se crea, aunque el elemento se le dé después.
            let at = scripts.partition_point(|own| *own < id);
            scripts.insert(at, id);
        }
    }

    pub fn set_frames(&mut self, id: u32, frames: Option<Frames>) {
        self.change(id, |animation, _| {
            animation.frames = frames;
            (animation.timeline, animation.has_own_frames) = (None, true);
        });
    }

    pub fn set_timing(&mut self, id: u32, timing: Timing) {
        self.change(id, |animation, now| {
            (animation.timing, animation.has_own_timing) = (timing, true);
            animation.playback.update_finished(now, animation.timing.end(), false, false);
        });
    }

    /// Detiene una y le quita su efecto. `is_asked` dice si lo ha pedido un guion.
    pub fn cancel(&mut self, id: u32, is_asked: bool) {
        let now = self.now;
        let Some(animation) = self.all.get_mut(&id) else { return };
        let elapsed = match &animation.owner {
            // En las animaciones Chromium cuenta también la espera; en las transiciones no.
            Owner::Rule(_) => animation.playback.time(now).unwrap_or(0.0).max(0.0) / 1000.0,
            _ => animation.elapsed(now),
        };
        let was_alive = animation.playback.cancel(now, animation.timing.end());
        (animation.applied, animation.stirs, animation.has_own_state) = (None, false, is_asked);
        let last = std::mem::replace(&mut animation.last, (Phase::Idle, 0.0)).0;
        if let Some(place) = &animation.place {
            self.touched.push(place.0);
            let event = match &animation.owner {
                Owner::Rule(name) => Some(("animationcancel", name)),
                Owner::Transition(name) => Some(("transitioncancel", name)),
                Owner::Script => None,
            };
            if let Some((event, name)) = event.filter(|_| !matches!(last, Phase::Idle | Phase::After)) {
                let kind = NoticeKind::Event { event, place: place.clone(), name: name.clone(), elapsed };
                self.notices.push(Notice { at: None, kind });
            }
            if let (Owner::Transition(name), Some(track)) = (&animation.owner, self.tracks.get_mut(place))
                && track.moving.get(name) == Some(&id)
            {
                track.moving.remove(name);
                track.transitions.remove(name);
            }
        }
        if was_alive && animation.handles > 0 {
            self.notices.push(Notice { at: None, kind: NoticeKind::Playback { event: "cancel", id, time: None } });
        }
    }

    /// Los elementos que hay que recalcular, y los olvida.
    pub fn take_touched(&mut self) -> Vec<NodeId> {
        std::mem::take(&mut self.touched)
    }

    pub fn has_touched(&self) -> bool {
        !self.touched.is_empty()
    }

    // ------------------------------------------------------------------ el paso del tiempo

    /// Pone el reloj en hora y avanza todo. Devuelve las que tienen un objeto al que quizá le haya cambiado una promesa.
    pub fn tick(&mut self, now: f64) -> Vec<u32> {
        // Antes de mover el reloj: lo que acabe ahora todavía tiene que contarlo y dejar de mandar en su elemento.
        self.collect();
        self.advance(now, true);
        std::mem::take(&mut self.late)
    }

    /// Adelanta el reloj entre dos fotogramas, para quien pregunta. Lo que haya pasado se cuenta en el siguiente, y lo que espera a empezar sigue esperando.
    pub fn set_hour(&mut self, now: f64) {
        if now > self.now {
            self.advance(now, false);
        }
    }

    fn advance(&mut self, now: f64, is_frame: bool) {
        self.now = self.now.max(now);
        let now = self.now;
        let (mut over, mut carried) = (Vec::new(), Vec::new());
        for (id, animation) in &mut self.all {
            let end = animation.timing.end();
            if !is_frame && animation.playback.is_pending() {
                continue;
            }
            if animation.state(now) == PlayState::Idle && animation.last.0 == Phase::Idle {
                continue;
            }
            let mut is_news = animation.playback.get_ready(now, end);
            animation.playback.update_finished(now, end, false, false);
            if animation.playback.conclude(now, end) {
                is_news = true;
                over.push(*id);
            }
            if is_news && animation.handles > 0 {
                self.late.push(*id);
            }
            let moment = animation.moment(now);
            animation.note_events(moment, now, &mut self.notices);
            if animation.is_behind(now)
                && let Some(place) = &animation.place
            {
                // Quien la mueve sabe cuánto vale a cada hora, pero no que deje de tener su propio sitio en el orden de la página.
                if animation.is_relevant(now) == animation.stirs && self.carried.contains_key(place) {
                    carried.push(place.clone());
                } else {
                    self.touched.push(place.0);
                }
            }
        }
        for id in over {
            self.note_over(id);
        }
        // Lo que mueve otro ya está donde le toca, salvo que haya acabado o vaya de otra manera.
        for place in carried {
            if !self.is_carried(&place) {
                self.touched.push(place.0);
            }
        }
    }

    /// Lo que se ha empezado al preparar este mismo fotograma empieza a contar desde él. Devuelve lo mismo que [`tick`](Self::tick).
    pub fn get_ready(&mut self) -> Vec<u32> {
        let now = self.now;
        let ready = |(id, animation): (&u32, &mut Animation)| {
            let is_news = animation.playback.get_ready(now, animation.timing.end());
            (is_news && animation.handles > 0).then_some(*id)
        };
        self.all.iter_mut().filter_map(ready).collect()
    }

    /// Una ha llegado al final.
    pub fn note_over(&mut self, id: u32) {
        let Some(animation) = self.all.get(&id) else { return };
        if animation.handles > 0 {
            let time = animation.playback.time(self.now);
            let at = animation.playback.start_time().map(|start| start + animation.timing.end());
            self.notices.push(Notice { at, kind: NoticeKind::Playback { event: "finish", id, time } });
        }
        let Some(place) = animation.place.clone() else { return };
        let Some(track) = self.tracks.get_mut(&place) else { return };
        match &animation.owner {
            Owner::Transition(name) => {
                if track.moving.get(name) == Some(&id) {
                    track.moving.remove(name);
                    track.transitions.remove(name);
                    self.touched.push(place.0);
                }
            }
            _ => self.replace_finished(&place),
        }
    }

    /// Quita las que han acabado y se conservan por su relleno si otras posteriores, también acabadas, ponen todo lo que ponen ellas (Web Animations 1
    /// §5.5). Sin esto, un botón que se anima cada vez que pasa el ratón las guardaría todas.
    fn replace_finished(&mut self, place: &Place) {
        let Some(track) = self.tracks.get(place) else { return };
        let mut covered: HashSet<String> = HashSet::default();
        for id in track.scripts.iter().rev() {
            let Some(animation) = self.all.get_mut(id) else { continue };
            let is_done =
                animation.state(self.now) == PlayState::Finished && animation.moment(self.now).progress.is_some();
            let Some(timeline) = animation.timeline.as_ref().filter(|_| is_done && !animation.is_replaced) else {
                continue;
            };
            let names: Vec<String> = timeline.names().map(str::to_owned).collect();
            if !animation.persists && !names.is_empty() && names.iter().all(|name| covered.contains(name)) {
                animation.is_replaced = true;
                self.touched.push(place.0);
                if animation.handles > 0 {
                    let time = animation.playback.time(self.now);
                    let kind = NoticeKind::Playback { event: "remove", id: *id, time };
                    self.notices.push(Notice { at: Some(self.now), kind });
                }
            }
            covered.extend(names);
        }
    }

    /// Olvida las que ni hacen nada ni las tiene nadie.
    fn collect(&mut self) {
        for id in self.dropped.take() {
            if let Some(animation) = self.all.get_mut(&id) {
                animation.handles = animation.handles.saturating_sub(1);
            }
        }
        let (now, tracks) = (self.now, &mut self.tracks);
        self.all.retain(|id, animation| {
            let track = animation.place.as_ref().and_then(|place| tracks.get_mut(place));
            // Una regla recuerda las suyas aunque hayan acabado: si no, empezarían otra vez. Una transición se va cuando se cuenta su final.
            let is_kept = animation.handles > 0
                || animation.is_relevant(now)
                || track.as_ref().is_some_and(|t| t.rules.contains(id) || t.moving.values().any(|own| own == id));
            if !is_kept && let Some(track) = track {
                track.scripts.retain(|own| own != id);
            }
            is_kept
        });
        self.tracks.retain(|_, track| !track.is_empty());
    }

    /// Los elementos a los que hay que contarles algo.
    pub fn noticed(&self) -> impl Iterator<Item = NodeId> + '_ {
        self.notices.iter().filter_map(|notice| match &notice.kind {
            NoticeKind::Event { place, .. } => Some(place.0),
            NoticeKind::Playback { .. } => None,
        })
    }

    /// Quita las de los nodos que ya no existen. Nadie puede nombrarlas: quien tiene el objeto de una tiene también su elemento.
    pub fn forget_freed(&mut self, is_alive: impl Fn(&NodeId) -> bool) {
        self.all.retain(|_, animation| animation.place.as_ref().is_none_or(|(node, _)| is_alive(node)));
        self.tracks.retain(|(node, _), _| is_alive(node));
        self.carried.retain(|(node, _), _| is_alive(node));
        self.touched.retain(is_alive);
    }

    /// Estos nodos cambian de sitio con `moveBefore`: aunque se les vuelva a calcular el estilo desde cero, sus animaciones siguen.
    pub fn move_along(&mut self, nodes: impl Iterator<Item = NodeId>) {
        self.moved_along.extend(nodes);
    }

    /// Cancela lo que han puesto las reglas en lo que ya no se dibuja.
    pub fn sweep(&mut self, is_drawn: impl Fn(&Place) -> bool) {
        // Se llama tras recalcular los estilos: lo que cambiaba de sitio ya está en el suyo.
        self.moved_along.clear();
        let is_from_rules = |track: &Track| !track.rules.is_empty() || !track.moving.is_empty();
        let gone = self.tracks.iter().filter(|(place, track)| is_from_rules(track) && !is_drawn(place));
        for place in gone.map(|(place, _)| place.clone()).collect::<Vec<_>>() {
            self.forget_rules(&place);
        }
    }

    /// Cancela las animaciones de las reglas y las transiciones de algo.
    fn forget_rules(&mut self, place: &Place) {
        let Some(track) = self.tracks.get_mut(place) else { return };
        let mut ids = std::mem::take(&mut track.rules);
        ids.extend(track.moving.values());
        ids.sort_unstable();
        for id in ids {
            self.cancel(id, false);
        }
    }

    /// Cuándo hay que dar otro paso: una hora ya pasada si es cuanto antes, o `None` si no se mueve nada.
    pub fn next_tick(&self) -> Option<f64> {
        if !self.notices.is_empty() || !self.touched.is_empty() {
            return Some(self.now);
        }
        let next = |animation: &Animation| {
            let is_carried = animation.place.as_ref().is_some_and(|place| self.is_carried(place));
            if is_carried { animation.next_event(self.now) } else { animation.next_tick(self.now) }
        };
        self.all.values().filter_map(next).min_by(f64::total_cmp)
    }

    /// Lo que hay que contar, en el orden en el que ha pasado.
    pub fn take_notices(&mut self) -> Vec<Notice> {
        let mut out = std::mem::take(&mut self.notices);
        out.sort_by(|a, b| match (a.at, b.at) {
            (Some(a), Some(b)) => a.total_cmp(&b),
            (a, b) => a.is_some().cmp(&b.is_some()),
        });
        out
    }

    /// De las que tienen un objeto, las que ya no hacen nada: JavaScript no tiene que conservarlas por si acaso.
    pub fn idle(&self) -> Vec<u32> {
        let is_idle = |(_, animation): &(&u32, &Animation)| {
            animation.handles > 0 && !animation.is_relevant(self.now) && !animation.playback.is_pending()
        };
        self.all.iter().filter(is_idle).map(|(id, _)| *id).collect()
    }

    /// Las que hacen algo en los elementos que se digan, por orden de prioridad: primero las transiciones y al final las de los guiones.
    pub fn list(&self, document: &Document, is_wanted: impl Fn(&Place) -> bool) -> Vec<u32> {
        let mut found: Vec<(u8, usize, u8, u32, u32)> = Vec::new();
        let mut places = HashMap::default();
        if self.tracks.len() > 1 {
            places.extend(document.descendants(document.root()).enumerate().map(|(i, node)| (node, i)));
        }
        for (place, track) in self.tracks.iter().filter(|(place, _)| is_wanted(place)) {
            let at = places.get(&place.0).copied().unwrap_or(usize::MAX);
            let part = match &place.1 {
                None => 0,
                Some(PseudoElement::Marker) => 1,
                Some(PseudoElement::Before) => 2,
                Some(PseudoElement::After) => 4,
                Some(_) => 3,
            };
            found.extend(track.moving.values().map(|id| (0, at, part, self.all.get(id).map_or(0, |a| a.batch), *id)));
            found.extend((0..).zip(&track.rules).map(|(i, id)| (1, at, part, i, *id)));
            found.extend(track.scripts.iter().map(|id| (2, 0, 0, 0, *id)));
        }
        found.sort_unstable();
        let ids = found.into_iter().map(|(.., id)| id);
        ids.filter(|id| self.all.get(id).is_some_and(|animation| animation.is_relevant(self.now))).collect()
    }

    /// De dónde sale y adónde va una transición, y su ritmo.
    pub fn transition_ends(&self, id: u32) -> Option<[String; 2]> {
        let animation = self.all.get(&id)?;
        let Owner::Transition(name) = &animation.owner else { return None };
        let track = self.tracks.get(animation.place.as_ref()?)?;
        track.transitions.iter().find(|transition| transition.name() == &**name).map(|transition| transition.ends())
    }

    /// Los nombres de lo que cambia una animación, si se ha llegado a calcular.
    pub fn names(&self, id: u32) -> Vec<String> {
        let Some(animation) = self.all.get(&id) else { return Vec::new() };
        match &animation.owner {
            Owner::Transition(name) => vec![name.to_string()],
            _ => animation.timeline.as_ref().map_or(Vec::new(), |t| t.names().map(str::to_owned).collect()),
        }
    }
}

impl Track {
    fn is_empty(&self) -> bool {
        self.rules.is_empty() && self.scripts.is_empty() && self.moving.is_empty()
    }
}

impl Animation {
    /// Lo que lleva en marcha, en segundos, para los sucesos.
    fn elapsed(&self, now: f64) -> f64 {
        let active = self.playback.time(now).unwrap_or(0.0) - self.timing.delay;
        active.clamp(0.0, self.timing.active_duration()) / 1000.0
    }

    fn next_tick(&self, now: f64) -> Option<f64> {
        if self.playback.is_pending() {
            return Some(now);
        }
        if self.state(now) != PlayState::Running {
            return None;
        }
        let moment = self.moment(now);
        let is_forwards = self.playback.rate() > 0.0;
        let does_nothing = self.owner == Owner::Script && self.timeline.is_none();
        if does_nothing {
            // Sin elemento, sin fotogramas o sin dibujar, solo importa cuándo acaba.
            return self.playback.when(if is_forwards { self.timing.end() } else { 0.0 });
        }
        match moment.phase {
            Phase::Before if is_forwards => self.playback.when(self.timing.delay),
            Phase::After if is_forwards => self.playback.when(self.timing.end()),
            _ => Some(now),
        }
    }

    /// Lo mismo si la mueve otro: solo hay que contar lo que le pase. Va siempre hacia delante.
    fn next_event(&self, now: f64) -> Option<f64> {
        let moment = self.moment(now);
        let time = match (moment.phase, &self.owner) {
            (Phase::Idle, _) => return None,
            (Phase::Before, _) => self.timing.delay,
            (Phase::Active, Owner::Rule(_)) => {
                let turns = moment.iteration.unwrap_or(0.0) + 1.0 - self.timing.iteration_start;
                (self.timing.delay + turns * self.timing.duration).min(self.timing.bounds().1)
            }
            (Phase::Active, _) => self.timing.bounds().1,
            _ => self.timing.end(),
        };
        self.playback.when(time).map(|at| at.max(now))
    }

    /// Apunta los sucesos de haber llegado hasta aquí desde la última vez (CSS Animations 2 §4, CSS Transitions 2 §5).
    fn note_events(&mut self, moment: Moment, now: f64, out: &mut Vec<Notice>) {
        use Phase as P;
        let iteration = moment.iteration.unwrap_or(0.0);
        let (last, last_iteration) = std::mem::replace(&mut self.last, (moment.phase, iteration));
        let (Some(place), false) = (&self.place, self.owner == Owner::Script) else { return };
        let (first, end) = self.timing.visible_interval();
        // A qué hora pasó por un instante, contado desde que está en marcha.
        let when =
            |active: f64| self.playback.start_time().map(|at| at + (self.timing.delay + active) / self.playback.rate());
        let mut note = |event, name: &Arc<str>, elapsed: f64, at| {
            let kind = NoticeKind::Event { event, place: place.clone(), name: name.clone(), elapsed: elapsed / 1000.0 };
            out.push(Notice { at, kind });
        };
        match &self.owner {
            Owner::Script => {}
            Owner::Rule(name) => match (last, moment.phase) {
                (P::Idle | P::Before, P::Active) => note("animationstart", name, first, when(first)),
                (P::Idle | P::Before, P::After) => {
                    note("animationstart", name, first, when(first));
                    note("animationend", name, end, when(end));
                }
                (P::Active, P::Before) => note("animationend", name, first, when(first)),
                (P::Active, P::Active) if last_iteration != iteration => {
                    let turn = if iteration > last_iteration { iteration } else { iteration + 1.0 };
                    let elapsed = (turn - self.timing.iteration_start) * self.timing.duration;
                    note("animationiteration", name, elapsed, when(elapsed).map(|at| at.min(now)));
                }
                (P::Active, P::After) => note("animationend", name, end, when(end)),
                (P::After, P::Active) => note("animationstart", name, end, when(end)),
                (P::After, P::Before) => {
                    note("animationstart", name, end, when(end));
                    note("animationend", name, first, when(first));
                }
                _ => {}
            },
            Owner::Transition(name) => {
                if last == P::Idle && moment.phase != P::Idle {
                    note("transitionrun", name, first, None);
                }
                match (last, moment.phase) {
                    (P::Idle | P::Before, P::Active) => note("transitionstart", name, first, when(first)),
                    (P::Idle | P::Before, P::After) => {
                        note("transitionstart", name, first, when(first));
                        note("transitionend", name, end, when(end));
                    }
                    (P::Active, P::After) => note("transitionend", name, end, when(end)),
                    (P::Active, P::Before) => note("transitionend", name, first, when(first)),
                    (P::After, P::Active) => note("transitionstart", name, end, when(end)),
                    (P::After, P::Before) => {
                        note("transitionstart", name, end, when(end));
                        note("transitionend", name, first, when(first));
                    }
                    _ => {}
                }
            }
        }
    }
}
