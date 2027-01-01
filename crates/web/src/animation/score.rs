//! Lo que puede mover sin la página quien la enseña: cómo está un elemento a cada hora.
//!
//! Solo vale si lo que se anima es `transform`, `translate`, `rotate`, `scale` u `opacity`: eso no mueve nada más. En vez de una lista de posturas ya
//! calculadas se manda con qué se calculan, que son las mismas cuentas que hace la página. Así sale lo mismo a cualquier hora, también mucho después de
//! que ella haya dejado de contestar, y ocupa igual dure lo que dure.

use std::sync::Arc;

use faro_base::{Rect, Size};
use faro_css::values::{AnimationComposition, Matrix4, TransformBox};
use faro_css::{AnimatedValues, ComputedStyle, Timeline, Transition};
use faro_dom::NodeId;
use faro_paint::{Motion, Pose, Sweep};

use super::{Animations, Owner, Phase, Place, Playback, Timing, Track};

/// Lo que se puede animar así.
pub(super) const MOVES: [&str; 5] = ["transform", "translate", "rotate", "scale", "opacity"];

/// En cuántos puntos se mira por dónde pasa algo.
const SAMPLES: usize = 64;

/// Una animación vista desde aquí: cuál es y por dónde va a cada hora.
#[derive(Clone, Debug)]
struct Course {
    id: u32,
    playback: Playback,
    timing: Timing,
}

impl Course {
    fn progress(&self, at: f64) -> Option<f64> {
        self.timing.at(self.playback.time(at), self.playback.rate() < 0.0).progress
    }

    fn phase(&self, at: f64) -> Phase {
        self.timing.at(self.playback.time(at), self.playback.rate() < 0.0).phase
    }

    /// Cuándo cambia, de esa hora en adelante.
    fn next(&self, at: f64) -> Option<f64> {
        let when = self.playback.when(self.timing.delay)?;
        match self.phase(at) {
            Phase::Before => Some(when.max(at)),
            Phase::Active => Some(at),
            Phase::Idle | Phase::After => None,
        }
    }

    /// Cuándo empieza y cuándo acaba.
    fn span(&self, now: f64) -> [f64; 2] {
        let start = self.playback.when(0.0).unwrap_or(now);
        [start, start + self.timing.end() / self.playback.rate()]
    }

    /// Los avances por los que pasa, en orden.
    fn samples(&self, now: f64, count: usize, stops: &[f32]) -> Vec<Option<f64>> {
        let mut all: Vec<f64> = (0..=count).map(|i| i as f64 / count as f64).collect();
        all.extend(stops.iter().map(|stop| f64::from(*stop)));
        all.sort_by(f64::total_cmp);
        let mut out: Vec<_> = all.iter().map(|simple| Some(self.timing.easing.evaluate(*simple, false))).collect();
        // Antes de empezar y después de acabar puede estar en otro sitio.
        let [start, end] = self.span(now);
        out.insert(0, self.progress(start - 1.0));
        if end.is_finite() {
            out.push(self.progress(end + 1.0));
        }
        out
    }
}

/// Lo que hace falta de la caja de un elemento: con qué se miden los porcentajes y alrededor de qué punto gira.
#[derive(Clone, Copy, PartialEq, Debug)]
pub(crate) struct Stage {
    reference: Size,
    origin: [f64; 3],
}

impl Stage {
    /// `boxes` son la caja de borde y la de contenido.
    pub fn new(style: &ComputedStyle, [border, content]: [Rect; 2]) -> Stage {
        let reference = match style.transform_box() {
            TransformBox::ContentBox | TransformBox::FillBox => content,
            _ => border,
        };
        let origin = style.transform_origin();
        let x = f64::from(reference.x + origin.x.resolve(reference.width));
        let y = f64::from(reference.y + origin.y.resolve(reference.height));
        Stage { reference: reference.size(), origin: [x, y, origin.z.0.into()] }
    }

    fn place(&self, m: &Matrix4) -> Matrix4 {
        let [x, y, z] = self.origin;
        Matrix4::translate(x, y, z).then_inner(m).then_inner(&Matrix4::translate(-x, -y, -z))
    }
}

/// Cómo está un elemento a cada hora.
#[derive(Debug)]
pub(crate) struct Score {
    /// Su estilo sin nada animado.
    base: Arc<ComputedStyle>,
    stage: Stage,
    /// Sus animaciones, de la que menos manda a la que más.
    layers: Vec<(Course, Arc<Timeline>, AnimationComposition)>,
    transitions: Vec<(Course, Transition)>,
    turns: bool,
    fades: bool,
    sweep: Sweep,
}

impl Score {
    fn courses(&self) -> impl Iterator<Item = &Course> {
        self.layers.iter().map(|(course, ..)| course).chain(self.transitions.iter().map(|(course, _)| course))
    }

