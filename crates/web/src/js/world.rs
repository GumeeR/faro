//! Lo que comparten la página y sus guiones.

use faro_base::hash::{HashMap, HashSet};
use std::cell::{Cell, RefCell};
use std::collections::{BTreeMap, VecDeque};
use std::rc::{Rc, Weak};
use std::sync::Arc;
use std::time::{Duration, Instant};

use faro_css::{ElementState, SelectorList};
use faro_dom::{Document, NodeId, NodeKind, names};
use faro_html::Parser;
use faro_js::{
    ConsoleLevel, Context, ErrorLocation, Host, JsResult, JsString, ModuleRequest, Object, Reservation, Script, Trace,
    Tracer, Value, WeakObject,
};

use faro_url::Url;

use super::loose::{Grove, Hoard, Lists};
use super::named::{self, FormNames};
use super::natives::OwnDesk;
use super::script::Loader;
use super::scrolls::{Hand, Scrolls};
use super::target::{Kind, Target};
use super::words::Words;
use crate::core::Core;
use crate::embedder::Embedder;
use crate::frames::{Place, Pulse, Shift};
use crate::input::Popup;
use crate::languages::Languages;
use crate::live::Live;
use crate::network::{Arrival, Order, Purpose};
use crate::workers::WorkerNews;

/// Lo que puede estar un guion sin devolver el control antes de que se le corte.
const PATIENCE: Duration = Duration::from_secs(20);

/// Y si la persona ya ha pedido otra cosa.
const MANNERS: Duration = Duration::from_millis(500);

/// Cada cuánto hay un fotograma.
pub(crate) const FRAME: Duration = Duration::from_nanos(16_666_667);

/// Cada cuánto miran los observadores lo que se mueve sin contar con la página.
const GLANCE: Duration = Duration::from_millis(250);

/// Las horas a las que refresca la pantalla: `phase + n · every`, en nanosegundos la primera.
#[derive(Clone, Copy)]
pub(crate) struct Grid {
    every: Duration,
    phase: i128,
}

impl Grid {
    /// Cada cuánto refresca y cuándo lo hizo alguna vez.
    pub fn new(every: Duration, last: Duration) -> Grid {
        Grid { every, phase: last.as_nanos() as i128 }
    }

    /// Lo que puede temblar la hora que da la ventana. Lo que llega un pelo antes que un refresco es de ese y no del anterior: si no, habría dos
    /// fotogramas seguidos, o la página se volvería a dormir para nada.
    pub fn slack(self) -> Duration {
        self.every / 16
    }

    /// El último refresco que ya ha pasado a una hora.
    pub fn at_or_before(self, at: Duration) -> Duration {
        let (at, every) = (at.as_nanos() as i128, self.every.as_nanos() as i128);
        Duration::from_nanos((at - (at - self.phase).rem_euclid(every)).max(0) as u64)
    }

    /// El primero que viene después.
    pub fn after(self, at: Duration) -> Duration {
        let (at, every) = (at.as_nanos() as i128, self.every.as_nanos() as i128);
        Duration::from_nanos((at - (at - self.phase).rem_euclid(every) + every).max(0) as u64)
    }
}

/// Cada cuánto se buscan nodos que ya no usa nadie, si no han aparecido muchos de golpe.
const COLLECT_EVERY: Duration = Duration::from_secs(1);

/// Un mensaje de la consola.
#[derive(Clone, PartialEq, Debug)]
pub struct ConsoleLine {
    /// Lo grave que es.
    pub level: ConsoleLevel,
    /// Lo que dice, como lo escribiría Node.
    pub text: String,
}

/// A dónde quiere ir una página.
#[derive(Clone, PartialEq, Debug)]
pub struct Navigation {
    /// La dirección, ya completa.
    pub url: String,
    /// Hay que abrirla aparte: un enlace con `target=_blank`, con ⌘ o con la rueda.
    pub in_new_tab: bool,
    /// Hay que guardarla en vez de abrirla, y con qué nombre.
    pub download: Option<String>,
    /// Lo que manda un formulario con `method=post`, y su tipo.
    pub post: Option<(Vec<u8>, String)>,
    /// Ocupa el sitio de esta en el historial: `location.replace`, o la página aún no había terminado de cargar.
    pub replaces: bool,
    /// La persona ha hecho algo hace poco. Lo demás lo pide la página por su cuenta.
    pub is_by_person: bool,
}

/// Una función que hay que llamar a una hora.
pub(super) struct Timer {
    pub callback: Value,
    pub args: Vec<Value>,
    /// Cada cuánto se repite.
    pub every: Option<Duration>,
    /// Cuántos temporizadores ha puesto uno dentro de otro.
    pub nesting: u32,
}

/// Lo que espera una respuesta de la red.
pub(super) enum Waiting {
    /// Una función de JavaScript, a la que se llama cada vez que llega algo: con el principio de la respuesta o `null`, más contenido, si ya no hay
    /// más y, si se ha cortado, el motivo.
    Call(Object),
    /// El de un `Worker` que se está creando.
    Worker(u32),
    Module(ModuleRequest),
    Script(NodeId),
}

type Task = Box<dyn FnOnce(&mut Context) -> JsResult<()>>;

/// Qué es cada uno de los objetos que deja apuntados la preparación de un mundo.
#[derive(Clone)]
pub(crate) enum Noted {
    Prototype(String),
    Hook(String),
    /// El del propio documento.
    Document,
}

pub(crate) type Setup = Vec<(Noted, Object)>;

