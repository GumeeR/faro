//! Los marcos de una página: el documento de la pestaña y los de sus `<iframe>`, y lo que comparten.
//!
//! Cada documento tiene su mundo de JavaScript ([`Realm`]), y los que son del mismo origen lo tienen en el mismo montón ([`Agent`]): así
//! `iframe.contentDocument` es el documento de verdad, y no una copia ni un intermediario. Los de orígenes distintos están en montones distintos, de
//! modo que ningún fallo de las comprobaciones puede hacer que uno llegue a tocar un objeto del otro: lo único que pasa de un montón a otro son
//! mensajes ya copiados (`Parcel`).
//!
//! Todo va en el mismo hilo. Quien está ejecutando JavaScript tiene prestado su montón, así que lo que haya que hacer en otro se deja apuntado —como
//! una tarea de su [`World`] o en [`Tree::landed`]— y se atiende al volver a [`Tree::advance`].

mod input;
mod model;
mod open;
mod paint;
mod policy;
mod shift;
mod stage;
mod trips;
mod upkeep;
mod wheel;
mod worker;

use faro_base::hash::HashMap;
use std::cell::{Cell, OnceCell, RefCell};
use std::collections::{BTreeMap, VecDeque};
use std::rc::{Rc, Weak};
use std::sync::Arc;
use std::sync::mpsc::{Receiver, Sender, channel};
use std::time::{Duration, Instant};

use faro_base::Size;
use faro_dom::NodeId;
use faro_js::{Context, Object, Realm};
use faro_paint::Rasterizer;
use faro_url::Origin;

use crate::core::Reach;
use crate::database::Vault;
use crate::input::Popup;
use crate::js::{self, ConsoleLine, Navigation, World};
use crate::mailbox::Mailbox;
use crate::network::{Arrival, Network};
use crate::page::Options;
use crate::workers::{Handle, Inside, Mail};
pub(crate) use open::{Fresh, How, open};
pub(crate) use policy::{Filling, Sandbox, may_open};
pub(crate) use shift::Shift;
pub(crate) use trips::Request;
use upkeep::Upkeep;
pub(crate) use worker::WorkerSetup;

/// Hasta qué profundidad puede haber marcos dentro de marcos.
const MAX_DEPTH: usize = 8;

/// Cuántos marcos puede haber a la vez en una pestaña. Cada uno con documento es un mundo de JavaScript entero.
const MAX_FRAMES: usize = 64;

/// Cuántos temporizadores se atienden seguidos antes de dejar que se dibuje.
const MAX_TIMERS: usize = 256;

/// Lo que dura el permiso que da haber hecho algo en la página (HTML §6.4.1).
const ACTIVATION: Duration = Duration::from_secs(5);

/// Lo que guarda la consola hasta que alguien la lee: líneas y octetos.
const MAX_LINES: usize = 10_000;
const MAX_CONSOLE: usize = 16 << 20;

/// Cuánto JavaScript hay en marcha en un montón.
#[derive(Default)]
pub(crate) struct Pulse {
    /// Llamadas unas dentro de otras: las microtareas esperan a que no quede ninguna.
    pub depth: Cell<u32>,
    /// Cuántas veces se ha entrado en la página.
    pub turn: Cell<u64>,
    /// Cuándo se le dio el control.
    pub since: Cell<Option<Instant>>,
    /// Lo que hay que hacer cuando acaben las microtareas.
    pub endings: RefCell<Vec<Ending>>,
}

impl Pulse {
    /// Espera a la persona sin que ese tiempo le cuente al guion.
    pub fn apart<T>(&self, work: impl FnOnce() -> T) -> T {
        let start = Instant::now();
        let out = work();
        self.since.set(self.since.get().map(|since| since + start.elapsed()));
        out
    }
}

/// Algo que se hace una sola vez, cuando el montón se queda quieto.
pub(crate) type Ending = Box<dyn FnOnce(&mut Context)>;

/// Un montón de JavaScript, con todos los documentos de un origen.
pub(crate) struct Agent {
    pub origin: Origin,
    /// De dónde se copian los mundos de sus marcos.
    models: RefCell<model::Models>,
    ctx: RefCell<Context>,
    pub pulse: Rc<Pulse>,
    /// Todavía no ha tenido ningún documento.
    is_new: Cell<bool>,
    /// La ventana de cada marco tal como se ve desde aquí. Es siempre el mismo objeto aunque el marco cambie de documento.
    pub windows: RefCell<HashMap<u32, Object>>,
}

