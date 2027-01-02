//! `Event` y cómo recorre el árbol (DOM §2).

use std::cell::{Cell, RefCell};
use std::rc::Rc;

use faro_dom::{Document, NodeId, NodeKind};
use faro_js::{Args, Context, JsResult, NativeData, Object, Trace, Tracer, Value};

use super::proxy::behind;
use super::secret::Secret;
use super::target::{Handler, Kind, Listener, Target, handler, note_heard};
use super::world::{World, world};
use super::{exception, require, wheel};

/// Los sucesos cuyos atributos en `<body>` son en realidad de la ventana.
pub(super) const WINDOW_EVENTS: [&str; 19] = [
    "afterprint",
    "beforeprint",
    "beforeunload",
    "blur",
    "error",
    "focus",
    "hashchange",
    "languagechange",
    "load",
    "message",
    "messageerror",
    "offline",
    "online",
    "pagehide",
    "pageshow",
    "popstate",
    "resize",
    "scroll",
    "storage",
];

/// Los que se mandan a la ventana y dicen que son del documento (HTML §8.1.7.3, «legacy target override»).
const DOCUMENT_EVENTS: [&str; 5] = ["beforeunload", "load", "pagehide", "pageshow", "unload"];

/// Un sitio por el que pasa un suceso.
#[derive(Clone)]
struct Step {
    kind: Kind,
    /// El objeto, si no es un nodo que se pueda buscar.
    object: Option<Object>,
    /// Lo que se ve desde ahí como destino: lo que hay dentro de un árbol de sombra se ve como su anfitrión.
    target: Option<NodeId>,
    related: Option<NodeId>,
}

pub(super) struct Event {
    kind: RefCell<Rc<str>>,
    bubbles: Cell<bool>,
    cancelable: Cell<bool>,
    composed: Cell<bool>,
    is_canceled: Cell<bool>,
    is_stopped: Cell<bool>,
    is_stopped_now: Cell<bool>,
    is_passive: Cell<bool>,
    is_dispatching: Cell<bool>,
    is_trusted: Cell<bool>,
    phase: Cell<u8>,
    target: RefCell<Option<Object>>,
    current: RefCell<Option<Object>>,
    related: RefCell<Option<Object>>,
    path: RefCell<Vec<Step>>,
    position: Cell<usize>,
    time: f64,
    /// Lo de las clases que heredan de esta.
    pub secret: RefCell<Option<Secret>>,
}

impl Event {
    fn new(kind: &str, time: f64) -> Event {
        Event {
            kind: RefCell::new(kind.into()),
            bubbles: Cell::new(false),
            cancelable: Cell::new(false),
            composed: Cell::new(false),
            is_canceled: Cell::new(false),
            is_stopped: Cell::new(false),
            is_stopped_now: Cell::new(false),
            is_passive: Cell::new(false),
            is_dispatching: Cell::new(false),
            is_trusted: Cell::new(false),
            phase: Cell::new(0),
            target: RefCell::default(),
            current: RefCell::default(),
            related: RefCell::default(),
            path: RefCell::default(),
            position: Cell::new(0),
            time,
            secret: RefCell::default(),
        }
    }

    fn cancel(&self) {
        if self.cancelable.get() && !self.is_passive.get() {
            self.is_canceled.set(true);
        }
    }
}

impl Trace for Event {
    fn trace(&self, tracer: &mut Tracer<'_>) {
        for slot in [&self.target, &self.current, &self.related] {
            slot.borrow().iter().for_each(|o| o.trace(tracer));
        }
        self.path.borrow().iter().filter_map(|s| s.object.as_ref()).for_each(|o| o.trace(tracer));
        self.secret.borrow().iter().for_each(|secret| secret.trace(tracer));
    }
}

impl NativeData for Event {
    fn class_name(&self) -> &'static str {
        "Event"
    }
}

/// Crea un suceso corriente que viene del navegador.
fn create(ctx: &mut Context, kind: &str, bubbles: bool, cancelable: bool) -> Object {
    let time = world(ctx).now.get().as_secs_f64() * 1000.0;
    let event = Event::new(kind, time);
    event.bubbles.set(bubbles);
    event.cancelable.set(cancelable);
    event.is_trusted.set(true);
    ctx.new_instance(event)
}