/// El estado de un documento con guiones. Va en su mundo de JavaScript, y se va con él.
pub(crate) struct World {
    /// El número de su mundo.
    pub(super) realm: u32,
    /// En qué marco está y qué puede hacer.
    pub place: Place,
    /// Cuánto JavaScript hay en marcha en su montón, que puede tener más documentos.
    pub(super) pulse: Rc<Pulse>,
    /// No hay que contar fuera que ha terminado de cargar.
    pub(super) is_silent: Cell<bool>,
    /// Está atendiendo su `unload`.
    pub(super) is_leaving: Cell<bool>,
    /// El nodo del documento, que no cambia. Está aparte para poder preguntarlo con `core` en uso.
    root: NodeId,
    pub core: RefCell<Core>,
    pub loader: RefCell<Loader>,
    /// El objeto de cada nodo que ya tiene uno: pedir dos veces el mismo nodo da el mismo objeto. Los guarda mientras viva el nodo, porque JavaScript
    /// puede haberles puesto propiedades. Ver `loose.rs`.
    pub(super) objects: RefCell<HashMap<NodeId, Object>>,
    /// Los formularios de los que se recuerda algo: hay que decirles cuándo pueden haber cambiado sus campos.
    pub(super) forms: RefCell<Vec<WeakObject>>,
    /// Los documentos sin ventana en los que la página está escribiendo, con su analizador.
    pub(super) apart: RefCell<Vec<(NodeId, Parser)>>,
    /// Los nombres que son una propiedad del objeto del documento.
    pub(super) shown_names: RefCell<HashSet<Box<str>>>,
    /// Las listas de los elementos que comparten nombre, desde la ventana y desde el documento.
    pub(super) named_lists: RefCell<HashMap<String, WeakObject>>,
    pub(super) words: Words,
    /// Los últimos selectores que ha usado la página, ya leídos.
    pub(super) selectors: RefCell<HashMap<JsString, SelectorList>>,
    /// Las listas de nodos que no cambian.
    pub(super) lists: RefCell<Lists>,
    /// Cómo están repartidos los nodos sueltos, durante una recolección a fondo.
    pub(super) grove: RefCell<Option<Grove>>,
    pub(super) hoard: Cell<Hoard>,
    /// El prototipo de cada interfaz.
    prototypes: RefCell<HashMap<String, Object>>,
    /// Las funciones que la parte de JavaScript da a la de Rust.
    hooks: RefCell<HashMap<String, Object>>,
    pub(super) timers: RefCell<BTreeMap<(Duration, u32), Timer>>,
    pub(super) last_timer: Cell<u32>,
    /// El anidamiento del temporizador en marcha.
    pub(super) nesting: Cell<u32>,
    /// Lo que hay que llamar antes de dibujar.
    pub(super) frame_callbacks: RefCell<BTreeMap<u32, Object>>,
    pub(super) tasks: RefCell<VecDeque<Task>>,
    pub(super) waiting: RefCell<HashMap<u64, Waiting>>,
    /// Lo que ha llegado de la red y aún no se ha entregado.
    arrived: RefCell<VecDeque<(u64, Arrival)>>,
    /// La hora de la página, desde que se abrió.
    pub now: Cell<Duration>,
    pub focused: Cell<Option<NodeId>>,
    /// El que ha abierto algo por encima de la página y espera a que la persona elija. Un campo de archivos no suele estar en el documento.
    pub asking: Cell<Option<NodeId>>,
    pub(super) is_observing: Cell<bool>,
    /// La página ha definido algún elemento.
    pub(super) has_customs: Cell<bool>,
    /// Lo que se está cambiando de sitio es un `moveBefore`: no se desmonta nada.
    pub(super) moving: Cell<bool>,
    /// Hay algún árbol de sombra.
    pub(super) has_shadows: Cell<bool>,
    /// Lo que enseñaba cada ranura la última vez que se avisó de que había cambiado.
    pub(super) slots: RefCell<HashMap<NodeId, Vec<NodeId>>>,
    /// Los árboles de sombra cuyas ranuras hay que volver a mirar.
    pub(super) slots_due: RefCell<HashSet<NodeId>>,
    pub(super) has_content_loaded: Cell<bool>,
    /// Los `MutationObserver` que miran algo.
    pub(super) observers: RefCell<Vec<Object>>,
    /// Los WebSocket y los `EventSource`.
    pub live: Live,
    /// Las cuentas de `crypto.subtle` que se hacen en otro hilo, y la memoria de sus datos. Soltar la marca las para.
    pub(super) sums: RefCell<HashMap<u32, (Arc<()>, Reservation)>>,
    /// Por dónde usa sus bases de datos, si ha usado alguna.
    pub(super) desk: RefCell<Option<Rc<OwnDesk>>>,
    /// Las funciones de la página que han lanzado algo sin capturar.
    pub(super) failures: Cell<u32>,
    /// Hay observadores que miran la página en cada fotograma.
    pub(super) watches_frames: Cell<bool>,
    /// Hay que contar a la página lo que ha entrado o salido de la pantalla completa.
    pub(super) owes_screen_news: Cell<bool>,
    /// Alguno ha mirado algo de otro documento.
    pub(super) watches_others: Cell<bool>,
    /// La página ha dicho que se va a ir sola.
    pub(super) refresh: RefCell<Option<super::refresh::Refresh>>,
    /// Por qué movimiento iba la página la última vez que miraron. Sin ninguno, hay uno nuevo que aún no ha mirado.
    pub(super) seen_moves: Cell<Option<u64>>,
    /// Y qué recolocación. Ninguna si acaban de empezar a mirar algo.
    pub(super) seen_layouts: Cell<Option<u64>>,
    /// Cómo estaba la página la última vez que se miró si lo que tiene el foco aún puede tenerlo.
    seen_focus: Cell<(u64, u64)>,
    /// Los temporizadores anulados mientras se llama a los que tocan.
    pub(super) cleared: RefCell<HashSet<u32>>,
    /// Lo que se desplaza, para contarlo en el próximo fotograma.
    pub(super) scrolls: RefCell<Scrolls>,
    /// Las imágenes que aún no han contado cómo han acabado.
    pub(super) images: RefCell<Vec<NodeId>>,
    /// Lo que tiene, o ha tenido, alguna función para la rueda.
    pub(super) wheel_targets: RefCell<Vec<Weak<Target>>>,
    /// Cuándo se dio la hora por última vez: entre medias, el reloj sigue corriendo.
    pub(super) clock: Cell<Option<Instant>>,
    /// Cuándo se llamó por última vez a lo que va antes de dibujar.
    pub last_frame: Cell<Duration>,
    /// Cuándo se limpiaron los nodos sueltos por última vez y cuántos quedaron.
    collected: Cell<(Duration, usize)>,
    /// Nadie ve la página: no hay fotogramas hasta que vuelva a verse.
    pub is_hidden: Cell<bool>,
}

/// El estado del documento en cuyo mundo se está.
pub(crate) fn world(ctx: &Context) -> Rc<World> {
    ctx.realm().state::<World>().expect("se guarda antes de ejecutar nada")
}

impl Trace for World {
    /// Lo que guarda de su propio montón. Lo que falte aquí no se pierde: solo tarda en soltarse hasta que se cierre la página.
    fn trace(&self, tracer: &mut Tracer<'_>) {
        for map in [&self.prototypes, &self.hooks] {
            if let Ok(map) = map.try_borrow() {
                map.values().for_each(|object| object.trace(tracer));
            }
        }
        self.trace_nodes(tracer);
        if let Ok(timers) = self.timers.try_borrow() {
            for timer in timers.values() {
                timer.callback.trace(tracer);
                timer.args.iter().for_each(|arg| arg.trace(tracer));
            }
        }
        if let Ok(callbacks) = self.frame_callbacks.try_borrow() {
            callbacks.values().for_each(|object| object.trace(tracer));
        }
        if let Ok(waiting) = self.waiting.try_borrow() {
            for waiting in waiting.values() {
                if let Waiting::Call(object) = waiting {
                    object.trace(tracer);
                }
            }
        }
    }

    fn purge(&self) {
        self.purge_nodes();
    }
}