/// Un documento en marcha. El montón va al final porque lo demás son objetos suyos.
pub(crate) struct Living {
    pub world: Rc<World>,
    pub realm: Realm,
    pub agent: Rc<Agent>,
}

/// El sitio que ocupa un documento, para lo que hay dentro de él.
pub(crate) struct Place {
    pub tree: Rc<Tree>,
    pub frame: Rc<Frame>,
    pub agent: Weak<Agent>,
    pub origin: Origin,
    pub sandbox: Sandbox,
    /// Si puede ponerse a pantalla completa.
    pub filling: Filling,
    /// La hora de la pestaña a la que se abrió: la suya empieza a contar ahí.
    pub opened: Duration,
    /// Se ejecutan sus guiones.
    pub is_scripting: bool,
}

/// Lo que ha habido en un marco, para volver a ello.
#[derive(Clone)]
pub(crate) enum Visit {
    Blank,
    Url(String, Option<(Vec<u8>, String)>),
    Srcdoc(String),
}

/// Un sitio donde hay documentos: la pestaña o un `<iframe>`.
pub(crate) struct Frame {
    pub id: u32,
    pub parent: Option<u32>,
    pub depth: usize,
    /// El `<iframe>`, en el documento de fuera.
    pub owner: Cell<Option<NodeId>>,
    pub name: RefCell<String>,
    pub living: RefCell<Option<Rc<Living>>>,
    /// Los de su documento, en el orden en que se crearon.
    pub children: RefCell<Vec<Rc<Frame>>>,
    pub is_alive: Cell<bool>,
    /// La petición de documento que se espera. Una nueva deja sin efecto a la anterior.
    trip: Cell<Option<u64>>,
    /// Con `loading=lazy`, lo que falta por abrir cuando se acerque a lo que se ve.
    lazy: RefCell<Option<trips::Trip>>,
    /// Se ha dejado para luego, así que el `load` de fuera no lo espera.
    is_deferred: Cell<bool>,
    /// Lo que mide por dentro, y si ya se ha medido alguna vez.
    size: Cell<Size>,
    is_fitted: Cell<bool>,
    /// Lo que su `<iframe>` y los de fuera agrandan con `zoom` lo de dentro: crece la escala, no lo que mide.
    zoom: Cell<f32>,
    visits: RefCell<Vec<Visit>>,
    visit: Cell<usize>,
    /// Lo dibujado, mientras valga.
    picture: RefCell<Option<paint::Shot>>,
    /// Lo cerca que estaba de lo que se ve la última vez que se dibujó el documento que lo contiene. Mientras no se sepa, cerca.
    reach: Cell<Reach>,
    /// Cuántos elementos de su documento hay a pantalla completa, y si su `<iframe>` lo está porque lo ha pedido él, y no algo de dentro.
    pub filled: Cell<u32>,
    pub is_asked: Cell<bool>,
}

/// Un paso del historial: de qué marco es, y si cambia de documento.
#[derive(Clone, Copy)]
struct Step {
    frame: u32,
    is_document: bool,
}

