//! La mesa de una pestaña: lo que comparten la ventana, la página y el pintor.
//!
//! - La **página** deja lo que se ve de ella y lo que hay alrededor ([`Written`]), por dónde va cada caja con barra y qué movería la rueda bajo el ratón.
//! - La **ventana** empuja las cajas sin esperar a nadie, avisa de que ha recogido lo dibujado y dice si la pestaña se ve.
//! - El **pintor** duerme aquí hasta que hay algo que dibujar y le toca: tiene un visto bueno, que gasta con cada dibujo y vuelve con el refresco
//!   siguiente de la pantalla ([`Pace`]). Mientras se desliza, primero es lo que se mueve: ver [`Inside::hold`].
//!
//! Lo que se anima solo con transformaciones u opacidad va en el rollo con cómo está a cada hora: mientras haya algo así a la vista, el pintor lo dibuja en
//! cada refresco sin que nadie se lo pida ([`Desk::stir`]).
//!
//! Lo que pide una muesca de la rueda no se mueve de golpe: lo lleva el pintor, un paso por refresco ([`Ride`]).
//!
//! El cerrojo es corto: con él echado no se dibuja, no se espera y no se suelta nada grande. Aquí solo duerme el pintor, y solo se le despierta si tiene
//! trabajo. A la página se la avisa por su canal, y a la ventana con un [`Report`](super::Report). Lo único que se manda con el cerrojo echado es lo que se
//! ha movido: lo mueven dos hilos, y a la página tiene que llegarle en el orden de sus números.

use std::sync::{Arc, Condvar, Mutex, MutexGuard, PoisonError};
use std::time::{Duration, Instant};

use faro_base::{Lu, Point};
use faro_dom::NodeId;
use faro_paint::{Roll, Scroller};
use faro_web::{Caret, Ramp, Slope, Urge};

use super::course::{Course, Pushed};
use super::pace::{Pace, Tempo};

/// Lo que se espera desde el último dibujo para soltar la memoria que no se está viendo.
const QUIET: Duration = Duration::from_secs(1);
/// Lo que puede pasar entre dos movimientos seguidos sin que se dé por acabado: tres refrescos de una pantalla corriente.
const SLIDE: Duration = Duration::from_millis(50);
/// Con cuánto adelanto tiene que recoger la ventana un dibujo para que se vea en el refresco siguiente.
const LEAD: Duration = Duration::from_millis(2);

/// Lo que escribe la página. No cambia: si hay algo nuevo, se escribe otro.
pub(super) struct Written {
    pub roll: Roll,
    /// Desde cuándo cuenta las horas.
    pub born: Instant,
    /// Píxeles de la pantalla por cada uno de la página.
    pub scale: f32,
    /// Lo que mide en la pantalla.
    pub size: (u32, u32),
    /// Puntos por cada píxel de la página.
    pub zoom: f32,
    /// El nodo de la ventana, y a qué altura iba.
    pub window: NodeId,
    pub top: f32,
    /// Lo que mide de alto la página y lo que se ve de ella.
    pub heights: (f32, f32),
}

impl Written {
    /// Lo que se ve a una hora.
    pub fn at(&self, now: Instant) -> Roll {
        self.roll.at(now.saturating_duration_since(self.born).as_secs_f64() * 1000.0)
    }
}

/// Lo que movería la rueda en un punto de la pestaña.
pub(super) struct Hint {
    /// En puntos.
    pub at: Point,
    /// Hasta qué empujón había atendido la página al mirarlo. Si después ha habido más, ahí ya hay otra cosa.
    pub heard: u64,
    pub slope: Slope,
}

/// Lo que le toca al pintor.
pub(super) enum Task {
    Paint(Job),
    /// Hace un rato que no cambia nada: que suelte la memoria que no se está viendo.
    Trim,
    /// La pestaña ha dejado de verse: que suelte lo que ocupa.
    Rest,
    /// Algo va tan despacio que en este refresco no se nota. En el siguiente se verá.
    Pass,
    End,
}

/// Algo que dibujar.
pub(super) struct Job {
    pub written: Arc<Written>,
    /// A qué hora hay que poner lo que se mueve solo.
    pub hour: Instant,
    /// Por dónde va cada caja, en píxeles enteros de la pantalla.
    pub places: Vec<Point<Lu>>,
    /// Dónde estaba el cursor al escribirlo.
    pub caret: Option<Caret>,
    /// La ventana no tiene nada de esta pestaña, así que hay que dárselo entero.
    pub is_lost: bool,
    /// La página estaba esperando a que se cogiera para escribir más.
    pub is_awaited: bool,
}

/// Una caja con barra, o la ventana, y el número de su página: los nodos de una no valen en otra.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(crate) struct Handle {
    pub page: u64,
    pub node: NodeId,
}

/// Una caja que va poco a poco a donde ha dicho una muesca de la rueda. Se cuenta desde donde estaba: si mientras la página la recoloca, sigue desde ahí.
struct Ride {
    node: NodeId,
    ramp: Ramp,
}

/// A quién se le cuenta lo que se ha movido: qué caja, el número del empujón y cuánto.
pub(super) type Teller<'a> = &'a dyn Fn(Handle, u64, Point<Lu>);

/// Quién mueve lo que pide la rueda.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(crate) enum Mover {
    /// La ventana, esta caja.
    Window(Handle),
    /// La página, que además tiene que decir si se la queda.
    Asked,
    /// La página, sin más.
    Page,
}

pub(super) struct Desk {
    inside: Mutex<Inside>,
    /// Hay trabajo para el pintor.
    bell: Condvar,
    pace: Arc<Pace>,
}

/// Un dibujo que va de camino a la ventana. Al soltarlo, porque lo ha recogido o porque ya no lo quiere nadie, se puede hacer otro: si la ventana está
/// ocupada, no se amontonan.
pub(crate) struct Delivery(Arc<Desk>);

impl Drop for Delivery {
    fn drop(&mut self) {
        self.0.with(|inside| (inside.is_on_way, inside.takes) = (false, inside.spent.elapsed()));
    }
}

struct Inside {
    /// Desde cuándo se cuentan las horas de lo que va poco a poco.
    born: Instant,
    is_shown: bool,
    is_over: bool,
    /// El pintor ha fallado.
    is_broken: bool,
    /// Qué página hay, contando desde que se abrió la pestaña. Los nodos de una no valen en otra.
    page: u64,
    /// Lo último que se ha escrito, y qué página lo hizo: al ir a otra se sigue viendo hasta que la nueva escriba algo.
    written: Option<Arc<Written>>,
    author: u64,
    course: Course,
    rides: Vec<Ride>,
    caret: Option<Caret>,
    /// El pintor aún no lo ha cogido, y la página está esperando a que lo haga.
    is_untaken: bool,
    is_awaited: bool,
    /// Alguna caja va por otro sitio, la haya movido la ventana o la página, y no se ha dibujado.
    is_moved: bool,
    /// La página ha cambiado otra cosa que no se ha dibujado.
    is_new: bool,
    /// Algo de lo que se ve se mueve solo, y en este refresco ya está en otro sitio.
    is_stirring: bool,
    /// Cuándo empezará a moverse lo que todavía no lo hace.
    stirs: Option<Instant>,
    /// La ventana está tapada: lo que se mueve solo no lo ve nadie.
    is_covered: bool,
    /// Cuándo se dibujó por última vez algo movido.
    slid: Option<Instant>,
    /// El visto bueno: en este refresco aún no se ha dibujado nada.
    is_open: bool,
    /// Cuándo se gastó por última vez.
    spent: Instant,
    /// La ventana no ha recogido el último dibujo.
    is_on_way: bool,
    /// Lo que pasó desde que se empezó el último hasta que lo recogió.
    takes: Duration,
    /// Cuándo hay que soltar la memoria que no se esté viendo.
    trim: Option<Instant>,
    /// La ventana no tiene lo último que se le dio.
    is_lost: bool,
    /// Ha dejado de verse, y el pintor aún no ha soltado lo suyo.
    must_rest: bool,
    hint: Option<Hint>,
    /// Hay que preguntarle a la página antes de mover nada, sea donde sea. Si no, dónde hay que hacerlo lo dice el rollo.
    asks_everywhere: bool,
}

