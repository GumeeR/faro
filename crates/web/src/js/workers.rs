//! La clase `Worker` y lo que hay dentro de uno: lo que la parte de JavaScript pide para los dos lados.

use std::rc::Rc;

use faro_js::{Args, ConsoleLevel, Context, JsResult, NativeFn, Script, Value};
use faro_url::Url;

use super::parcel::Parcel;
use super::world::{Waiting, World, world};
use super::{exception, script};
use crate::frames::Tree;
use crate::network::{Answer, Order, Outcome, Purpose, read_local};
use crate::workers::{Handle, Launch, MAX_IMPATIENT, MAX_OWN_WORKERS, Mail, WorkerNews, wait_for};

fn text(ctx: &mut Context, args: &[Value], index: usize) -> JsResult<String> {
    args.arg(index).to_std_string(ctx)
}

/// Llama a un aviso de un documento cuando no haya nada en marcha.
fn queue(tree: &Tree, frame: u32, work: impl FnOnce(&mut Context, &World) -> JsResult<()> + 'static) {
    if let Some(living) = tree.frame(frame).and_then(|frame| frame.living.borrow().clone()) {
        living.world.queue(move |ctx| {
            let world = world(ctx);
            work(ctx, &world)
        });
    }
}

/// Reparte lo que ha llegado al buzón de una pestaña.
pub(crate) fn deliver(tree: &Rc<Tree>, mail: Mail) {
    match mail {
        Mail::Port { frame, id, parcel } => queue(tree, frame, move |ctx, world| {
            let list = parcel.unpack(ctx).into();
            world.hook(ctx, "portMessage", &[(id as f64).into(), list]).map(drop)
        }),
        Mail::Channel { frame, id, parcel, origin } => queue(tree, frame, move |ctx, world| {
            let list = parcel.unpack(ctx).into();
            world.hook(ctx, "channelMessage", &[(id as f64).into(), list, origin.into()]).map(drop)
        }),
        Mail::Lock { frame, id, is_held } => queue(tree, frame, move |ctx, world| {
            world.hook(ctx, "lockChanged", &[(id as f64).into(), is_held.into()]).map(drop)
        }),
        Mail::Message(parcel) => {
            let Some(inside) = &tree.inside else { return };
            if inside.is_ready.get() {
                hear(tree, parcel);
            } else {
                inside.early.borrow_mut().push(parcel);
            }
        }
        Mail::Database { frame, desk, news } => {
            queue(tree, frame, move |ctx, world| super::natives::database_news(ctx, world, desk, news));
        }
        Mail::Sum { frame, id, result } => {
            queue(tree, frame, move |ctx, world| super::natives::sum_arrived(ctx, world, id, result));
        }
        Mail::Worker { frame, id, news } => {
            // Lo que mandara antes de que lo pararan ya no interesa, salvo lo que haya dicho por la consola.
            if let WorkerNews::Console(lines) = news {
                tree.console.borrow_mut().extend(lines);
                return;
            }
            if tree.workers.borrow().contains_key(&id) {
                hear_worker(tree, frame, id, news);
            }
        }
    }
}

/// Un mensaje para este `Worker`.
fn hear(tree: &Tree, parcel: Parcel) {
    queue(tree, 0, move |ctx, world| {
        if world.place.tree.inside.as_ref().is_some_and(|inside| inside.is_closing.get()) {
            return Ok(());
        }
        let list = parcel.unpack(ctx).into();
        world.hook(ctx, "input", &[list]).map(drop)
    });
}

fn hear_worker(tree: &Rc<Tree>, frame: u32, id: u32, news: WorkerNews) {
    match news {
        WorkerNews::Message(parcel) => queue(tree, frame, move |ctx, world| {
            let list = parcel.unpack(ctx).into();
            world.hook(ctx, "workerNews", &[id.into(), "message".into(), list]).map(drop)
        }),
        WorkerNews::Error { message, file, line, column, text } => queue(tree, frame, move |ctx, world| {
            let args =
                [id.into(), "error".into(), message.clone().into(), file.clone().into(), line.into(), column.into()];
            if world.hook(ctx, "workerNews", &args)?.to_boolean() {
                return Ok(());
            }
            // Nadie lo ha querido: sigue hacia fuera, hasta la consola.
            match &world.place.tree.inside {
                Some(inside) => inside.tell(WorkerNews::Error { message, file, line, column, text }),
                None => world.log(ConsoleLevel::Error, text),
            }
            Ok(())
        }),
        WorkerNews::Order(both) => {
            let (order, reply) = *both;
            if order.url.scheme() != "blob" {
                tree.network.start(order, reply);
                return;
            }
            // La de su propio guion puede estar ya liberada.
            let kept = tree
                .workers
                .borrow()
                .get(&id)
                .and_then(|handle| handle.kept.borrow_mut().take_if(|answer| answer.url == order.url));
            if let Some(answer) = kept {
                reply.send(Ok(answer));
                return;
            }
            queue(tree, frame, move |ctx, world| {
                match super::frames::blob(ctx, world, order.url.clone()) {
                    Some(answer) => reply.send(Ok(answer)),
                    // Puede ser de quien creó a su vez a este `Worker`.
                    None if world.place.tree.inside.is_some() => world.place.tree.network.start(order, reply),
                    None => reply.send(Err("no existe".into())),
                }
                Ok(())
            });
        }
        WorkerNews::Ended => {
            let handle = tree.workers.borrow_mut().remove(&id);
            drop(handle);
            queue(tree, frame, move |ctx, world| world.hook(ctx, "workerNews", &[id.into(), "ended".into()]).map(drop));
        }
        WorkerNews::Console(_) => {}
    }
}

