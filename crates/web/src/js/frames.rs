//! Los `<iframe>` de un documento: cuándo aparece y desaparece cada uno, qué abre, y lo que la parte de JavaScript necesita saber de ellos.

use std::rc::Rc;

use faro_dom::{Document, NodeId, names};
use faro_js::{Args, ConsoleLevel, Context, JsResult, NativeFn, Script, Value};
use faro_url::{Origin, Url};

use super::parcel::{Parcel, Waiting};
use super::proxy::{child_of, window_of};
use super::script::pump;
use super::world::{World, world};
use super::{event, items};
use crate::core::Blob;
use crate::frames::{self, Frame, Fresh, How, Request, Sandbox, Visit};
use crate::network::Answer;

fn is_frame(document: &Document, node: NodeId) -> bool {
    document.is_html(node, &names::IFRAME)
}

/// Los `<iframe>` que hay en unos árboles.
fn frames_in(document: &Document, tops: &[NodeId]) -> Vec<NodeId> {
    tops.iter().flat_map(|top| document.inclusive_descendants(*top)).filter(|n| is_frame(document, *n)).collect()
}

/// Los de un documento que ha llegado ya leído.
pub(crate) fn find_frames(ctx: &mut Context) {
    let world = world(ctx);
    let found = world.read(|d| frames_in(d, &[d.root()]));
    for node in found {
        inserted(ctx, node);
    }
}

/// Han entrado unos árboles en el documento.
pub(super) fn added(ctx: &mut Context, world: &World, tops: &[NodeId]) {
    let found = world.read(|d| frames_in(d, tops));
    for node in found {
        inserted(ctx, node);
    }
}

/// Han salido. Los marcos que hubiera se cierran, aunque solo estén cambiando de sitio: al volver a entrar empiezan de nuevo.
pub(super) fn removed(world: &World, tops: &[NodeId]) {
    let place = &world.place;
    if place.frame.children.borrow().is_empty() {
        return;
    }
    let children = place.frame.children.borrow().clone();
    for child in children {
        let is_gone = child.owner.get().is_some_and(|owner| {
            world.read(|d| {
                !d.is_alive(owner) || d.inclusive_ancestors(owner).any(|n| tops.contains(&n)) || !d.is_connected(owner)
            })
        });
        if is_gone {
            place.tree.remove(&child);
        }
    }
}

fn inserted(ctx: &mut Context, node: NodeId) {
    let world = world(ctx);
    let place = &world.place;
    if child(&world, node).is_some() || !place.frame.is_alive.get() || !world.read(|d| d.is_connected(node)) {
        return;
    }
    let name = world.read(|d| d.get_attribute(node, "name").unwrap_or("").to_owned());
    let Some(frame) = place.tree.add_child(&place.frame, node, name) else {
        world.log(ConsoleLevel::Error, "Hay demasiados marcos en esta página: este se queda vacío.");
        return;
    };
    load(ctx, &world, &frame, true);
}

/// Ha cambiado un atributo de un `<iframe>`. `name` solo cuenta al crear el marco, como en Chromium.
pub(super) fn attribute_changed(ctx: &mut Context, world: &Rc<World>, node: NodeId, name: &str) {
    if !matches!(name, "src" | "srcdoc" | "loading") {
        return;
    }
    let Some(frame) = child(world, node) else { return };
    match name {
        "loading" => {
            if !is_lazy(world, node) {
                world.place.tree.hasten(&frame);
            }
        }
        // Mientras haya `srcdoc`, `src` no cuenta.
        "src" if world.read(|d| d.get_attribute(node, "srcdoc").is_some()) => {}
        _ => load(ctx, world, &frame, false),
    }
}

fn is_lazy(world: &World, node: NodeId) -> bool {
    // Sin guiones serviría para saber hasta dónde se ha movido la página, así que no se atiende (HTML §4.8.5).
    world.place.is_scripting
        && world.read(|d| d.get_attribute(node, "loading").is_some_and(|v| v.eq_ignore_ascii_case("lazy")))
}

/// El marco de un `<iframe>`.
fn child(world: &World, node: NodeId) -> Option<Rc<Frame>> {
    world.place.frame.children.borrow().iter().find(|child| child.owner.get() == Some(node)).cloned()
}