impl Inside {
    /// Lo escrito, si es de la página que hay.
    fn current(&self) -> Option<&Arc<Written>> {
        self.written.as_ref().filter(|_| self.author == self.page)
    }

    /// Un paso de la rueda en la página que se ve, y su escala. Nada si la caja es de otra.
    fn asked(&self, handle: Handle, delta: Point) -> Option<(Point<Lu>, f32)> {
        let written = self.current().filter(|_| handle.page == self.page)?;
        Some((on_page(delta, written.zoom), written.scale))
    }

    /// La caja que se mueve de una cadena, si puede hacerlo la ventana.
    fn pick(&self, chain: impl IntoIterator<Item = NodeId>, by: Point<Lu>) -> Mover {
        let node = self.course.choose(chain, by);
        node.map_or(Mover::Page, |node| Mover::Window(Handle { page: self.page, node }))
    }

    fn has_work(&self) -> bool {
        let can_paint = self.is_open && !self.is_on_way;
        let is_stale = self.is_moved || self.is_new || !self.rides.is_empty() || self.is_stirring && !self.is_covered;
        self.is_over || self.must_rest || is_stale && self.written.is_some() && can_paint
    }

    /// Hasta cuándo puede esperar lo que ha cambiado la página. Al deslizar, con cada refresco llega un paso: si la página cambia algo un poco antes y se
    /// dibuja enseguida, el paso se queda para el refresco siguiente, y eso se nota en los dedos. Se espera a que llegue, y van juntos, o hasta que falte lo
    /// justo para verse en el mismo refresco que si no se hubiera esperado.
    fn hold(&self, tempo: Tempo) -> Option<Instant> {
        let last = tempo.last.unwrap_or(self.spent + tempo.patience);
        let is_sliding = self.slid.is_some_and(|slid| last < slid + SLIDE);
        (is_sliding && !self.is_moved && self.rides.is_empty())
            .then(|| last + tempo.every.saturating_sub(self.takes + LEAD))
    }

    /// Hasta cuándo se puede dormir si no avisa nadie. Mientras falta el visto bueno siempre hay una hora, así que lo que llegue entonces no tiene que
    /// despertar al pintor.
    fn deadline(&self, tempo: Tempo) -> Option<Instant> {
        let opens = (!self.is_open).then(|| self.spent + tempo.patience);
        let hold = self.hold(tempo).filter(|_| self.has_work());
        let stirs = self.stirs.filter(|_| !self.is_covered);
        [opens, hold, stirs, self.trim].into_iter().flatten().min()
    }

    /// Da el paso de este refresco en todo lo que va poco a poco, y lo cuenta.
    fn step_rides(&mut self, now: Instant, tempo: Tempo, tell: Teller<'_>) {
        let (seen, page) = (tempo.next(now).saturating_duration_since(self.born), self.page);
        let Inside { rides, course, is_moved, .. } = self;
        rides.retain_mut(|ride| {
            let (pushed, is_seen) = course.push(ride.node, ride.ramp.step(seen, tempo.every));
            *is_moved |= is_seen;
            let Pushed::By(number, by) = pushed else { return false };
            if by != Point::default() {
                tell(Handle { page, node: ride.node }, number, by);
            }
            !ride.ramp.is_over()
        });
    }

    fn task(&mut self, now: Instant, tempo: Tempo, tell: Teller<'_>) -> Option<Task> {
        if self.is_over {
            return Some(Task::End);
        }
        if std::mem::take(&mut self.must_rest) {
            self.trim = None;
            return Some(Task::Rest);
        }
        // Un refresco que no llega no deja nada sin dibujar.
        self.is_open |= now >= self.spent + tempo.patience;
        self.is_stirring |= !self.is_covered && self.stirs.take_if(|at| *at <= now).is_some();
        if !self.has_work() || self.hold(tempo).is_some_and(|until| now < until) {
            return self.trim.take_if(|at| *at <= now).map(|_| Task::Trim);
        }
        let written = self.written.clone()?;
        self.step_rides(now, tempo, tell);
        (self.is_open, self.spent) = (false, now);
        if !self.is_moved && !self.is_new && !self.is_stirring {
            return Some(Task::Pass);
        }
        self.slid = if self.is_moved { Some(now) } else { self.slid };
        (self.is_moved, self.is_new, self.is_untaken) = (false, false, false);
        (self.is_stirring, self.stirs) = (false, None);
        Some(Task::Paint(Job {
            written,
            hour: tempo.hour(now),
            places: self.course.shown(),
            caret: self.caret,
            is_lost: std::mem::take(&mut self.is_lost),
            is_awaited: std::mem::take(&mut self.is_awaited),
        }))
    }
}

impl Desk {
    pub fn new(is_shown: bool, pace: Arc<Pace>) -> Desk {
        Desk {
            inside: Mutex::new(Inside {
                born: Instant::now(),
                is_shown,
                is_over: false,
                is_broken: false,
                page: 0,
                written: None,
                author: 0,
                course: Course::default(),
                rides: Vec::new(),
                caret: None,
                is_untaken: false,
                is_awaited: false,
                is_moved: false,
                is_new: false,
                is_stirring: false,
                stirs: None,
                is_covered: false,
                slid: None,
                is_open: true,
                spent: Instant::now(),
                is_on_way: false,
                takes: Duration::ZERO,
                trim: None,
                is_lost: false,
                must_rest: false,
                hint: None,
                asks_everywhere: true,
            }),
            bell: Condvar::new(),
            pace,
        }
    }

    /// Si alguien falló con esto en la mano, lo que hay sigue siendo cierto: cada cambio se hace entero.
    fn lock(&self) -> MutexGuard<'_, Inside> {
        self.inside.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// Cambia algo y, si con eso el pintor tiene trabajo, lo despierta. Lo que devuelva `change` se suelta ya sin el cerrojo.
    fn with<T>(&self, change: impl FnOnce(&mut Inside) -> T) -> T {
        let mut inside = self.lock();
        let out = change(&mut inside);
        let has_work = inside.has_work();
        drop(inside);
        if has_work {
            self.bell.notify_one();
        }
        out
    }

    // ------------------------------------------------------------------ la página

    /// El pintor ya ha cogido lo último, así que se puede escribir más. Si no, avisa a la página en cuanto lo haga.
    pub fn is_ready(&self) -> bool {
        let mut inside = self.lock();
        inside.is_awaited = inside.is_untaken;
        !inside.is_untaken
    }

    /// Deja lo que se acaba de escribir, con cada caja por donde va y el cursor donde está. `heard` es el último empujón que ha atendido la página.
    pub fn write(&self, written: Written, told: &[Point<Lu>], heard: u64, caret: Option<Caret>) {
        let written = Arc::new(written);
        self.lay(written.clone(), written.roll.scrollers(), told, heard, caret);
    }

    fn lay(&self, written: Arc<Written>, scrollers: &[Scroller], told: &[Point<Lu>], heard: u64, caret: Option<Caret>) {
        // Lo que se cambia se suelta fuera, y también lo nuevo si ha llegado tarde: la ventana ya no enseña la pestaña.
        drop(self.with(|inside| {
            if !inside.is_shown {
                return Some(written);
            }
            inside.is_moved |= inside.course.renew(scrollers, written.scale, told, heard);
            (inside.author, inside.caret) = (inside.page, caret);
            (inside.is_new, inside.is_untaken) = (true, true);
            inside.written.replace(written)
        }));
    }