/// Una pestaña.
pub(crate) struct Tree {
    pub network: Rc<dyn Network>,
    pub options: RefCell<Options>,
    frames: RefCell<BTreeMap<u32, Rc<Frame>>>,
    agents: RefCell<Vec<Weak<Agent>>>,
    last_frame: Cell<u32>,
    pub now: Cell<Duration>,
    /// Cada cuánto refresca la pantalla y cuándo lo hizo la última vez. Sin decirlo, sesenta por segundo desde que se pidan.
    pub refresh: Cell<Option<(Duration, Duration)>>,
    /// Lo que puede trabajar la página antes de que toque dibujarla.
    pub shift: Shift,
    /// Cuándo se suelta lo que ya no se usa.
    pub upkeep: Upkeep,
    sender: Sender<(u64, Arrival)>,
    receiver: Receiver<(u64, Arrival)>,
    /// Los documentos que se han pedido, por el número con el que llegarán.
    trips: RefCell<HashMap<u64, trips::Trip>>,
    last_trip: Cell<u64>,
    /// Los que ya se pueden abrir.
    pub landed: RefCell<VecDeque<(u32, Fresh)>>,
    /// Los que se han cerrado y aún no se han despedido.
    pub farewells: RefCell<Vec<Rc<Living>>>,
    pub console: RefCell<Vec<ConsoleLine>>,
    /// Octetos de texto que hay en la consola desde que alguien la vació.
    console_size: Cell<usize>,
    /// A dónde quiere ir la pestaña entera, y qué más quiere abrir o guardar.
    pub navigation: RefCell<VecDeque<Navigation>>,
    /// Lo que hay que abrir por encima, y qué marco lo pide.
    pub popup: RefCell<Option<(u32, Popup)>>,
    /// El último que ha abierto algo por encima: la respuesta es para él.
    pub asker: Cell<u32>,
    /// Cuántas páginas de la pestaña hay que avanzar o retroceder.
    pub travel: Cell<i32>,
    steps: RefCell<Vec<Step>>,
    step: Cell<usize>,
    /// Los sitios de la página, que se están guardando para soltarla.
    pub kept: RefCell<Option<(Vec<(String, Option<js::Parcel>)>, usize)>>,
    /// Pasos del historial que se han pedido y no se han dado.
    pub strides: Cell<i32>,
    /// El marco que recibe el teclado.
    pub focused: Cell<u32>,
    focus_news: RefCell<VecDeque<input::FocusNews>>,
    /// El que está bajo el ratón, y el que lo tiene atrapado mientras hay un botón pulsado.
    hovered: Cell<u32>,
    held: Cell<Option<(u32, u8)>>,
    /// De quién es la rueda en el gesto de ahora.
    claim: RefCell<wheel::Claim>,
    activated: Cell<Option<Duration>>,
    /// Lo último que ha hecho la persona ya se ha gastado en algo.
    is_spent: Cell<bool>,
    /// La pantalla completa.
    stage: stage::Stage,
    /// Cambia cada vez que alguien guarda algo en `localStorage` o en `sessionStorage`.
    pub storage_version: Cell<u32>,
    vault: OnceCell<Arc<Vault>>,
    /// La pestaña no se ve.
    is_hidden: Cell<bool>,
    /// Los puertos y los canales, que comparte con sus `Worker`.
    pub hub: js::Hub,
    /// Lo que llega de otros hilos.
    pub inbox: Arc<Mailbox<Mail>>,
    /// Los `Worker` que han creado sus documentos.
    pub workers: RefCell<HashMap<u32, Handle>>,
    pub last_worker: Cell<u32>,
    /// Si todo esto es a su vez un `Worker`, lo que tiene de particular.
    pub inside: Option<Inside>,
    /// La pila y la memoria de cada montón de JavaScript.
    limits: (usize, usize),
    rasterizer: Rasterizer,
}

impl Tree {
    pub fn new(network: Rc<dyn Network>, options: Options) -> Rc<Tree> {
        Tree::build(network, options, None)
    }

    fn build(network: Rc<dyn Network>, options: Options, worker: Option<WorkerSetup>) -> Rc<Tree> {
        let (sender, receiver) = channel();
        let (hub, inbox, limits, inside) = match worker {
            Some(own) => (own.hub, own.inbox, (own.stack, own.memory), Some(own.inside)),
            None => {
                let inbox = Arc::new(Mailbox::new(options.wake.clone()));
                (js::Hub::default(), inbox, (js::SCRIPT_STACK, js::SCRIPT_MEMORY), None)
            }
        };
        let tree = Rc::new(Tree {
            network,
            options: RefCell::new(options),
            frames: RefCell::default(),
            agents: RefCell::default(),
            last_frame: Cell::new(0),
            now: Cell::default(),
            refresh: Cell::default(),
            shift: Shift::default(),
            upkeep: Upkeep::default(),
            sender,
            receiver,
            trips: RefCell::default(),
            last_trip: Cell::new(0),
            landed: RefCell::default(),
            farewells: RefCell::default(),
            console: RefCell::default(),
            console_size: Cell::new(0),
            navigation: RefCell::default(),
            popup: RefCell::default(),
            asker: Cell::new(0),
            travel: Cell::new(0),
            steps: RefCell::default(),
            step: Cell::new(0),
            kept: RefCell::default(),
            strides: Cell::new(0),
            focused: Cell::new(0),
            focus_news: RefCell::default(),
            hovered: Cell::new(0),
            held: Cell::new(None),
            claim: RefCell::default(),
            activated: Cell::new(None),
            is_spent: Cell::new(false),
            stage: stage::Stage::default(),
            storage_version: Cell::new(0),
            vault: OnceCell::new(),
            is_hidden: Cell::new(false),
            hub,
            inbox,
            workers: RefCell::default(),
            last_worker: Cell::new(0),
            inside,
            limits,
            rasterizer: Rasterizer::new(),
        });
        tree.add(None, None, String::new());
        tree
    }

