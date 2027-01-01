//! Lo que mueve quien enseña la página sin contar con ella: animaciones y transiciones que solo transforman o cambian de opacidad.
//!
//! Al escribir un rollo se mira cuáles valen, y con él va cómo está cada una a cada hora ([`Score`]). Desde entonces la página no hace nada con ellas: solo
//! cuenta sus sucesos. Lo que sabe de dónde están se queda atrás, y se pone al día cuando alguien lo necesita: un guion que pregunta, el ratón, otro
//! rollo.

use std::cell::{Cell, OnceCell};
use std::rc::Rc;
use std::sync::Arc;
use std::time::{Duration, Instant};

use faro_base::hash::{HashMap, HashSet};
use faro_css::PseudoElement;
use faro_css::properties::Change;
use faro_dom::NodeId;
use faro_layout::{BoxId, LayoutTree, Pseudo, Source};
use faro_paint::{Motion, Roll};
use faro_style::Damage;

use super::Core;
use crate::animation::{Place, Score, Stage};
use crate::frames::Pulse;
use crate::js::Grid;

/// La hora entre fotogramas.
///
/// Un guion ve siempre la misma mientras no acabe lo que está haciendo, y es la del refresco siguiente: lo que pregunte ahora se verá entonces. Es lo que hace
/// Chromium.
#[derive(Default)]
pub(crate) struct Clock {
    now: Cell<Duration>,
    /// Desde cuándo, si sigue corriendo sola.
    since: Cell<Option<Instant>>,
    grid: Cell<Option<Grid>>,
    /// Lo que se está ejecutando en la página.
    pulse: OnceCell<Rc<Pulse>>,
    /// En qué tarea se ha preguntado por última vez.
    asked: Cell<u64>,
    /// Se está preparando un fotograma: la hora es la suya.
    is_framing: Cell<bool>,
}

impl Clock {
    pub fn follow(&self, pulse: &Rc<Pulse>) {
        let _ = self.pulse.set(pulse.clone());
    }

    pub fn set(&self, now: Duration, is_live: bool, grid: Grid) {
        self.now.set(now);
        self.since.set(is_live.then(Instant::now));
        self.grid.set(Some(grid));
    }

    pub fn set_framing(&self, is_framing: bool) {
        self.is_framing.set(is_framing);
    }

    /// Hay un guion en marcha.
    fn is_running(&self) -> bool {
        self.pulse.get().is_some_and(|pulse| pulse.depth.get() > 0)
    }

    fn now(&self) -> Duration {
        self.now.get() + self.since.get().map_or(Duration::ZERO, |since| since.elapsed())
    }

    /// El refresco siguiente, en milisegundos, para quien pregunta. `None` si ya se ha preguntado en esta tarea.
    fn next(&self) -> Option<f64> {
        let grid = self.grid.get().filter(|_| !self.is_framing.get())?;
        if self.is_running() {
            let turn = self.pulse.get().map_or(0, |pulse| pulse.turn.get());
            if self.asked.replace(turn) == turn {
                return None;
            }
        }
        Some(milliseconds(grid.after(self.now())))
    }

    /// El último refresco que ha pasado: lo que se dibuje ahora es para él.
    fn last(&self) -> Option<f64> {
        self.grid.get().map(|grid| milliseconds(grid.at_or_before(self.now() + grid.slack())))
    }
}

fn milliseconds(at: Duration) -> f64 {
    at.as_secs_f64() * 1000.0
}

/// Lo que hay que recordar de lo que mueve otro.
#[derive(Default)]
pub(crate) struct Shared {
    pub clock: Clock,
    /// Lo que se le puede dar en el rollo que se está escribiendo.
    scores: HashMap<BoxId, Arc<Score>>,
    /// Las cajas que mueve de sitio desde el último.
    boxes: HashSet<BoxId>,
    /// Los elementos que se están poniendo al día solo porque ha pasado el tiempo.
    caught_up: HashSet<NodeId>,
}

impl Core {
    /// Pone el reloj donde lo ve quien pregunta ahora.
    pub fn look_at_clock(&mut self) {
        if self.animations.is_carrying()
            && let Some(hour) = self.shared.clock.next()
        {
            self.animations.set_hour(hour);
        }
    }

    /// Empieza un fotograma: la hora ya es la suya, también para lo que se haya cambiado antes.
    pub fn begin_frame(&mut self, now: f64) {
        self.shared.clock.set_framing(true);
        if self.animations.is_carrying() {
            self.animations.set_hour(now);
        }
    }

    /// Acaba un fotograma. Lo que hayan cambiado sus guiones es de este, no del siguiente.
    pub fn end_frame(&mut self) {
        if self.animations.is_carrying() && self.styles.is_dirty() {
            self.update_styles();
        }
        self.shared.clock.set_framing(false);
    }

    /// Lo que mueve otro se va a recalcular si alguien pregunta por los estilos, o si cambian: lo que empiece ahora sale de donde se ve.
    pub(super) fn catch_up_if_asked(&mut self) {
        let is_dirty = self.styles.is_dirty();
        if self.animations.is_carrying() && (is_dirty || self.shared.clock.is_running()) {
            self.look_at_clock();
            self.catch_up(is_dirty);
        }
    }

    /// Lo mismo, pregunte quien pregunte.
    pub(super) fn catch_up_now(&mut self) {
        if self.animations.is_carrying() {
            self.look_at_clock();
            self.catch_up(self.styles.is_dirty());
        }
    }