    /// Lo escrito vale, pero la página va por aquí. El cursor, si ha cambiado de sitio.
    pub fn move_to(&self, told: &[Point<Lu>], heard: u64, caret: Option<Option<Caret>>) {
        // Se guarda donde estaría al escribir el rollo, que es desde donde se mueve. Eso es recorrerlo, y se hace sin el cerrojo: solo escribe la página,
        // que es quien está aquí.
        let caret = caret.map(|caret| {
            let caret = caret?;
            let (written, places) = {
                let inside = self.lock();
                (inside.current()?.clone(), inside.course.snapped(told))
            };
            Some(Caret { rect: caret.rect.translate(-shift_of(&written.roll, &caret, &places)), ..caret })
        });
        self.with(|inside| {
            // Lo que se ve es aún de la página anterior.
            if inside.current().is_none() {
                return;
            }
            inside.is_moved |= inside.course.hear(told, heard);
            if let Some(caret) = caret {
                inside.is_new |= inside.caret != caret;
                inside.caret = caret;
            }
        });
    }

    /// A una caja la lleva ya la página a otro sitio, así que lo que le quede de una muesca sobra.
    pub fn halt(&self, handle: Handle) {
        let mut inside = self.lock();
        if handle.page == inside.page {
            inside.rides.retain(|ride| ride.node != handle.node);
        }
    }

    /// Hay otra página: devuelve su número. Lo de la anterior se sigue viendo, y donde está, hasta que esta escriba algo.
    pub fn turn_page(&self) -> u64 {
        self.with(|inside| {
            inside.page += 1;
            inside.course.settle();
            inside.rides.clear();
            (inside.hint, inside.asks_everywhere, inside.slid) = (None, true, None);
            inside.page
        })
    }

    /// Qué movería la rueda bajo el ratón, y si hay que preguntar sea donde sea.
    pub fn publish(&self, hint: Option<Hint>, asks_everywhere: bool) {
        let mut inside = self.lock();
        inside.asks_everywhere = asks_everywhere;
        if hint.is_some() {
            inside.hint = hint;
        }
    }

    /// El pintor ha fallado, y la pestaña no puede seguir.
    pub fn is_broken(&self) -> bool {
        self.lock().is_broken
    }

    // ------------------------------------------------------------------ el pintor

    /// Espera a que haya algo que hacer. Lo que haya que dibujar gasta el visto bueno: después hay que llamar a [`spend`](Desk::spend), a
    /// [`keep`](Desk::keep) o, si no se nota nada, a [`pass`](Desk::pass).
    pub fn wait(&self, tell: Teller<'_>) -> Task {
        let mut inside = self.lock();
        loop {
            let (now, tempo) = (Instant::now(), self.pace.tempo());
            if let Some(task) = inside.task(now, tempo, tell) {
                return task;
            }
            inside = match inside.deadline(tempo) {
                Some(until) => {
                    let left = until.saturating_duration_since(now);
                    self.bell.wait_timeout(inside, left).unwrap_or_else(PoisonError::into_inner).0
                }
                None => self.bell.wait(inside).unwrap_or_else(PoisonError::into_inner),
            };
        }
    }

    /// Se va a dibujar. Lo que se devuelve va con el dibujo a la ventana.
    pub fn spend(self: &Arc<Self>) -> Delivery {
        {
            let mut inside = self.lock();
            (inside.is_on_way, inside.trim) = (true, Some(inside.spent + QUIET));
        }
        self.pace.spend(self);
        Delivery(self.clone())
    }

    /// Cuándo hay que volver a dibujar algo que se mueve solo: una hora que ya ha pasado si no para. Se dice después de coger cada dibujo, y vale para ese.
    pub fn stir(&self, next: Option<Instant>, hour: Instant) {
        let mut inside = self.lock();
        // Si mientras tanto ha dejado de verse, ya no hay nada que mover.
        if inside.is_shown {
            inside.is_stirring = next.is_some_and(|next| next <= hour);
            inside.stirs = next.filter(|next| *next > hour);
        }
    }

    /// No había nada distinto que dibujar, así que el visto bueno sigue valiendo. Si algo se mueve poco a poco, para el refresco siguiente.
    pub fn keep(self: &Arc<Self>) {
        let is_still = {
            let inside = self.lock();
            inside.rides.is_empty() && !inside.is_stirring
        };
        if is_still { self.open() } else { self.pass() }
    }

    /// En este refresco ya no se dibuja nada.
    pub fn pass(self: &Arc<Self>) {
        self.pace.spend(self);
    }

    /// No se ha podido dibujar: hay que volver a intentarlo, con el refresco siguiente.
    pub fn retry(&self) {
        self.with(|inside| inside.is_new = true);
    }

    /// Se puede dibujar otra vez.
    pub(super) fn open(&self) {
        self.with(|inside| inside.is_open = true);
    }

    /// No puede seguir dibujando.
    pub fn break_down(&self) {
        self.with(|inside| (inside.is_broken, inside.is_over) = (true, true));
    }

    // ------------------------------------------------------------------ la ventana

    /// La pestaña se ve o deja de verse.
    pub fn show(&self, is_shown: bool) {
        drop(self.with(|inside| {
            let has_left = inside.is_shown && !is_shown;
            inside.is_shown = is_shown;
            inside.is_lost = true;
            if !has_left {
                return None;
            }
            inside.course.clear();
            inside.rides.clear();
            (inside.is_moved, inside.is_new, inside.is_untaken, inside.is_awaited) = (false, false, false, false);
            (inside.caret, inside.hint, inside.slid, inside.must_rest) = (None, None, None, true);
            (inside.is_stirring, inside.stirs) = (false, None);
            inside.written.take()
        }));
    }

    /// La ventana está tapada o ha dejado de estarlo.
    pub fn cover(&self, is_covered: bool) {
        self.with(|inside| inside.is_covered = is_covered);
    }

    /// La pestaña se ha acabado.
    pub fn close(&self) {
        self.with(|inside| inside.is_over = true);
    }

    /// Quién mueve lo que pide la rueda en un punto de la pestaña, los dos en puntos. Con `is_asked`, a la página ya se le ha preguntado en este gesto.
    pub fn mover(&self, at: Point, delta: Point, is_asked: bool) -> Mover {
        let inside = self.lock();
        let Some(written) = inside.current() else { return Mover::Page };
        let by = on_page(delta, written.zoom);
        let hint = inside.hint.as_ref().filter(|hint| {
            let away = at - hint.at;
            hint.heard >= inside.course.last() && away.x.abs().max(away.y.abs()) < 1.0
        });
        let asks = hint.map_or(inside.asks_everywhere, |hint| hint.slope.asks);
        if asks && !is_asked {
            return Mover::Asked;
        }
        if let Some(hint) = hint {
            return inside.pick(hint.slope.chain.iter().copied(), by);
        }
        // La página está ocupada, y de este sitio no ha dicho nada. Lo que hay ahí está en el rollo, y buscarlo es recorrerlo: sin el cerrojo.
        let (written, page, places) = (written.clone(), inside.page, inside.course.shown());
        drop(inside);
        let at = Point::new(at.x / written.zoom, at.y / written.zoom);
        let roll = written.at(Instant::now());
        if !is_asked && roll.asks(&places, at) {
            return Mover::Asked;
        }
        let chain = chain_at(&roll, &places, at);
        let inside = self.lock();
        if inside.page == page { inside.pick(chain, by) } else { Mover::Page }
    }