/// Manda un suceso sin más datos que su nombre. Devuelve si nadie lo ha cancelado.
pub(crate) fn dispatch_simple(ctx: &mut Context, target: &Object, kind: &str, bubbles: bool, cancelable: bool) -> bool {
    let event = create(ctx, kind, bubbles, cancelable);
    dispatch(ctx, target, &event)
}

pub(super) fn dispatch_from_script(ctx: &mut Context, target: &Value, event: &Value) -> JsResult {
    let what = "'dispatchEvent' on 'EventTarget'";
    let Some(object) = event.as_object().filter(|o| o.is::<Event>()) else {
        return Err(ctx.type_error(format!("Failed to execute {what}: parameter 1 is not of type 'Event'.")));
    };
    let data = ctx.receiver::<Event>(event)?;
    if data.is_dispatching.get() || data.kind.borrow().is_empty() {
        let message = format!("Failed to execute {what}: The event is already being dispatched.");
        return Err(exception(ctx, "InvalidStateError", &message));
    }
    data.is_trusted.set(false);
    let target = target.to_object(ctx)?;
    Ok(dispatch(ctx, &target, object).into())
}

/// Marca un suceso como del navegador y lo manda.
pub(super) fn dispatch_trusted(ctx: &mut Context, target: &Object, event: &Object) -> bool {
    if let Some(data) = event.data::<Event>() {
        data.is_trusted.set(true);
    }
    dispatch(ctx, target, event)
}

/// Lo manda en el mundo de quien lo recibe, que puede no ser el de quien lo manda.
fn dispatch(ctx: &mut Context, target: &Object, event: &Object) -> bool {
    let target = &behind(target);
    ctx.at_home(target, |ctx| dispatch_here(ctx, target, event))
}

fn dispatch_here(ctx: &mut Context, target: &Object, event: &Object) -> bool {
    let Some(data) = event.data::<Event>() else { return true };
    let Some(receiver) = target.data::<Target>() else { return true };
    let world = world(ctx);
    let kind = data.kind.borrow().clone();
    let related = event_related(ctx, event);
    let steps = match receiver.kind.get() {
        Kind::Node(node) => world.read(|d| node_path(d, node, related, data.composed.get(), &kind)),
        Kind::Window => {
            let is_of_document = data.is_trusted.get() && DOCUMENT_EVENTS.contains(&&*kind);
            vec![Step { kind: Kind::Window, object: None, target: is_of_document.then(|| world.root()), related: None }]
        }
        Kind::Other => {
            let up = |object: &Object| object.data::<Target>().and_then(|own| own.parent());
            let line = std::iter::successors(Some(target.clone()), up);
            line.map(|own| Step { kind: Kind::Other, object: Some(own), target: None, related: None }).collect()
        }
    };
    data.is_dispatching.set(true);
    *data.target.borrow_mut() =
        Some(if receiver.kind.get() == Kind::Window { ctx.global_this() } else { target.clone() });
    let clicked = match receiver.kind.get() {
        Kind::Node(_) if &*kind == "click" => {
            let nodes = steps.iter().filter_map(|s| if let Kind::Node(n) = s.kind { Some(n) } else { None });
            nodes.take(if data.bubbles.get() { usize::MAX } else { 1 }).find(|n| world.read(|d| is_activatable(d, *n)))
        }
        _ => None,
    };
    let clicked = clicked.map(|n| Value::from(world.object(ctx, n)));
    let before = clicked.as_ref().map(|element| {
        let args = [event.clone().into(), element.clone()];
        world.run(ctx, |ctx| world.hook(ctx, "beforeClick", &args)).unwrap_or(Value::Undefined)
    });
    *data.path.borrow_mut() = steps.clone();
    let own_target = steps.first().and_then(|s| s.target);
    let is_at_target = |step: &Step| {
        (step.kind == steps[0].kind && (step.kind != Kind::Other || step.object == steps[0].object))
            || matches!(step.kind, Kind::Node(n) if Some(n) == step.target && step.target != own_target)
    };
    // Primero de fuera adentro.
    for (i, step) in steps.iter().enumerate().rev() {
        let at_target = is_at_target(step);
        data.phase.set(if at_target { 2 } else { 1 });
        visit(ctx, &world, event, &data, i, step, true);
    }
    for (i, step) in steps.iter().enumerate() {
        let at_target = is_at_target(step);
        if at_target || data.bubbles.get() {
            data.phase.set(if at_target { 2 } else { 3 });
            visit(ctx, &world, event, &data, i, step, false);
        }
    }
    data.phase.set(0);
    let old = data.current.borrow_mut().take();
    drop(old);
    // Quien mire el suceso después no debe ver lo que hay dentro de un árbol de sombra.
    if let Some(last) = steps.last().and_then(|s| s.target).filter(|t| Some(*t) != own_target) {
        let seen = world.object(ctx, last);
        *data.target.borrow_mut() = Some(seen);
    }
    data.path.borrow_mut().clear();
    data.is_dispatching.set(false);
    data.is_stopped.set(false);
    data.is_stopped_now.set(false);
    let is_canceled = data.is_canceled.get();
    if let (Some(element), Some(state)) = (clicked, before) {
        let args = [event.clone().into(), element, state, is_canceled.into()];
        world.run(ctx, |ctx| world.hook(ctx, "afterClick", &args));
    }
    !is_canceled
}