/// Abre en un marco lo que dicen sus atributos (HTML §4.8.5, «process the iframe attributes»).
fn load(ctx: &mut Context, world: &Rc<World>, frame: &Rc<Frame>, is_first: bool) {
    let (Some(node), tree) = (frame.owner.get(), &world.place.tree) else { return };
    let (srcdoc, src) = world.read(|d| {
        let read = |name: &str| d.get_attribute(node, name).map(str::to_owned);
        (read("srcdoc"), read("src"))
    });
    let src = src.map(|src| src.trim().to_owned()).filter(|src| !src.is_empty());
    let base = world.core.borrow().base();
    let url = src.and_then(|src| base.join(&src).ok());
    let is_empty = url.as_ref().is_none_or(|url| url.scheme() == "about");
    if srcdoc.is_none() && is_empty && is_first {
        // El documento en blanco ya está puesto: `load` llega antes de que siga el guion que ha metido el marco.
        fire_load(ctx, node);
        return;
    }
    // Otro punto del documento que ya está abierto.
    if let (None, Some(url), false) = (&srcdoc, &url, is_first)
        && url.fragment().is_some()
    {
        let living = frame.living.borrow().clone();
        if living.is_some_and(|l| l.world.core.borrow().url.without_fragment() == url.without_fragment()) {
            jump(frame, url, false);
            return;
        }
    }
    let how = if is_first || tree.is_loading(frame) { How::Replace } else { How::New };
    let visit = match (srcdoc, url) {
        (Some(text), _) => Visit::Srcdoc(text),
        (None, None) => Visit::Blank,
        (None, Some(url)) if url.scheme() == "about" => Visit::Url(url.href(), None),
        (None, Some(url)) if url.scheme() == "javascript" => {
            let source = faro_url::percent::decode(&url.href().as_bytes()["javascript:".len()..]);
            evaluate(world, frame, String::from_utf8_lossy(&source).into_owned());
            return;
        }
        (None, Some(url)) if url.scheme() == "blob" => {
            if let Some(answer) = blob(ctx, world, url) {
                give(world, frame, answer, how);
            }
            return;
        }
        (None, Some(url)) => Visit::Url(url.href(), None),
    };
    if is_lazy(world, node) && (is_first || !frame.is_alive.get()) {
        tree.postpone(world, frame, visit);
    } else {
        tree.set_out(world, frame, visit, how);
    }
}

/// Lleva a un documento a otro punto de sí mismo.
fn jump(frame: &Frame, url: &Url, replaces: bool) {
    let href = url.href();
    if let Some(living) = &*frame.living.borrow() {
        living.world.queue(move |ctx| world(ctx).hook(ctx, "jump", &[href.into(), replaces.into()]).map(drop));
    }
}

/// Lleva un marco a una dirección. Un sitio dentro del mismo documento no lo cambia, así que se queda como está.
pub(super) fn take_frame(world: &World, frame: Rc<Frame>, url: String, replaces: bool) {
    let near = Url::parse(&url).ok().filter(|url| {
        let living = frame.living.borrow().clone();
        url.fragment().is_some()
            && living.is_some_and(|l| l.world.core.borrow().url.without_fragment() == url.without_fragment())
    });
    match near {
        Some(url) => jump(&frame, &url, replaces),
        None => {
            let request = Request { url, frame: Some(frame), replaces, ..Request::default() };
            world.place.tree.go(world, request);
        }
    }
}

/// Lo que hay detrás de una dirección `blob:`, la haya hecho este documento u otro de su origen.
fn blob_source(ctx: &mut Context, world: &World, url: &Url) -> Option<Value> {
    let place = &world.place;
    let others = place.tree.all().into_iter().filter(|frame| frame.id != place.frame.id);
    std::iter::once(place.frame.clone()).chain(others).find_map(|frame| {
        let living = frame.living.borrow().clone().filter(|living| living.is_in(&place.agent))?;
        let ask = |ctx: &mut Context| living.world.hook(ctx, "blobSource", &[url.href().into()]);
        ctx.in_realm(&living.realm, ask).ok().filter(Value::is_object)
    })
}

/// Lo que ha hecho un `Worker`.
fn made_outside(world: &World, url: &Url) -> Option<(String, std::sync::Arc<[u8]>)> {
    super::ports::made(&world.place.tree, &world.place.origin, &url.without_fragment().href())
}

