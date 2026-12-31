//! El reparto de conexiones: cuántas se abren con cada servidor, cuáles se reutilizan y quién espera a quién.

use std::collections::{BTreeSet, HashMap};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Condvar, Mutex, MutexGuard, PoisonError, Weak, mpsc};
use std::thread;
use std::time::{Duration, Instant};

use faro_url::Host;

use super::exchange::{self, Exchange, Job, WireRequest};
use super::link::{Commander, Link, no_threads};
use super::{Connector, Duplex, TlsProvider, http1, http2};
use crate::cancel::Canceller;
use crate::error::{Error, ErrorKind, Result};
use crate::request::Priority;

/// Conexiones abiertas en total, como en Chromium.
const MAX_CONNECTIONS: usize = 256;

/// Un servidor al que conectarse.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub(crate) struct Endpoint {
    pub is_secure: bool,
    pub host: Host,
    pub port: u16,
}

pub(crate) struct PoolConfig {
    pub connector: Arc<dyn Connector>,
    pub tls: Arc<dyn TlsProvider>,
    pub connect_timeout: Duration,
    /// Lo que se guarda una conexión que nadie usa.
    pub keep_alive: Duration,
    pub max_per_host: usize,
}

/// Órdenes para el hilo de una conexión.
pub(crate) enum Command {
    Start(Box<Job>),
    /// Se han recogido tantos bytes de la respuesta de una petición.
    Consumed(u64, usize),
    Cancel(u64),
    /// Nadie la va a usar más.
    Shutdown,
}

/// Una conexión vista desde fuera. Cuando se suelta la última copia, se cierra.
pub(crate) struct Handle {
    id: u64,
    commander: Commander<Command>,
    is_shared: bool,
    is_open: AtomicBool,
}

impl Handle {
    pub fn consumed(&self, job: u64, bytes: usize) {
        self.commander.send(Command::Consumed(job, bytes));
    }

    pub fn cancel(&self, job: u64) {
        self.commander.send(Command::Cancel(job));
    }
}

impl Drop for Handle {
    fn drop(&mut self) {
        self.commander.send(Command::Shutdown);
    }
}

#[derive(Default)]
struct Group {
    /// Conexiones abiertas o abriéndose.
    open: usize,
    connecting: usize,
    /// Conexiones HTTP/1.1 sin nada que hacer, la última usada al final.
    idle: Vec<Arc<Handle>>,
    /// La conexión HTTP/2, que comparten todos.
    shared: Option<Arc<Handle>>,
    /// Lo que contestó la última vez: si habla HTTP/2.
    speaks_http2: Option<bool>,
    /// Los que esperan conexión, primero el más urgente.
    waiting: BTreeSet<Ticket>,
}

/// Turno en la cola: al revés que la prioridad, para que el menor sea el primero.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
struct Ticket(std::cmp::Reverse<Priority>, u64);

#[derive(Default)]
struct State {
    groups: HashMap<Endpoint, Group>,
    total: usize,
    tickets: u64,
}

pub(crate) struct Pool {
    config: PoolConfig,
    state: Mutex<State>,
    changed: Condvar,
}

/// El sitio que ocupa una conexión en el reparto. Lo tiene su hilo, y al destruirse queda libre.
pub(super) struct Slot {
    pool: Weak<Pool>,
    endpoint: Endpoint,
    is_connecting: bool,
    handle: Weak<Handle>,
    keep_alive: Duration,
}

impl Slot {
    pub fn idle_timeout(&self) -> Duration {
        self.keep_alive
    }

    /// La conexión queda libre para otra petición. Falso si ya no hay quien la use.
    pub fn release(&self) -> bool {
        let (Some(pool), Some(handle)) = (self.pool.upgrade(), self.handle.upgrade()) else { return false };
        pool.lock().group(&self.endpoint).idle.push(handle);
        pool.changed.notify_all();
        true
    }

    /// La conexión sigue con lo que tiene, pero no admite nada más.
    pub fn retire(&self) {
        let Some(handle) = self.handle.upgrade() else { return };
        if handle.is_open.swap(false, Ordering::SeqCst) {
            self.forget(&handle);
        }
    }

    /// Saca una conexión del reparto y avisa a quien pudiera estar contando con ella.
    fn forget(&self, handle: &Arc<Handle>) {
        let Some(pool) = self.pool.upgrade() else { return };
        let mut state = pool.lock();
        let group = state.group(&self.endpoint);
        group.idle.retain(|other| other.id != handle.id);
        // Si era la última copia, se destruye después de soltar el cerrojo.
        let shared = group.shared.take_if(|other| other.id == handle.id);
        drop(state);
        drop(shared);
        pool.changed.notify_all();
    }
}