impl World {
    pub fn new(realm: u32, mut core: Core, loader: Loader, pulse: Rc<Pulse>, place: Place) -> World {
        core.document.watch_shown();
        let wake = place.tree.options.borrow().wake.clone();
        World {
            realm,
            live: Live::new(wake),
            place,
            pulse,
            is_silent: Cell::new(false),
            is_leaving: Cell::new(false),
            root: core.document.root(),
            core: RefCell::new(core),
            loader: RefCell::new(loader),
            objects: RefCell::default(),
            forms: RefCell::default(),
            apart: RefCell::default(),
            shown_names: RefCell::default(),
            named_lists: RefCell::default(),
            words: Words::default(),
            selectors: RefCell::default(),
            lists: RefCell::default(),
            grove: RefCell::default(),
            hoard: Cell::default(),
            prototypes: RefCell::default(),
            hooks: RefCell::default(),
            timers: RefCell::default(),
            last_timer: Cell::new(0),
            nesting: Cell::new(0),
            frame_callbacks: RefCell::default(),
            tasks: RefCell::default(),
            waiting: RefCell::default(),
            arrived: RefCell::default(),
            observers: RefCell::default(),
            now: Cell::new(Duration::ZERO),
            focused: Cell::new(None),
            asking: Cell::new(None),
            is_observing: Cell::new(false),
            has_customs: Cell::new(false),
            moving: Cell::new(false),
            has_shadows: Cell::new(false),
            slots: RefCell::default(),
            slots_due: RefCell::default(),
            has_content_loaded: Cell::new(false),
            sums: RefCell::default(),
            desk: RefCell::default(),
            failures: Cell::new(0),
            watches_frames: Cell::new(false),
            owes_screen_news: Cell::new(false),
            watches_others: Cell::new(false),
            refresh: RefCell::default(),
            seen_moves: Cell::new(None),
            seen_layouts: Cell::new(None),
            seen_focus: Cell::new((0, 0)),
            cleared: RefCell::default(),
            scrolls: RefCell::default(),
            images: RefCell::default(),
            wheel_targets: RefCell::default(),
            clock: Cell::new(None),
            last_frame: Cell::new(Duration::ZERO),
            collected: Cell::default(),
            is_hidden: Cell::new(false),
        }
    }

    /// Lee algo del documento.
    pub fn read<T>(&self, read: impl FnOnce(&Document) -> T) -> T {
        read(&self.core.borrow().document)
    }

    /// Cambia el documento. Quien llame tiene que avisar después con [`settle`](super::mutation::settle).
    pub fn write<T>(&self, write: impl FnOnce(&mut Document) -> T) -> T {
        write(&mut self.core.borrow_mut().document)
    }

    /// Pone la hora. Con `is_live` sigue corriendo sola hasta la próxima vez.
    pub fn set_time(&self, now: Duration, is_live: bool) {
        self.now.set(now);
        let grid = self.grid().unwrap_or(Grid::new(FRAME, self.last_frame.get()));
        self.core.borrow().shared.clock.set(now, is_live, grid);
        self.clock.set(is_live.then(Instant::now));
    }

    /// La hora. Si la da un reloj de verdad, también avanza dentro de un guion largo.
    pub fn now(&self) -> Duration {
        self.now.get() + self.clock.get().map_or(Duration::ZERO, |at| at.elapsed())
    }

    /// Cambia la dirección sin cambiar de página.
    pub fn set_url(&self, url: Url) {
        self.core.borrow_mut().url = url;
    }

    /// Quien contesta a los avisos y guarda las cosas de la página.
    pub fn embedder(&self) -> Option<Rc<dyn Embedder>> {
        self.place.tree.options.borrow().embedder.clone()
    }

    /// Pide abrir algo por encima de la página.
    pub fn open_popup(&self, popup: Popup) {
        let is_over = matches!(&popup, Popup::Suggestions { suggestions, .. } if suggestions.is_empty());
        self.asking.set((!is_over).then(|| popup.node()));
        *self.place.tree.popup.borrow_mut() = Some((self.place.frame.id, popup));
    }

    /// Todavía falta algo por llegar, o no se ha terminado de leer el documento.
    pub fn is_loading(&self) -> bool {
        self.core.borrow().is_loading() || self.owes_arrivals() || !self.loader.borrow().is_done()
    }

    /// Ha llegado algo que el documento espera y todavía no se le ha dado. Lo que pide un guion por su cuenta no cuenta.
    pub(super) fn owes_arrivals(&self) -> bool {
        let waiting = self.waiting.borrow();
        let is_own = |(id, _): &(u64, Arrival)| waiting.get(id).is_some_and(|it| !matches!(it, Waiting::Call(_)));
        self.arrived.borrow().iter().any(is_own)
    }

    /// Apunta que algo se ha movido de una vez, sin que lo haga la persona.
    pub fn scrolled(&self, node: NodeId) {
        let is_back = self.core.borrow_mut().is_back(node);
        let mut scrolls = self.scrolls.borrow_mut();
        if !is_back {
            scrolls.pass(node);
        }
        scrolls.settle(node);
    }

    /// Apunta que la persona ha movido algo.
    pub fn carried(&self, node: NodeId) {
        self.core.borrow_mut().is_back(node);
        self.scrolls.borrow_mut().carry(node);
    }

    /// La persona sigue moviendo cosas. Con `pause`, si pasa eso sin que haga nada más es que lo ha dejado.
    pub fn grip(&self, hand: Hand, pause: Option<Duration>) {
        self.scrolls.borrow_mut().grip(hand, pause.map(|pause| self.now() + pause));
    }

    /// La persona lo deja, salvo que antes de eso siga.
    pub fn lift(&self, hand: Hand, after: Duration) {
        self.scrolls.borrow_mut().lift(hand, self.now() + after);
    }

    /// Apunta algo que puede tener funciones para la rueda.
    pub(super) fn watch_wheel(&self, target: &Rc<Target>) {
        let mut targets = self.wheel_targets.borrow_mut();
        // Los que ya no existen se quitan cada vez que se dobla la lista.
        if targets.len().is_power_of_two() {
            targets.retain(|target| target.strong_count() > 0);
        }
        targets.push(Rc::downgrade(target));
    }

    /// Cambia el elemento que tiene el foco, sin avisar a nadie. Si va camino de `next`, lo que contiene a los dos lo sigue teniendo dentro: puede ser lo que
    /// hace que `next` se vea.
    pub fn set_focused(&self, new: Option<NodeId>, by_keyboard: bool, next: Option<NodeId>) {
        use ElementState as S;
        let old = self.focused.replace(new);
        self.move_keyboard(old, new);
        let mut core = self.core.borrow_mut();
        core.focused = new;
        let kept = next.map_or_else(Vec::new, |next| around(&core.document, next));
        for (node, on) in old.map(|n| (n, false)).into_iter().chain(new.map(|n| (n, true))) {
            let shows = by_keyboard || crate::fields::is_typed(&core.document, node);
            core.set_state(node, S::FOCUS, on);
            core.set_state(node, S::FOCUS_VISIBLE, on && shows);
            // Los componentes en los que está también lo tienen.
            let host =
                |node: NodeId| core.document.containing_shadow_root(node).and_then(|root| core.document.host(root));
            let hosts: Vec<NodeId> = std::iter::successors(host(node), |outer| host(*outer)).collect();
            for host in hosts {
                core.set_state(host, S::FOCUS, on);
            }
            for outer in around(&core.document, node).into_iter().filter(|outer| on || !kept.contains(outer)) {
                core.set_state(outer, S::FOCUS_WITHIN, on);
            }
        }
    }

    /// El foco iba para este y no ha llegado: lo que lo contiene deja de tenerlo dentro, salvo que contenga a quien lo tiene ahora.
    pub fn miss_focus(&self, next: NodeId) {
        let mut core = self.core.borrow_mut();
        let held = self.focused.get().map_or_else(Vec::new, |node| around(&core.document, node));
        for outer in around(&core.document, next).into_iter().filter(|outer| !held.contains(outer)) {
            core.set_state(outer, ElementState::FOCUS | ElementState::FOCUS_WITHIN, false);
        }
    }

