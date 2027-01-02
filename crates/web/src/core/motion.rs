//! El movimiento en el estado de la página: las animaciones, que cambian estilos, y los desplazamientos suaves.

use std::time::Duration;

use faro_base::{Lu, Point};
use faro_css::Device;
use faro_css::properties::Change;
use faro_css::values::{Easing, NamedEasing, ScrollBehavior};
use faro_dom::{NodeId, names};
use faro_style::Damage;

use super::{Core, StyleHost};
use crate::animation::{Animations, Notice};
use crate::ramp::{Ramp, Urge};

/// Lo más que tarda un desplazamiento suave, y lo que tarda por cada píxel antes de llegar a eso: crece con la raíz de la distancia, como en
/// Chromium.
const LONGEST_GLIDE: f64 = 720.0;
const GLIDE_PACE: f64 = 1000.0 / 60.0;

/// Un desplazamiento suave en marcha.
pub(crate) struct Glide {
    pub(super) node: NodeId,
    from: Point,
    to: Point,
    /// La hora del primer fotograma. `None` si aún no ha llegado.
    start: Option<f64>,
    duration: f64,
}

/// Algo que va poco a poco a donde ha mandado la persona. Va contado desde donde empezó: si mientras un guion lo lleva a otra parte, sigue desde ahí.
pub(crate) struct Ride {
    pub(super) node: NodeId,
    ramp: Ramp,
}

/// Lo que ha pasado en un paso del reloj.
#[derive(Default)]
pub(crate) struct Step {
    /// Animaciones con un objeto al que quizá le haya cambiado una promesa.
    pub watched: Vec<u32>,
    pub notices: Vec<Notice>,
}

impl Core {
    /// Lo que imponen las animaciones ha cambiado, y hay que recalcular a quien le toque.
    pub(super) fn pass_on_motion(&mut self) {
        self.catch_up_if_asked();
        for node in self.animations.take_touched() {
            self.styles.note_time(&self.document, node);
        }
    }

    /// Recalcula los estilos y pone en marcha lo que haya que poner.
    pub(super) fn restyle(&mut self) -> Damage {
        let host = StyleHost {
            fonts: &self.fonts,
            containers: Some(&self.containers),
            fields: Some(&self.fields),
            states: Some(&self.states),
        };
        let damage = self.styles.update_moving(&self.document, &host, &mut self.animations);
        let styles = &self.styles;
        self.animations.sweep(|(node, pseudo)| match pseudo {
            None => styles.style(*node).is_some(),
            Some(which) => styles.pseudo(*node, which).is_some(),
        });
        if damage.level > Change::None {
            self.effects = None;
            self.repaint.extend(damage.nodes.iter().map(|(node, _)| *node));
            self.forget_vectors(&damage);
        }
        damage
    }

    /// Olvida los `<svg>` a los que les afecta un cambio de estilos. Resolver uno cuesta, y con un icono dando vueltas no hay que repetir los demás.
    fn forget_vectors(&mut self, damage: &Damage) {
        self.forget_look();
        for (node, _) in &damage.nodes {
            if self.vectors.is_empty() {
                return;
            }
            let document = &self.document;
            let is_svg = |n: &NodeId| document.element(*n).is_some_and(|e| *e.namespace() == faro_dom::Namespace::Svg);
            let mut around = document.inclusive_ancestors(*node).take_while(is_svg).peekable();
            if around.peek().is_none() {
                // Lo que un dibujo hereda de fuera le cambia también el estilo a él.
                continue;
            }
            let chain: Vec<NodeId> = around.collect();
            // Lo que tiene nombre puede estar usándose en otro dibujo.
            if chain.iter().any(|n| document.attr(*n, &names::ID).is_some()) {
                self.vectors.clear();
                return;
            }
            for outer in chain {
                self.vectors.remove(&outer);
            }
        }
    }

    /// Las animaciones con los estilos al día, que es como las ve un guion.
    pub fn current_animations(&mut self) -> &mut Animations {
        self.note_changes();
        self.update_styles();
        &mut self.animations
    }

    /// Da un paso al reloj de las animaciones. `now` va en milisegundos.
    pub fn step(&mut self, now: f64) -> Step {
        if self.animations.is_empty() && !self.awaits_styles() && self.document.mutations().is_empty() {
            self.animations.now = self.animations.now.max(now);
            return Step::default();
        }
        // Lo que cambió antes de este fotograma, a la hora de antes: así no se mezcla con lo que solo cambia por el paso del tiempo.
        self.note_changes();
        self.update_styles();
        let watched = self.animations.tick(now);
        Step { watched, notices: self.animations.take_notices() }
    }

    /// Cuándo hay que dar el siguiente paso, en milisegundos. `None` si no se mueve nada.
    pub fn next_step(&self) -> Option<f64> {
        let is_moving = !self.glides.is_empty() || !self.rides.is_empty();
        if is_moving { Some(self.animations.now) } else { self.animations.next_tick() }
    }

    // ------------------------------------------------------------------ desplazamientos suaves

    fn device(&self) -> &Device {
        self.styles.device()
    }

