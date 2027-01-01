//! `EventTarget`: quien puede recibir sucesos.

use faro_base::hash::HashMap;
use std::cell::{Cell, RefCell};
use std::rc::Rc;

use faro_dom::NodeId;
use faro_js::{Args, Context, HandlerSource, JsResult, NativeData, Object, Trace, Tracer, Value};

use super::proxy::behind;
use super::world::{World, report, world};
use super::{event, require, wheel};

/// Qué es un objeto que recibe sucesos.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(super) enum Kind {
    Node(NodeId),
    Window,
    /// Cualquier otra cosa: `new EventTarget()` y las clases de la parte de JavaScript.
    Other,
}

/// Una función apuntada a un suceso.
pub(super) struct Listener {
    pub kind: Rc<str>,
    /// `None` si es el hueco de una propiedad como `onclick`: la función está en [`Target::handlers`].
    pub callback: Option<Object>,
    pub capture: bool,
    pub once: bool,
    pub passive: bool,
    /// Se ha quitado mientras se recorría la lista.
    pub is_removed: Cell<bool>,
}

/// Una función puesta con una propiedad o con un atributo `on…`.
#[derive(Clone)]
pub(super) enum Handler {
    Function(Object),
    /// El texto de un atributo, que se compila la primera vez que hace falta.
    Source(String),
    /// Un atributo que se ha quitado, o que estaba mal escrito.
    None,
}

/// Lo que lleva dentro todo lo que recibe sucesos.
pub(super) struct Target {
    /// Un nodo que se lleva a otro documento cambia de número.
    pub kind: Cell<Kind>,
    pub listeners: RefCell<Vec<Rc<Listener>>>,
    pub handlers: RefCell<HashMap<Rc<str>, Handler>>,
    /// Por dónde sigue un suceso que sube, en lo que no es un nodo: de una petición de una base de datos a su transacción.
    pub parent: RefCell<Option<Object>>,
    /// Ya está entre los que a lo mejor paran la rueda.
    pub is_on_wheel: Cell<bool>,
}

impl Target {
    pub fn new(kind: Kind) -> Target {
        Target {
            kind: Cell::new(kind),
            listeners: RefCell::default(),
            handlers: RefCell::default(),
            parent: RefCell::default(),
            is_on_wheel: Cell::new(false),
        }
    }

    pub fn node(&self) -> Option<NodeId> {
        if let Kind::Node(node) = self.kind.get() { Some(node) } else { None }
    }

    /// Una función apuntada sigue ahí: el hueco de una propiedad `on…` puede haberse quedado vacío.
    pub fn is_set(&self, listener: &Listener) -> bool {
        listener.callback.is_some() || !matches!(self.handlers.borrow().get(&listener.kind), None | Some(Handler::None))
    }

    /// Tiene alguna función para un suceso.
    pub fn hears(&self, kind: &str) -> bool {
        self.listeners.borrow().iter().any(|listener| &*listener.kind == kind && self.is_set(listener))
    }

    /// Pone o quita la función de una propiedad `on…`. La primera vez ocupa su sitio entre las demás, y ya no lo cambia; tampoco si es `passive`.
    pub fn set_handler(&self, kind: &str, handler: Handler, passive: bool) {
        let kind: Rc<str> = kind.into();
        let is_known = self.handlers.borrow().contains_key(&kind);
        if !is_known && !matches!(handler, Handler::None) {
            self.listeners.borrow_mut().push(Rc::new(Listener {
                kind: kind.clone(),
                callback: None,
                capture: false,
                once: false,
                passive,
                is_removed: Cell::new(false),
            }));
        }
        if is_known || !matches!(handler, Handler::None) {
            let old = self.handlers.borrow_mut().insert(kind, handler);
            drop(old);
        }
    }
}

impl Trace for Target {
    fn trace(&self, tracer: &mut Tracer<'_>) {
        self.parent.borrow().iter().for_each(|parent| parent.trace(tracer));
        for listener in self.listeners.borrow().iter() {
            listener.callback.iter().for_each(|f| f.trace(tracer));
        }
        for handler in self.handlers.borrow().values() {
            if let Handler::Function(function) = handler {
                function.trace(tracer);
            }
        }
    }
}

impl NativeData for Target {
    fn class_name(&self) -> &'static str {
        match self.kind.get() {
            Kind::Node(_) => "Node",
            Kind::Window => "Window",
            Kind::Other => "EventTarget",
        }
    }
}

/// La función de una propiedad `on…`, compilada si venía de un atributo.
pub(super) fn handler(ctx: &mut Context, object: &Object, kind: &str) -> Option<Object> {
    let target = object.data::<Target>()?;
    let handler = target.handlers.borrow().get(kind).cloned();
    let source = match handler {
        Some(Handler::Function(function)) => return Some(function),
        Some(Handler::Source(source)) => source,
        _ => return None,
    };
    let world = world(ctx);
    if !world.place.is_scripting {
        return None;
    }
    let file = world.core.borrow().url.href();
    // Un atributo ve las propiedades del elemento, de su formulario y del documento como si fueran variables.
    let mut scopes = Vec::new();
    if let Some(node) = target.node() {
        let (root, form) = world.read(|d| (d.owner_document(node), d.form_owner(node)));
        for node in root.into_iter().chain(form.filter(|f| *f != node)) {
            scopes.push(world.object(ctx, node));
        }
        scopes.push(object.clone());
    }
    let params = if target.kind.get() == Kind::Window && kind == "error" {
        "event, source, lineno, colno, error"
    } else {
        "event"
    };
    let name = format!("on{kind}");
    let source = HandlerSource { name: &name, params, body: &source, file: &file, line: 1 };
    let compiled = match ctx.compile_handler(&source, &scopes) {
        Ok(function) => Handler::Function(function),
        Err(error) => {
            report(ctx, &world, &error);
            Handler::None
        }
    };
    target.handlers.borrow_mut().insert(kind.into(), compiled.clone());
    if let Handler::Function(function) = compiled { Some(function) } else { None }
}