    /// Mueve una caja lo que se pueda de un paso de la rueda, en puntos, y lo cuenta. Lo que fuera poco a poco a otro sitio se queda donde esté.
    pub fn push(&self, handle: Handle, delta: Point, tell: Teller<'_>) -> Pushed {
        self.with(|inside| {
            let Some((by, _)) = inside.asked(handle, delta) else { return Pushed::Gone };
            let (pushed, is_seen) = inside.course.push(handle.node, by);
            if let Pushed::By(number, by) = pushed {
                if by != Point::default() {
                    inside.rides.retain(|ride| ride.node != handle.node);
                }
                tell(handle, number, by);
            }
            inside.is_moved |= is_seen;
            pushed
        })
    }

    /// Lo mismo poco a poco, y contando desde donde fuera a acabar. Se cuenta ya, aunque aún no se haya movido nada: los pasos los dará el pintor.
    pub fn ride(&self, handle: Handle, delta: Point, tell: Teller<'_>) -> Pushed {
        self.with(|inside| {
            let Some((by, scale)) = inside.asked(handle, delta) else { return Pushed::Gone };
            let ride = inside.rides.iter_mut().find(|ride| ride.node == handle.node);
            let ahead = ride.as_ref().map_or(Point::default(), |ride| ride.ramp.left());
            let pushed = inside.course.try_push(handle.node, ahead, by);
            if let Pushed::By(number, by) = pushed {
                match ride {
                    _ if by == Point::default() => {}
                    Some(ride) => ride.ramp.extend(by),
                    None => {
                        let ramp = Ramp::new(Urge::Wheel, by, scale);
                        inside.rides.push(Ride { node: handle.node, ramp });
                    }
                }
                tell(handle, number, Point::default());
            }
            pushed
        })
    }
}

fn on_page(delta: Point, zoom: f32) -> Point<Lu> {
    Point::new(Lu::from_f32_round(delta.x / zoom), Lu::from_f32_round(delta.y / zoom))
}

/// Las cajas con barra que hay en un punto de la página, de dentro afuera.
fn chain_at(roll: &Roll, places: &[Point<Lu>], at: Point) -> Vec<NodeId> {
    let scrollers = roll.scrollers();
    let first = roll.under(places, at);
    // La de fuera va siempre antes.
    let chain = std::iter::successors(first, |i| scrollers[*i].parent.filter(|parent| parent < i));
    chain.map(|i| scrollers[i].node).collect()
}

/// La caja con la que se mueve un cursor.
pub(super) fn box_of(roll: &Roll, caret: &Caret) -> Option<usize> {
    let node = caret.scroller?;
    roll.scrollers().iter().position(|scroller| scroller.node == node)
}

/// Cuánto se ha movido un cursor desde que se escribió el rollo, con las cajas por ahí.
pub(super) fn shift_of(roll: &Roll, caret: &Caret, places: &[Point<Lu>]) -> Point {
    box_of(roll, caret).map_or(Point::default(), |i| roll.shift(i, places))
}

#[cfg(test)]
pub(super) mod tests {
    use std::cell::RefCell;
    use std::sync::atomic::{AtomicU64, Ordering};
    use std::sync::mpsc::{Receiver, channel};
    use std::time::Duration;

    use faro_base::{Color, Rect, Rng};
    use faro_paint::DisplayList;
    use faro_web::Glide;

    use super::super::course::tests::{at, nodes, scroller};
    use super::super::pace::tests::Screen;
    use super::super::{Command, Line};
    use super::*;

    /// Lo que escribiría una página de 400 por 300.
    fn page(window: NodeId, zoom: f32) -> Arc<Written> {
        Arc::new(Written {
            roll: Roll::fixed(DisplayList::empty()),
            born: Instant::now(),
            scale: zoom,
            size: (400, 300),
            zoom,
            window,
            top: 0.0,
            heights: (1300.0, 300.0),
        })
    }

    /// Una pestaña sin hilos, para probar lo que hace la ventana con ella: lo que se le dice a la página se queda en el canal.
    pub(crate) struct Still {
        pub line: Line,
        pub commands: Receiver<Command>,
        pub window: NodeId,
        pub inner: NodeId,
    }

    impl Still {
        pub fn new() -> Still {
            let ((desk, window, inner), (sender, commands)) = (laid(1.0), channel());
            Still {
                line: Line { sender, hurry: Arc::default(), told: Arc::default(), desk: Arc::new(desk) },
                commands,
                window,
                inner,
            }
        }

        /// La página cuenta qué hay en un punto: la caja y, detrás, la ventana.
        pub fn say(&self, place: Point, asks: bool) {
            say(&self.line.desk, place, &[self.inner, self.window], asks);
        }

        /// A qué altura van la ventana y la caja.
        pub fn places(&self) -> [i32; 2] {
            let places = self.line.desk.lock().course.shown();
            [places[0].y.round(), places[1].y.round()]
        }

        /// Hace de pintor el tiempo justo para que llegue a su sitio lo que vaya poco a poco.
        pub fn settle(&self) {
            let (line, start) = (&self.line, Instant::now());
            let tell = |handle: Handle, number, by| {
                line.tell(Command::Glided(handle.page, number, Glide { wheel: None, node: handle.node, by }));
            };
            for i in 0..20 {
                line.desk.open();
                line.desk.lock().task(start + TEMPO.every * i, TEMPO, &tell);
            }
        }

        /// Va a otra página igual.
        pub fn turn_page(&self) {
            let desk = &self.line.desk;
            desk.turn_page();
            let boxes = [scroller(self.window, None, at(0, 1000)), scroller(self.inner, Some(0), at(0, 200))];
            desk.lay(page(self.window, 1.0), &boxes, &[], 0, None);
        }
    }

    /// Lo que se espera a un refresco en estas pruebas.
    const WAIT: Duration = Duration::from_millis(100);
    const TEMPO: Tempo = Tempo { every: Duration::from_millis(16), last: None, patience: WAIT };

    /// Una mesa con una página que tiene una ventana con 1000 de recorrido y, dentro, una caja con 200.
    fn laid(zoom: f32) -> (Desk, NodeId, NodeId) {
        let ([window, inner], desk) = (nodes(), Desk::new(true, Arc::default()));
        let scrollers = [scroller(window, None, at(0, 1000)), scroller(inner, Some(0), at(0, 200))];
        desk.lay(page(window, zoom), &scrollers, &[], 0, None);
        (desk, window, inner)
    }

    fn say(desk: &Desk, place: Point, chain: &[NodeId], asks: bool) {
        let heard = desk.lock().course.last();
        let slope = Slope { chain: chain.to_vec(), asks };
        desk.publish(Some(Hint { at: place, heard, slope }), asks);
    }

    fn nobody(_: Handle, _: u64, _: Point<Lu>) {}

    /// Empuja una caja sin que se le cuente a nadie.
    fn push(desk: &Desk, handle: Handle, by: Point) -> Pushed {
        desk.push(handle, by, &nobody)
    }

    /// Lo que haría el pintor a esa hora.
    fn task(desk: &Desk, now: Instant) -> Option<Task> {
        desk.lock().task(now, TEMPO, &nobody)
    }

    /// Lo que hay que dibujar, con la pantalla recién refrescada.
    fn job(desk: &Desk) -> Job {
        desk.open();
        match task(desk, Instant::now()) {
            Some(Task::Paint(job)) => job,
            _ => panic!("no hay nada que dibujar"),
        }
    }

    /// Al pintor le toca soltar lo suyo.
    fn is_rest(desk: &Desk) -> bool {
        matches!(task(desk, Instant::now()), Some(Task::Rest))
    }

    fn is_idle(desk: &Desk) -> bool {
        !desk.lock().has_work()
    }

    const DOWN: Point = Point::new(0.0, 10.0);