/// Lo mismo, como si hubiera llegado de la red.
pub(super) fn blob(ctx: &mut Context, world: &World, url: Url) -> Option<Answer> {
    let (mime, body) = match blob_source(ctx, world, &url) {
        Some(found) => {
            let found = found.as_object()?;
            let mime = found.get(ctx, "type").ok()?.to_std_string(ctx).ok()?;
            let body = found.get(ctx, "bytes").ok()?.to_js_string(ctx).ok()?;
            (mime, body.view().units().map(|unit| unit as u8).collect())
        }
        None => {
            let (mime, bytes) = made_outside(world, &url)?;
            (mime, bytes.to_vec())
        }
    };
    let essence = mime.split(';').next().unwrap_or("").trim().to_owned();
    let mut answer = Answer::local(url, Some(if essence.is_empty() { "text/plain" } else { &essence }), body);
    answer.charset = mime.split_once("charset=").map(|(_, label)| label.trim_matches('"').to_owned());
    Some(answer)
}

/// Da a la página lo que ha pedido de lo que ha hecho ella.
pub(super) fn give_blobs(ctx: &mut Context, world: &World) {
    let wanted = world.core.borrow_mut().take_blobs();
    give_all(ctx, world, wanted);
}

/// Lo mismo en la microtarea siguiente, que es cuando mira Chromium la dirección de un elemento. Si la página la libera antes, no se ve.
pub(super) fn give_blobs_later(ctx: &mut Context, world: &Rc<World>) {
    if world.core.borrow().has_blobs() {
        let world = world.clone();
        ctx.queue_job(move |ctx| {
            give_blobs(ctx, &world);
            Ok(())
        });
    }
}

fn give_all(ctx: &mut Context, world: &World, wanted: Vec<Blob>) {
    for Blob { order, reply, .. } in wanted {
        match blob(ctx, world, order.url.clone()) {
            Some(answer) => reply.send(Ok(answer)),
            // En un `Worker` puede ser de quien lo ha creado.
            None if world.place.tree.inside.is_some() => world.place.tree.network.start(order, reply),
            None => reply.send(Err("no existe".into())),
        }
    }
}

/// Abre en un marco algo que ya se tiene, con el origen de quien lo da.
fn give(world: &World, frame: &Frame, answer: Answer, how: How) {
    let place = &world.place;
    let sandbox = place.tree.sandbox_of(frame);
    let is_apart = sandbox.forbids(Sandbox::ORIGIN);
    let fresh = Fresh {
        visit: Visit::Url(answer.url.href(), None),
        answer,
        origin: if is_apart { Origin::opaque() } else { place.origin.clone() },
        sandbox,
        base: Some(world.core.borrow().base()),
        is_srcdoc: false,
        how,
    };
    place.tree.landed.borrow_mut().push_back((frame.id, fresh));
}

/// `src="javascript:…"`: se ejecuta en el documento del marco, y si da un texto, ese es su nuevo contenido.
fn evaluate(world: &Rc<World>, frame: &Rc<Frame>, source: String) {
    let frame = frame.clone();
    world.queue(move |ctx| {
        let outer = super::world::world(ctx);
        ensure_document(ctx, &outer, &frame);
        let Some(living) = frame.living.borrow().clone() else { return Ok(()) };
        if !living.is_in(&outer.place.agent) || !living.world.place.is_scripting {
            return Ok(());
        }
        let result = ctx.in_realm(&living.realm, |ctx| {
            let name = living.world.core.borrow().url.href();
            ctx.run_script(&Script { source: &source, name: &name, first_line: 1 })
        })?;
        if let Value::String(html) = result {
            let url = living.world.core.borrow().url.clone();
            let mut answer = Answer::local(url, Some("text/html"), html.to_std_string().into_bytes());
            answer.charset = Some("utf-8".to_owned());
            give(&outer, &frame, answer, How::Replace);
        } else if let Some(node) = frame.owner.get().filter(|_| frame.is_alive.get()) {
            fire_load(ctx, node);
        }
        Ok(())
    });
}

fn fire_load(ctx: &mut Context, node: NodeId) {
    let object = world(ctx).object(ctx, node);
    event::dispatch_simple(ctx, &object, "load", false, false);
}

