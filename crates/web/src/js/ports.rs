//! `MessagePort` y `BroadcastChannel`: por dónde van los mensajes que no son para una ventana. Y los cerrojos de `navigator.locks`.
//!
//! La lista de puertos y la de cerrojos las comparten una pestaña y sus `Worker`. Cada mensaje va al buzón de quien atiende el puerto, esté en el hilo que esté.

use faro_base::hash::HashMap;
use std::collections::VecDeque;
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};

use faro_dom::NodeKind;
use faro_js::{Args, Context, JsResult, NativeFn, Value};
use faro_url::Origin;

use super::exception;
use super::parcel::Parcel;
use super::target::Target;
use super::world::world;
use crate::frames::Tree;
use crate::mailbox::Mailbox;
use crate::workers::{MAX_IMPATIENT, Mail};

/// Quién atiende un puerto o un canal.
#[derive(Clone)]
struct Owner {
    inbox: Arc<Mailbox<Mail>>,
    frame: u32,
}

impl Owner {
    fn is(&self, tree: &Tree, frame: u32) -> bool {
        self.frame == frame && Arc::ptr_eq(&self.inbox, &tree.inbox)
    }
}

struct Port {
    peer: u64,
    /// Quien ha llamado a `start`, si hay alguien.
    owner: Option<Owner>,
    /// Lo que ha llegado mientras no lo atendía nadie.
    queue: VecDeque<Parcel>,
}

struct Channel {
    id: u64,
    name: String,
    origin: Origin,
    owner: Owner,
}

/// Lo que hay detrás de una dirección `blob:` que ha hecho un `Worker`: la puede usar la página y cualquier otro de la pestaña.
struct Made {
    origin: Origin,
    owner: Owner,
    mime: String,
    bytes: Arc<[u8]>,
}

/// Un cerrojo echado, o quien lo espera.
struct Lock {
    id: u64,
    name: String,
    origin: Origin,
    is_shared: bool,
    owner: Owner,
    /// Cómo se llama a quien lo tiene en `locks.query()`.
    client: String,
}

impl Lock {
    fn is_same(&self, other: &Lock) -> bool {
        self.name == other.name && self.origin == other.origin
    }

    /// Cuenta a su dueño que ya lo tiene, o que se lo han quitado.
    fn tell(&self, is_held: bool) {
        self.owner.inbox.post(Mail::Lock { frame: self.owner.frame, id: self.id, is_held });
    }
}

#[derive(Default)]
struct Ports {
    last: u64,
    ports: HashMap<u64, Port>,
    channels: Vec<Channel>,
    /// Los cerrojos que tiene alguien, y los que esperan, por orden de llegada.
    held: Vec<Lock>,
    queue: Vec<Lock>,
    /// Lo que ocupa lo que espera en los puertos.
    waiting: usize,
    blobs: HashMap<String, Made>,
    /// Lo que ocupan.
    blob_bytes: usize,
}

impl Ports {
    /// Si nadie lo impide. Dos que solo leen pueden tenerlo a la vez.
    fn is_free(&self, lock: &Lock) -> bool {
        !self.held.iter().any(|held| held.is_same(lock) && !(held.is_shared && lock.is_shared))
    }

    /// Da los que se puedan dar. Nadie se adelanta a quien llegó antes pidiendo el mismo.
    fn grant(&mut self) {
        let mut at = 0;
        while let Some(lock) = self.queue.get(at) {
            if self.queue[..at].iter().any(|first| first.is_same(lock)) || !self.is_free(lock) {
                at += 1;
                continue;
            }
            let lock = self.queue.remove(at);
            lock.tell(true);
            self.held.push(lock);
        }
    }

    fn release(&mut self, is_gone: impl Fn(&Lock) -> bool) {
        let before = self.held.len() + self.queue.len();
        self.held.retain(|lock| !is_gone(lock));
        self.queue.retain(|lock| !is_gone(lock));
        if self.held.len() + self.queue.len() < before {
            self.grant();
        }
    }
}

/// Los puertos, los canales y los cerrojos de una pestaña y de sus `Worker`.
#[derive(Clone, Default)]
pub(crate) struct Hub(Arc<Mutex<Ports>>);

impl Hub {
    fn lock(&self) -> MutexGuard<'_, Ports> {
        self.0.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// Un documento se ha ido: nadie va a atender lo suyo.
    pub fn forget(&self, tree: &Tree, frame: u32) {
        let mut all = self.lock();
        all.ports.retain(|_, port| !port.owner.as_ref().is_some_and(|owner| owner.is(tree, frame)));
        all.channels.retain(|channel| !channel.owner.is(tree, frame));
        all.release(|lock| lock.owner.is(tree, frame));
        all.blobs.retain(|_, made| !made.owner.is(tree, frame));
        all.blob_bytes = all.blobs.values().map(|made| made.bytes.len()).sum();
    }
}

/// Lo que ha hecho un `Worker` de ese origen con esa dirección, sin fragmento: qué es y sus octetos.
pub(super) fn made(tree: &Tree, origin: &Origin, url: &str) -> Option<(String, Arc<[u8]>)> {
    let all = tree.hub.lock();
    let made = all.blobs.get(url).filter(|made| made.origin == *origin)?;
    Some((made.mime.clone(), made.bytes.clone()))
}