    /// Si lo que tiene el foco se ha escondido o se ha desactivado, lo pierde. Se mira antes de dibujar, así que no importa lo que haya cambiado por el camino.
    pub fn mend_focus(&self, ctx: &mut Context) {
        if self.focused.get().is_none() {
            return;
        }
        let now = {
            let core = self.core.borrow();
            (core.document.version(), core.stirs())
        };
        if self.seen_focus.replace(now) != now {
            self.run(ctx, |ctx| self.hook(ctx, "focusDoubted", &[]));
        }
    }

    /// El teclado sigue al foco: entra en el marco que lo recibe, o vuelve a este.
    fn move_keyboard(&self, old: Option<NodeId>, new: Option<NodeId>) {
        let own = &self.place.frame;
        let child = |node: NodeId| own.children.borrow().iter().find(|c| c.owner.get() == Some(node)).cloned();
        match new {
            Some(node) => match child(node) {
                Some(child) => self.place.tree.ask_focus(self, &child, false),
                None => self.place.tree.ask_focus(self, own, true),
            },
            None if old.is_some_and(|old| child(old).is_some()) => {
                // Solo si no se ha ido ya a otra parte.
                let focused = self.place.tree.focused_frame();
                if self.place.tree.lineage(&focused).iter().any(|frame| frame.id == own.id) {
                    self.place.tree.take_focus(own);
                }
            }
            None => {}
        }
    }

    pub fn root(&self) -> NodeId {
        self.root
    }

    // ------------------------------------------------------------------ clases y objetos

    pub fn register(&self, name: &str, prototype: Object) {
        self.prototypes.borrow_mut().insert(name.to_owned(), prototype);
    }

    pub fn prototype(&self, name: &str) -> Option<Object> {
        self.prototypes.borrow().get(name).cloned()
    }