    fn catch_up(&mut self, is_dirty: bool) {
        let behind = self.animations.touch_carried();
        self.shared.caught_up.clear();
        if !is_dirty {
            self.shared.caught_up.extend(behind);
        }
    }

    /// Para dibujar: todo a la hora del refresco que toca.
    pub(super) fn catch_up_to_paint(&mut self) {
        if self.animations.is_carrying() {
            if let Some(hour) = self.shared.clock.last() {
                self.animations.set_hour(hour);
            }
            self.catch_up(self.styles.is_dirty());
        }
    }

    /// Pone las cajas en su sitio para los observadores, con lo que mueve otro donde está en este fotograma.
    pub fn settle_for_observers(&mut self) {
        self.catch_up_now();
        self.update_layout();
    }

    /// Lo que hay que rehacer por un cambio de estilos. Lo que mueve otro ya se ve así.
    pub(super) fn weigh(&mut self, damage: &Damage) -> Change {
        let caught_up = std::mem::take(&mut self.shared.caught_up);
        let is_known = !caught_up.is_empty()
            && damage.level <= Change::Paint
            && damage.nodes.iter().all(|(node, _)| caught_up.contains(node));
        if is_known { Change::None } else { damage.level }
    }

    /// Mira qué puede mover otro. Con las cajas ya puestas.
    pub(super) fn prepare_scores(&mut self) -> Vec<(Place, BoxId, Arc<Score>)> {
        self.shared.scores.clear();
        self.shared.boxes.clear();
        if !self.animations.can_share || self.animations.is_empty() {
            return Vec::new();
        }
        let places = self.animations.places();
        let found: Vec<_> =
            places.filter_map(|place| self.score_of(place).map(|(id, s)| (place.clone(), id, s))).collect();
        self.shared.scores.extend(found.iter().map(|(_, id, score)| (*id, score.clone())));
        found
    }

    fn score_of(&self, place: &Place) -> Option<(BoxId, Arc<Score>)> {
        let view = self.view.as_ref()?;
        let (tree, (node, pseudo)) = (&view.tree, place);
        // El fondo de `<html>` es el de la ventana entera.
        if self.document.document_element(self.document.root()) == Some(*node) {
            return None;
        }
        let &[own] = tree.boxes_of(*node) else { return None };
        let id = match pseudo {
            None => own,
            Some(pseudo) => pseudo_box(tree, own, *node, pseudo)?,
        };
        let (b, style) = (&tree[id], &tree[id].style);
        if !style.filter().is_empty() || !style.backdrop_filter().is_empty() {
            return None;
        }
        let stage = Stage::new(style, [b.border_box().to_f32(), b.content_box().to_f32()]);
        let score = self.animations.score(place, self.styles.base(*node, pseudo.as_ref())?, stage)?;
        // Tiene que estar ya como dice: así lo que se escribe alrededor es lo mismo que escribiría la página.
        let pose = score.pose(self.animations.now);
        let is_placed = !score.turns() || tree.transform(id) == Some(pose.matrix);
        let is_faded = !score.fades() || *style.opacity() == pose.opacity && view.stacking().layer_at(id).is_some();
        (is_placed && is_faded).then_some((id, score))
    }

    /// Ya se ha escrito: lo que no se haya podido separar de lo que tiene alrededor lo sigue moviendo la página.
    pub(super) fn share(&mut self, scores: Vec<(Place, BoxId, Arc<Score>)>, roll: &Roll) {
        let refused: HashSet<BoxId> = roll.moving().filter(|(_, is_free)| !is_free).map(|(id, _)| id).collect();
        let shared: Vec<_> = scores.into_iter().filter(|(_, id, _)| !refused.contains(id)).collect();
        let turning = shared.iter().filter(|(.., score)| score.turns()).map(|(_, id, _)| *id);
        self.shared.boxes = turning.collect();
        self.animations.carry(shared.into_iter().map(|(place, _, score)| (place, score)));
        self.shared.scores.clear();
    }

    /// Cómo se mueve una caja en el rollo que se está escribiendo.
    pub(super) fn motion_of(&self, id: BoxId) -> Option<Arc<dyn Motion>> {
        self.shared.scores.get(&id).map(|score| score.clone() as Arc<dyn Motion>)
    }

    /// Una caja va dentro de algo que mueve otro: puede estar en cualquier parte de su recorrido.
    pub(super) fn is_carried_around(&self, tree: &LayoutTree, id: BoxId) -> bool {
        !self.shared.boxes.is_empty()
            && std::iter::successors(Some(id), |id| tree.containing_block(*id))
                .any(|id| self.shared.boxes.contains(&id))
    }
}

/// La caja de un pseudoelemento. Puede estar envuelta en otras que no son de nadie.
fn pseudo_box(tree: &LayoutTree, own: BoxId, node: NodeId, pseudo: &PseudoElement) -> Option<BoxId> {
    let which = match pseudo {
        PseudoElement::Before => Pseudo::Before,
        PseudoElement::After => Pseudo::After,
        _ => return None,
    };
    let mut pending = vec![own];
    while let Some(id) = pending.pop() {
        for child in tree[id].children() {
            match tree[*child].source {
                Source::Pseudo(of, kind) if of == node && kind == which => return Some(*child),
                Source::Anonymous => pending.push(*child),
                _ => {}
            }
        }
    }
    None
}