    /// Lo que se le impone si cada animación va por ahí.
    fn values(&self, at: f64, progress: impl Fn(usize, &Course) -> Option<f64>) -> AnimatedValues {
        let mut out = AnimatedValues::new();
        for (i, (course, timeline, composition)) in self.layers.iter().enumerate() {
            if let Some(progress) = progress(i, course) {
                timeline.sample(progress, &self.base, *composition, &mut out);
            }
        }
        let mut moving = AnimatedValues::new();
        for (course, transition) in &self.transitions {
            let elapsed = course.playback.time(at).unwrap_or(0.0);
            transition.sample_at(at / 1000.0, elapsed / 1000.0, &mut moving);
        }
        moving.yield_to(&out);
        out.join(moving);
        out
    }

    fn matrix(&self, values: &AnimatedValues) -> Matrix4 {
        self.stage.place(&values.matrix_over(&self.base, self.stage.reference))
    }

    /// Mira por dónde pasa. `now` es la hora a la que se sabe que está en marcha.
    fn find_sweep(&self, now: f64) -> Sweep {
        if !self.turns {
            return Sweep::default();
        }
        let is_moving = |course: &&Course| course.next(now).is_some();
        if self.courses().filter(is_moving).all(|course| course.timing.iterations <= 1.0) {
            // Nada se repite: basta con mirar cómo está a cada hora hasta que acabe.
            let mut hours = vec![now];
            for course in self.courses().filter(is_moving) {
                let [start, end] = course.span(now);
                let part = |i: usize| start + (end - start) * i as f64 / SAMPLES as f64;
                hours.extend((0..=SAMPLES).map(part).chain([start - 1.0, end + 1.0]));
            }
            hours.sort_by(f64::total_cmp);
            return Sweep { matrices: hours.into_iter().map(|at| self.pose(at).matrix).collect(), is_whole: true };
        }
        let turns = |timeline: &Timeline| timeline.names().any(|name| name != "opacity");
        let is_turning =
            |(course, timeline, _): &(Course, Arc<Timeline>, _)| course.next(now).is_some() && turns(timeline);
        // Con dos a la vez hay que mirar cada punto de una con todos los de la otra. Con más, o con una transición por medio, que esté donde sea.
        let count = match self.layers.iter().filter(|layer| is_turning(layer)).count() {
            0 | 1 => SAMPLES,
            2 => SAMPLES / 4,
            _ => 0,
        };
        if count == 0 || self.transitions.iter().any(|(course, _)| is_moving(&course)) {
            return Sweep { matrices: vec![self.pose(now).matrix], is_whole: false };
        }
        let path = |layer: &(Course, Arc<Timeline>, AnimationComposition)| {
            let (course, timeline, _) = layer;
            if is_turning(layer) { course.samples(now, count, &timeline.stops()) } else { vec![course.progress(now)] }
        };
        let paths: Vec<Vec<Option<f64>>> = self.layers.iter().map(path).collect();
        let pick = |mut turn: usize| {
            let mut next = |path: &Vec<Option<f64>>| {
                let at = turn % path.len();
                turn /= path.len();
                path[at]
            };
            let picked: Vec<Option<f64>> = paths.iter().map(&mut next).collect();
            self.matrix(&self.values(now, |i, _| picked[i]))
        };
        Sweep { matrices: (0..paths.iter().map(Vec::len).product()).map(pick).collect(), is_whole: true }
    }

    /// Sale lo mismo con ese estilo de partida.
    pub(super) fn suits(&self, base: &ComputedStyle) -> bool {
        let own = &*self.base;
        std::ptr::eq(own, base)
            || (own.transform() == base.transform()
                && own.translate() == base.translate()
                && own.rotate() == base.rotate()
                && own.scale() == base.scale()
                && own.opacity() == base.opacity())
    }
}

impl Motion for Score {
    fn pose(&self, at: f64) -> Pose {
        let values = self.values(at, |_, course| course.progress(at));
        Pose { matrix: self.matrix(&values), opacity: values.opacity_over(&self.base) }
    }

    fn next(&self, at: f64) -> Option<f64> {
        self.courses().filter_map(|course| course.next(at)).min_by(f64::total_cmp)
    }

    fn turns(&self) -> bool {
        self.turns
    }

    fn fades(&self) -> bool {
        self.fades
    }

    fn sweep(&self) -> &Sweep {
        &self.sweep
    }
}

impl Track {
    /// Las animaciones que hacen algo, de la que menos manda a la que más, y después las de las transiciones.
    fn ids(&self) -> impl Iterator<Item = u32> + '_ {
        let moving = self.transitions.iter().filter_map(|transition| self.moving.get(transition.name()));
        self.rules.iter().chain(&self.scripts).chain(moving).copied()
    }
}