    #[test]
    fn el_pintor_solo_tiene_trabajo_si_hay_algo_nuevo_y_le_toca() {
        let (desk, window, _) = laid(1.0);
        assert!(!is_idle(&desk), "lo primero no espera a ningún refresco");
        job(&desk);
        assert!(is_idle(&desk), "no le toca, ni hay nada nuevo");
        assert_eq!(push(&desk, Handle { page: 0, node: window }, DOWN), Pushed::By(1, at(0, 10)));
        assert!(is_idle(&desk), "no le toca");
        desk.open();
        assert_eq!(job(&desk).places, [at(0, 10), at(0, 0)]);
        // La página lo atiende y dice lo mismo que ya se ve.
        desk.open();
        desk.move_to(&[at(0, 10), at(0, 0)], 1, None);
        assert!(is_idle(&desk), "se dibujaría lo mismo otra vez");
        // Al final del todo no hay nada que mover.
        push(&desk, Handle { page: 0, node: window }, Point::new(0.0, 5000.0));
        job(&desk);
        desk.open();
        assert_eq!(push(&desk, Handle { page: 0, node: window }, DOWN), Pushed::By(2, at(0, 0)));
        assert!(is_idle(&desk));
    }

    /// Una muesca de tres líneas.
    const NOTCH: Point = Point::new(0.0, 120.0);

    /// Lo que se le va contando a la página: el número de cada empujón y cuánto.
    #[derive(Default)]
    struct Diary(RefCell<Vec<(u64, Lu)>>);

    impl Diary {
        fn tell(&self) -> impl Fn(Handle, u64, Point<Lu>) {
            |_, number, by| self.0.borrow_mut().push((number, by.y))
        }

        /// Por dónde va una caja después de cada refresco, hasta que no hay nada más que hacer. `None` en los que no se dibuja.
        fn follow(&self, desk: &Desk, box_: usize) -> Vec<Option<i32>> {
            let (start, mut seen) = (Instant::now(), Vec::new());
            loop {
                assert!(is_idle(desk), "en este refresco ya no le toca");
                desk.open();
                match desk.lock().task(start + TEMPO.every * seen.len() as u32, TEMPO, &self.tell()) {
                    Some(Task::Paint(job)) => seen.push(Some(job.places[box_].y.round())),
                    Some(Task::Pass) => seen.push(None),
                    _ => return seen,
                }
                assert!(seen.len() < 100, "no acaba: {seen:?}");
            }
        }
    }

    #[test]
    fn una_muesca_da_un_paso_en_cada_refresco() {
        let ((desk, window, _), diary) = (laid(1.0), Diary::default());
        let handle = Handle { page: 0, node: window };
        job(&desk);
        assert_eq!(desk.ride(handle, NOTCH, &diary.tell()), Pushed::By(0, at(0, 120)));
        assert_eq!(diary.0.take(), [(0, Lu::ZERO)], "la rueda se cuenta ya, aunque no se haya movido nada");
        assert_eq!(desk.lock().course.shown()[0], at(0, 0));
        let seen = diary.follow(&desk, 0);
        // Dura 200 ms, de 16 en 16. Lo poco que falta en el último no se nota.
        let places: Vec<i32> = seen.iter().copied().flatten().collect();
        assert!(seen.len() == 13 && places.len() >= 12 && places[0] > 0, "{seen:?}");
        assert!(places.windows(2).all(|pair| pair[0] < pair[1]) && places.last() == Some(&120), "{seen:?}");
        let told = diary.0.take();
        assert!(told.iter().zip(1..).all(|((number, _), i)| *number == i), "{told:?}");
        assert_eq!(told.iter().fold(Lu::ZERO, |sum, (_, by)| sum + *by), Lu::px(120));
    }

    #[test]
    fn si_un_paso_no_se_nota_no_se_dibuja() {
        let ((desk, _, inner), diary) = (laid(1.0), Diary::default());
        job(&desk);
        desk.ride(Handle { page: 0, node: inner }, Point::new(0.0, 2.0), &diary.tell());
        let seen = diary.follow(&desk, 1);
        assert_eq!(seen.iter().flatten().collect::<Vec<_>>(), [&1, &2], "{seen:?}");
        // En una pantalla con el doble de píxeles, lo mismo se nota en el doble de pasos.
        let ((desk, _, inner), diary) = (laid(2.0), Diary::default());
        job(&desk);
        desk.ride(Handle { page: 0, node: inner }, Point::new(0.0, 4.0), &diary.tell());
        assert_eq!(diary.follow(&desk, 1).iter().flatten().count(), 4);
        assert_eq!(diary.0.take().iter().fold(Lu::ZERO, |sum, (_, by)| sum + *by), Lu::px(2));
    }

    #[test]
    fn varias_muescas_seguidas_llegan_a_donde_piden_y_no_mas_alla_del_final() {
        let ((desk, window, _), diary) = (laid(1.0), Diary::default());
        let handle = Handle { page: 0, node: window };
        job(&desk);
        let start = Instant::now();
        let step = |i: u32| {
            desk.open();
            desk.lock().task(start + TEMPO.every * i, TEMPO, &diary.tell());
        };
        for i in 0..4 {
            assert_eq!(desk.ride(handle, NOTCH, &diary.tell()), Pushed::By(u64::from(i) * 2, at(0, 120)));
            step(i * 2);
            step(i * 2 + 1);
        }
        (8..40).for_each(step);
        assert_eq!(desk.lock().course.shown()[0], at(0, 480));
        // Queda sitio para otros 520, y se cuenta desde donde se va a acabar.
        assert!(matches!(desk.ride(handle, NOTCH * 4.0, &diary.tell()), Pushed::By(_, by) if by == at(0, 480)));
        assert!(matches!(desk.ride(handle, NOTCH, &diary.tell()), Pushed::By(_, by) if by == at(0, 40)));
        assert!(matches!(desk.ride(handle, NOTCH, &diary.tell()), Pushed::By(_, by) if by == at(0, 0)));
        // Hacia atrás también.
        assert!(matches!(desk.ride(handle, NOTCH * -1.0, &diary.tell()), Pushed::By(_, by) if by == at(0, -120)));
        (40..80).for_each(step);
        assert_eq!(desk.lock().course.shown()[0], at(0, 880));
        desk.open();
        assert!(is_idle(&desk));
    }

    #[test]
    fn lo_que_para_una_muesca() {
        let stops: [(&str, fn(&Desk, Handle), i32); 5] = [
            ("nada", |_, _| {}, 120),
            ("los dedos en la misma caja", |desk, handle| _ = push(desk, handle, DOWN), 10),
            ("los dedos al final de la caja", |desk, handle| _ = push(desk, handle, Point::default()), 120),
            ("la página", |desk, handle| desk.halt(handle), 0),
            ("lo que diga una página de antes", |desk, handle| desk.halt(Handle { page: 9, ..handle }), 120),
        ];
        for (what, stop, after) in stops {
            let ((desk, window, _), diary) = (laid(1.0), Diary::default());
            let handle = Handle { page: 0, node: window };
            job(&desk);
            desk.ride(handle, NOTCH, &nobody);
            let start = Instant::now();
            for i in 0..3 {
                desk.open();
                desk.lock().task(start + TEMPO.every * i, TEMPO, &nobody);
            }
            let half = desk.lock().course.shown()[0].y.round();
            assert!(half > 0 && half < 40, "{half}");
            stop(&desk, handle);
            diary.follow(&desk, 0);
            let end = desk.lock().course.shown()[0].y.round();
            assert_eq!(end, if after == 120 { 120 } else { half + after }, "{what}");
        }
        // Al cambiar de página o esconderse, se queda a medias.
        for stop in [|desk: &Desk| _ = desk.turn_page(), |desk: &Desk| desk.show(false)] {
            let (desk, window, _) = laid(1.0);
            job(&desk);
            desk.ride(Handle { page: 0, node: window }, NOTCH, &nobody);
            stop(&desk);
            desk.open();
            assert!(!matches!(task(&desk, Instant::now()), Some(Task::Paint(_))));
            assert!(desk.lock().rides.is_empty());
        }
    }