fn event_related(ctx: &mut Context, event: &Object) -> Option<NodeId> {
    event.get(ctx, "relatedTarget").ok().and_then(|related| super::as_node(ctx, &related))
}

/// Lo que hace algo por sí mismo al pulsarlo.
fn is_activatable(document: &Document, node: NodeId) -> bool {
    let Some(element) = document.element(node) else { return false };
    match element.local_name().as_str() {
        "a" | "area" => {
            document.get_attribute(node, "href").is_some()
                || element.attr_ns(&faro_dom::Namespace::XLink, "href").is_some()
        }
        "button" | "input" | "label" | "summary" => true,
        // Sin `<summary>`, el que se ve es del navegador.
        "details" => !document.children(node).any(|child| document.is_html(child, &faro_dom::names::SUMMARY)),
        _ => false,
    }
}

/// Por dónde pasaría un suceso que se mandara a un nodo, de dentro afuera.
pub(super) fn path_from(document: &Document, node: NodeId, kind: &str) -> Vec<Kind> {
    node_path(document, node, None, true, kind).into_iter().map(|step| step.kind).collect()
}

/// Por dónde pasa un suceso, de dentro afuera.
fn node_path(document: &Document, start: NodeId, related: Option<NodeId>, composed: bool, kind: &str) -> Vec<Step> {
    let mut out = Vec::new();
    let start_root = document.tree_root(start);
    let mut current = Some(start);
    let mut target = start;
    while let Some(node) = current {
        let seen = related.map(|r| retarget(document, r, node));
        // Si los dos se ven como el mismo, desde ahí fuera no ha pasado nada.
        if seen == Some(target) && related != Some(start) && node != start {
            return out;
        }
        out.push(Step { kind: Kind::Node(node), object: None, target: Some(target), related: seen });
        current = match document.kind(node) {
            Some(NodeKind::ShadowRoot(shadow)) => {
                if !composed && node == start_root {
                    return out;
                }
                target = retarget(document, target, shadow.host);
                Some(shadow.host)
            }
            Some(NodeKind::Document(_)) => {
                if node == document.root() && kind != "load" {
                    out.push(Step { kind: Kind::Window, object: None, target: Some(target), related: seen });
                }
                None
            }
            _ => document.assigned_slot(node).or_else(|| document.parent(node)),
        };
    }
    out
}

/// Lo que se ve de un nodo desde otro: él mismo, o el anfitrión del árbol de sombra en el que esté escondido.
fn retarget(document: &Document, mut node: NodeId, from: NodeId) -> NodeId {
    while let Some(NodeKind::ShadowRoot(shadow)) = document.kind(document.tree_root(node)) {
        let root = document.tree_root(node);
        let mut outer = Some(from);
        while let Some(id) = outer {
            let top = document.tree_root(id);
            if top == root {
                return node;
            }
            outer = match document.kind(top) {
                Some(NodeKind::ShadowRoot(shadow)) => Some(shadow.host),
                _ => None,
            };
        }
        node = shadow.host;
    }
    node
}