    /// Dónde guardan sus bases de datos las páginas.
    pub fn vault(&self) -> Arc<Vault> {
        self.vault.get_or_init(|| self.options.borrow().vault.clone().unwrap_or_else(Vault::in_memory)).clone()
    }

    /// Apunta algo en la consola. Un guion que escribe sin parar no puede llenar la memoria mientras nadie lo lee: lo que no cabe se pierde.
    pub fn note_line(&self, line: ConsoleLine) {
        let mut lines = self.console.borrow_mut();
        let size = if lines.is_empty() { 0 } else { self.console_size.get() } + line.text.len();
        if lines.len() < MAX_LINES && (size <= MAX_CONSOLE || lines.is_empty()) {
            self.console_size.set(size);
            lines.push(line);
        }
    }

    /// Abre el documento de la pestaña.
    pub fn start(self: &Rc<Tree>, fresh: Fresh) {
        let agent = self.agent(&fresh.origin);
        let mut ctx = agent.ctx.borrow_mut();
        ctx.note_memory();
        open(self, &mut ctx, &agent, &self.top(), fresh);
        ctx.note_memory();
    }

    /// Se despide de todos los documentos: la pestaña se va.
    pub fn leave_all(&self) {
        for frame in self.all() {
            let living = frame.living.borrow().clone();
            if let Some(living) = living {
                self.enter(&living, js::unload);
            }
        }
    }

    /// Lo suelta todo. Cada documento conoce su pestaña y ella los conoce a todos: sin esto no se irían nunca.
    pub fn close(&self) {
        let workers = self.workers.take();
        drop(workers);
        self.hub.forget(self, 0);
        self.inbox.close();
        let frames = self.frames.take();
        for frame in frames.values() {
            let living = frame.living.take();
            if let Some(living) = &living {
                living.world.close_desk();
            }
            frame.children.take();
            frame.lazy.take();
            drop(living);
        }
        drop((self.landed.take(), self.farewells.take(), self.trips.take()));
    }

    /// Han cambiado las medidas de la ventana, su escala o los colores que prefiere la persona.
    pub fn update_device(&self) {
        self.tell_device("resized");
    }

    /// Cambia el medio en el que se ven los documentos, y se lo cuenta.
    fn tell_device(&self, news: &'static str) {
        let options = self.options.borrow().clone();
        for frame in self.all() {
            let Some(living) = frame.living.borrow().clone() else { continue };
            let mut device = options.device();
            device.scripting = living.world.place.is_scripting;
            if frame.parent.is_some() {
                device.viewport = frame.size.get();
                device.device_pixel_ratio *= frame.zoom.get();
            }
            living.world.core.borrow_mut().set_device(device);
            living.world.queue(move |ctx| js::world(ctx).hook(ctx, news, &[]).map(drop));
        }
    }

    /// La ventana ocupa ahora toda la pantalla, o ya no. Su tamaño se dice aparte.
    pub fn update_display(&self) {
        self.tell_device("preferred");
    }

    /// La pestaña ha dejado de verse o ha vuelto a verse.
    pub fn set_hidden(&self, is_hidden: bool) {
        if is_hidden != self.is_hidden.get() {
            self.upkeep.hide(is_hidden);
        }
        self.is_hidden.set(is_hidden);
        for living in self.all().iter().filter_map(|frame| frame.living.borrow().clone()) {
            if living.world.is_hidden.replace(is_hidden) != is_hidden {
                living.world.core.borrow_mut().set_hidden(is_hidden);
                living.world.queue(|ctx| js::world(ctx).hook(ctx, "shown", &[]).map(drop));
            }
        }
    }

    /// El marco ya no está en esos otros montones: su ventana pasa a ser la de un sitio ajeno.
    pub fn forget_windows(&self, frame: u32, own: &Rc<Agent>) {
        for agent in self.agents.borrow().iter().filter_map(Weak::upgrade).filter(|agent| !Rc::ptr_eq(agent, own)) {
            if let Some(window) = agent.windows.borrow().get(&frame) {
                js::detach_window(window);
            }
        }
    }