impl Drop for Slot {
    fn drop(&mut self) {
        if let Some(handle) = self.handle.upgrade() {
            handle.is_open.store(false, Ordering::SeqCst);
            self.forget(&handle);
        }
        let Some(pool) = self.pool.upgrade() else { return };
        let mut state = pool.lock();
        state.total -= 1;
        let is_connecting = self.is_connecting;
        let group = state.group(&self.endpoint);
        group.open -= 1;
        group.connecting -= usize::from(is_connecting);
        // Un servidor sin conexiones solo se recuerda por el protocolo que habla, y no de todos para siempre.
        if group.open == 0 && group.waiting.is_empty() && state.groups.len() > 1000 {
            state.groups.remove(&self.endpoint);
        }
        drop(state);
        pool.changed.notify_all();
    }
}

impl State {
    fn group(&mut self, endpoint: &Endpoint) -> &mut Group {
        if !self.groups.contains_key(endpoint) {
            self.groups.insert(endpoint.clone(), Group::default());
        }
        self.groups.get_mut(endpoint).expect("se acaba de crear si no estaba")
    }
}

/// Cómo conseguir una conexión.
enum Plan {
    Use(Arc<Handle>),
    Connect(Slot),
}

impl Pool {
    pub fn new(config: PoolConfig) -> Arc<Pool> {
        Arc::new(Pool { config, state: Mutex::default(), changed: Condvar::new() })
    }

    fn lock(&self) -> MutexGuard<'_, State> {
        self.state.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// Manda una petición, esperando su turno si hace falta. Con `is_fresh` no se fía de las conexiones que hubiera sin usar.
    pub fn send(
        self: &Arc<Pool>,
        endpoint: &Endpoint,
        request: WireRequest,
        is_fresh: bool,
        canceller: &Canceller,
    ) -> Result<Exchange> {
        let handle = match self.plan(endpoint, request.priority, is_fresh, canceller)? {
            Plan::Use(handle) => handle,
            Plan::Connect(slot) => self.connect(slot, canceller)?,
        };
        let (job, exchange) = exchange::pair(request, Some(handle.clone()));
        handle.commander.send(Command::Start(Box::new(job)));
        Ok(exchange)
    }

    /// Espera hasta que haya una conexión libre o sitio para abrir otra.
    fn plan(
        self: &Arc<Pool>,
        endpoint: &Endpoint,
        priority: Priority,
        is_fresh: bool,
        canceller: &Canceller,
    ) -> Result<Plan> {
        let pool = Arc::downgrade(self);
        // Se toca el cerrojo antes de avisar: si no, el aviso podría llegar justo antes de que el otro hilo se pusiera a esperar.
        let _watch = canceller.watch(move || {
            if let Some(pool) = pool.upgrade() {
                drop(pool.lock());
                pool.changed.notify_all();
            }
        });
        let mut state = self.lock();
        state.tickets += 1;
        let ticket = Ticket(std::cmp::Reverse(priority), state.tickets);
        let group = state.group(endpoint);
        group.waiting.insert(ticket);
        // Las conexiones que sobran se destruyen sin el cerrojo puesto.
        let mut discarded = if is_fresh { std::mem::take(&mut group.idle) } else { Vec::new() };
        let plan = loop {
            if canceller.is_cancelled() {
                break Err(Error::cancelled());
            }
            if let Some(plan) = self.try_plan(&mut state, endpoint, ticket, &mut discarded) {
                break Ok(plan);
            }
            state = self.changed.wait(state).unwrap_or_else(PoisonError::into_inner);
        };
        state.group(endpoint).waiting.remove(&ticket);
        drop(state);
        drop(discarded);
        // El siguiente de la cola puede tener ahora lo que esperaba.
        self.changed.notify_all();
        plan
    }