/// Las opciones de `addEventListener`: un booleano o un objeto.
struct ListenerOptions {
    capture: bool,
    once: bool,
    passive: Option<bool>,
    signal: Value,
}

fn options(ctx: &mut Context, value: &Value) -> JsResult<ListenerOptions> {
    let mut out = ListenerOptions { capture: false, once: false, passive: None, signal: Value::Undefined };
    let Some(object) = value.as_object() else {
        out.capture = value.to_boolean();
        return Ok(out);
    };
    out.capture = object.get(ctx, "capture")?.to_boolean();
    out.once = object.get(ctx, "once")?.to_boolean();
    let passive = object.get(ctx, "passive")?;
    out.passive = (!passive.is_undefined()).then(|| passive.to_boolean());
    out.signal = object.get(ctx, "signal")?;
    Ok(out)
}

fn target(ctx: &mut Context, this: &Value) -> JsResult<Rc<Target>> {
    // `addEventListener(…)` a secas es el de la ventana.
    if this.is_nullish() {
        let global = ctx.global().into();
        return ctx.receiver::<Target>(&global);
    }
    if let Some(object) = this.as_object() {
        return ctx.receiver::<Target>(&behind(object).into());
    }
    ctx.receiver::<Target>(this)
}

fn add(ctx: &mut Context, this: &Value, args: &[Value]) -> JsResult {
    require(ctx, args, 2, "'addEventListener' on 'EventTarget'")?;
    let target = target(ctx, this)?;
    let kind: Rc<str> = args.arg(0).to_std_string(ctx)?.into();
    let options = options(ctx, args.arg(2))?;
    let Some(callback) = args.arg(1).as_object().cloned() else {
        if args.arg(1).is_nullish() {
            return Ok(Value::Undefined);
        }
        let message = "Failed to execute 'addEventListener' on 'EventTarget': parameter 2 is not of type 'Object'.";
        return Err(ctx.type_error(message));
    };
    if let Some(signal) = options.signal.as_object() {
        if signal.get(ctx, "aborted")?.to_boolean() {
            return Ok(Value::Undefined);
        }
        let owner = if this.is_nullish() { ctx.global_this().into() } else { this.clone() };
        let args = [signal.clone().into(), owner, args.arg(0).clone(), args.arg(1).clone(), options.capture.into()];
        world(ctx).hook(ctx, "removeOnAbort", &args)?;
    }
    let is_same = |l: &Rc<Listener>| {
        l.kind == kind && l.capture == options.capture && l.callback.as_ref().is_some_and(|c| c.ptr_eq(&callback))
    };
    if target.listeners.borrow().iter().any(is_same) {
        return Ok(Value::Undefined);
    }
    let passive = options.passive;
    let listener = Listener {
        kind: kind.clone(),
        callback: Some(callback),
        capture: options.capture,
        once: options.once,
        passive: passive.unwrap_or_else(|| is_passive_by_default(&world(ctx), target.kind.get(), &kind)),
        is_removed: Cell::new(false),
    };
    target.listeners.borrow_mut().push(Rc::new(listener));
    let object = this.as_object().cloned().unwrap_or_else(|| ctx.global());
    wheel::note(ctx, &object, &kind);
    Ok(Value::Undefined)
}

/// Los gestos que mueven la página no la frenan salvo que se pida, si se escuchan en un sitio por el que pasan todos (DOM §2.7).
pub(super) fn is_passive_by_default(world: &World, target: Kind, kind: &str) -> bool {
    matches!(kind, "touchstart" | "touchmove" | "wheel" | "mousewheel")
        && match target {
            Kind::Window => true,
            Kind::Node(n) => {
                world.read(|d| n == d.root() || Some(n) == d.document_element(d.root()) || Some(n) == d.body(d.root()))
            }
            Kind::Other => false,
        }
}

fn remove(ctx: &mut Context, this: &Value, args: &[Value]) -> JsResult {
    require(ctx, args, 2, "'removeEventListener' on 'EventTarget'")?;
    let target = target(ctx, this)?;
    let kind = args.arg(0).to_std_string(ctx)?;
    let capture = options(ctx, args.arg(2))?.capture;
    let Some(callback) = args.arg(1).as_object() else { return Ok(Value::Undefined) };
    let is_same = |l: &Rc<Listener>| {
        *l.kind == *kind && l.capture == capture && l.callback.as_ref().is_some_and(|c| c.ptr_eq(callback))
    };
    let position = target.listeners.borrow().iter().position(is_same);
    if let Some(position) = position {
        let removed = target.listeners.borrow_mut().remove(position);
        removed.is_removed.set(true);
    }
    Ok(Value::Undefined)
}

pub(super) fn define(ctx: &mut Context) {
    let builder = ctx
        .class::<Target>("EventTarget", 0, |ctx, _, _| {
            ctx.construct_instance(Target::new(Kind::Other)).map(Value::from)
        })
        .method("addEventListener", 2, add)
        .method("removeEventListener", 2, remove)
        .method("dispatchEvent", 1, |ctx, this, args| {
            let this = if this.is_nullish() { ctx.global_this().into() } else { this.clone() };
            target(ctx, &this)?;
            event::dispatch_from_script(ctx, &this, args.arg(0))
        });
    let prototype = builder.prototype().clone();
    let constructor = builder.finish();
    world(ctx).register("EventTarget", prototype);
    let global = ctx.global();
    drop(ctx.define(&global).value("EventTarget", constructor));
}