    /// De qué clase es el objeto del documento.
    pub fn document_interface(document: &Document) -> &'static str {
        interface(document, document.root())
    }

    /// Lo que deja apuntado la preparación.
    pub fn setup(&self) -> Setup {
        let (prototypes, hooks, objects) = (self.prototypes.borrow(), self.hooks.borrow(), self.objects.borrow());
        debug_assert!(objects.len() <= 1, "nadie ha usado más nodos que el documento");
        let prototypes = prototypes.iter().map(|(name, object)| (Noted::Prototype(name.clone()), object.clone()));
        let hooks = hooks.iter().map(|(name, object)| (Noted::Hook(name.clone()), object.clone()));
        let document = objects.get(&self.root()).map(|object| (Noted::Document, object.clone()));
        prototypes.chain(hooks).chain(document).collect()
    }

    /// Apunta lo mismo en el estado de un mundo que es copia de ese.
    pub fn adopt_setup(&self, setup: Setup) {
        for (noted, object) in setup {
            match noted {
                Noted::Prototype(name) => self.register(&name, object),
                Noted::Hook(name) => self.set_hook(&name, object),
                Noted::Document => {
                    // El número puede ser otro.
                    if let Some(target) = object.data::<Target>() {
                        target.kind.set(Kind::Node(self.root()));
                    }
                    self.adopt_object(self.root(), object);
                }
            }
        }
    }

    /// El objeto de un nodo: el que ya tuviera, o uno nuevo de su clase.
    pub fn object(&self, ctx: &mut Context, node: NodeId) -> Object {
        if let Some(object) = self.objects.borrow().get(&node) {
            return object.clone();
        }
        debug_assert!(self.read(|d| d.is_alive(node)), "alguien ha guardado el número de un nodo y no el nodo");
        let interface = self.read(|d| interface(d, node));
        let proto = self.prototype(interface).or_else(|| self.prototype(fallback(interface)));
        let proto = proto.or_else(|| self.prototype("Node")).expect("las clases se definen al empezar");
        let object = ctx.new_object_with(&proto, self.target(ctx, node));
        self.adopt_object(node, object.clone());
        object
    }

    /// Lo que lleva dentro el objeto de un nodo.
    pub(super) fn target(&self, ctx: &Context, node: NodeId) -> Target {
        if self.read(|d| d.is_html(node, &names::FORM)) {
            Target::form(node, FormNames::new(&world(ctx)))
        } else {
            Target::new(Kind::Node(node))
        }
    }

    /// Dice cuál es el objeto de un nodo que acaba de crear un constructor.
    pub fn adopt_object(&self, node: NodeId, object: Object) {
        if node == self.root() {
            named::prepare_document(&object);
        }
        self.objects.borrow_mut().insert(node, object);
    }

    /// Suelta el objeto de un nodo que se va a otro documento.
    pub(super) fn forget_object(&self, node: NodeId) -> Option<Object> {
        self.objects.borrow_mut().remove(&node)
    }

    /// El objeto de un nodo, si ya tiene.
    pub fn known_object(&self, node: NodeId) -> Option<Object> {
        self.objects.borrow().get(&node).cloned()
    }

    pub fn object_or_null(&self, ctx: &mut Context, node: Option<NodeId>) -> Value {
        node.map_or(Value::Null, |node| self.object(ctx, node).into())
    }

    /// Libera los trozos de documento que ya no usa nadie, si toca: hay que repasar todos los nodos, y una página que se mueve pasa por aquí en cada
    /// fotograma.
    pub fn collect_nodes(&self, now: Duration) {
        let (last, count) = self.collected.get();
        let is_due = now.saturating_sub(last) >= COLLECT_EVERY;
        if !is_due && self.core.borrow().document.len() < count + count / 2 + 1000 {
            return;
        }
        self.free_nodes();
        self.count_loose();
        self.core.borrow_mut().forget_images();
        self.collected.set((now, self.core.borrow().document.len()));
    }

    // ------------------------------------------------------------------ llamar a JavaScript

    pub fn set_hook(&self, name: &str, function: Object) {
        self.hooks.borrow_mut().insert(name.to_owned(), function);
    }

    /// La función, para quien la necesita a ella.
    pub(super) fn hook_function(&self, name: &str) -> Option<Object> {
        self.hooks.borrow().get(name).cloned()
    }

    /// En el documento se está oyendo algo.
    pub fn is_sounding(&self) -> bool {
        self.core.borrow().is_sounding()
    }

    /// Llama a una función de la parte de JavaScript. Si no existe, no hace nada.
    pub fn hook(&self, ctx: &mut Context, name: &str, args: &[Value]) -> JsResult {
        let hook = self.hooks.borrow().get(name).cloned();
        hook.map_or(Ok(Value::Undefined), |hook| hook.call(ctx, &Value::Undefined, args))
    }

    /// Ejecuta algo que puede llamar a JavaScript, avisa si falla y, si no queda nada a medias, vacía la cola de microtareas.
    pub fn run<T>(&self, ctx: &mut Context, work: impl FnOnce(&mut Context) -> JsResult<T>) -> Option<T> {
        let depth = self.pulse.depth.get();
        if depth == 0 {
            self.pulse.since.set(Some(Instant::now()));
            self.pulse.turn.set(self.pulse.turn.get() + 1);
        }
        self.pulse.depth.set(depth + 1);
        let result = work(ctx);
        let out = match result {
            Ok(value) => Some(value),
            Err(error) => {
                self.failures.set(self.failures.get().wrapping_add(1));
                report(ctx, self, &error);
                None
            }
        };
        self.pulse.depth.set(depth);
        if depth == 0 {
            self.pulse.depth.set(1);
            ctx.run_jobs();
            // Lo que queda por hacer se hace con todo quieto.
            for ending in self.pulse.endings.take() {
                ending(ctx);
            }
            self.pulse.depth.set(0);
            self.pulse.since.set(None);
        }
        out
    }

    /// Hace algo como si no hubiera nada en marcha: las microtareas de lo que se llame dentro se hacen detrás de cada función, y no al final. Solo se puede
    /// en una tarea, cuando aún no se está ejecutando nada de la página.
    pub fn at_rest<T>(&self, ctx: &mut Context, work: impl FnOnce(&mut Context) -> T) -> T {
        let depth = self.pulse.depth.replace(0);
        let out = work(ctx);
        self.pulse.depth.set(depth);
        out
    }

    /// Cierra sus bases de datos.
    pub fn close_desk(&self) {
        let desk = self.desk.take();
        drop(desk);
    }

    /// Llama a una función de la página.
    pub fn call(&self, ctx: &mut Context, function: &Object, this: &Value, args: &[Value]) -> Option<Value> {
        self.run(ctx, |ctx| function.call(ctx, this, args))
    }

    /// Deja algo para cuando no haya nada en marcha.
    pub fn queue(&self, task: impl FnOnce(&mut Context) -> JsResult<()> + 'static) {
        self.tasks.borrow_mut().push_back(Box::new(task));
    }

    // ------------------------------------------------------------------ el paso del tiempo

    pub fn has_tasks(&self) -> bool {
        !self.tasks.borrow().is_empty() || !self.arrived.borrow().is_empty() || self.loader.borrow().is_cut()
    }

    /// Lo que se puede trabajar antes de que toque dibujar.
    pub(super) fn shift(&self) -> &Shift {
        &self.place.tree.shift
    }

    /// Hace lo que estaba pendiente. Lo que se añada mientras tanto también, hasta un límite: una tarea puede dejar siempre otra.
    pub fn run_tasks(&self, ctx: &mut Context) {
        for _ in 0..1000 {
            let Some(task) = self.tasks.borrow_mut().pop_front() else { return };
            self.run(ctx, task);
            if self.shift().is_over(|| !self.tasks.borrow().is_empty()) {
                return;
            }
        }
    }

    pub fn next_timer(&self) -> Option<Duration> {
        self.timers.borrow().keys().next().map(|(at, _)| *at)
    }

    /// Llama a los temporizadores que ya tocan.
    pub fn run_timers(&self, ctx: &mut Context, now: Duration, limit: usize) {
        for _ in 0..limit {
            if self.next_timer().is_none_or(|at| at > now) {
                return;
            }
            let next = self.timers.borrow_mut().pop_first();
            let Some(((at, id), timer)) = next else { return };
            self.cleared.borrow_mut().clear();
            self.nesting.set(timer.nesting);
            let global = Value::from(ctx.global_this());
            match &timer.callback {
                Value::Object(function) if function.is_callable() => {
                    self.call(ctx, function, &global, &timer.args);
                }
                source => {
                    self.run(ctx, |ctx| {
                        let source = source.to_std_string(ctx)?;
                        let name = self.core.borrow().url.href();
                        ctx.run_script(&Script { source: &source, name: &name, first_line: 1 })
                    });
                }
            }
            self.nesting.set(0);
            if let Some(every) = timer.every
                && !self.cleared.borrow().contains(&id)
            {
                // Si se ha retrasado, no se recuperan las veces perdidas.
                let every = if timer.nesting > 5 { every.max(Duration::from_millis(4)) } else { every };
                let next = (at + every).max(now);
                let nesting = timer.nesting.saturating_add(1);
                self.timers.borrow_mut().insert((next, id), Timer { nesting, ..timer });
            }
            if self.shift().is_over(|| self.next_timer().is_some_and(|at| at <= now)) {
                return;
            }
        }
    }

    /// Empieza un fotograma. El siguiente cuenta desde cuando tocaba este, no desde que ha llegado: si no, cada pequeño retraso del reloj se sumaría al
    /// anterior y nunca se llegaría a los sesenta por segundo. Si el retraso es de uno entero, se vuelve a empezar.
    pub fn start_frame(&self) {
        if let Some(grid) = self.grid() {
            self.last_frame.set(grid.at_or_before(self.now.get() + grid.slack()));
            return;
        }
        let (now, due) = (self.now.get(), self.last_frame.get() + FRAME);
        self.last_frame.set(if now < due + FRAME { due } else { now });
    }

    /// Ya toca el siguiente fotograma.
    pub fn is_frame_due(&self) -> bool {
        let slack = self.grid().map_or(Duration::ZERO, Grid::slack);
        self.next_frame().is_some_and(|at| self.now.get() + slack >= at)
    }

    /// La hora de este fotograma. Es la del refresco, aunque la página se haya despertado algo tarde: así lo que se anima avanza siempre lo mismo.
    fn frame_time(&self) -> Duration {
        let now = self.now.get();
        if self.grid().is_some() { self.last_frame.get().min(now) } else { now }
    }

    /// Cuándo toca el siguiente fotograma, si alguien lo quiere.
    pub fn next_frame(&self) -> Option<Duration> {
        if self.is_hidden.get() {
            return None;
        }
        let grid = self.grid();
        // Medio refresco de holgura: la hora que da la ventana tiembla, y con eso no puede haber dos en uno.
        let soon = match grid {
            Some(grid) => grid.after(self.last_frame.get() + grid.every / 2),
            None => self.last_frame.get() + FRAME,
        };
        if self.wants_frame() {
            return Some(soon);
        }
        // Lo que no acaba nunca puede estar más lejos de lo que cabe en una duración.
        let (step, moves) = {
            let core = self.core.borrow();
            (core.next_step(), core.animations.carries_around())
        };
        // Lo que mueve otro puede entrar o salir de la vista sin que nadie lo diga: los observadores lo miran de vez en cuando.
        let glance = (moves && self.watches_frames.get()).then(|| self.last_frame.get() + GLANCE);
        let step = step.and_then(|step| Duration::try_from_secs_f64(step.max(0.0) / 1000.0).ok());
        let at = soon.max([step, glance, self.scrolls.borrow().deadline()].into_iter().flatten().min()?);
        Some(grid.map_or(at, |grid| grid.after(at.saturating_sub(Duration::from_nanos(1)))))
    }

    /// La rejilla de la pantalla en el reloj de este documento, si la ventana la ha dicho.
    fn grid(&self) -> Option<Grid> {
        let (every, last) = self.place.tree.refresh.get()?;
        let nanos = |at: Duration| at.as_nanos() as i128;
        Some(Grid { every, phase: nanos(last) - nanos(self.place.opened) })
    }

    /// Alguien quiere que se le llame antes de dibujar.
    fn wants_frame(&self) -> bool {
        !self.frame_callbacks.borrow().is_empty()
            || self.owes_screen_news.get()
            || self.scrolls.borrow().is_due()
            || self.core.borrow().owes_shifts()
            || self.observers_are_behind()
    }

    /// Los observadores no han visto todavía cómo está ahora la página.
    fn observers_are_behind(&self) -> bool {
        if !self.watches_frames.get() {
            return false;
        }
        self.seen_moves.get() != Some(self.moves()) || self.core.borrow().is_unsettled()
    }

    /// Por qué movimiento va todo lo que decide lo que ven los observadores de este documento: también cuentan los que lo contienen y, si han mirado algo de
    /// otro, todos.
    fn moves(&self) -> u64 {
        let (tree, own) = (&self.place.tree, &self.place.frame);
        let others = if self.watches_others.get() { tree.all() } else { tree.lineage(own) };
        let others = others.iter().filter(|frame| !Rc::ptr_eq(frame, own)).filter_map(|f| f.living.borrow().clone());
        self.core.borrow().moves() + others.map(|other| other.world.core.borrow().moves()).sum::<u64>()
    }

    /// Da un paso en todo lo que se desplaza poco a poco. Devuelve lo que hay que contar: quién y qué, y quién ha llegado a donde le mandaron.
    fn step_scrolls(&self, now: Duration) -> (Vec<(NodeId, &'static str)>, Vec<NodeId>) {
        let (mut core, mut scrolls) = (self.core.borrow_mut(), self.scrolls.borrow_mut());
        for node in core.take_shifts() {
            scrolls.pass(node);
            // Si va de camino a otro sitio, aún no se ha acabado.
            if !core.is_gliding(node) {
                scrolls.settle(node);
            }
        }
        let (moved, arrived) = core.step_glides(now.as_secs_f64() * 1000.0);
        for node in moved {
            core.is_back(node);
            scrolls.pass(node);
        }
        arrived.iter().for_each(|node| scrolls.settle(*node));
        let every = self.grid().map_or(FRAME, |grid| grid.every);
        for node in core.step_rides(now, every) {
            core.is_back(node);
            scrolls.carry(node);
        }
        (scrolls.take(now, |node| core.is_riding(node)), arrived)
    }

    /// Lo que va antes de cada fotograma: `scroll`, las animaciones, `requestAnimationFrame` y los observadores de tamaño y de visibilidad.
    pub fn run_frame(&self, ctx: &mut Context) {
        let time = self.frame_time();
        let now = time.as_secs_f64() * 1000.0;
        self.core.borrow_mut().begin_frame(now);
        let (news, arrived) = self.step_scrolls(time);
        let has_scrolled = !news.is_empty();
        for (node, kind) in news {
            let object = self.object(ctx, node);
            super::event::dispatch_simple(ctx, &object, kind, node == self.root(), false);
        }
        // Las promesas de lo que se mandó desplazar se cumplen detrás de sus sucesos.
        if has_scrolled {
            let arrived: Vec<Value> = arrived.into_iter().map(|node| self.object(ctx, node).into()).collect();
            let arrived = ctx.new_array(arrived).into();
            self.run(ctx, |ctx| self.hook(ctx, "glided", &[arrived]));
        }
        super::animation::run_step(ctx, self, now);
        if self.owes_screen_news.take() {
            self.run(ctx, |ctx| self.hook(ctx, "screenNews", &[]));
        }
        let time = Value::from(now);
        let last = self.last_timer.get();
        // Los que se pidan desde aquí son para el siguiente.
        loop {
            let next = self.frame_callbacks.borrow().keys().next().copied().filter(|id| *id <= last);
            let Some(id) = next else { break };
            let callback = self.frame_callbacks.borrow_mut().remove(&id);
            if let Some(callback) = callback {
                self.call(ctx, &callback, &Value::Undefined, std::slice::from_ref(&time));
            }
        }
        self.settle_shifts();
        {
            let mut core = self.core.borrow_mut();
            if core.has_moorings() {
                core.update_layout();
                core.follow_anchors();
            }
        }
        if self.watches_frames.get() {
            self.tell_observers(ctx);
        }
        self.core.borrow_mut().end_frame();
    }

    /// Mira si alguna caja con barra no está donde estaba por lo que se ha recolocado.
    fn settle_shifts(&self) {
        let mut core = self.core.borrow_mut();
        if core.owes_shifts() {
            core.update_layout();
            core.settle_shifts();
        }
    }

    /// Avisa a los observadores. Primero a los de tamaños: lo que cambien al enterarse se coloca antes de dibujar y antes de mirar qué se ve.
    fn tell_observers(&self, ctx: &mut Context) {
        self.core.borrow_mut().settle_for_observers();
        let layouts = Some(self.core.borrow().layouts());
        let is_settled = self.seen_layouts.replace(layouts) == layouts;
        let is_late = self.run(ctx, |ctx| self.hook(ctx, "sizes", &[is_settled.into()]));
        self.settle_shifts();
        // Se apunta con las cajas puestas y antes de llamarlos: lo que cambien ellos pide otro fotograma. Y lo que no se haya contado, también.
        self.core.borrow_mut().settle_for_observers();
        let is_done = !is_late.is_some_and(|is_late| is_late.to_boolean());
        self.seen_moves.set(is_done.then(|| self.moves()));
        self.run(ctx, |ctx| self.hook(ctx, "sights", &[]));
    }

    /// Lo que haya dicho la preparación desde que había `lines` mensajes no es de la página, salvo que sea un fallo.
    pub fn forget_setup(&self, lines: usize) {
        let mut console = self.place.tree.console.borrow_mut();
        let start = lines.min(console.len());
        let said = console.split_off(start);
        console.extend(said.into_iter().filter(|line| line.level == ConsoleLevel::Error));
    }

    // ------------------------------------------------------------------ red y consola

    pub(super) fn request(&self, order: Order, waiting: Waiting) -> u64 {
        let is_background = matches!(waiting, Waiting::Call(_));
        let id = self.core.borrow_mut().request(order, is_background);
        self.waiting.borrow_mut().insert(id, waiting);
        id
    }

    pub(super) fn request_script(&self, url: faro_url::Url, waiting: Waiting) -> u64 {
        let order = self.core.borrow().order(url, Purpose::Script);
        self.request(order, waiting)
    }

    /// Recoge lo que ha llegado de la red y lo entrega en el mismo orden.
    pub fn take_answers(&self, ctx: &mut Context) {
        super::frames::give_blobs(ctx, self);
        let answers = self.core.borrow_mut().receive();
        self.arrived.borrow_mut().extend(answers);
        loop {
            let Some((id, arrival)) = self.arrived.borrow_mut().pop_front() else { return };
            self.arrive(ctx, id, arrival);
            if self.shift().is_over(|| !self.arrived.borrow().is_empty()) {
                return;
            }
        }
    }

    /// Entrega algo a quien lo espera.
    fn arrive(&self, ctx: &mut Context, id: u64, arrival: Arrival) {
        let caller = match self.waiting.borrow().get(&id) {
            Some(Waiting::Call(function)) => Some(function.clone()),
            _ => None,
        };
        if let Some(function) = caller {
            if arrival.is_last() {
                let finished = self.waiting.borrow_mut().remove(&id);
                drop(finished);
            }
            self.run(ctx, |ctx| {
                let args = super::natives::arrival_args(ctx, arrival)?;
                function.call(ctx, &Value::Undefined, &args).map(drop)
            });
            return;
        }
        // Lo demás se pide entero.
        let Arrival::Whole(outcome) = arrival else { return };
        let Some(waiting) = self.waiting.borrow_mut().remove(&id) else { return };
        match waiting {
            Waiting::Script(node) => super::script::arrived(ctx, node, outcome),
            Waiting::Module(request) => {
                let text = match outcome {
                    Ok(answer)
                        if answer.is_ok() && (answer.url.scheme() != "blob" || super::workers::is_known(&answer)) =>
                    {
                        Ok(crate::sheets::decode(&answer))
                    }
                    _ => Err(ctx.type_error(format!("Failed to fetch dynamically imported module: {}", request.url()))),
                };
                self.run(ctx, |ctx| {
                    request.finish(ctx, text);
                    Ok(())
                });
            }
            Waiting::Worker(worker) => super::workers::script_arrived(ctx, self, worker, outcome),
            Waiting::Call(_) => {}
        }
    }

    pub fn log(&self, level: ConsoleLevel, text: impl Into<String>) {
        self.place.tree.note_line(ConsoleLine { level, text: text.into() });
    }
}

