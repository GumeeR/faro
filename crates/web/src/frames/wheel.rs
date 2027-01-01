//! La rueda: a qué marco le toca, y qué se mueve en él o en los que lo contienen.
//!
//! Hay dos caminos. En uno ([`Tree::wheel`]) se le pregunta a la página, que puede quedársela. En el otro la ventana ya ha movido algo de la página de la
//! pestaña ([`Tree::slope`] le dijo qué) y a la página solo se le cuenta ([`Tree::glide`]). Los dos deciden con las mismas cuentas.

use std::rc::{Rc, Weak};
use std::time::Duration;

use faro_base::Point;
use faro_dom::{NodeId, names};
use faro_js::Value;

use super::{Frame, Living, Tree};
use crate::core::{Asked, Push, Reach, Stop};
use crate::input::{Glide, Slope, Wheel, Wheeled};
use crate::js::{self, Hand};
use crate::ramp::Urge;

/// Lo que tiene que medir un marco, a lo ancho y a lo alto, para que alguien pueda poner el ratón encima. Los que solo sirven para contar visitas miden un
/// píxel.
const MIN_SIZE: f32 = 3.0;

/// De quién es la rueda mientras dura un gesto. No cambia aunque el ratón acabe encima de otra cosa. Los nodos van con su documento.
#[derive(Default)]
pub(super) struct Claim {
    gesture: u64,
    /// El elemento que la oye.
    hearer: Option<(Weak<Living>, NodeId)>,
    /// La caja que mueve.
    moves: Option<(Weak<Living>, NodeId)>,
}

impl Tree {
    /// La rueda o el panel táctil. Quien puede pararla la oye antes de que se mueva nada. Quien solo escucha, cuando ya se ha movido.
    pub fn wheel(&self, wheel: &Wheel) -> Wheeled {
        self.join_gesture(wheel);
        let (frame, element) = self.hearer(wheel.at);
        if !element.is_some_and(|element| self.may_stop_at(&frame, element)) {
            let wheeled = self.turn(&frame, wheel);
            self.tell_wheel(wheel, false);
            return wheeled;
        }
        if self.tell_wheel(wheel, true) { Wheeled::Taken } else { self.turn(&frame, wheel) }
    }

    /// Mueve lo que toque con la rueda sobre un marco: lo que ya esté moviendo el gesto, y si no, lo primero que se pueda, de dentro afuera.
    fn turn(&self, frame: &Rc<Frame>, wheel: &Wheel) -> Wheeled {
        if let Some((frame, stop)) = self.moving() {
            return self.push_in(&frame, &[stop], wheel).unwrap_or(Wheeled::Nothing);
        }
        // Lo que un marco no aprovecha lo aprovecha el de fuera, aunque él no reciba el suceso.
        for (i, frame) in self.lineage(frame).iter().enumerate() {
            if i > 0 {
                self.warn(frame, wheel);
            }
            if let Some(wheeled) = self.push_in(frame, &self.stops(frame, wheel.at), wheel) {
                return wheeled;
            }
        }
        Wheeled::Nothing
    }

    /// Empuja una de estas cajas de un marco. Ninguna respuesta si no se pueden mover, y puede que las de fuera sí.
    fn push_in(&self, frame: &Rc<Frame>, stops: &[Stop], wheel: &Wheel) -> Option<Wheeled> {
        let living = frame.living.borrow().clone()?;
        let urge = wheel.is_smooth.then_some(Urge::Wheel);
        let pushed = living.world.core.borrow_mut().push(stops, wheel.delta, urge);
        match pushed {
            Push::Moved(node) => {
                self.claim.borrow_mut().moves = Some((Rc::downgrade(&living), node));
                living.world.grip(Hand::Wheel, wheel.pause);
                // Si va poco a poco, se apunta con cada paso.
                if !wheel.is_smooth {
                    living.world.carried(node);
                }
                Some(Wheeled::Moved(frame.parent.is_none().then_some(node)))
            }
            Push::Led => Some(Wheeled::Moved(None)),
            Push::Held => Some(Wheeled::Nothing),
            Push::Nothing => None,
        }
    }

    /// Si un paso es de otro gesto, olvida de quién era el de antes.
    fn join_gesture(&self, wheel: &Wheel) {
        let mut claim = self.claim.borrow_mut();
        if wheel.gesture == 0 || claim.gesture != wheel.gesture {
            *claim = Claim { gesture: wheel.gesture, ..Claim::default() };
        }
    }