    #[test]
    fn a_la_pagina_le_llega_todo_en_el_orden_en_que_se_ha_movido() {
        let (_, pace) = Screen::new();
        let (desk, [window, inner]) = (Arc::new(Desk::new(true, pace.clone())), nodes());
        let scrollers = [scroller(window, None, at(0, 900_000)), scroller(inner, Some(0), at(0, 900_000))];
        desk.lay(page(window, 1.0), &scrollers, &[], 0, None);
        let (sender, told) = channel();
        let (painter, line) = (desk.clone(), sender.clone());
        let thread = std::thread::spawn(move || {
            let tell = move |_: Handle, number: u64, by: Point<Lu>| _ = line.send((number, by.y));
            loop {
                match painter.wait(&tell) {
                    Task::Paint(_) => drop(painter.spend()),
                    Task::Pass => painter.pass(),
                    Task::End => return,
                    _ => {}
                }
            }
        });
        let tell = move |_: Handle, number: u64, by: Point<Lu>| _ = sender.send((number, by.y));
        let mut rng = Rng::new(11);
        for _ in 0..3000 {
            let (node, lines) = (*rng.pick(&[window, inner]), rng.below(200) as f32);
            let (handle, by) = (Handle { page: 0, node }, Point::new(0.0, lines));
            let _ = if rng.below(3) == 0 { desk.push(handle, by, &tell) } else { desk.ride(handle, by, &tell) };
            desk.open();
        }
        desk.close();
        drop(tell);
        thread.join().expect("el pintor no falla");
        let (last, total) = {
            let inside = desk.lock();
            (inside.course.last(), inside.course.shown())
        };
        let told: Vec<(u64, Lu)> = told.iter().collect();
        assert!(told.is_sorted_by_key(|(number, _)| *number), "se ha colado alguno");
        assert_eq!(told.last().map(|(number, _)| *number), Some(last));
        let sum = told.iter().fold(Lu::ZERO, |sum, (_, by)| sum + *by);
        // Por dónde va cada una se sabe en píxeles enteros.
        assert!((sum - total[0].y - total[1].y).abs() <= Lu::px(1), "{sum:?} de {total:?}");
    }

    #[test]
    fn en_cada_refresco_se_dibuja_una_vez_y_con_todo() {
        let (desk, window, inner) = laid(1.0);
        let (handle, start) = (Handle { page: 0, node: window }, Instant::now());
        let boxes = [scroller(window, None, at(0, 1000)), scroller(inner, Some(0), at(0, 200))];
        let paint = |ms| match task(&desk, start + Duration::from_millis(ms)) {
            Some(Task::Paint(job)) => Some(job.places[0].y.round()),
            _ => None,
        };
        assert_eq!(paint(0), Some(0));
        // Una animación, y sesenta pasos por segundo. Da igual quién llegue antes.
        for i in 1..=10 {
            push(&desk, handle, DOWN);
            assert_eq!(paint(i * 16 - 9), None, "ya se ha dibujado en este");
            assert!(desk.is_ready());
            desk.lay(page(window, 1.0), &boxes, &[at(0, i as i32 * 10)], i, None);
            assert_eq!(paint(i * 16 - 5), None);
            desk.open();
            assert_eq!(paint(i * 16), Some(i as i32 * 10));
        }
        desk.open();
        assert!(is_idle(&desk));
    }

    #[test]
    fn al_deslizar_la_pagina_no_retrasa_los_pasos() {
        const EVERY: u64 = 16;
        let ms = Duration::from_millis;
        // En cada refresco la página cambia algo al empezar, y el paso llega cuando llega.
        for phase in 0..EVERY {
            let (desk, window, inner) = laid(1.0);
            let boxes = [scroller(window, None, at(0, 1000)), scroller(inner, Some(0), at(0, 200))];
            job(&desk);
            desk.lock().takes = ms(3);
            let (start, mut steps, mut paints) = (Instant::now(), Vec::new(), Vec::new());
            for now in EVERY..EVERY * 14 {
                let (turn, part) = (now / EVERY, now % EVERY);
                let tempo = Tempo { every: ms(EVERY), last: Some(start + ms(now - part)), patience: WAIT };
                if part == 0 {
                    desk.open();
                }
                if part == 1 {
                    desk.lay(page(window, 1.0), &boxes, &[at(0, steps.len() as i32 * 10)], steps.len() as u64, None);
                }
                if part == phase && turn <= 8 {
                    push(&desk, Handle { page: 0, node: window }, DOWN);
                    steps.push(now);
                }
                let mut inside = desk.lock();
                if let Some(Task::Paint(job)) = inside.task(start + ms(now), tempo, &nobody) {
                    paints.push((now, job.places[0].y.round() / 10));
                }
                let next = inside.deadline(tempo).filter(|_| inside.is_new && inside.is_open);
                assert!(next.is_none_or(|at| at > start + ms(now)), "se dormiría de más");
            }
            // El último momento en que lo de la página llega al mismo refresco.
            let last = EVERY - 3 - 2;
            for (i, step) in steps.iter().enumerate() {
                let seen = paints.iter().find(|(_, place)| *place > i as i32).map(|(at, _)| at - step);
                assert_eq!(seen, Some(if phase <= last { 0 } else { EVERY - phase }), "el paso {i}, a los {phase} ms");
            }
            let times = |turn| paints.iter().filter(move |(at, _)| at / EVERY == turn).map(|(at, _)| at % EVERY);
            for turn in 2..14 {
                assert_eq!(times(turn).count(), 1, "una vez en cada refresco, a los {phase} ms: {paints:?}");
            }
            assert_eq!(times(10).next(), Some(last), "por si llega otro paso");
            assert_eq!(times(13).next(), Some(1), "ya no se desliza nada");
        }
    }

    #[test]
    fn lo_que_mueve_la_pagina_tampoco_espera() {
        let (desk, window, inner) = laid(1.0);
        let boxes = [scroller(window, None, at(0, 1000)), scroller(inner, Some(0), at(0, 200))];
        let now = Instant::now();
        let paint = || match task(&desk, now) {
            Some(Task::Paint(job)) => Some(job.places[0].y.round()),
            _ => None,
        };
        let turn = || {
            desk.open();
            // Con la pantalla recién refrescada: lo que no se mueva puede esperar.
            desk.lock().spent = now - WAIT;
        };
        assert_eq!(paint(), Some(0), "lo primero que escribe una página");
        turn();
        desk.move_to(&[at(0, 40)], 0, None);
        assert_eq!(paint(), Some(40), "lo dice la página, por ejemplo tras preguntarle por la rueda");
        turn();
        desk.lay(page(window, 1.0), &boxes, &[at(0, 70)], 0, None);
        assert_eq!(paint(), Some(70), "y además ha cambiado otra cosa");
        turn();
        desk.lay(page(window, 1.0), &boxes, &[at(0, 70)], 0, None);
        assert_eq!(paint(), None, "sigue en el mismo sitio");
        // Al ir a otra página no se espera a nada.
        desk.turn_page();
        desk.lay(page(window, 1.0), &boxes, &[at(0, 70)], 0, None);
        assert_eq!(paint(), Some(70));
    }