/// Se asegura de que un marco tiene documento si es de los que se pueden mirar por dentro. El que está en blanco no se crea hasta que alguien lo mira:
/// muchas páginas ponen marcos que no usan, y cada documento es un mundo entero.
pub(super) fn ensure_document(ctx: &mut Context, world: &World, frame: &Rc<Frame>) {
    if frame.living.borrow().is_some() || !frame.is_alive.get() {
        return;
    }
    let (place, tree) = (&world.place, &world.place.tree);
    let outer = tree.parent(frame).and_then(|parent| parent.living.borrow().clone());
    let Some(outer) = outer.filter(|outer| outer.is_in(&place.agent)) else { return };
    let sandbox = tree.sandbox_of(frame);
    let (Some(agent), false) = (place.agent.upgrade(), sandbox.forbids(Sandbox::ORIGIN)) else { return };
    let url = Url::parse("about:blank").expect("está bien escrita");
    let fresh = Fresh {
        answer: Answer::local(url, Some("text/html"), Vec::new()),
        origin: place.origin.clone(),
        sandbox,
        base: Some(outer.world.core.borrow().base()),
        is_srcdoc: false,
        how: How::Replace,
        visit: Visit::Blank,
    };
    let living = frames::open(tree, ctx, &agent, frame, fresh);
    tree.fit(frame);
    // Su `load` ya se contó al poner el marco.
    living.world.is_silent.set(true);
    ctx.in_realm(&living.realm, pump);
    living.world.is_silent.set(false);
}

/// Un documento ha terminado de cargar: lo sabe el `<iframe>` que lo contiene.
pub(super) fn loaded(world: &World) {
    let place = &world.place;
    if world.is_silent.get() {
        return;
    }
    let Some(outer) = place.tree.parent(&place.frame).and_then(|parent| parent.living.borrow().clone()) else { return };
    let frame = place.frame.clone();
    outer.world.queue(move |ctx| {
        if let Some(node) = frame.owner.get().filter(|_| frame.is_alive.get()) {
            fire_load(ctx, node);
        }
        Ok(())
    });
}

/// Se despide ya de los documentos de este montón que se acaban de quitar. Los de los demás esperan a que se salga de aquí.
pub(super) fn say_goodbye(ctx: &mut Context, world: &World) {
    let tree = &world.place.tree;
    let gone = tree.farewells.take();
    let (near, far): (Vec<_>, Vec<_>) = gone.into_iter().partition(|living| living.is_in(&world.place.agent));
    tree.farewells.borrow_mut().extend(far);
    for living in near {
        ctx.in_realm(&living.realm, |ctx| unload(ctx, &living.world));
    }
}

/// Se despide de un documento que se va.
pub(crate) fn unload(ctx: &mut Context, world: &Rc<World>) {
    // Mientras se despide todavía puede hablar con quien lo contiene.
    world.is_leaving.set(true);
    world.run(ctx, |ctx| world.hook(ctx, "unload", &[]));
    world.close_desk();
    world.is_leaving.set(false);
    // Lo que quede por hacer se pierde con él, y no hay que esperar a que nadie suelte su ventana para soltar lo que guarda.
    let tasks = world.tasks.take();
    let timers = world.timers.take();
    let frames = world.frame_callbacks.take();
    let waiting = world.waiting.take();
    world.live.forget_all();
    world.core.borrow_mut().hang_up();
    world.place.tree.stop_workers(world.place.frame.id);
    drop((tasks, timers, frames, waiting));
}

// ---------------------------------------------------------------------- lo que usa la parte de JavaScript

fn frame_arg(ctx: &mut Context, args: &[Value], index: usize) -> JsResult<Option<Rc<Frame>>> {
    let id = args.arg(index).to_uint32(ctx)?;
    Ok(world(ctx).place.tree.frame(id))
}

fn id_or_null(frame: Option<Rc<Frame>>) -> JsResult {
    Ok(frame.map_or(Value::Null, |frame| frame.id.into()))
}

fn text(ctx: &mut Context, args: &[Value], index: usize) -> JsResult<String> {
    args.arg(index).to_std_string(ctx)
}

