//! `Worker`: otro hilo con su propio montón de JavaScript.
//!
//! Por dentro es una pestaña como las demás ([`Tree`]), con un solo documento vacío que nadie ve: así `fetch`, los temporizadores, los puertos y todo lo
//! que no es DOM son exactamente los mismos. Lo único que comparte con la página son buzones ([`Mailbox`]) por los que pasan copias.

use std::cell::{Cell, RefCell};
use std::rc::Rc;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::mpsc::channel;
use std::time::{Duration, Instant};

use faro_base::Size;
use faro_http::{Canceller, ErrorKind};
use faro_js::Context;
use faro_url::{Origin, Url};

use crate::database::Vault;
use crate::frames::{Tree, WorkerSetup};
use crate::js::{ConsoleLine, Hub, Parcel};
use crate::languages::Languages;
use crate::mailbox::Mailbox;
use crate::network::{Answer, Arrival, Network, Order, Outcome, Reply, Socket, SocketSink, StreamSink};
use crate::page::Options;

/// Cuántos puede haber a la vez en todo el programa, y cuántos en una pestaña. Cada uno es un hilo.
const MAX_WORKERS: usize = 32;
pub(crate) const MAX_OWN_WORKERS: usize = 16;

/// La memoria que puede ocupar cada uno, y la que pueden ocupar entre todos. Al pasar de esta, se para a los que gastan más de lo que les toca.
const MAX_MEMORY: usize = 512 << 20;
const MAX_ALL_MEMORY: usize = 1 << 30;

/// La pila de JavaScript de cada uno, y la de su hilo. Solo ocupa memoria la parte que se usa.
const SCRIPT_STACK: usize = 16 << 20;
const THREAD_STACK: usize = 80 << 20;

/// Lo que puede esperar en el buzón de quien no recoge: con mensajes que se pueden hacer esperar y con los que no.
const MAX_PATIENT: usize = 32 << 20;
pub(crate) const MAX_IMPATIENT: usize = 256 << 20;

static RUNNING: AtomicUsize = AtomicUsize::new(0);
static MEMORY: AtomicUsize = AtomicUsize::new(0);

/// Lo que llega a una pestaña, o a un `Worker`, desde otro hilo.
pub(crate) enum Mail {
    /// Un mensaje para un puerto que atiende ese marco.
    Port { frame: u32, id: u64, parcel: Parcel },
    /// Uno para un `BroadcastChannel`, con el origen de quien lo manda.
    Channel { frame: u32, id: u64, parcel: Parcel, origin: String },
    /// Un cerrojo que esperaba ese marco ya es suyo, o se lo han quitado.
    Lock { frame: u32, id: u64, is_held: bool },
    /// Uno para el propio `Worker`.
    Message(Parcel),
    /// Algo de un `Worker` que ha creado ese marco.
    Worker { frame: u32, id: u32, news: WorkerNews },
    /// Algo que le ha pasado a una base de datos que usa ese marco, y de qué mostrador viene.
    Database { frame: u32, desk: u64, news: crate::database::News },
    /// Lo que ha salido de una cuenta de `crypto.subtle` que pidió ese marco.
    Sum { frame: u32, id: u32, result: crate::crypto::Answer },
}

pub(crate) enum WorkerNews {
    Message(Parcel),
    /// Un error que no ha capturado nadie.
    Error {
        message: String,
        file: String,
        line: u32,
        column: u32,
        text: String,
    },
    Console(Vec<ConsoleLine>),
    /// Algo que tiene que pedir la página en su nombre.
    Order(Box<(Order, Reply)>),
    Ended,
}

/// Un `Worker` visto desde quien lo creó.
pub(crate) struct Handle {
    pub frame: u32,
    pub inbox: Arc<Mailbox<Mail>>,
    is_over: Arc<AtomicBool>,
    /// Lo que hace falta para ponerlo en marcha, mientras no lo esté.
    pub launch: RefCell<Option<Launch>>,
    /// Su guion, si es un módulo y su dirección es de las que libera la página.
    pub kept: RefCell<Option<Answer>>,
}

/// Lo que se decide al crearlo.
pub(crate) struct Launch {
    pub url: Url,
    pub is_module: bool,
    pub name: String,
    pub origin: Origin,
    pub is_opaque: bool,
    /// Lo crea un contexto seguro.
    pub is_secure: bool,
    /// Dónde guarda sus datos: con quien lo crea.
    pub site: Option<String>,
    /// La página en cuyo nombre pide cosas, si su dirección no sirve para eso.
    pub page: Url,
    pub top: Url,
}

impl Handle {
    pub fn new(frame: u32, launch: Launch) -> Handle {
        // Quien está dentro espera en el propio buzón, así que no hay que avisar a nadie más.
        let inbox = Arc::new(Mailbox::new(Arc::new(|| {})));
        Handle { frame, inbox, is_over: Arc::default(), launch: RefCell::new(Some(launch)), kept: RefCell::default() }
    }

