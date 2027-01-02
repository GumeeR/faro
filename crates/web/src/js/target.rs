//! `EventTarget`: quien puede recibir sucesos.

use faro_base::hash::HashMap;
use std::cell::{Cell, RefCell};
use std::rc::Rc;

use faro_dom::NodeId;
use faro_js::{
    Args, Context, Forker, Group, HandlerSource, IndexedAccess, JsResult, NamedAccess, NativeData, Object, Trace,
    Tracer, Value,
};

use super::named::{FORM_FIELDS, FORM_NAMES, FormNames};
use super::proxy::behind;
use super::secret::Secret;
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
    /// Lo que casi ningún nodo tiene.
    other: RefCell<Option<Box<Extra>>>,
    /// Es un formulario: se llega a sus campos como si fueran propiedades suyas.
    is_form: bool,
    /// Ya está entre los que a lo mejor paran la rueda.
    pub is_on_wheel: Cell<bool>,
    /// El árbol suelto en el que está, si es un nodo. Lo pone el mundo antes de cada recolección a fondo.
    pub group: Cell<Option<Group>>,
    /// La ventana del documento al que se ha llevado un nodo de otro. Su clase es la de antes, así que por ella no se llega a donde está, y de un nodo
    /// depende su documento aunque el marco se haya cerrado.
    pub abode: RefCell<Option<Object>>,
}

/// Lo que solo llevan unos pocos.
#[derive(Default)]
struct Extra {
    /// Por dónde sigue un suceso que sube: de una petición de una base de datos a su transacción.
    parent: Option<Object>,
    secret: Option<Secret>,
    form: Option<FormNames>,
}

impl Target {
    pub fn new(kind: Kind) -> Target {
        Target {
            kind: Cell::new(kind),
            listeners: RefCell::default(),
            handlers: RefCell::default(),
            other: RefCell::default(),
            is_form: false,
            is_on_wheel: Cell::new(false),
            group: Cell::new(None),
            abode: RefCell::default(),
        }
    }

    /// El de un `<form>`.
    pub fn form(node: NodeId, names: FormNames) -> Target {
        let target = Target { is_form: true, ..Target::new(Kind::Node(node)) };
        target.set_form(names);
        target
    }

    pub fn is_form(&self) -> bool {
        self.is_form
    }

    pub fn set_form(&self, names: FormNames) {
        self.other.borrow_mut().get_or_insert_default().form = Some(names);
    }

    /// Hace algo con los nombres de un formulario.
    pub fn with_form<T>(&self, action: impl FnOnce(&FormNames) -> Option<T>) -> Option<T> {
        self.other.borrow().as_ref()?.form.as_ref().and_then(action)
    }

    pub fn node(&self) -> Option<NodeId> {
        if let Kind::Node(node) = self.kind.get() { Some(node) } else { None }
    }

    /// Por dónde sigue un suceso que sube.
    pub fn parent(&self) -> Option<Object> {
        self.other.borrow().as_ref()?.parent.clone()
    }

    pub fn set_parent(&self, parent: Option<Object>) {
        let old = std::mem::replace(&mut self.other.borrow_mut().get_or_insert_default().parent, parent);
        drop(old);
    }

    /// Mira lo que guarda de la parte de JavaScript.
    pub fn with_secret<T>(&self, action: impl FnOnce(&mut Secret) -> T) -> Option<T> {
        self.other.borrow_mut().as_mut()?.secret.as_mut().map(action)
    }

    pub fn set_secret(&self, secret: Secret) {
        let old = self.other.borrow_mut().get_or_insert_default().secret.replace(secret);
        drop(old);
    }

    /// Una función apuntada sigue ahí: el hueco de una propiedad `on…` puede haberse quedado vacío.
    pub fn is_set(&self, listener: &Listener) -> bool {
        listener.callback.is_some() || !matches!(self.handlers.borrow().get(&listener.kind), None | Some(Handler::None))
    }

    /// Tiene alguna función para un suceso.
    pub fn hears(&self, kind: &str) -> bool {
        self.listeners.borrow().iter().any(|listener| &*listener.kind == kind && self.is_set(listener))
    }