/// Un error que nadie ha capturado: primero se cuenta a la página, con el suceso `error` de la ventana, y si no dice nada, a la consola.
pub(crate) fn report(ctx: &mut Context, world: &World, error: &Value) {
    if ctx.was_stopped() {
        // A un `Worker` lo suele parar quien lo creó, y entonces no hay nada que contar.
        match &world.place.tree.inside {
            Some(inside) if inside.is_over() => {}
            Some(_) => world.log(ConsoleLevel::Error, "Se ha detenido un Worker que ocupaba demasiada memoria."),
            None => world.log(ConsoleLevel::Error, "Se ha detenido un guion que no terminaba."),
        }
        return;
    }
    let place = ctx.error_location(error);
    let at = place.map_or((String::new(), 0, 0), |ErrorLocation { name, line, column }| (name, line, column));
    let text = format!("Uncaught {}", ctx.format_error(error));
    let short = ctx.describe(error);
    let args = [Value::from(format!("Uncaught {short}")), at.0.clone().into(), at.1.into(), at.2.into(), error.clone()];
    let is_handled = match world.hook(ctx, "error", &args) {
        Ok(answer) => answer.to_boolean(),
        Err(_) => false,
    };
    match &world.place.tree.inside {
        _ if is_handled => {}
        // Quien lo creó puede querer saberlo.
        Some(inside) => {
            let message = format!("Uncaught {short}");
            inside.tell(WorkerNews::Error { message, file: at.0, line: at.1, column: at.2, text });
        }
        None => world.log(ConsoleLevel::Error, text),
    }
}