/// Dice que es JavaScript.
pub(super) fn is_known(answer: &Answer) -> bool {
    const KINDS: [&str; 5] = [
        "text/javascript",
        "application/javascript",
        "application/x-javascript",
        "text/ecmascript",
        "application/ecmascript",
    ];
    answer.mime.as_deref().is_some_and(|mime| KINDS.contains(&mime))
}

/// Un guion con el que se puede poner en marcha un `Worker`.
fn is_script(answer: &Answer) -> bool {
    // Lo que no viene de un servidor no siempre dice lo que es.
    is_known(answer) || !matches!(answer.url.scheme(), "http" | "https")
}

/// El guion de un `Worker` es siempre UTF-8, diga lo que diga quien lo manda.
fn decode(answer: &Answer) -> String {
    let body = answer.body.strip_prefix(b"\xef\xbb\xbf").unwrap_or(&answer.body);
    String::from_utf8_lossy(body).into_owned()
}

/// Ha llegado el guion de un `Worker` que se estaba creando.
pub(super) fn script_arrived(ctx: &mut Context, world: &World, id: u32, outcome: Outcome) {
    let tree = &world.place.tree;
    let why = match outcome {
        Ok(answer) if answer.is_ok() && is_script(&answer) => return launch(ctx, world, id, Some(decode(&answer))),
        Ok(answer) if answer.is_ok() => {
            let mime = answer.mime.as_deref().unwrap_or("");
            format!(
                "Refused to execute script from '{}' because its MIME type ('{mime}') is not executable.",
                answer.url.href()
            )
        }
        Ok(answer) => format!("No se puede abrir el Worker: el servidor contesta con un {}", answer.status),
        Err(why) => format!("No se puede abrir el Worker: {why}"),
    };
    if tree.workers.borrow_mut().remove(&id).is_some() {
        fail(ctx, world, id, &why);
    }
}

fn fail(ctx: &mut Context, world: &World, id: u32, why: &str) {
    world.log(ConsoleLevel::Error, why);
    world.run(ctx, |ctx| world.hook(ctx, "workerNews", &[id.into(), "failed".into()]).map(drop));
}

fn launch(ctx: &mut Context, world: &World, id: u32, script: Option<String>) {
    let tree = &world.place.tree;
    let has_started = tree.workers.borrow().get(&id).is_none_or(|handle| handle.start(id, script, tree));
    if !has_started {
        let handle = tree.workers.borrow_mut().remove(&id);
        drop(handle);
        fail(ctx, world, id, "Hay demasiados Workers en marcha: este no se abre.");
    }
}

/// Ejecuta el guion de este `Worker`.
pub(crate) fn run_script(ctx: &mut Context, world: &Rc<World>, url: &str, source: Option<String>) {
    world.run(ctx, |ctx| match source {
        Some(source) => ctx.run_script(&Script { source: &source, name: url, first_line: 1 }).map(drop),
        None => world.hook(ctx, "startModule", &[url.into()]).map(drop),
    });
    script::pump(ctx);
}

/// Este `Worker` ya puede recibir mensajes.
pub(crate) fn get_ready(tree: &Tree) {
    let Some(inside) = &tree.inside else { return };
    inside.is_ready.set(true);
    for parcel in inside.early.take() {
        hear(tree, parcel);
    }
}