    #[test]
    fn si_no_llega_ningun_refresco_se_dibuja_igual() {
        let (desk, window, _) = laid(1.0);
        let (start, ms) = (Instant::now(), Duration::from_millis);
        assert!(matches!(task(&desk, start), Some(Task::Paint(_))));
        push(&desk, Handle { page: 0, node: window }, DOWN);
        assert_eq!(desk.lock().deadline(TEMPO), Some(start + WAIT), "el pintor se despierta solo");
        assert!(task(&desk, start + ms(99)).is_none());
        assert!(matches!(task(&desk, start + WAIT), Some(Task::Paint(_))));
        // Aunque no haya nada, se da por llegado: lo siguiente ya no espera, y nadie vuelve a mirar.
        assert!(task(&desk, start + ms(200)).is_none());
        assert!(desk.lock().is_open && desk.lock().deadline(TEMPO).is_none());
    }

    #[test]
    fn con_todo_quieto_se_suelta_la_memoria_una_vez_y_no_se_despierta_nadie() {
        let desk = Arc::new(laid(1.0).0);
        job(&desk);
        let start = desk.lock().spent;
        drop(desk.spend());
        desk.open();
        assert_eq!(desk.lock().deadline(TEMPO), Some(start + QUIET));
        assert!(task(&desk, start + QUIET - Duration::from_millis(1)).is_none());
        assert!(matches!(task(&desk, start + QUIET), Some(Task::Trim)));
        assert!(desk.lock().deadline(TEMPO).is_none() && task(&desk, start + QUIET * 9).is_none());
    }

    #[test]
    fn lo_que_se_mueve_solo_se_dibuja_en_cada_refresco_mientras_se_vea() {
        let desk = Arc::new(laid(1.0).0);
        // Lo que haría el pintor en un refresco, con algo que no para.
        let turn = || {
            desk.open();
            let Some(Task::Paint(job)) = task(&desk, Instant::now()) else { return false };
            desk.stir(Some(job.hour), job.hour);
            assert!(is_idle(&desk), "una vez en cada refresco");
            true
        };
        assert!((0..5).all(|_| turn()));
        // Con la ventana tapada nadie lo ve, y al destaparla sigue.
        desk.cover(true);
        desk.open();
        assert!(is_idle(&desk) && !turn() && desk.lock().deadline(TEMPO).is_none());
        desk.cover(false);
        assert!(!is_idle(&desk) && turn());
        // Si no se nota la diferencia, se mira otra vez en el refresco siguiente y no antes.
        desk.keep();
        assert!(is_idle(&desk));
        // Ni con la pestaña detrás.
        desk.show(false);
        desk.stir(Some(Instant::now()), Instant::now());
        assert!(is_rest(&desk) && !turn() && is_idle(&desk));
    }

    #[test]
    fn lo_que_va_a_empezar_a_moverse_despierta_al_pintor_a_su_hora() {
        let desk = laid(1.0).0;
        let (job, ms) = (job(&desk), Duration::from_millis);
        desk.open();
        desk.stir(Some(job.hour + ms(700)), job.hour);
        assert!(is_idle(&desk));
        assert_eq!(desk.lock().deadline(TEMPO), Some(job.hour + ms(700)));
        assert!(task(&desk, job.hour + ms(699)).is_none());
        assert!(matches!(task(&desk, job.hour + ms(700)), Some(Task::Paint(_))));
        // Lo que se escriba después dice otra cosa.
        desk.stir(None, job.hour);
        desk.open();
        assert!(is_idle(&desk) && desk.lock().deadline(TEMPO).is_none());
    }

    #[test]
    fn mientras_la_ventana_no_recoge_lo_dibujado_no_se_dibuja_mas() {
        let (desk, window, _) = laid(1.0);
        let (desk, handle) = (Arc::new(desk), Handle { page: 0, node: window });
        job(&desk);
        let first = desk.spend();
        push(&desk, handle, DOWN);
        desk.open();
        assert!(is_idle(&desk) && task(&desk, Instant::now() + WAIT * 2).is_none(), "se amontonarían");
        drop(first);
        assert_eq!(job(&desk).places[0], at(0, 10));
        // Si no se ha podido dibujar, o no hacía falta, no hay nada que recoger.
        desk.retry();
        assert!(is_idle(&desk));
        assert_eq!(job(&desk).places[0], at(0, 10));
        desk.keep();
        push(&desk, handle, DOWN);
        assert!(!is_idle(&desk), "el visto bueno sigue valiendo");
    }

    #[test]
    fn la_pagina_espera_a_que_se_coja_lo_anterior() {
        let (desk, window, _) = laid(1.0);
        assert!(!desk.is_ready());
        let first = job(&desk);
        assert!(first.is_awaited, "hay que avisarla");
        assert!(desk.is_ready());
        desk.lay(page(window, 1.0), &[], &[], 0, None);
        assert!(!job(&desk).is_awaited, "no ha vuelto a preguntar");
    }

    #[test]
    fn lo_que_no_se_ve_no_ocupa_nada() {
        let (desk, window, _) = laid(1.0);
        push(&desk, Handle { page: 0, node: window }, DOWN);
        desk.show(false);
        assert!(is_rest(&desk));
        assert!(desk.lock().written.is_none() && is_idle(&desk));
        // Lo que venía de camino.
        desk.lay(page(window, 1.0), &[], &[], 0, None);
        assert!(desk.lock().written.is_none());
        assert!(desk.is_ready(), "la página no se queda esperando a nadie");
        assert_eq!(push(&desk, Handle { page: 0, node: window }, DOWN), Pushed::Gone);
        assert_eq!(desk.mover(Point::default(), DOWN, false), Mover::Page);
        // Al volver, la ventana no tiene nada.
        desk.show(true);
        assert!(is_idle(&desk));
        desk.lay(page(window, 1.0), &[], &[], 1, None);
        assert!(job(&desk).is_lost);
    }

    #[test]
    fn se_esconda_cuando_se_esconda_despues_se_vuelve_a_dibujar() {
        let boxes = |window| [scroller(window, None, at(0, 1000))];
        // Antes de su primer dibujo, con él de camino o con él recogido cuando ya se vuelve a ver.
        for when in 0..4 {
            let ([window], desk) = (nodes(), Arc::new(Desk::new(true, Arc::default())));
            let mut delivery = None;
            if when > 0 {
                desk.lay(page(window, 1.0), &boxes(window), &[], 0, None);
            }
            if when > 1 {
                job(&desk);
                delivery = Some(desk.spend());
            }
            desk.show(false);
            if when == 2 {
                delivery = None;
            }
            assert!(is_rest(&desk));
            desk.show(true);
            desk.lay(page(window, 1.0), &boxes(window), &[], 0, None);
            drop(delivery);
            assert!(job(&desk).is_lost, "{when}");
        }
    }

    #[test]
    fn esconderla_y_volver_enseguida_tambien_la_vacia() {
        let (desk, window, _) = laid(1.0);
        desk.show(false);
        desk.show(true);
        desk.lay(page(window, 1.0), &[], &[], 0, None);
        assert!(is_rest(&desk), "el pintor tiene que olvidar lo que enseñaba");
        assert!(job(&desk).is_lost);
    }

    #[test]
    fn lo_de_una_pagina_no_vale_en_la_siguiente() {
        let (desk, window, _) = laid(1.0);
        push(&desk, Handle { page: 0, node: window }, DOWN);
        job(&desk);
        desk.open();
        assert_eq!(desk.turn_page(), 1);
        // Se sigue viendo la de antes, y donde estaba.
        assert!(is_idle(&desk));
        desk.move_to(&[], 0, None);
        assert!(is_idle(&desk), "la nueva aún no ha escrito nada");
        assert_eq!(push(&desk, Handle { page: 0, node: window }, DOWN), Pushed::Gone);
        assert_eq!(push(&desk, Handle { page: 1, node: window }, DOWN), Pushed::Gone);
        assert_eq!(desk.mover(Point::default(), DOWN, true), Mover::Page);
        // En la nueva, la ventana es un nodo con el mismo número.
        desk.lay(page(window, 1.0), &[scroller(window, None, at(0, 50))], &[], 0, None);
        assert_eq!(job(&desk).places, [at(0, 0)]);
        assert_eq!(push(&desk, Handle { page: 0, node: window }, DOWN), Pushed::Gone);
        assert_eq!(push(&desk, Handle { page: 1, node: window }, DOWN), Pushed::By(2, at(0, 10)));
    }