fn id(ctx: &mut Context, args: &[Value]) -> JsResult<u64> {
    Ok(args.arg(0).to_number(ctx)? as u64)
}

fn too_much(ctx: &mut Context) -> Value {
    exception(ctx, "DataCloneError", "Data cannot be cloned, out of memory.")
}

pub(super) const PORTS: &[(&str, NativeFn)] = &[
    ("classOf", |_, _, args| Ok(args.arg(0).as_object().map_or("", faro_js::Object::class_name).into())),
    ("nodeKind", |ctx, _, args| {
        // Qué nodo es, o "" si no lo es. Los de otro documento del mismo origen no son `instanceof` de las clases de este.
        let Some(object) = args.arg(0).as_object().cloned() else { return Ok("".into()) };
        let Some(node) = object.data::<Target>().and_then(|target| target.node()) else { return Ok("".into()) };
        let world = ctx.at_home(&object, |ctx| world(ctx));
        let kind = world.read(|d| match d.kind(node) {
            Some(NodeKind::Element(_)) => "element",
            Some(NodeKind::ShadowRoot(_)) => "shadow",
            Some(NodeKind::Text(_) | NodeKind::Comment(_) | NodeKind::ProcessingInstruction(_)) => "text",
            _ => "other",
        });
        Ok(kind.into())
    }),
    ("newPorts", |ctx, _, _| {
        let world = world(ctx);
        let (a, b) = {
            let mut all = world.place.tree.hub.lock();
            let (a, b) = (all.last + 1, all.last + 2);
            all.last = b;
            all.ports.insert(a, Port { peer: b, owner: None, queue: VecDeque::new() });
            all.ports.insert(b, Port { peer: a, owner: None, queue: VecDeque::new() });
            (a, b)
        };
        Ok(ctx.new_array(vec![(a as f64).into(), (b as f64).into()]).into())
    }),
    ("startPort", |ctx, _, args| {
        // (puerto, número): lo atiende el mundo del puerto
        let id = id(ctx, &args[1..])?;
        let world = world(ctx);
        let (tree, frame) = (&world.place.tree, world.place.frame.id);
        let mut all = tree.hub.lock();
        let Some(port) = all.ports.get_mut(&id) else { return Ok(Value::Undefined) };
        port.owner = Some(Owner { inbox: tree.inbox.clone(), frame });
        let waiting = std::mem::take(&mut port.queue);
        all.waiting -= waiting.iter().map(Parcel::size).sum::<usize>();
        for parcel in waiting {
            tree.inbox.post(Mail::Port { frame, id, parcel });
        }
        Ok(Value::Undefined)
    }),
    ("leavePort", |ctx, _, args| {
        // Se va con un mensaje: hasta que alguien lo atienda, lo que llegue espera.
        let id = id(ctx, args)?;
        if let Some(port) = world(ctx).place.tree.hub.lock().ports.get_mut(&id) {
            port.owner = None;
        }
        Ok(Value::Undefined)
    }),
    ("closePort", |ctx, _, args| {
        let id = id(ctx, args)?;
        let world = world(ctx);
        let mut all = world.place.tree.hub.lock();
        if let Some(port) = all.ports.remove(&id) {
            all.waiting -= port.queue.iter().map(Parcel::size).sum::<usize>();
        }
        Ok(Value::Undefined)
    }),
    ("postToPort", |ctx, _, args| {
        let id = id(ctx, args)?;
        let parcel = Parcel::pack(ctx, args.arg(1))?;
        let size = parcel.size();
        let fits = {
            let world = world(ctx);
            let mut all = world.place.tree.hub.lock();
            let Some(peer) = all.ports.get(&id).map(|port| port.peer) else { return Ok(Value::Undefined) };
            let has_room = all.waiting.saturating_add(size) <= MAX_IMPATIENT;
            let Some(port) = all.ports.get_mut(&peer) else { return Ok(Value::Undefined) };
            match port.owner.clone() {
                Some(Owner { inbox, frame }) => {
                    inbox.try_post(Mail::Port { frame, id: peer, parcel }, size, MAX_IMPATIENT)
                }
                None if has_room => {
                    port.queue.push_back(parcel);
                    all.waiting += size;
                    true
                }
                None => false,
            }
        };
        if fits { Ok(Value::Undefined) } else { Err(too_much(ctx)) }
    }),
    ("shareBlob", |ctx, _, args| {
        // (dirección, tipo, octetos): falso si ya hay demasiado. Entonces solo la entiende quien la ha hecho.
        let (url, mime) = (args.arg(0).to_std_string(ctx)?, args.arg(1).to_std_string(ctx)?);
        let bytes: Arc<[u8]> = args.arg(2).to_js_string(ctx)?.view().units().map(|unit| unit as u8).collect();
        let world = world(ctx);
        let place = &world.place;
        let mut all = place.tree.hub.lock();
        if all.blob_bytes.saturating_add(bytes.len()) > MAX_IMPATIENT {
            return Ok(false.into());
        }
        all.blob_bytes += bytes.len();
        let owner = Owner { inbox: place.tree.inbox.clone(), frame: place.frame.id };
        all.blobs.insert(url, Made { origin: place.origin.clone(), owner, mime, bytes });
        Ok(true.into())
    }),
    ("dropBlob", |ctx, _, args| {
        let url = args.arg(0).to_std_string(ctx)?;
        let world = world(ctx);
        let (mut all, origin) = (world.place.tree.hub.lock(), &world.place.origin);
        if all.blobs.get(&url).is_some_and(|made| made.origin == *origin) {
            all.blob_bytes -= all.blobs.remove(&url).map_or(0, |made| made.bytes.len());
        }
        Ok(Value::Undefined)
    }),
    ("joinChannel", |ctx, _, args| {
        let name = args.arg(0).to_std_string(ctx)?;
        let world = world(ctx);
        let place = &world.place;
        let owner = Owner { inbox: place.tree.inbox.clone(), frame: place.frame.id };
        let mut all = place.tree.hub.lock();
        all.last += 1;
        let id = all.last;
        all.channels.push(Channel { id, name, origin: place.origin.clone(), owner });
        Ok((id as f64).into())
    }),
    ("leaveChannel", |ctx, _, args| {
        let id = id(ctx, args)?;
        world(ctx).place.tree.hub.lock().channels.retain(|channel| channel.id != id);
        Ok(Value::Undefined)
    }),
    ("postToChannel", |ctx, _, args| {
        // A todos los que tengan el mismo nombre en el mismo origen, menos a quien habla.
        let id = id(ctx, args)?;
        let parcel = Parcel::pack(ctx, args.arg(1))?;
        let size = parcel.size();
        let world = world(ctx);
        let origin = world.place.origin.to_string();
        let others: Vec<(u64, Owner)> = {
            let all = world.place.tree.hub.lock();
            let Some(own) = all.channels.iter().find(|channel| channel.id == id) else { return Ok(Value::Undefined) };
            let hears = |c: &&Channel| c.id != id && c.name == own.name && c.origin == own.origin;
            all.channels.iter().filter(hears).map(|c| (c.id, c.owner.clone())).collect()
        };
        for (id, Owner { inbox, frame }) in others {
            let mail = Mail::Channel { frame, id, parcel: parcel.clone(), origin: origin.clone() };
            if !inbox.try_post(mail, size, MAX_IMPATIENT) {
                return Err(too_much(ctx));
            }
        }
        Ok(Value::Undefined)
    }),
    ("askLock", |ctx, _, args| {
        // (nombre, es para leer, solo si está libre, quitándoselo a quien lo tenga, quién lo pide): su número y si ya lo tiene. 0 si no estaba libre.
        let (name, client) = (args.arg(0).to_std_string(ctx)?, args.arg(4).to_std_string(ctx)?);
        let [is_shared, only_free, steals] = [1, 2, 3].map(|i| args.arg(i).to_boolean());
        let world = world(ctx);
        let place = &world.place;
        let owner = Owner { inbox: place.tree.inbox.clone(), frame: place.frame.id };
        let mut all = place.tree.hub.lock();
        let id = all.last + 1;
        let lock = Lock { id, name, origin: place.origin.clone(), is_shared, owner, client };
        if steals {
            let (lost, kept) = std::mem::take(&mut all.held).into_iter().partition(|held| held.is_same(&lock));
            all.held = kept;
            let lost: Vec<Lock> = lost;
            lost.iter().for_each(|lock| lock.tell(false));
        }
        let is_held = steals || (all.is_free(&lock) && !all.queue.iter().any(|first| first.is_same(&lock)));
        if !is_held && only_free {
            return Ok(ctx.new_array(vec![0.into(), false.into()]).into());
        }
        all.last = id;
        if is_held {
            all.held.push(lock)
        } else {
            all.queue.push(lock)
        }
        Ok(ctx.new_array(vec![(id as f64).into(), is_held.into()]).into())
    }),
    ("dropLock", |ctx, _, args| {
        let id = id(ctx, args)?;
        world(ctx).place.tree.hub.lock().release(|lock| lock.id == id);
        Ok(Value::Undefined)
    }),
    ("locks", |ctx, _, _| {
        // [los echados, los que esperan], cada uno como nombre, es para leer, quién…
        let world = world(ctx);
        let place = &world.place;
        let all = place.tree.hub.lock();
        let lists = [&all.held, &all.queue].map(|list| {
            let own = list.iter().filter(|lock| lock.origin == place.origin);
            own.map(|lock| (lock.name.clone(), lock.is_shared, lock.client.clone())).collect::<Vec<_>>()
        });
        drop(all);
        let lists = lists.map(|list| {
            let flat =
                list.into_iter().flat_map(|(name, is_shared, client)| [name.into(), is_shared.into(), client.into()]);
            let flat = flat.collect();
            Value::from(ctx.new_array(flat))
        });
        Ok(ctx.new_array(lists.to_vec()).into())
    }),
];