    /// Un marco nuevo. El primero, que no tiene padre, es el 0.
    fn add(&self, parent: Option<&Rc<Frame>>, owner: Option<NodeId>, name: String) -> Rc<Frame> {
        let id = self.last_frame.get();
        self.last_frame.set(id + 1);
        let frame = Rc::new(Frame {
            id,
            parent: parent.map(|p| p.id),
            depth: parent.map_or(0, |p| p.depth + 1),
            owner: Cell::new(owner),
            name: RefCell::new(name),
            living: RefCell::default(),
            children: RefCell::default(),
            is_alive: Cell::new(true),
            trip: Cell::new(None),
            lazy: RefCell::default(),
            is_deferred: Cell::new(false),
            // Lo que mide un `<iframe>` del que no se dice nada, hasta que se sepa.
            size: Cell::new(Size::new(300.0, 150.0)),
            is_fitted: Cell::new(false),
            zoom: Cell::new(1.0),
            visits: RefCell::new(vec![Visit::Blank]),
            visit: Cell::new(0),
            picture: RefCell::default(),
            reach: Cell::new(Reach::Near),
            filled: Cell::new(0),
            is_asked: Cell::new(false),
        });
        if let Some(parent) = parent {
            parent.children.borrow_mut().push(frame.clone());
        }
        self.frames.borrow_mut().insert(id, frame.clone());
        frame
    }

    /// Crea el marco de un `<iframe>`, si todavía cabe.
    pub fn add_child(&self, parent: &Rc<Frame>, owner: NodeId, name: String) -> Option<Rc<Frame>> {
        let is_full = parent.depth >= MAX_DEPTH || self.frames.borrow().len() > MAX_FRAMES;
        (!is_full && parent.is_alive.get()).then(|| self.add(Some(parent), Some(owner), name))
    }

    pub fn top(&self) -> Rc<Frame> {
        self.frame(0).expect("la pestaña no se quita nunca")
    }

    pub fn frame(&self, id: u32) -> Option<Rc<Frame>> {
        self.frames.borrow().get(&id).cloned()
    }

    pub fn parent(&self, frame: &Frame) -> Option<Rc<Frame>> {
        self.frame(frame.parent?)
    }

    /// El propio marco y los que lo contienen, de dentro afuera.
    pub fn lineage(&self, frame: &Rc<Frame>) -> Vec<Rc<Frame>> {
        std::iter::successors(Some(frame.clone()), |f| self.parent(f)).collect()
    }

    /// Los que hay, cada uno después del que lo contiene.
    pub fn all(&self) -> Vec<Rc<Frame>> {
        self.frames.borrow().values().cloned().collect()
    }

    /// Hace algo en el mundo de un documento. `None` si su montón está ocupado: solo pasa si se llama desde dentro de él.
    pub fn enter<T>(&self, living: &Living, work: impl FnOnce(&mut Context, &Rc<World>) -> T) -> Option<T> {
        let mut ctx = living.agent.ctx.try_borrow_mut().ok()?;
        ctx.note_memory();
        let out = ctx.in_realm(&living.realm, |ctx| work(ctx, &living.world));
        ctx.note_memory();
        Some(out)
    }

    /// El montón de los documentos de un origen.
    fn agent(&self, origin: &Origin) -> Rc<Agent> {
        let mut agents = self.agents.borrow_mut();
        agents.retain(|agent| agent.strong_count() > 0);
        if let Some(agent) = agents.iter().filter_map(Weak::upgrade).find(|agent| agent.origin == *origin) {
            return agent;
        }
        let languages = self.options.borrow().languages.clone();
        let mut ctx = Context::with_host(Rc::new(js::WebHost(languages)));
        ctx.set_stack_size(self.limits.0);
        ctx.set_memory_limit(self.limits.1);
        // Un `Worker` puede no devolver nunca el control, y a nadie le molesta que se pare.
        ctx.leave_sweeping_to_host(self.inside.is_none());
        let agent = Rc::new(Agent {
            origin: origin.clone(),
            models: RefCell::default(),
            ctx: RefCell::new(ctx),
            pulse: Rc::default(),
            is_new: Cell::new(true),
            windows: RefCell::default(),
        });
        agents.push(Rc::downgrade(&agent));
        agent
    }