impl Animations {
    /// Cómo está un elemento a cada hora, si lo puede mover otro. `base` es su estilo sin nada animado, puesto al día a la hora de ahora.
    pub fn score(&self, place: &Place, base: &Arc<ComputedStyle>, stage: Stage) -> Option<Arc<Score>> {
        if let Some(known) = self.carried.get(place)
            && known.stage == stage
            && known.suits(base)
            && self.is_carried(place)
        {
            return Some(known.clone());
        }
        let track = self.tracks.get(place)?;
        if track.is_overruled == Some(true) || base.effective_zoom() != 1.0 {
            return None;
        }
        // Las ruedas de carga suelen tenerla a cero. Entonces lo que va en letras no se calcula como lo demás.
        let has_letters = base.font_size().px > 0.0;
        let (mut layers, mut transitions) = (Vec::new(), Vec::new());
        let (mut turns, mut fades) = (false, false);
        for id in track.ids() {
            let animation = self.all.get(&id)?;
            let playback = &animation.playback;
            if playback.is_pending() || !playback.has_timeline {
                return None;
            }
            let course = Course { id, playback: playback.clone(), timing: animation.timing.clone() };
            let is_moving = course.next(self.now).is_some();
            // Hacia atrás los sucesos van al revés. Hay muy pocas.
            if is_moving && playback.rate() <= 0.0 {
                return None;
            }
            let mut note = |name: &str| {
                turns |= is_moving && name != "opacity";
                fades |= is_moving && name == "opacity";
                MOVES.contains(&name)
            };
            if let Owner::Transition(name) = &animation.owner {
                let transition = track.transitions.iter().find(|transition| transition.name() == &**name)?;
                if !note(name) {
                    return None;
                }
                transitions.push((course, transition.clone()));
            } else if animation.frames.is_some() {
                let timeline = animation.timeline.as_ref()?;
                if !timeline.names().all(note) || !has_letters && timeline.depends_on_letters() {
                    return None;
                }
                if !animation.is_replaced {
                    layers.push((course, timeline.clone(), animation.composition));
                }
            }
        }
        if !turns && !fades {
            return None;
        }
        let sweep = Sweep::default();
        let mut score = Score { base: base.clone(), stage, layers, transitions, turns, fades, sweep };
        score.sweep = score.find_sweep(self.now);
        Some(Arc::new(score))
    }

    /// Un elemento lo mueve otro y sigue yendo como se le dijo.
    pub fn is_carried(&self, place: &Place) -> bool {
        let (Some(score), Some(track)) = (self.carried.get(place), self.tracks.get(place)) else { return false };
        let does_something = |id: &u32| self.all.get(id).is_some_and(|a| !a.is_replaced && !a.is_empty());
        let mut ids = track.ids().filter(does_something);
        let is_same = |course: &Course| {
            ids.next() == Some(course.id)
                && self.all.get(&course.id).is_some_and(|animation| {
                    animation.playback.goes_like(&course.playback) && animation.timing == course.timing
                })
        };
        let is_same = score.courses().all(is_same) && ids.next().is_none();
        is_same
            && score.layers.iter().all(|(course, timeline, composition)| {
                self.all.get(&course.id).is_some_and(|animation| {
                    animation.composition == *composition
                        && animation.timeline.as_ref().is_some_and(|own| Arc::ptr_eq(own, timeline))
                })
            })
    }

    /// Lo que mueve otro desde ahora.
    pub fn carry(&mut self, carried: impl Iterator<Item = (Place, Arc<Score>)>) {
        self.carried = carried.collect();
        self.is_outdated = false;
    }

    /// Otro mueve algo.
    pub fn is_carrying(&self) -> bool {
        !self.carried.is_empty()
    }

    /// Algo de lo que mueve otro ya no va como se le dijo: hay que volver a decírselo.
    pub fn is_outdated(&self) -> bool {
        self.is_outdated || self.carried.keys().any(|place| !self.is_carried(place))
    }

    /// Entre lo que mueve otro hay algo que cambia de sitio.
    pub fn carries_around(&self) -> bool {
        self.carried.values().any(|score| score.turns)
    }

    /// Apunta lo que mueve otro y no está como tendría que estar ahora. Devuelve esos elementos, si no hay nada más que recalcular por el paso del tiempo.
    pub fn touch_carried(&mut self) -> Vec<NodeId> {
        let is_alone = self.touched.is_empty();
        let is_behind =
            |course: &Course| self.all.get(&course.id).is_some_and(|animation| animation.is_behind(self.now));
        let behind = self.carried.iter().filter(|(_, score)| score.courses().any(is_behind));
        let behind: Vec<&Place> = behind.map(|(place, _)| place).collect();
        let is_alone = is_alone && behind.iter().all(|place| self.is_carried(place));
        let nodes: Vec<NodeId> = behind.into_iter().map(|(node, _)| *node).collect();
        self.touched.extend_from_slice(&nodes);
        if is_alone { nodes } else { Vec::new() }
    }

    /// Los elementos que se mueven.
    pub fn places(&self) -> impl Iterator<Item = &Place> {
        self.tracks.keys()
    }
}