/// Lo que el motor de JavaScript le pide a la página.
pub(crate) struct WebHost(pub Languages);

impl Host for WebHost {
    fn locale(&self) -> &str {
        self.0.first()
    }

    fn console(&self, ctx: &mut Context, level: ConsoleLevel, args: &[Value]) -> JsResult<()> {
        let text = ctx.format_log(args)?;
        world(ctx).log(level, text);
        Ok(())
    }

    fn uncaught_error(&self, ctx: &mut Context, error: &Value) {
        report(ctx, &world(ctx), error);
    }

    fn unhandled_rejection(&self, ctx: &mut Context, promise: &Object, reason: &Value) {
        let world = world(ctx);
        let is_handled = world.hook(ctx, "rejection", &[promise.clone().into(), reason.clone()]);
        if !is_handled.is_ok_and(|v| v.to_boolean()) {
            let text = ctx.format_error(reason);
            world.log(ConsoleLevel::Error, format!("Uncaught (in promise) {text}"));
        }
    }

    fn should_stop(&self, ctx: &mut Context) -> bool {
        let world = world(ctx);
        // Un `Worker` está para tardar: solo se para si ya no hace falta.
        if let Some(inside) = &world.place.tree.inside {
            return inside.should_stop(ctx);
        }
        world.pulse.since.get().is_some_and(|since| {
            let time = since.elapsed();
            time > PATIENCE || time > MANNERS && world.embedder().is_some_and(|embedder| embedder.is_waiting())
        })
    }

    fn resolve_module(&self, ctx: &mut Context, specifier: &str, referrer: Option<&str>) -> JsResult<String> {
        let world = world(ctx);
        let page = world.core.borrow().base();
        let base = referrer.and_then(|r| faro_url::Url::parse(r).ok()).unwrap_or(page);
        let found = world.loader.borrow().imports.resolve(specifier, &base);
        found.ok_or_else(|| {
            let why = if ["/", "./", "../"].iter().any(|start| specifier.starts_with(start)) {
                "Invalid relative url or base scheme isn't hierarchical."
            } else {
                "Relative references must start with either \"/\", \"./\", or \"../\"."
            };
            ctx.type_error(format!("Failed to resolve module specifier \"{specifier}\". {why}"))
        })
    }

    fn load_module(&self, ctx: &mut Context, request: ModuleRequest) {
        match faro_url::Url::parse(request.url()) {
            Ok(url) => {
                let world = world(ctx);
                // El guion principal de un `Worker` no puede venir de otro origen, tampoco si el servidor redirige. Los que importa, sí.
                let is_main = world.place.tree.inside.is_some()
                    && matches!(url.scheme(), "http" | "https")
                    && *world.core.borrow().address() == url;
                let purpose = if is_main { Purpose::Worker } else { Purpose::Script };
                let order = world.core.borrow().order(url, purpose);
                world.request(order, Waiting::Module(request));
            }
            Err(_) => {
                let error = ctx.type_error(format!("Failed to fetch dynamically imported module: {}", request.url()));
                request.finish(ctx, Err(error));
            }
        }
    }
}

/// Un nodo y todo lo que lo contiene en lo que se ve.
fn around(document: &Document, node: NodeId) -> Vec<NodeId> {
    std::iter::successors(Some(node), |node| document.flat_parent(*node)).collect()
}

/// La interfaz de un nodo.
fn interface(document: &Document, node: NodeId) -> &'static str {
    match document.kind(node) {
        Some(NodeKind::Element(element)) => {
            if *element.namespace() == faro_dom::Namespace::Svg {
                return svg_interface(element.local_name().as_str());
            }
            if *element.namespace() == faro_dom::Namespace::MathMl {
                return "MathMLElement";
            }
            if *element.namespace() != faro_dom::Namespace::Html {
                return "Element";
            }
            html_interface(element.local_name().as_str())
        }
        Some(NodeKind::Text(_)) => {
            if document.get(node).is_some_and(faro_dom::Node::is_cdata) {
                "CDATASection"
            } else {
                "Text"
            }
        }
        Some(NodeKind::Comment(_)) => "Comment",
        Some(NodeKind::ProcessingInstruction(_)) => "ProcessingInstruction",
        Some(NodeKind::Doctype(_)) => "DocumentType",
        Some(NodeKind::Document(_)) => {
            if document.document_info(node).kind == faro_dom::DocumentKind::Xml {
                "XMLDocument"
            } else {
                "HTMLDocument"
            }
        }
        Some(NodeKind::ShadowRoot(_)) => "ShadowRoot",
        Some(NodeKind::Fragment(_)) => "DocumentFragment",
        _ => "Node",
    }
}

/// La interfaz más general de las que podría tener una que no está definida.
fn fallback(interface: &str) -> &'static str {
    match interface {
        name if name.starts_with("HTML") && name.ends_with("Element") => "HTMLElement",
        name if name.starts_with("SVG") => "SVGElement",
        name if name.ends_with("Document") => "Document",
        "CDATASection" => "Text",
        "ProcessingInstruction" => "CharacterData",
        _ => "Element",
    }
}