/// Llama a lo que haya apuntado en un sitio del camino.
fn visit(
    ctx: &mut Context,
    world: &Rc<World>,
    event: &Object,
    data: &Rc<Event>,
    index: usize,
    step: &Step,
    capturing: bool,
) {
    if data.is_stopped.get() {
        return;
    }
    let kind = data.kind.borrow().clone();
    let old_name = (&*kind == "wheel" && data.is_trusted.get()).then(|| Rc::<str>::from(wheel::OLD_NAME));
    let names = || [Some(&kind), old_name.as_ref()].into_iter().flatten();
    let object = match (&step.object, step.kind) {
        (Some(object), _) => object.clone(),
        (None, Kind::Node(node)) => {
            let is_written = |d: &Document, kind: &str| d.get_attribute(node, &format!("on{kind}")).is_some();
            let has_attribute =
                !capturing && world.read(|d| d.element(node).is_some() && names().any(|kind| is_written(d, kind)));
            match world.known_object(node) {
                Some(object) => object,
                None if has_attribute => world.object(ctx, node),
                None => return,
            }
        }
        _ => ctx.global(),
    };
    let Some(target) = object.data::<Target>() else { return };
    if !capturing {
        names().for_each(|kind| load_attribute(world, &target, kind));
    }
    let used = old_name.as_ref().filter(|_| !target.hears(&kind)).unwrap_or(&kind);
    let own_name = data.kind.replace(used.clone());
    call_listeners(ctx, world, event, data, index, step, capturing, &object, &target);
    data.kind.replace(own_name);
}

/// Llama a las funciones de un sitio, en el orden en que se apuntaron.
#[allow(clippy::too_many_arguments)]
fn call_listeners(
    ctx: &mut Context,
    world: &Rc<World>,
    event: &Object,
    data: &Rc<Event>,
    index: usize,
    step: &Step,
    capturing: bool,
    object: &Object,
    target: &Rc<Target>,
) {
    let kind = data.kind.borrow().clone();
    let listeners: Vec<Rc<Listener>> =
        target.listeners.borrow().iter().filter(|l| l.kind == kind && l.capture == capturing).cloned().collect();
    if listeners.is_empty() {
        return;
    }
    if let Some(node) = step.target {
        let seen = world.object(ctx, node);
        *data.target.borrow_mut() = Some(seen);
    }
    let related = step.related.map(|n| world.object(ctx, n));
    *data.related.borrow_mut() = related;
    let seen = if step.kind == Kind::Window { ctx.global_this() } else { object.clone() };
    *data.current.borrow_mut() = Some(seen.clone());
    data.position.set(index);
    let this = Value::from(seen);
    for listener in listeners {
        if data.is_stopped_now.get() {
            break;
        }
        if listener.is_removed.get() {
            continue;
        }
        if listener.once {
            target.listeners.borrow_mut().retain(|l| !Rc::ptr_eq(l, &listener));
            listener.is_removed.set(true);
            note_heard(ctx, object, target, &listener.kind);
        }
        data.is_passive.set(listener.passive);
        match &listener.callback {
            Some(callback) => {
                world.run(ctx, |ctx| {
                    if callback.is_callable() {
                        return callback.call(ctx, &this, &[event.clone().into()]);
                    }
                    // También vale un objeto con `handleEvent`.
                    match callback.get(ctx, "handleEvent")? {
                        Value::Object(method) if method.is_callable() => {
                            method.call(ctx, &callback.clone().into(), &[event.clone().into()])
                        }
                        _ => Err(ctx.type_error("EventListener.handleEvent is not a function")),
                    }
                });
            }
            None => {
                let Some(function) = handler(ctx, object, &kind) else { continue };
                let is_error = target.kind.get() == Kind::Window && &*kind == "error";
                let answer = world.run(ctx, |ctx| {
                    if is_error && event.has_property(ctx, "message")? {
                        let mut args = Vec::with_capacity(5);
                        for name in ["message", "filename", "lineno", "colno", "error"] {
                            args.push(event.get(ctx, name)?);
                        }
                        return function.call(ctx, &this, &args);
                    }
                    function.call(ctx, &this, &[event.clone().into()])
                });
                let cancels = match answer {
                    Some(Value::Bool(true)) if is_error => true,
                    Some(Value::Bool(false)) => !is_error,
                    // Lo que devuelva es el motivo para no irse.
                    Some(value) => &*kind == "beforeunload" && !value.is_nullish(),
                    _ => false,
                };
                if cancels {
                    data.cancel();
                }
            }
        }
        data.is_passive.set(false);
    }
}