    /// Arranca su hilo. `script` es su guion, si no es un módulo. Falso si no puede haber más.
    pub fn start(&self, id: u32, script: Option<String>, parent: &Tree) -> bool {
        let Some(launch) = self.launch.take() else { return true };
        if RUNNING.fetch_add(1, Ordering::SeqCst) >= MAX_WORKERS {
            RUNNING.fetch_sub(1, Ordering::SeqCst);
            return false;
        }
        let options = parent.options.borrow();
        let start = Start {
            launch,
            script,
            looks: (options.scale, options.dark, options.reduced_motion),
            languages: options.languages.clone(),
            hub: parent.hub.clone(),
            vault: parent.vault(),
            network: parent.network.share(),
            inbox: self.inbox.clone(),
            line: Line { frame: self.frame, id, parent: parent.inbox.clone(), is_over: self.is_over.clone() },
        };
        let guard = Guard(start.line.clone());
        let thread = std::thread::Builder::new().name("faro-worker".into()).stack_size(THREAD_STACK);
        // Si no hay hilos, la guarda se suelta con lo que se iba a hacer.
        thread.spawn(move || run(start, guard)).is_ok()
    }

    /// Lo para donde esté. No espera a que lo haga.
    pub fn stop(&self) {
        self.is_over.store(true, Ordering::SeqCst);
        self.inbox.close();
    }
}

impl Drop for Handle {
    fn drop(&mut self) {
        self.stop();
    }
}

/// Por dónde habla un `Worker` con quien lo creó.
#[derive(Clone)]
struct Line {
    frame: u32,
    id: u32,
    parent: Arc<Mailbox<Mail>>,
    is_over: Arc<AtomicBool>,
}

impl Line {
    fn mail(&self, news: WorkerNews) -> Mail {
        Mail::Worker { frame: self.frame, id: self.id, news }
    }
}

/// Cuenta que el hilo ha terminado, aunque sea porque ha fallado.
struct Guard(Line);

impl Drop for Guard {
    fn drop(&mut self) {
        RUNNING.fetch_sub(1, Ordering::SeqCst);
        self.0.parent.post(self.0.mail(WorkerNews::Ended));
    }
}

/// Todo lo que se lleva al hilo nuevo.
struct Start {
    launch: Launch,
    script: Option<String>,
    looks: (f32, bool, bool),
    languages: Languages,
    hub: Hub,
    vault: Arc<Vault>,
    network: Option<Box<dyn Network + Send>>,
    inbox: Arc<Mailbox<Mail>>,
    line: Line,
}

/// Un `Worker` visto desde dentro.
pub(crate) struct Inside {
    line: Line,
    /// Ha llamado a `close`: acaba lo que esté haciendo y nada más.
    pub is_closing: Cell<bool>,
    /// Lo creó un contexto seguro, y por eso también lo es.
    pub is_secure: bool,
    /// Dónde guarda sus datos.
    pub site: Option<String>,
    /// Su guion ya se ha ejecutado, y puede recibir mensajes.
    pub is_ready: Cell<bool>,
    /// Los que han llegado antes.
    pub early: RefCell<Vec<Parcel>>,
    /// Lo que tiene apuntado en [`MEMORY`].
    memory: Cell<usize>,
}

impl Inside {
    /// Manda un mensaje a quien lo creó. Si no los recoge, espera.
    pub fn send(&self, parcel: Parcel) {
        let size = parcel.size();
        let mail = self.line.mail(WorkerNews::Message(parcel));
        self.line.parent.post_patiently(mail, size, MAX_PATIENT, || self.line.is_over.load(Ordering::SeqCst));
    }

    pub fn tell(&self, news: WorkerNews) {
        self.line.parent.post(self.line.mail(news));
    }

    /// Verdadero si hay que parar lo que esté haciendo: porque ya no hace falta o porque entre todos ocupan demasiado.
    pub fn should_stop(&self, ctx: &Context) -> bool {
        self.line.is_over.load(Ordering::SeqCst) || self.count_memory(ctx.memory_used())
    }

    /// Apunta lo que ocupa. Verdadero si entre todos se pasan y él es de los que más gastan.
    fn count_memory(&self, used: usize) -> bool {
        let old = self.memory.replace(used);
        let all = if used >= old {
            MEMORY.fetch_add(used - old, Ordering::SeqCst) + (used - old)
        } else {
            MEMORY.fetch_sub(old - used, Ordering::SeqCst) - (old - used)
        };
        all > MAX_ALL_MEMORY && used > MAX_ALL_MEMORY / RUNNING.load(Ordering::SeqCst).max(1)
    }

    /// Ya no hay que hacer nada más.
    pub fn is_over(&self) -> bool {
        self.is_closing.get() || self.line.is_over.load(Ordering::SeqCst)
    }
}