pub(super) const FRAMES: &[(&str, NativeFn)] = &[
    ("frameOf", |ctx, _, args| {
        let world = world(ctx);
        id_or_null(super::as_node(ctx, args.arg(0)).and_then(|node| child(&world, node)))
    }),
    ("ownFrame", |ctx, _, _| {
        // [el propio, el de fuera, el de la pestaña]; el de la pestaña es su propio padre
        let frame = world(ctx).place.frame.clone();
        let list = [frame.id, frame.parent.unwrap_or(frame.id), 0].map(Value::from).to_vec();
        Ok(ctx.new_array(list).into())
    }),
    ("parentOf", |ctx, _, args| {
        let frame = frame_arg(ctx, args, 0)?;
        Ok(frame.map_or(Value::Null, |frame| frame.parent.unwrap_or(frame.id).into()))
    }),
    ("frameWindow", |ctx, _, args| {
        // La propia no se pierde aunque el marco ya no esté.
        if args.arg(0).to_uint32(ctx)? == world(ctx).place.frame.id {
            return Ok(ctx.global_this().into());
        }
        let frame = frame_arg(ctx, args, 0)?;
        Ok(frame.map_or(Value::Null, |frame| window_of(ctx, &frame)))
    }),
    ("frameDocument", |ctx, _, args| {
        // El documento de un marco, si es del mismo origen
        let Some(frame) = frame_arg(ctx, args, 0)? else { return Ok(Value::Null) };
        let own = world(ctx);
        ensure_document(ctx, &own, &frame);
        let Some(living) = frame.living.borrow().clone().filter(|l| l.is_in(&own.place.agent)) else {
            return Ok(Value::Null);
        };
        Ok(ctx.in_realm(&living.realm, |ctx| living.world.object(ctx, living.world.root()).into()))
    }),
    ("frameElement", |ctx, _, _| {
        // El `<iframe>` en el que está este documento, si el de fuera es del mismo origen
        let own = world(ctx);
        let place = &own.place;
        let outer = place.tree.parent(&place.frame).and_then(|parent| parent.living.borrow().clone());
        let (Some(outer), Some(node)) = (outer.filter(|o| o.is_in(&place.agent)), place.frame.owner.get()) else {
            return Ok(Value::Null);
        };
        Ok(ctx.in_realm(&outer.realm, |ctx| outer.world.object(ctx, node).into()))
    }),
    ("ownerOf", |ctx, _, args| {
        // El `<iframe>` de este documento en el que está un marco
        let world = world(ctx);
        let frame = frame_arg(ctx, args, 0)?.filter(|frame| frame.parent == Some(world.place.frame.id));
        Ok(world.object_or_null(ctx, frame.and_then(|frame| frame.owner.get())))
    }),
    ("childCount", |ctx, _, args| {
        let frame = if args.is_empty() { Some(world(ctx).place.frame.clone()) } else { frame_arg(ctx, args, 0)? };
        Ok(frame.map_or(0, |frame| frame.children.borrow().len()).into())
    }),
    ("childNamed", |ctx, _, args| {
        // Un marco de este documento, por su nombre o por su número
        let name = text(ctx, args, 0)?;
        id_or_null(child_of(&world(ctx).place.frame, &name))
    }),
    ("frameName", |ctx, _, _| Ok(world(ctx).place.frame.name.borrow().as_str().into())),
    ("setFrameName", |ctx, _, args| {
        let name = text(ctx, args, 0)?;
        *world(ctx).place.frame.name.borrow_mut() = name;
        Ok(Value::Undefined)
    }),
    ("blobSource", |ctx, _, args| {
        // {type, bytes} de una dirección que no es de este documento, o null
        let Ok(url) = Url::parse(&text(ctx, args, 0)?) else { return Ok(Value::Null) };
        let own = world(ctx);
        if let Some(found) = blob_source(ctx, &own, &url) {
            return Ok(found);
        }
        let Some((mime, bytes)) = made_outside(&own, &url) else { return Ok(Value::Null) };
        let found = ctx.new_object();
        found.set(ctx, "type", mime)?;
        found.set(ctx, "bytes", faro_js::JsString::from_latin1(&bytes))?;
        Ok(found.into())
    }),
    ("blobLeaves", |ctx, _, args| {
        // (dirección): se va a liberar
        let (own, url) = (world(ctx), text(ctx, args, 0)?);
        let wanted = own.core.borrow_mut().take_blobs_leaving(&url);
        give_all(ctx, &own, wanted);
        Ok(Value::Undefined)
    }),
    ("isClosed", |ctx, _, args| {
        let frame = if args.is_empty() { Some(world(ctx).place.frame.clone()) } else { frame_arg(ctx, args, 0)? };
        let is_leaving = args.is_empty() && world(ctx).is_leaving.get();
        Ok((!is_leaving && !frame.is_some_and(|frame| frame.is_alive.get())).into())
    }),
    ("origin", |ctx, _, _| Ok(world(ctx).place.origin.to_string().into())),
    ("forbids", |ctx, _, args| {
        let what = match text(ctx, args, 0)?.as_str() {
            "origin" => Sandbox::ORIGIN,
            "scripts" => Sandbox::SCRIPTS,
            "forms" => Sandbox::FORMS,
            "popups" => Sandbox::POPUPS,
            _ => Sandbox::MODALS,
        };
        Ok(world(ctx).place.sandbox.forbids(what).into())
    }),
    ("post", |ctx, _, args| {
        // (marco, lista, a qué origen, puertos): un mensaje para la ventana de un marco
        let own = world(ctx);
        let wanted = text(ctx, args, 2)?;
        let wanted = match wanted.as_str() {
            "*" => None,
            "/" => Some(own.place.origin.clone()),
            url => match Url::parse(url) {
                Ok(url) => Some(url.origin()),
                Err(_) => return Ok(false.into()),
            },
        };
        let parcel = Waiting::pack(ctx, args.arg(1))?;
        let Some(frame) = frame_arg(ctx, args, 0)? else { return Ok(true.into()) };
        let Some(living) = frame.living.borrow().clone() else { return Ok(true.into()) };
        let (origin, source) = (own.place.origin.to_string(), own.place.frame.id);
        living.world.queue(move |ctx| {
            let world = world(ctx);
            let receiver = &world.place.origin;
            if let Some(wanted) = wanted.filter(|wanted| wanted != receiver) {
                let text = format!("Failed to execute 'postMessage' on 'DOMWindow': The target origin provided ('{wanted}') does not match the recipient window's origin ('{receiver}').");
                world.log(ConsoleLevel::Error, text);
                return Ok(());
            }
            let list = parcel.unpack(ctx);
            world.hook(ctx, "message", &[list.into(), origin.into(), source.into()]).map(drop)
        });
        Ok(true.into())
    }),
    ("navigateFrame", |ctx, _, args| {
        // (marco, dirección, sustituye): lo que hace `ventana.location = …` con una de otro origen
        let (url, replaces) = (text(ctx, args, 1)?, args.arg(2).to_boolean());
        let Some(frame) = frame_arg(ctx, args, 0)? else { return Ok(Value::Undefined) };
        let world = world(ctx);
        take_frame(&world, frame, url, replaces);
        Ok(Value::Undefined)
    }),
    ("focusFrame", |ctx, _, args| {
        let world = world(ctx);
        if let Some(frame) = frame_arg(ctx, args, 0)? {
            world.place.tree.ask_focus(&world, &frame, false);
        }
        Ok(Value::Undefined)
    }),
    ("hasFocus", |ctx, _, _| {
        let world = world(ctx);
        let tree = &world.place.tree;
        let focused = tree.focused_frame();
        Ok(tree.lineage(&focused).iter().any(|frame| frame.id == world.place.frame.id).into())
    }),
    ("pushStep", |ctx, _, _| {
        let world = world(ctx);
        world.place.tree.push_step(world.place.frame.id, false);
        Ok(Value::Undefined)
    }),
    ("keepSteps", |ctx, _, args| {
        // (en cuál está, [dirección, lo que guardó o null…])
        let at = args.arg(0).to_uint32(ctx)? as usize;
        let mut steps = Vec::new();
        for [url, state] in items(ctx, args.arg(1))?.as_chunks::<2>().0 {
            let state = if state.is_nullish() { None } else { Some(Parcel::pack(ctx, state)?) };
            steps.push((url.to_std_string(ctx)?, state));
        }
        world(ctx).place.tree.kept.replace(Some((steps, at)));
        Ok(Value::Undefined)
    }),
    ("keptSteps", |ctx, _, _| {
        // Lo mismo, si este documento es uno que se soltó
        let world = world(ctx);
        let Some((steps, at)) = crate::rest::steps_for(&world.place.tree, &world) else { return Ok(Value::Null) };
        let mut list = Vec::new();
        for (url, state) in steps {
            list.push(url.into());
            list.push(state.map_or(Value::Null, |parcel| parcel.unpack(ctx).into()));
        }
        let list = ctx.new_array(list);
        Ok(ctx.new_array(vec![(at as f64).into(), list.into()]).into())
    }),
    ("steps", |ctx, _, _| {
        let (behind, ahead) = world(ctx).place.tree.depth();
        Ok(((behind + ahead) as f64).into())
    }),
    ("stride", |ctx, _, args| {
        // Avanza o retrocede en el historial de toda la pestaña
        let by = args.arg(0).to_int32(ctx)?;
        let tree = world(ctx).place.tree.clone();
        tree.strides.set(tree.strides.get().saturating_add(by));
        Ok(Value::Undefined)
    }),
];