    /// Verdadero si lo de dentro de un nodo se desplaza poco a poco cuando nadie dice cómo.
    pub fn scrolls_smoothly(&mut self, node: NodeId) -> bool {
        let root = self.document.root();
        let element = if node == root { self.document.document_element(root) } else { Some(node) };
        element.and_then(|node| self.style_of(node)).is_some_and(|s| *s.scroll_behavior() == ScrollBehavior::Smooth)
    }

    /// Empieza a mover poco a poco lo de dentro de un nodo. Si no hay que ir a ningún sitio, o si la persona prefiere que nada se mueva, lo mueve de
    /// una vez y devuelve si se ha movido.
    pub fn glide_to(&mut self, node: NodeId, to: Point) -> bool {
        self.stop_glide(node);
        self.stop_ride(node);
        self.update_layout();
        let Some(view) = &self.view else { return false };
        let is_root = node == self.document.root();
        let id = if is_root { Some(view.tree.root()) } else { view.tree.scroll_box(&self.document, node) };
        let Some(id) = id else { return false };
        // Lo que se desplaza con la ventana se apunta en el documento.
        let node = if id == view.tree.root() { self.document.root() } else { node };
        let (min, max) = view.tree.scroll_range(id);
        let clamp = |v: f32, min: Lu, max: Lu| Lu::from_f32(v).max(min).min(max).to_f32();
        let to = Point::new(clamp(to.x, min.x, max.x), clamp(to.y, min.y, max.y));
        let from = self.scroll.get(node).to_f32();
        let distance = f64::from((to.x - from.x).abs().max((to.y - from.y).abs()));
        if distance == 0.0 || self.device().reduced_motion {
            return self.scroll_node(node, to);
        }
        let duration = (distance.sqrt() * GLIDE_PACE).min(LONGEST_GLIDE);
        self.glides.push(Glide { node, from, to, start: None, duration });
        false
    }

    /// Deja donde esté lo que se estaba moviendo dentro de un nodo.
    pub fn stop_glide(&mut self, node: NodeId) {
        self.glides.retain(|glide| glide.node != node);
    }

    /// Un guion acaba de mandar lo de dentro de un nodo a otro sitio, y aún no ha dado ningún paso.
    pub(super) fn is_starting(&self, node: NodeId) -> bool {
        self.glides.iter().any(|glide| glide.node == node && glide.start.is_none())
    }

    /// Lo de dentro de un nodo se está moviendo solo.
    pub fn is_gliding(&self, node: NodeId) -> bool {
        self.glides.iter().any(|glide| glide.node == node)
    }

    /// Lleva poco a poco una caja, eso más allá de donde ya fuera.
    pub(super) fn ride(&mut self, node: NodeId, by: Point<Lu>, urge: Urge) {
        match self.rides.iter_mut().find(|ride| ride.node == node) {
            Some(ride) => ride.ramp.extend(by),
            None => {
                let ramp = Ramp::new(urge, by, self.device().device_pixel_ratio);
                self.rides.push(Ride { node, ramp });
            }
        }
    }

    /// Lo que le falta por recorrer.
    pub(super) fn left_to_ride(&self, node: NodeId) -> Point<Lu> {
        let ride = self.rides.iter().find(|ride| ride.node == node);
        ride.map_or(Point::default(), |ride| ride.ramp.left())
    }

    /// Lo de dentro de un nodo va de camino a donde ha dicho la persona.
    pub fn is_riding(&self, node: NodeId) -> bool {
        self.rides.iter().any(|ride| ride.node == node)
    }

    pub(super) fn stop_ride(&mut self, node: NodeId) {
        self.rides.retain(|ride| ride.node != node);
    }

    /// Da un paso en todos. Devuelve los nodos en los que se ha movido algo.
    pub fn step_rides(&mut self, now: Duration, every: Duration) -> Vec<NodeId> {
        let mut rides = std::mem::take(&mut self.rides);
        let mut moved = Vec::new();
        for ride in &mut rides {
            let by = ride.ramp.step(now, every);
            if self.nudge(ride.node, by) == Some(true) {
                moved.push(ride.node);
            }
        }
        rides.retain(|ride| !ride.ramp.is_over());
        self.rides = rides;
        moved
    }

    /// Avanza los desplazamientos suaves. Devuelve los nodos en los que se ha movido algo y los que han llegado.
    pub fn step_glides(&mut self, now: f64) -> (Vec<NodeId>, Vec<NodeId>) {
        let (mut moved, mut arrived) = (Vec::new(), Vec::new());
        for mut glide in std::mem::take(&mut self.glides) {
            let elapsed = (now - *glide.start.get_or_insert(now)) / glide.duration;
            let part = Easing::Named(NamedEasing::EaseInOut).evaluate(elapsed.clamp(0.0, 1.0), false) as f32;
            let at = |from: f32, to: f32| if elapsed >= 1.0 { to } else { from + (to - from) * part };
            let to = Point::new(at(glide.from.x, glide.to.x), at(glide.from.y, glide.to.y));
            if self.scroll_node(glide.node, to) {
                moved.push(glide.node);
            }
            if elapsed >= 1.0 {
                arrived.push(glide.node);
            } else {
                self.glides.push(glide);
            }
        }
        (moved, arrived)
    }
}