    /// Quién oye la rueda: quien haya oído el primer paso del gesto, si sigue en la página, y si no, quien esté ahora bajo el ratón.
    fn hearer(&self, at: Point) -> (Rc<Frame>, Option<NodeId>) {
        let known = self.claim.borrow().hearer.clone();
        let known = known.and_then(|(living, element)| {
            let (frame, living) = self.still(&living)?;
            living.world.core.borrow().document.is_connected(element).then_some((frame, Some(element)))
        });
        known.unwrap_or_else(|| {
            let (frame, local) = self.under(at);
            let living = frame.living.borrow().clone();
            let element = living.and_then(|living| living.world.core.borrow_mut().touched(local).element);
            (frame, element)
        })
    }

    /// La caja que está moviendo el gesto, si sigue en la página.
    fn moving(&self) -> Option<(Rc<Frame>, Stop)> {
        let (living, node) = self.claim.borrow().moves.clone()?;
        let (frame, living) = self.still(&living)?;
        let is_locked = self.is_locked(&frame);
        let stops = living.world.core.borrow_mut().stops_from(node, is_locked);
        Some((frame, stops.into_iter().find(|stop| stop.node == node)?))
    }

    /// El marco de un documento, si sigue siendo el que tiene.
    fn still(&self, living: &Weak<Living>) -> Option<(Rc<Frame>, Rc<Living>)> {
        let living = living.upgrade()?;
        let frame = self.frame(living.world.place.frame.id)?;
        let is_same = frame.living.borrow().as_ref().is_some_and(|now| Rc::ptr_eq(now, &living));
        is_same.then_some((frame, living))
    }

    /// Lo que movería la rueda en un punto de la pestaña, y si hay que preguntarlo.
    pub fn slope(&self, at: Point) -> Slope {
        let (frame, local) = self.under(at);
        let element = {
            let Some(living) = frame.living.borrow().clone() else { return Slope::default() };
            living.world.core.borrow_mut().touched(local).element
        };
        let lineage = self.lineage(&frame);
        // De lo que se mueve dentro de un marco solo sabe él: se dibuja como una imagen.
        if lineage[..lineage.len() - 1].iter().any(|frame| !self.stops(frame, at).is_empty()) {
            return Slope { chain: Vec::new(), asks: true };
        }
        let stops = self.stops(&self.top(), at);
        // La ventana decide con lo que hay en el rollo. Si no es lo mismo que sabe la página, movería otra cosa.
        let is_known = self.top().living.borrow().as_ref().is_none_or(|top| top.world.core.borrow().is_rolled(&stops));
        let asks = !is_known || element.is_some_and(|element| self.may_stop_at(&frame, element));
        Slope { chain: stops.iter().map(|stop| stop.node).collect(), asks }
    }

    /// Alguna función de un documento puede parar la rueda si se mueve encima de un elemento suyo.
    fn may_stop_at(&self, frame: &Frame, element: NodeId) -> bool {
        let Some(living) = frame.living.borrow().clone() else { return false };
        // Con el montón ocupado no se puede mirar, y lo prudente es preguntar.
        self.enter(&living, |ctx, world| js::may_stop_at(ctx, world, element)).unwrap_or(true)
    }

    /// En algún sitio de la pestaña hay que preguntarle a la página antes de mover nada.
    pub fn asks_somewhere(&self) -> bool {
        self.asks_in(&self.top())
    }

    /// Dónde hay que preguntar en el documento de la pestaña.
    pub(super) fn asked(&self) -> Asked {
        let top = self.top();
        let Some(living) = top.living.borrow().clone() else { return Asked::default() };
        let (window, nodes) = js::stoppers(&living.world);
        if window {
            return Asked { everywhere: true, ..Asked::default() };
        }
        let frames: Vec<NodeId> = self.felt_frames(&top).filter_map(|child| child.owner.get()).collect();
        living.world.core.borrow().ask_at(nodes.chain(frames))
    }

    /// En cualquier sitio de la pestaña hay que preguntar, porque lo dice la ventana, el documento o `<body>`.
    pub fn asks_everywhere(&self) -> bool {
        self.asked().everywhere
    }

    /// Los marcos de un documento que aprovecharían la rueda, o que la escuchan.
    fn felt_frames(&self, frame: &Frame) -> impl Iterator<Item = Rc<Frame>> {
        // Encima de los que están lejos no se puede poner el ratón sin que antes se vuelva a dibujar la página.
        let is_reachable = |child: &Rc<Frame>| {
            let size = child.size.get();
            size.width >= MIN_SIZE && size.height >= MIN_SIZE && child.reach.get() != Reach::Far
        };
        let is_felt = |child: &Rc<Frame>| {
            let is_locked = self.is_locked(child);
            let living = child.living.borrow().clone();
            living.is_some_and(|living| living.world.core.borrow().has_stops(is_locked)) || self.asks_in(child)
        };
        let children = frame.children.borrow();
        let felt: Vec<_> = children.iter().filter(|child| is_reachable(child) && is_felt(child)).cloned().collect();
        felt.into_iter()
    }