    /// Quita un marco con todo lo que lleva dentro.
    pub fn remove(&self, frame: &Rc<Frame>) {
        self.clear(frame);
        frame.is_alive.set(false);
        self.frames.borrow_mut().remove(&frame.id);
        for agent in self.agents.borrow().iter().filter_map(Weak::upgrade) {
            // Quien ya tenga su ventana la conserva, y ve que está cerrada.
            let window = agent.windows.borrow_mut().remove(&frame.id);
            drop(window);
        }
        if let Some(parent) = self.parent(frame) {
            parent.children.borrow_mut().retain(|child| child.id != frame.id);
            for slot in [&self.focused, &self.hovered] {
                if slot.get() == frame.id {
                    slot.set(parent.id);
                }
            }
        }
        if self.held.get().is_some_and(|(id, _)| id == frame.id) {
            self.held.set(None);
        }
        // Sus pasos dejan de contar en el historial.
        let mut steps = self.steps.borrow_mut();
        let behind = steps[..self.step.get()].iter().filter(|step| step.frame != frame.id).count();
        steps.retain(|step| step.frame != frame.id);
        self.step.set(behind);
    }

    /// Cierra el documento de un marco y quita los que hubiera dentro.
    fn clear(&self, frame: &Rc<Frame>) {
        let children = frame.children.borrow().clone();
        children.iter().for_each(|child| self.remove(child));
        frame.trip.set(None);
        frame.lazy.take();
        frame.picture.take();
        frame.reach.set(Reach::Near);
        self.clear_stage(frame);
        self.hub.forget(self, frame.id);
        let living = frame.living.take();
        self.farewells.borrow_mut().extend(living);
    }

    // ------------------------------------------------------------------ el paso del tiempo

    /// Atiende lo que haya llegado y lo que toque a esta hora, en todos los marcos.
    pub fn advance(self: &Rc<Tree>, now: Duration) {
        self.now.set(now);
        if self.options.borrow().is_live {
            self.shift.begin(self.until_picture());
        }
        // Un marco que se abre puede traer otros, que a veces contestan en el momento.
        for _ in 0..4 {
            self.receive_mail();
            self.receive();
            self.say_goodbye();
            self.tell_focus();
            self.stride();
            self.land();
            self.advance_frames();
            self.tend_stage();
            if self.landed.borrow().is_empty() || self.shift.is_cut() {
                break;
            }
        }
        self.say_goodbye();
        self.shift.end();
        // Una pestaña lo pide después de dibujar. Un `Worker` no dibuja.
        if self.inside.is_some() {
            self.keep_up(self.now.get(), &|| false);
        }
    }

    /// Lo que falta para que toque dibujar. Un `Worker` no dibuja nunca, y una página que no se ve, tampoco: se la atiende de tarde en tarde, y a trozos
    /// tardaría mucho más en cargar.
    fn until_picture(&self) -> Option<Duration> {
        if self.inside.is_some() || self.is_hidden.get() {
            return None;
        }
        let now = self.now.get();
        // Aunque nadie haya pedido un fotograma, lo que se haga cambiará la página.
        let refresh = self.refresh.get().map_or(now + js::FRAME, |(every, last)| js::Grid::new(every, last).after(now));
        let frame = |frame: &Rc<Frame>| {
            let living = frame.living.borrow().clone()?;
            Some(living.world.next_frame()? + living.world.place.opened)
        };
        let first = self.all().iter().filter_map(frame).min();
        Some(first.map_or(refresh, |at| at.min(refresh)).saturating_sub(now))
    }

    /// Atiende a cada documento. Si no da tiempo a todos, la próxima vez se empieza por el que se ha quedado sin turno: si no, uno que no para dejaría a los
    /// demás esperando siempre.
    fn advance_frames(self: &Rc<Tree>) {
        let (frames, next) = (self.all(), self.shift.take_next());
        let first = frames.iter().position(|frame| frame.id == next).unwrap_or(0);
        for i in first..first + frames.len() {
            let frame = &frames[i % frames.len()];
            if frame.is_alive.get() {
                self.fit(frame);
            }
            if !self.shift.is_cut() {
                self.work(frame);
                if self.shift.is_cut() {
                    self.shift.leave(frames[(i + 1) % frames.len()].id);
                }
            }
            if first == 0 {
                self.prepare(frame);
            }
        }
        if first != 0 {
            // Lo de dibujar va siempre en el mismo orden: cada uno, después del que lo contiene.
            frames.iter().for_each(|frame| self.prepare(frame));
        }
    }