/// Lo mismo desde un objeto, para leer `elemento.onclick`.
pub(super) fn load_handler(ctx: &Context, object: &Object, kind: &str) {
    let object = &behind(object);
    if let Some(target) = object.data::<Target>() {
        load_attribute(&world(ctx), &target, kind);
    }
}

/// Apunta la función de un atributo `on…` que nadie había mirado todavía.
pub(super) fn load_attribute(world: &World, target: &Target, kind: &str) {
    if target.handlers.borrow().contains_key(kind) {
        return;
    }
    let holder = match target.kind.get() {
        Kind::Node(node) => Some(node),
        Kind::Window if WINDOW_EVENTS.contains(&kind) => world.read(|d| d.body(d.root())),
        _ => None,
    };
    let Some(node) = holder else { return };
    let source = world.read(|d| {
        d.element(node)?;
        let is_body =
            target.kind.get() != Kind::Window && d.body(d.root()) == Some(node) && WINDOW_EVENTS.contains(&kind);
        if is_body { None } else { d.get_attribute(node, &format!("on{kind}")).map(str::to_owned) }
    });
    if let Some(source) = source {
        target.set_handler(kind, Handler::Source(source), false);
    }
}

fn slot(value: &RefCell<Option<Object>>) -> Value {
    value.borrow().as_ref().map_or(Value::Null, |o| o.clone().into())
}

fn init(ctx: &mut Context, _: &Value, args: &[Value]) -> JsResult {
    require(ctx, args, 1, "constructor of 'Event'")
        .map_err(|_| ctx.type_error("Failed to construct 'Event': 1 argument required, but only 0 present."))?;
    let kind = args.arg(0).to_std_string(ctx)?;
    let time = world(ctx).now.get().as_secs_f64() * 1000.0;
    let event = Event::new(&kind, time);
    if let Some(init) = args.arg(1).as_object() {
        event.bubbles.set(init.get(ctx, "bubbles")?.to_boolean());
        event.cancelable.set(init.get(ctx, "cancelable")?.to_boolean());
        event.composed.set(init.get(ctx, "composed")?.to_boolean());
    }
    ctx.construct_instance(event).map(Value::from)
}

fn composed_path(ctx: &mut Context, this: &Value, _: &[Value]) -> JsResult {
    // El suceso puede ser de otro documento que el del camino.
    let target = ctx.receiver::<Event>(this)?.target.borrow().as_ref().map(behind);
    match target {
        Some(target) => ctx.at_home(&target, |ctx| path_of(ctx, this)),
        None => path_of(ctx, this),
    }
}

fn path_of(ctx: &mut Context, this: &Value) -> JsResult {
    let event = ctx.receiver::<Event>(this)?;
    let world = world(ctx);
    let steps = event.path.borrow().clone();
    let at = steps.get(event.position.get()).map(|s| s.kind);
    let mut list = Vec::new();
    for step in steps {
        // Desde fuera no se ve lo que hay dentro de un árbol de sombra cerrado.
        if let (Kind::Node(node), Some(Kind::Node(from))) = (step.kind, at) {
            let is_hidden = world.read(|d| {
                let mut root = d.tree_root(node);
                while let Some(NodeKind::ShadowRoot(shadow)) = d.kind(root) {
                    if !shadow.init.open && !d.contains(root, from) && d.tree_root(from) != root {
                        return true;
                    }
                    root = d.tree_root(shadow.host);
                }
                false
            });
            if is_hidden {
                continue;
            }
        }
        list.push(match (step.object, step.kind) {
            // Nunca el objeto global: la página solo conoce la ventana que hay delante.
            (_, Kind::Window) => ctx.global_this().into(),
            (Some(object), _) => object.into(),
            (None, Kind::Node(node)) => world.object(ctx, node).into(),
            _ => ctx.global_this().into(),
        });
    }
    Ok(ctx.new_array(list).into())
}