    fn asks_in(&self, frame: &Frame) -> bool {
        let Some(living) = frame.living.borrow().clone() else { return false };
        js::may_stop_somewhere(&living.world) || self.felt_frames(frame).next().is_some()
    }

    /// La ventana mueve algo de la página. Se entera igual, pero no lo puede parar, y cuando la oye ya se ha movido. Devuelve `false` si es la página la
    /// que lo está llevando a otro sitio.
    pub fn glide(&self, glide: &Glide) -> bool {
        let Some(living) = self.top().living.borrow().clone() else { return true };
        let world = &living.world;
        let has_moved = match &glide.wheel {
            Some(wheel) => {
                world.grip(Hand::Wheel, wheel.pause);
                world.core.borrow_mut().shift(glide.node, glide.by, wheel.is_smooth)
            }
            None => world.core.borrow_mut().follow(glide.node, glide.by),
        };
        if has_moved {
            world.carried(glide.node);
        }
        if let Some(wheel) = &glide.wheel {
            self.join_gesture(wheel);
            self.claim.borrow_mut().moves = Some((Rc::downgrade(&living), glide.node));
            let (frame, _) = self.hearer(wheel.at);
            for outer in self.lineage(&frame).iter().skip(1) {
                self.warn(outer, wheel);
            }
            self.tell_wheel(wheel, false);
        }
        !world.core.borrow().is_gliding(glide.node)
    }

    /// La persona deja de mover con esa mano lo que estuviera moviendo, salvo que antes de eso siga.
    pub fn lift(&self, hand: Hand, after: Duration) {
        for frame in self.all() {
            if let Some(living) = &*frame.living.borrow() {
                living.world.lift(hand, after);
            }
        }
    }

    /// Le cuenta la rueda a quien la oye, que lo seguirá haciendo hasta que acabe el gesto. Devuelve si la ha parado.
    fn tell_wheel(&self, wheel: &Wheel, is_cancelable: bool) -> bool {
        let (frame, element) = self.hearer(wheel.at);
        let living = frame.living.borrow().as_ref().map(Rc::downgrade);
        self.claim.borrow_mut().hearer = living.zip(element);
        self.tell_frame(&frame, element, wheel, is_cancelable)
    }

    /// Se va a mover algo de un marco, pero la rueda la oye uno de los de dentro. Aquí solo se cierra lo que estorbe.
    fn warn(&self, frame: &Rc<Frame>, wheel: &Wheel) {
        self.tell_frame(frame, None, wheel, false);
    }

    fn tell_frame(&self, frame: &Rc<Frame>, element: Option<NodeId>, wheel: &Wheel, is_cancelable: bool) -> bool {
        let (local, delta, notches) = (self.local(frame, wheel.at), wheel.delta, wheel.notches);
        let numbers = [local.x, local.y, delta.x, delta.y, notches.x, notches.y].map(|v| Value::from(f64::from(v)));
        let told = self.tell_with(frame, "wheel", |ctx, world| {
            let mut args = vec![world.object_or_null(ctx, element)];
            args.extend(numbers);
            args.extend([wheel.modifiers.bits().into(), is_cancelable.into()]);
            args
        });
        told.to_boolean()
    }

    /// El camino de la rueda en un punto de la pestaña, dentro de un documento.
    fn stops(&self, frame: &Rc<Frame>, at: Point) -> Vec<Stop> {
        let Some(living) = frame.living.borrow().clone() else { return Vec::new() };
        let (local, is_locked) = (self.local(frame, at), self.is_locked(frame));
        living.world.core.borrow_mut().stops_at(local, is_locked)
    }

    /// Su `<iframe>` dice que la persona no mueve lo de dentro, con `scrolling=no`.
    pub fn is_locked(&self, frame: &Frame) -> bool {
        let (Some(parent), Some(owner)) = (self.parent(frame), frame.owner.get()) else { return false };
        let Some(outer) = parent.living.borrow().clone() else { return false };
        let Ok(core) = outer.world.core.try_borrow() else { return false };
        let how = core.document.attr(owner, &names::SCROLLING).map(str::trim);
        how.is_some_and(|how| ["no", "off", "noscroll"].iter().any(|no| how.eq_ignore_ascii_case(no)))
    }
}