    /// Hace algo en un documento, si sigue ahí, con su reloj en hora.
    fn attend(self: &Rc<Tree>, frame: &Rc<Frame>, work: impl FnOnce(&mut Context, &Rc<World>, Duration)) {
        let Some(living) = frame.living.borrow().clone().filter(|_| frame.is_alive.get()) else { return };
        self.enter(&living, |ctx, world| {
            let now = (self.now.get() + self.shift.elapsed()).saturating_sub(world.place.opened);
            world.set_time(now, self.options.borrow().is_live);
            world.core.borrow_mut().images.now = now;
            work(ctx, world, now);
        });
    }

    /// Cuántos nodos hay en todos los documentos, y cuántos objetos en todos los montones.
    pub fn counts(&self) -> (usize, usize) {
        let living = self.all().into_iter().filter_map(|frame| frame.living.borrow().clone());
        let nodes = living.map(|living| living.world.read(faro_dom::Document::len)).sum();
        let agents = self.agents.borrow();
        let agents = agents.iter().filter_map(Weak::upgrade);
        (nodes, agents.filter_map(|agent| Some(agent.ctx.try_borrow().ok()?.live_objects())).sum())
    }

    /// Hace lo que un documento tiene pendiente. De cada clase de cosa, al menos una, aunque ya no quede tiempo: así ninguna deja a otra sin turno.
    fn work(self: &Rc<Tree>, frame: &Rc<Frame>) {
        self.attend(frame, |ctx, world, now| {
            world.take_answers(ctx);
            js::tell_news(ctx, world);
            js::tell_media(ctx, world);
            js::pump(ctx);
            world.run_tasks(ctx);
            world.run_timers(ctx, now, MAX_TIMERS);
            js::finish_sheets(ctx);
            js::finish_images(ctx);
            js::finish_uses(ctx);
            js::finish_fonts(ctx);
            if !self.shift.is_cut() {
                js::pump(ctx);
            }
            ctx.release_unused_code();
        });
    }

    /// Lo que va antes de dibujar un documento: su fotograma, si toca, y poner las cajas en su sitio.
    fn prepare(self: &Rc<Tree>, frame: &Rc<Frame>) {
        self.attend(frame, |ctx, world, now| {
            let is_frame = world.is_frame_due();
            if is_frame {
                world.start_frame();
                world.run_frame(ctx);
            }
            if !self.shift.is_cut() {
                world.run_tasks(ctx);
            }
            // Al colocar las cajas se descubre qué más hace falta: imágenes de fondo, fuentes…
            world.core.borrow_mut().update_layout();
            world.mend_focus(ctx);
            self.close_hollows(frame, world, now);
            if is_frame {
                js::get_ready(ctx);
            }
            // Y cómo ha acabado lo que ya había llegado.
            js::finish_uses(ctx);
            if !self.shift.is_cut() {
                js::pump(ctx);
            }
            world.collect_nodes(now);
        });
        if frame.is_alive.get() {
            self.start_lazy(frame);
        }
    }

    /// Quita de la vista los huecos de los anuncios que no han salido, si toca mirarlo.
    fn close_hollows(&self, frame: &Rc<Frame>, world: &World, now: Duration) {
        if world.core.borrow().next_hollows().is_none_or(|at| at > now) {
            return;
        }
        let is_blank = |child: &&Rc<Frame>| {
            let living = child.living.borrow().clone();
            living.is_some_and(|living| {
                let core = living.world.core.borrow();
                core.has_stopped() && core.is_blank()
            })
        };
        let blank = frame.children.borrow().iter().filter(is_blank).filter_map(|child| child.owner.get()).collect();
        world.core.borrow_mut().close_hollows(now, &blank);
        // A quien lo enmarca le puede haber quedado un hueco con este marco dentro.
        let outer = self.parent(frame).and_then(|outer| outer.living.borrow().clone());
        if let (Some(outer), Some(owner)) = (outer, frame.owner.get()) {
            outer.world.core.borrow_mut().note_stopped_frame(owner);
        }
    }