pub(super) fn define(ctx: &mut Context) {
    let builder = ctx
        .class::<Event>("Event", 1, init)
        .constant("NONE", 0)
        .constant("CAPTURING_PHASE", 1)
        .constant("AT_TARGET", 2)
        .constant("BUBBLING_PHASE", 3)
        .getter("type", |ctx, this, _| Ok(Value::from(&**ctx.receiver::<Event>(this)?.kind.borrow())))
        .getter("target", |ctx, this, _| Ok(slot(&ctx.receiver::<Event>(this)?.target)))
        .getter("srcElement", |ctx, this, _| Ok(slot(&ctx.receiver::<Event>(this)?.target)))
        .getter("currentTarget", |ctx, this, _| Ok(slot(&ctx.receiver::<Event>(this)?.current)))
        .getter("eventPhase", |ctx, this, _| Ok(Value::from(u32::from(ctx.receiver::<Event>(this)?.phase.get()))))
        .getter("bubbles", |ctx, this, _| Ok(ctx.receiver::<Event>(this)?.bubbles.get().into()))
        .getter("cancelable", |ctx, this, _| Ok(ctx.receiver::<Event>(this)?.cancelable.get().into()))
        .getter("composed", |ctx, this, _| Ok(ctx.receiver::<Event>(this)?.composed.get().into()))
        .getter("defaultPrevented", |ctx, this, _| Ok(ctx.receiver::<Event>(this)?.is_canceled.get().into()))
        .getter("isTrusted", |ctx, this, _| Ok(ctx.receiver::<Event>(this)?.is_trusted.get().into()))
        .getter("timeStamp", |ctx, this, _| Ok(ctx.receiver::<Event>(this)?.time.into()))
        .accessor(
            "returnValue",
            |ctx, this, _| Ok((!ctx.receiver::<Event>(this)?.is_canceled.get()).into()),
            |ctx, this, args| {
                if !args.arg(0).to_boolean() {
                    ctx.receiver::<Event>(this)?.cancel();
                }
                Ok(Value::Undefined)
            },
        )
        .accessor(
            "cancelBubble",
            |ctx, this, _| Ok(ctx.receiver::<Event>(this)?.is_stopped.get().into()),
            |ctx, this, args| {
                if args.arg(0).to_boolean() {
                    ctx.receiver::<Event>(this)?.is_stopped.set(true);
                }
                Ok(Value::Undefined)
            },
        )
        .method("composedPath", 0, composed_path)
        .method("preventDefault", 0, |ctx, this, _| {
            ctx.receiver::<Event>(this)?.cancel();
            Ok(Value::Undefined)
        })
        .method("stopPropagation", 0, |ctx, this, _| {
            ctx.receiver::<Event>(this)?.is_stopped.set(true);
            Ok(Value::Undefined)
        })
        .method("stopImmediatePropagation", 0, |ctx, this, _| {
            let event = ctx.receiver::<Event>(this)?;
            event.is_stopped.set(true);
            event.is_stopped_now.set(true);
            Ok(Value::Undefined)
        })
        .method("initEvent", 1, |ctx, this, args| {
            let event = ctx.receiver::<Event>(this)?;
            let kind = args.arg(0).to_std_string(ctx)?;
            if !event.is_dispatching.get() {
                *event.kind.borrow_mut() = kind.into();
                event.bubbles.set(args.arg(1).to_boolean());
                event.cancelable.set(args.arg(2).to_boolean());
                event.is_canceled.set(false);
            }
            Ok(Value::Undefined)
        });
    let constructor = builder.finish();
    let global = ctx.global();
    drop(ctx.define(&global).value("Event", constructor));
}