    #[test]
    fn la_ventana_mueve_lo_que_dice_la_pagina_si_no_hay_que_preguntarle() {
        let (desk, window, inner) = laid(1.0);
        let here = Point::new(20.0, 20.0);
        assert_eq!(desk.mover(here, DOWN, false), Mover::Asked, "no se sabe nada");
        say(&desk, here, &[inner, window], false);
        assert_eq!(desk.mover(here, DOWN, false), Mover::Window(Handle { page: 0, node: inner }));
        assert_eq!(
            desk.mover(Point::new(20.4, 20.0), DOWN, false),
            Mover::Window(Handle { page: 0, node: inner }),
            "es el mismo sitio"
        );
        assert_eq!(desk.mover(here, Point::new(0.0, -5.0), false), Mover::Page, "no hay nada que mover hacia ahí");
        // Con algo movido después, ahí ya hay otra cosa.
        push(&desk, Handle { page: 0, node: inner }, DOWN);
        assert_eq!(desk.mover(here, DOWN, false), Mover::Page, "en ese rollo no hay nada debajo");
        say(&desk, here, &[inner, window], true);
        assert_eq!(desk.mover(here, DOWN, false), Mover::Asked);
        assert_eq!(
            desk.mover(here, DOWN, true),
            Mover::Window(Handle { page: 0, node: inner }),
            "ya ha dicho que no se la queda"
        );
    }

    #[test]
    fn con_la_pagina_ampliada_se_mueve_lo_mismo_en_la_pantalla() {
        let (desk, window, _) = laid(2.0);
        assert_eq!(push(&desk, Handle { page: 0, node: window }, DOWN), Pushed::By(1, at(0, 5)));
    }

    #[test]
    fn el_cursor_que_cambia_de_sitio_se_dibuja_aunque_la_pagina_este_igual() {
        let (desk, ..) = laid(1.0);
        job(&desk);
        let caret = Caret { rect: Rect::new(5.0, 5.0, 1.0, 10.0), color: Color::BLACK, scroller: None };
        desk.move_to(&[], 0, Some(Some(caret)));
        assert_eq!(job(&desk).caret, Some(caret));
        desk.open();
        desk.move_to(&[], 0, Some(Some(caret)));
        assert!(is_idle(&desk));
    }

    /// Un pintor que no dibuja: apunta a qué altura va la ventana cada vez, y lo recoge otro hilo, como hace ella.
    fn watch(desk: &Arc<Desk>, seen: &Arc<AtomicU64>) -> std::thread::JoinHandle<(u32, u32)> {
        let (desk, seen) = (desk.clone(), seen.clone());
        std::thread::spawn(move || {
            let (sender, frames) = std::sync::mpsc::channel::<Delivery>();
            let window = std::thread::spawn(move || frames.into_iter().for_each(drop));
            let (mut paints, mut rests) = (0, 0);
            loop {
                match desk.wait(&nobody) {
                    Task::End => break,
                    Task::Rest => rests += 1,
                    Task::Trim => {}
                    Task::Pass => desk.pass(),
                    Task::Paint(job) => {
                        paints += 1;
                        seen.store(job.places.first().map_or(0, |place| place.y.raw() as u64), Ordering::SeqCst);
                        sender.send(desk.spend()).expect("la ventana sigue ahí");
                    }
                }
            }
            drop(sender);
            window.join().expect("la ventana no falla");
            (paints, rests)
        })
    }

    /// Una pantalla que se refresca sin parar mientras alguien quiera, hasta que se suelta lo que devuelve.
    fn screen() -> (Screen, Arc<Pace>, std::sync::mpsc::Sender<()>) {
        let ((screen, pace), (stop, over)) = (Screen::new(), channel::<()>());
        let (own, beat) = (screen.clone(), pace.clone());
        std::thread::spawn(move || {
            while over.recv_timeout(Duration::from_micros(200)) == Err(std::sync::mpsc::RecvTimeoutError::Timeout) {
                own.refresh(&beat);
            }
        });
        (screen, pace, stop)
    }

    #[test]
    fn con_todos_a_la_vez_no_se_pierde_ningun_aviso() {
        const STEPS: u64 = 3000;
        let (screen, pace, _on) = screen();
        let ([window, _], desk) = (nodes::<2>(), Arc::new(Desk::new(true, pace)));
        let boxes = move || [scroller(window, None, at(0, 1_000_000))];
        desk.lay(page(window, 1.0), &boxes(), &[], 0, None);
        let (seen, heard) = (Arc::new(AtomicU64::new(0)), Arc::new(AtomicU64::new(0)));
        let painter = watch(&desk, &seen);
        // La página atiende tarde y a ratos escribe otro rollo.
        let (table, listened) = (desk.clone(), heard.clone());
        let writer = std::thread::spawn(move || {
            let mut turn = 0_u64;
            loop {
                let number = listened.load(Ordering::SeqCst);
                let told = [at(0, number as i32)];
                turn += 1;
                if !turn.is_multiple_of(7) {
                    table.move_to(&told, number, None);
                } else if table.is_ready() {
                    table.lay(page(window, 1.0), &boxes(), &told, number, None);
                }
                if number == STEPS {
                    return;
                }
                std::thread::yield_now();
            }
        });
        for step in 1..=STEPS {
            assert_eq!(push(&desk, Handle { page: 0, node: window }, Point::new(0.0, 1.0)), Pushed::By(step, at(0, 1)));
            if step % 5 == 0 {
                heard.store(step, Ordering::SeqCst);
            }
        }
        writer.join().expect("la página no falla");
        // Con todo quieto, lo último que se dibuja es lo que hay.
        let last = Lu::px(STEPS as i32).raw() as u64;
        for _ in 0..500 {
            if seen.load(Ordering::SeqCst) == last && is_idle(&desk) {
                break;
            }
            std::thread::sleep(Duration::from_millis(10));
        }
        assert_eq!(seen.load(Ordering::SeqCst), last);
        // Y nadie se queda pendiente de la pantalla.
        std::thread::sleep(Duration::from_millis(100));
        assert!(!screen.is_wanted() && desk.lock().is_open);
        desk.close();
        let (paints, rests) = painter.join().expect("el pintor no falla");
        // En un equipo cargado puede llegar tarde y dibujarlo todo de una vez.
        assert!(paints > 0 && rests == 0, "{paints} veces");
    }

    #[test]
    fn esconder_ensenar_y_cerrar_a_la_vez_no_deja_a_nadie_esperando() {
        let (_, pace, _on) = screen();
        for round in 0..200 {
            let ([window], desk) = (nodes(), Arc::new(Desk::new(true, pace.clone())));
            let painter = watch(&desk, &Arc::default());
            let table = desk.clone();
            let writer = std::thread::spawn(move || {
                for _ in 0..20 {
                    if table.is_ready() {
                        table.lay(page(window, 1.0), &[scroller(window, None, at(0, 900))], &[], 0, None);
                    }
                    std::thread::yield_now();
                }
            });
            for turn in 0..10 {
                desk.show((turn + round) % 2 == 0);
                push(&desk, Handle { page: 0, node: window }, DOWN);
                std::thread::yield_now();
            }
            desk.close();
            painter.join().expect("el pintor termina");
            writer.join().expect("la página termina");
        }
    }
}