    /// Pone o quita la función de una propiedad `on…`. Ocupa su sitio entre las demás mientras haya alguna, aunque se cambie por otra, y lo pierde al quitarla.
    pub fn set_handler(&self, kind: &str, handler: Handler, passive: bool) {
        let kind: Rc<str> = kind.into();
        let is_none = matches!(handler, Handler::None);
        let place = self.listeners.borrow().iter().position(|own| own.callback.is_none() && own.kind == kind);
        if let Some(place) = place.filter(|_| is_none) {
            self.listeners.borrow_mut().remove(place).is_removed.set(true);
        } else if place.is_none() && !is_none {
            self.listeners.borrow_mut().push(Rc::new(Listener {
                kind: kind.clone(),
                callback: None,
                capture: false,
                once: false,
                passive,
                is_removed: Cell::new(false),
            }));
        }
        if !is_none || self.handlers.borrow().contains_key(&kind) {
            let old = self.handlers.borrow_mut().insert(kind, handler);
            drop(old);
        }
    }
}

impl Trace for Target {
    fn trace(&self, tracer: &mut Tracer<'_>) {
        // Desde un nodo se llega a todos los de su árbol.
        if let Some(group) = self.group.get() {
            tracer.reaches(group);
        }
        self.abode.borrow().iter().for_each(|object| object.trace(tracer));
        if let Some(other) = &*self.other.borrow() {
            other.parent.iter().for_each(|object| object.trace(tracer));
            other.secret.iter().for_each(|secret| secret.trace(tracer));
        }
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

    fn indexed(&self) -> Option<&'static IndexedAccess> {
        self.is_form.then_some(&FORM_FIELDS)
    }

    fn named(&self) -> Option<&'static NamedAccess> {
        self.is_form.then_some(&FORM_NAMES)
    }

    /// Lo que tenga un objeto de un mundo que aún no ha estrenado nadie.
    fn fork(&self, forker: &mut Forker) -> Option<Rc<dyn NativeData>> {
        if self.is_form || self.is_on_wheel.get() || self.group.get().is_some() {
            return None;
        }
        let listeners = self.listeners.borrow();
        let listeners = listeners.iter().filter(|listener| !listener.is_removed.get()).map(|listener| {
            Rc::new(Listener {
                kind: listener.kind.clone(),
                callback: listener.callback.as_ref().map(|callback| forker.object(callback)),
                is_removed: Cell::new(false),
                ..**listener
            })
        });
        let listeners = RefCell::new(listeners.collect());
        let handlers = self.handlers.borrow();
        let handlers = handlers.iter().map(|(kind, handler)| {
            let handler = match handler {
                Handler::Function(function) => Handler::Function(forker.object(function)),
                other => other.clone(),
            };
            (kind.clone(), handler)
        });
        let handlers = RefCell::new(handlers.collect());
        let abode = RefCell::new(self.abode.borrow().as_ref().map(|object| forker.object(object)));
        let other = self.other.borrow().as_ref().map(|other| {
            let parent = other.parent.as_ref().map(|object| forker.object(object));
            Box::new(Extra { parent, secret: other.secret.as_ref().map(|secret| secret.fork(forker)), form: None })
        });
        let other = RefCell::new(other);
        Some(Rc::new(Target { listeners, handlers, other, abode, ..Target::new(self.kind.get()) }))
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
    if !options.capture {
        // La de un atributo estaba antes que esta, aunque nadie la haya mirado todavía.
        event::load_attribute(&world(ctx), &target, &kind);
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
    note_heard(ctx, &object, &target, &kind);
    Ok(Value::Undefined)
}

/// Lo que devuelve `matchMedia` avisa aunque la página no lo guarde, mientras alguien lo oiga. Lo lleva la parte de JavaScript.
pub(super) fn note_heard(ctx: &mut Context, object: &Object, target: &Target, kind: &str) {
    if kind != "change" || target.kind.get() != Kind::Other {
        return;
    }
    let args = [object.clone().into(), target.hears(kind).into()];
    // Solo apunta, y no llama a nada de la página.
    let _ = ctx.at_home(object, |ctx| world(ctx).hook(ctx, "heard", &args));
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
        if let Some(object) = this.as_object() {
            note_heard(ctx, object, &target, &kind);
        }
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