impl Drop for Inside {
    fn drop(&mut self) {
        MEMORY.fetch_sub(self.memory.get(), Ordering::SeqCst);
    }
}

fn run(start: Start, guard: Guard) {
    let Start { launch, script, looks: (scale, dark, reduced_motion), languages, hub, vault, network, inbox, line } =
        start;
    let nudged = inbox.clone();
    let options = Options {
        scale,
        languages,
        dark,
        reduced_motion,
        is_live: true,
        vault: Some(vault),
        wake: Arc::new(move || nudged.nudge()),
        ..Options::new(Size::new(0.0, 0.0))
    };
    let relay = Relay { direct: network, line: line.clone() };
    let inside = Inside {
        is_secure: launch.is_secure,
        site: launch.site.clone(),
        line,
        is_closing: Cell::new(false),
        is_ready: Cell::new(false),
        early: RefCell::default(),
        memory: Cell::new(0),
    };
    let setup = WorkerSetup { inside, hub, inbox: inbox.clone(), stack: SCRIPT_STACK, memory: MAX_MEMORY };
    let tree = Tree::for_worker(Rc::new(relay), options, setup);
    let inside = tree.inside.as_ref().expect("se acaba de poner");
    let clock = Instant::now();
    let is_module = launch.is_module;
    let url = launch.url.href();
    tree.start_worker(launch);
    tree.advance(Duration::ZERO);
    tree.run_worker_script(&url, script, is_module);
    while !inside.is_over() {
        tree.advance(clock.elapsed());
        let lines = tree.console.take();
        if !lines.is_empty() {
            inside.tell(WorkerNews::Console(lines));
        }
        if inside.is_over() {
            break;
        }
        inbox.wait(tree.next_wakeup().map(|at| clock + at));
    }
    let lines = tree.console.take();
    if !lines.is_empty() {
        inside.tell(WorkerNews::Console(lines));
    }
    inbox.close();
    tree.close();
    drop(guard);
}

/// La red de un `Worker`: la suya si la página puede darle una, y si no, la de la página.
struct Relay {
    direct: Option<Box<dyn Network + Send>>,
    line: Line,
}

impl Network for Relay {
    fn start(&self, order: Order, reply: Reply) {
        match &self.direct {
            // Las de `blob:` solo las conoce quien las ha hecho.
            Some(network) if order.url.scheme() != "blob" => network.start(order, reply),
            _ => self.line.parent.post(self.line.mail(WorkerNews::Order(Box::new((order, reply))))),
        }
    }

    fn socket(&self, order: Order, protocols: Vec<String>, sink: SocketSink) -> Option<Box<dyn Socket>> {
        self.direct.as_ref()?.socket(order, protocols, sink)
    }

    fn stream(&self, order: Order, sink: StreamSink) -> Option<Canceller> {
        self.direct.as_ref()?.stream(order, sink)
    }

    fn share(&self) -> Option<Box<dyn Network + Send>> {
        self.direct.as_ref()?.share()
    }

    fn wants_privacy(&self, top: &Url) -> bool {
        self.direct.as_ref().is_some_and(|network| network.wants_privacy(top))
    }
}

/// Pide algo y espera a tenerlo: `importScripts` no deja seguir al `Worker` hasta entonces. Quien lo creó no espera nunca por él, así que siempre
/// acaba contestando.
pub(crate) fn wait_for(tree: &Tree, order: Order) -> Outcome {
    let (sender, receiver) = channel();
    tree.network.start(order, Reply::new(0, sender, Arc::new(|| {})));
    let is_over = || tree.inside.as_ref().is_none_or(Inside::is_over);
    loop {
        match receiver.recv_timeout(Duration::from_millis(50)) {
            Ok((_, Arrival::Whole(outcome))) => return outcome,
            Ok(_) => {}
            Err(std::sync::mpsc::RecvTimeoutError::Timeout) if !is_over() => {}
            Err(_) => return Err(faro_http::Error::new(ErrorKind::Cancelled, "ya no hace falta").into()),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn la_memoria_se_reparte() {
        let inside = || {
            let parent = Arc::new(Mailbox::new(Arc::new(|| {})));
            Inside {
                is_secure: true,
                site: None,
                line: Line { frame: 0, id: 1, parent, is_over: Arc::default() },
                is_closing: Cell::new(false),
                is_ready: Cell::new(false),
                early: RefCell::default(),
                memory: Cell::new(0),
            }
        };
        let (greedy, modest) = (inside(), inside());
        assert!(!greedy.count_memory(900 << 20) && !modest.count_memory(100 << 20));
        assert!(!modest.count_memory(200 << 20), "se pasan, pero no por su culpa");
        assert!(greedy.count_memory(1100 << 20));
        assert!(!greedy.count_memory(100 << 20));
        drop((greedy, modest));
        assert_eq!(MEMORY.load(Ordering::SeqCst), 0);
    }
}