fn html_interface(tag: &str) -> &'static str {
    match tag {
        "a" => "HTMLAnchorElement",
        "area" => "HTMLAreaElement",
        "audio" => "HTMLAudioElement",
        "base" => "HTMLBaseElement",
        "blockquote" | "q" => "HTMLQuoteElement",
        "body" => "HTMLBodyElement",
        "br" => "HTMLBRElement",
        "button" => "HTMLButtonElement",
        "canvas" => "HTMLCanvasElement",
        "caption" => "HTMLTableCaptionElement",
        "col" | "colgroup" => "HTMLTableColElement",
        "data" => "HTMLDataElement",
        "datalist" => "HTMLDataListElement",
        "del" | "ins" => "HTMLModElement",
        "details" => "HTMLDetailsElement",
        "dialog" => "HTMLDialogElement",
        "div" => "HTMLDivElement",
        "dl" => "HTMLDListElement",
        "embed" => "HTMLEmbedElement",
        "fieldset" => "HTMLFieldSetElement",
        "font" => "HTMLFontElement",
        "form" => "HTMLFormElement",
        "dir" => "HTMLDirectoryElement",
        "frame" => "HTMLFrameElement",
        "frameset" => "HTMLFrameSetElement",
        "marquee" => "HTMLMarqueeElement",
        "h1" | "h2" | "h3" | "h4" | "h5" | "h6" => "HTMLHeadingElement",
        "head" => "HTMLHeadElement",
        "hr" => "HTMLHRElement",
        "html" => "HTMLHtmlElement",
        "iframe" => "HTMLIFrameElement",
        "img" => "HTMLImageElement",
        "input" => "HTMLInputElement",
        "label" => "HTMLLabelElement",
        "legend" => "HTMLLegendElement",
        "li" => "HTMLLIElement",
        "link" => "HTMLLinkElement",
        "map" => "HTMLMapElement",
        "menu" => "HTMLMenuElement",
        "meta" => "HTMLMetaElement",
        "meter" => "HTMLMeterElement",
        "object" => "HTMLObjectElement",
        "ol" => "HTMLOListElement",
        "optgroup" => "HTMLOptGroupElement",
        "option" => "HTMLOptionElement",
        "output" => "HTMLOutputElement",
        "p" => "HTMLParagraphElement",
        "param" => "HTMLParamElement",
        "picture" => "HTMLPictureElement",
        "pre" | "listing" | "xmp" => "HTMLPreElement",
        "progress" => "HTMLProgressElement",
        "script" => "HTMLScriptElement",
        "select" => "HTMLSelectElement",
        "slot" => "HTMLSlotElement",
        "source" => "HTMLSourceElement",
        "span" => "HTMLSpanElement",
        "style" => "HTMLStyleElement",
        "table" => "HTMLTableElement",
        "tbody" | "tfoot" | "thead" => "HTMLTableSectionElement",
        "td" | "th" => "HTMLTableCellElement",
        "template" => "HTMLTemplateElement",
        "textarea" => "HTMLTextAreaElement",
        "time" => "HTMLTimeElement",
        "title" => "HTMLTitleElement",
        "tr" => "HTMLTableRowElement",
        "track" => "HTMLTrackElement",
        "ul" => "HTMLUListElement",
        "video" => "HTMLVideoElement",
        "abbr" | "address" | "article" | "aside" | "b" | "bdi" | "bdo" | "center" | "cite" | "code" | "dd" | "dfn"
        | "dt" | "em" | "figcaption" | "figure" | "footer" | "header" | "hgroup" | "i" | "kbd" | "main" | "mark"
        | "nav" | "nobr" | "noembed" | "noframes" | "noscript" | "plaintext" | "rb" | "rp" | "rt" | "rtc" | "ruby"
        | "s" | "samp" | "search" | "section" | "small" | "strike" | "strong" | "sub" | "summary" | "sup" | "tt"
        | "u" | "var" | "wbr" | "acronym" | "basefont" | "big" => "HTMLElement",
        // Un nombre con guion puede ser de un elemento que alguien registre más tarde.
        name if name.contains('-') => "HTMLElement",
        _ => "HTMLUnknownElement",
    }
}

fn svg_interface(tag: &str) -> &'static str {
    match tag {
        "svg" => "SVGSVGElement",
        "g" => "SVGGElement",
        "path" => "SVGPathElement",
        "rect" => "SVGRectElement",
        "circle" => "SVGCircleElement",
        "ellipse" => "SVGEllipseElement",
        "line" => "SVGLineElement",
        "polyline" => "SVGPolylineElement",
        "polygon" => "SVGPolygonElement",
        "text" => "SVGTextElement",
        "tspan" => "SVGTSpanElement",
        "use" => "SVGUseElement",
        "defs" => "SVGDefsElement",
        "symbol" => "SVGSymbolElement",
        "image" => "SVGImageElement",
        "a" => "SVGAElement",
        "style" => "SVGStyleElement",
        "script" => "SVGScriptElement",
        "title" => "SVGTitleElement",
        "animate" => "SVGAnimateElement",
        "animateMotion" => "SVGAnimateMotionElement",
        "animateTransform" => "SVGAnimateTransformElement",
        "set" => "SVGSetElement",
        "linearGradient" => "SVGLinearGradientElement",
        "radialGradient" => "SVGRadialGradientElement",
        "clipPath" => "SVGClipPathElement",
        "desc" => "SVGDescElement",
        "filter" => "SVGFilterElement",
        "marker" => "SVGMarkerElement",
        "mask" => "SVGMaskElement",
        "metadata" => "SVGMetadataElement",
        "mpath" => "SVGMPathElement",
        "pattern" => "SVGPatternElement",
        "stop" => "SVGStopElement",
        "view" => "SVGViewElement",
        "foreignObject" => "SVGForeignObjectElement",
        "switch" => "SVGSwitchElement",
        "feBlend" => "SVGFEBlendElement",
        "feColorMatrix" => "SVGFEColorMatrixElement",
        "feComponentTransfer" => "SVGFEComponentTransferElement",
        "feComposite" => "SVGFECompositeElement",
        "feConvolveMatrix" => "SVGFEConvolveMatrixElement",
        "feDiffuseLighting" => "SVGFEDiffuseLightingElement",
        "feDisplacementMap" => "SVGFEDisplacementMapElement",
        "feDistantLight" => "SVGFEDistantLightElement",
        "feDropShadow" => "SVGFEDropShadowElement",
        "feFlood" => "SVGFEFloodElement",
        "feFuncA" => "SVGFEFuncAElement",
        "feFuncB" => "SVGFEFuncBElement",
        "feFuncG" => "SVGFEFuncGElement",
        "feFuncR" => "SVGFEFuncRElement",
        "feGaussianBlur" => "SVGFEGaussianBlurElement",
        "feImage" => "SVGFEImageElement",
        "feMerge" => "SVGFEMergeElement",
        "feMergeNode" => "SVGFEMergeNodeElement",
        "feMorphology" => "SVGFEMorphologyElement",
        "feOffset" => "SVGFEOffsetElement",
        "fePointLight" => "SVGFEPointLightElement",
        "feSpecularLighting" => "SVGFESpecularLightingElement",
        "feSpotLight" => "SVGFESpotLightElement",
        "feTile" => "SVGFETileElement",
        "feTurbulence" => "SVGFETurbulenceElement",
        _ => "SVGElement",
    }
}
