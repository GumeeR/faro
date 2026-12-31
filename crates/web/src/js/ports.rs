//! `MessagePort` y `BroadcastChannel`: por dónde van los mensajes que no son para una ventana.
//!
//! La lista de puertos la comparten una pestaña y sus `Worker`. Cada mensaje va al buzón de quien atiende el puerto, esté en el hilo que esté.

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

#[derive(Default)]
struct Ports {
    last: u64,
    ports: HashMap<u64, Port>,
    channels: Vec<Channel>,
    /// Lo que ocupa lo que espera en los puertos.
    waiting: usize,
}

/// Los puertos y los canales de una pestaña y de sus `Worker`.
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
    }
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
        let id = id(ctx, args)?;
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
];