    /// Cuenta a los documentos que se han cerrado que ya no están.
    fn say_goodbye(&self) {
        for living in self.farewells.take() {
            self.enter(&living, js::unload);
        }
    }

    /// Cuándo hay que volver a llamar a [`advance`](Self::advance) aunque no llegue nada.
    pub fn next_wakeup(&self) -> Option<Duration> {
        let upkeep = self.upkeep.next().filter(|_| self.inside.is_some());
        self.next_task().into_iter().chain(self.next_image()).chain(upkeep).min()
    }

    /// Cuándo cambia de fotograma alguna imagen. Las que no se ven no hace falta que se muevan.
    fn next_image(&self) -> Option<Duration> {
        let next = |frame: &Rc<Frame>| {
            let living = frame.living.borrow().clone()?;
            let at = living.world.core.borrow().next_change().filter(|_| self.is_shown(frame))?;
            Some(at + living.world.place.opened)
        };
        self.all().iter().filter_map(next).min()
    }

    /// Cuándo hay algo que hacer, sin contar con volver a dibujar.
    pub fn next_task(&self) -> Option<Duration> {
        if !self.inbox.is_empty()
            || !self.focus_news.borrow().is_empty()
            || !self.landed.borrow().is_empty()
            || !self.farewells.borrow().is_empty()
            || self.strides.get() != 0
            || self.stage.is_due()
        {
            return Some(self.now.get());
        }
        let next = |frame: &Rc<Frame>| {
            let living = frame.living.borrow().clone()?;
            let world = &living.world;
            let frame = world.next_frame();
            let is_due = world.has_tasks() || world.live.has_news() || world.core.borrow().sheets.has_news();
            let is_due = is_due || world.core.borrow().has_font_news() || world.core.borrow().has_media_news();
            let task = is_due.then(|| world.now.get());
            let hollows = world.core.borrow().next_hollows();
            let next = [world.next_timer(), frame, task, hollows].into_iter().flatten().min();
            next.map(|at| at + world.place.opened)
        };
        self.all().iter().filter_map(next).min()
    }

    /// Un documento todavía no ha terminado de cargar, o se espera otro.
    pub fn is_loading(&self, frame: &Frame) -> bool {
        if frame.trip.get().is_some() || self.landed.borrow().iter().any(|(id, _)| *id == frame.id) {
            return true;
        }
        let living = frame.living.borrow().clone();
        living.is_some_and(|living| living.world.is_loading()) || self.has_loading_children(frame)
    }

    /// Alguno de los marcos de dentro no ha terminado. El suceso `load` los espera, salvo a los que se han dejado para luego.
    pub fn has_loading_children(&self, frame: &Frame) -> bool {
        frame.children.borrow().iter().any(|child| !child.is_deferred.get() && self.is_loading(child))
    }

    // ------------------------------------------------------------------ lo que hace la persona

    /// La persona acaba de hacer algo.
    fn note_activation(&self) {
        self.activated.set(Some(self.now.get()));
        self.is_spent.set(false);
    }

    /// Hace poco que la persona ha hecho algo.
    pub fn is_activated(&self) -> bool {
        !self.is_spent.get() && self.activated.get().is_some_and(|at| self.now.get().saturating_sub(at) <= ACTIVATION)
    }

    /// Lo mismo, para algo que solo se puede hacer una vez por gesto: con el mismo no se puede después abrir otra pestaña.
    pub fn spend_activation(&self) -> bool {
        let is_activated = self.is_activated();
        self.is_spent.set(self.is_spent.get() || is_activated);
        is_activated
    }

    /// La persona ha hecho algo en esta página, aunque haga mucho.
    pub fn was_activated(&self) -> bool {
        self.activated.get().is_some()
    }

    /// Cuánto hay detrás y delante en el historial de esta página.
    pub fn depth(&self) -> (usize, usize) {
        (self.step.get(), self.steps.borrow().len() - self.step.get())
    }

    /// El origen de un marco: el de su documento o, si aún no tiene, el que tendrá el que está en blanco.
    pub fn origin_of(&self, frame: &Rc<Frame>) -> Option<Origin> {
        frame.living.borrow().as_ref().map(|living| living.world.place.origin.clone())
    }
}

impl Living {
    pub fn is_in(&self, agent: &Weak<Agent>) -> bool {
        Weak::ptr_eq(&Rc::downgrade(&self.agent), agent)
    }
}