pub(super) const WORKERS: &[(&str, NativeFn)] = &[
    ("isWorker", |ctx, _, _| Ok(world(ctx).place.tree.inside.is_some().into())),
    ("startWorker", |ctx, _, args| {
        // (dirección, es un módulo, nombre): su número, o 0 si es de otro origen
        let (href, is_module, name) = (text(ctx, args, 0)?, args.arg(1).to_boolean(), text(ctx, args, 2)?);
        let world = world(ctx);
        let (place, tree) = (&world.place, &world.place.tree);
        let Ok(url) = Url::parse(&href) else { return Ok(0.into()) };
        let is_data = url.scheme() == "data";
        // Se mira ya: la página suele olvidar la dirección nada más crear el Worker. Solo se encuentran las de su mismo origen, también si es opaco.
        let found = if url.scheme() == "blob" { super::frames::blob(ctx, &world, url.clone()) } else { None };
        let may_be_outer = url.scheme() == "blob" && tree.inside.is_some();
        if !is_data && found.is_none() && !may_be_outer && url.origin() != place.origin {
            return Ok(0.into());
        }
        let id = tree.last_worker.get() + 1;
        tree.last_worker.set(id);
        let mut order = world.core.borrow().order(url.clone(), Purpose::Worker);
        let top = order.top.clone().unwrap_or_else(|| order.page.clone());
        let launch_data = Launch {
            page: order.page.clone(),
            origin: if is_data { faro_url::Origin::opaque() } else { place.origin.clone() },
            is_opaque: is_data || order.is_opaque,
            is_secure: place.is_secure(&world.core.borrow().url),
            site: super::natives::site_name(&world).filter(|_| !is_data),
            url: url.clone(),
            is_module,
            name,
            top,
        };
        let is_full = tree.workers.borrow().len() >= MAX_OWN_WORKERS;
        if is_full {
            world.queue(move |ctx| {
                let world = super::world(ctx);
                fail(ctx, &world, id, "Hay demasiados Workers en esta página: este no se abre.");
                Ok(())
            });
            return Ok(id.into());
        }
        let handle = Handle::new(place.frame.id, launch_data);
        if is_module {
            handle.kept.replace(found.clone());
        }
        tree.workers.borrow_mut().insert(id, handle);
        if is_module {
            // Lo pide él mismo, como a los demás módulos.
            world.queue(move |ctx| {
                let world = super::world(ctx);
                launch(ctx, &world, id, None);
                Ok(())
            });
            return Ok(id.into());
        }
        let known = match url.scheme() {
            "data" => Some(read_local(&url)),
            "blob" => match found {
                Some(answer) => Some(Ok(answer)),
                None if tree.inside.is_some() => None,
                None => Some(Err("no existe".into())),
            },
            _ => None,
        };
        match known {
            Some(outcome) => world.queue(move |ctx| {
                let world = super::world(ctx);
                script_arrived(ctx, &world, id, outcome);
                Ok(())
            }),
            None => {
                order.headers.push(("Accept".to_owned(), "*/*".to_owned()));
                world.request(order, Waiting::Worker(id));
            }
        }
        Ok(id.into())
    }),
    ("postToWorker", |ctx, _, args| {
        let id = args.arg(0).to_uint32(ctx)?;
        let parcel = Parcel::pack(ctx, args.arg(1))?;
        let inbox = world(ctx).place.tree.workers.borrow().get(&id).map(|handle| handle.inbox.clone());
        let size = parcel.size();
        if inbox.is_none_or(|inbox| inbox.try_post(Mail::Message(parcel), size, MAX_IMPATIENT)) {
            return Ok(Value::Undefined);
        }
        Err(exception(ctx, "DataCloneError", "Data cannot be cloned, out of memory."))
    }),
    ("stopWorker", |ctx, _, args| {
        let id = args.arg(0).to_uint32(ctx)?;
        let handle = world(ctx).place.tree.workers.borrow_mut().remove(&id);
        drop(handle);
        Ok(Value::Undefined)
    }),
    // ------------------------------------------------------------------ dentro
    ("postToOwner", |ctx, _, args| {
        let parcel = Parcel::pack(ctx, args.arg(0))?;
        if let Some(inside) = &world(ctx).place.tree.inside {
            inside.send(parcel);
        }
        Ok(Value::Undefined)
    }),
    ("closeWorker", |ctx, _, _| {
        if let Some(inside) = &world(ctx).place.tree.inside {
            inside.is_closing.set(true);
        }
        Ok(Value::Undefined)
    }),
    ("workerReady", |ctx, _, _| {
        get_ready(&world(ctx).place.tree);
        Ok(Value::Undefined)
    }),
    ("importScript", |ctx, _, args| {
        // Falso si no se puede conseguir
        let href = text(ctx, args, 0)?;
        let world = world(ctx);
        let Ok(url) = Url::parse(&href) else { return Ok(false.into()) };
        // Uno que haya hecho él mismo no hay que pedírselo a nadie.
        let own = if url.scheme() == "blob" { super::frames::blob(ctx, &world, url.clone()) } else { None };
        let outcome = own.map_or_else(
            || {
                let order: Order = world.core.borrow().order(url, Purpose::Script);
                wait_for(&world.place.tree, order)
            },
            Ok,
        );
        let Ok(answer) = outcome else { return Ok(false.into()) };
        if !answer.is_ok() || !is_script(&answer) {
            return Ok(false.into());
        }
        ctx.run_script(&Script { source: &decode(&answer), name: &href, first_line: 1 })?;
        Ok(true.into())
    }),
];