    fn try_plan(
        self: &Arc<Pool>,
        state: &mut State,
        endpoint: &Endpoint,
        ticket: Ticket,
        discarded: &mut Vec<Arc<Handle>>,
    ) -> Option<Plan> {
        let group = state.group(endpoint);
        if let Some(handle) = &group.shared
            && handle.is_open.load(Ordering::SeqCst)
        {
            return Some(Plan::Use(handle.clone()));
        }
        if group.waiting.first() != Some(&ticket) {
            return None;
        }
        while let Some(handle) = group.idle.pop() {
            if handle.is_open.load(Ordering::SeqCst) {
                return Some(Plan::Use(handle));
            }
            discarded.push(handle);
        }
        // Mientras no se sepa si habla HTTP/2 se abre una sola: si resulta que sí, las demás sobrarían.
        let is_probing = endpoint.is_secure && group.connecting > 0 && group.speaks_http2 != Some(false);
        if is_probing || group.open >= self.config.max_per_host {
            return None;
        }
        if state.total >= MAX_CONNECTIONS {
            // Se cierra una que nadie use de otro servidor. Su sitio queda libre en cuanto su hilo termine.
            let spare = state.groups.values_mut().find_map(|group| group.idle.pop());
            discarded.extend(spare);
            return None;
        }
        state.total += 1;
        let group = state.group(endpoint);
        group.open += 1;
        group.connecting += 1;
        Some(Plan::Connect(Slot {
            pool: Arc::downgrade(self),
            endpoint: endpoint.clone(),
            is_connecting: true,
            handle: Weak::new(),
            keep_alive: self.config.keep_alive,
        }))
    }

    /// Abre una conexión y pone en marcha su hilo.
    fn connect(self: &Arc<Pool>, mut slot: Slot, canceller: &Canceller) -> Result<Arc<Handle>> {
        static NEXT: AtomicU64 = AtomicU64::new(1);
        let endpoint = slot.endpoint.clone();
        let link: Link<Command> = self.open(&endpoint, &["h2", "http/1.1"], canceller, || Command::Shutdown)?;
        let is_shared = link.protocol().as_deref() == Some("h2");
        let handle = Arc::new(Handle {
            id: NEXT.fetch_add(1, Ordering::Relaxed),
            commander: link.commander(),
            is_shared,
            is_open: AtomicBool::new(true),
        });
        slot.handle = Arc::downgrade(&handle);
        slot.is_connecting = false;
        let mut state = self.lock();
        let group = state.group(&endpoint);
        group.connecting -= 1;
        group.speaks_http2 = Some(is_shared);
        if handle.is_shared {
            group.shared = Some(handle.clone());
        }
        drop(state);
        self.changed.notify_all();
        let driver = thread::Builder::new().name("faro-conexión".into()).stack_size(512 * 1024);
        let started = driver.spawn(move || if is_shared { http2::run(link, slot) } else { http1::run(link, slot) });
        started.map_err(|_| no_threads())?;
        Ok(handle)
    }

    /// Conecta y cifra, sin pasar por el reparto. `stop` da la orden que se manda a la conexión si se cancela a mitad.
    pub fn open<C: Send + 'static>(
        &self,
        endpoint: &Endpoint,
        protocols: &[&str],
        canceller: &Canceller,
        stop: fn() -> C,
    ) -> Result<Link<C>> {
        let deadline = Instant::now() + self.config.connect_timeout;
        let start = || self.config.tls.start(&endpoint.host, protocols);
        let tls = endpoint.is_secure.then(start).transpose()?;
        let duplex = self.connect_cancellable(endpoint, canceller)?;
        let mut link = Link::new(duplex, tls)?;
        let commander = link.commander();
        let _watch = canceller.watch(move || commander.send(stop()));
        link.handshake(deadline)?;
        Ok(link)
    }

    /// Conectarse puede tardar mucho y no hay forma de interrumpirlo, así que se hace en otro hilo y aquí se espera a él o a que cancelen.
    fn connect_cancellable(&self, endpoint: &Endpoint, canceller: &Canceller) -> Result<Duplex> {
        let (sender, results) = mpsc::channel();
        let (connector, timeout) = (self.config.connector.clone(), self.config.connect_timeout);
        let (host, port, connected) = (endpoint.host.clone(), endpoint.port, sender.clone());
        let connecting = thread::Builder::new().name("faro-conecta".into()).stack_size(256 * 1024);
        let work = move || drop(connected.send(connector.connect(&host, port, timeout)));
        connecting.spawn(work).map_err(|_| no_threads())?;
        let _watch = canceller.watch(move || drop(sender.send(Err(Error::cancelled()))));
        // El margen es para el servidor de nombres, que tiene sus propios plazos.
        let slow = || Error::new(ErrorKind::Timeout, format!("«{}» no contesta", endpoint.host));
        results.recv_timeout(timeout + Duration::from_secs(5)).unwrap_or_else(|_| Err(slow()))
    }
}
