//! La ventana de un marco vista desde fuera (HTML §7.2.3, `WindowProxy`).
//!
//! Es siempre el mismo objeto aunque el marco cambie de documento, y también lo que valen `window` y `this` dentro de él. Si su documento es del mismo
//! origen, todo lo que se le pide lo contesta el objeto global de verdad. Si no, el de verdad está en otro montón: aquí solo hay una fachada con lo
//! poco que la norma deja ver, y todo lo demás es un `SecurityError`.

use std::cell::RefCell;
use std::rc::{Rc, Weak};

use faro_js::{
    Attrs, Context, InternalMethods, JsResult, NativeData, Object, Property, PropertyKey, Realm, ToKey, Trace, Tracer,
    Value, WellKnownSymbol,
};

use super::exception;
use super::world::world;
use crate::frames::{Agent, Frame, Tree};

struct WindowProxy {
    frame: u32,
    tree: Weak<Tree>,
    /// El objeto global de su documento, si está en este montón.
    target: RefCell<Option<Object>>,
}

impl Trace for WindowProxy {
    fn trace(&self, tracer: &mut Tracer<'_>) {
        self.target.borrow().iter().for_each(|target| target.trace(tracer));
    }
}

impl NativeData for WindowProxy {
    fn class_name(&self) -> &'static str {
        "Window"
    }

    fn methods(&self) -> Option<&'static InternalMethods> {
        Some(&METHODS)
    }
}

static METHODS: InternalMethods = InternalMethods {
    get_prototype_of: |ctx, window| match target(window) {
        Some(target) => target.prototype(ctx),
        None => Ok(None),
    },
    set_prototype_of: |ctx, window, proto| match target(window) {
        Some(target) => target.set_prototype(ctx, proto),
        None if proto.is_none() => Ok(true),
        None => Err(refuse(ctx, Attempt::Other)),
    },
    is_extensible: |_, _| Ok(true),
    prevent_extensions: |ctx, window| match target(window) {
        Some(_) => Ok(false),
        None => Err(refuse(ctx, Attempt::Other)),
    },
    get_own_property: |ctx, window, key| match target(window) {
        Some(target) => target.own_property(ctx, key),
        None => {
            let value = remote_get(ctx, window, key)?;
            // No se puede prometer que no cambie: el marco puede irse a otro sitio.
            Ok(Some(Property::data(value, Attrs::CONFIGURABLE)))
        }
    },
    define_own_property: |ctx, window, key, description| match target(window) {
        Some(target) => target.define_property(ctx, key, description),
        None => Err(refuse(ctx, Attempt::Other)),
    },
    has_property: |ctx, window, key| match target(window) {
        Some(target) => target.has_property(ctx, key),
        None if remote_get(ctx, window, key).is_ok() => Ok(true),
        None => Err(refuse(ctx, Attempt::Other)),
    },
    get: |ctx, window, key, _| match target(window) {
        Some(target) => target.get(ctx, key),
        None => remote_get(ctx, window, key),
    },
    set: |ctx, window, key, value, _| match target(window) {
        Some(target) => target.set(ctx, key, value).map(|()| true),
        None => {
            // De otro origen solo se puede cambiar a dónde va.
            if !key.as_string().is_some_and(|name| name.to_std_string() == "location") {
                return Err(refuse(ctx, Attempt::Set(key)));
            }
            let Some(facade) = facade(ctx, window)? else { return Ok(false) };
            facade.set(ctx, key, value).map(|()| true)
        }
    },
    delete: |ctx, window, key| match target(window) {
        Some(target) => target.delete_property(ctx, key),
        None => Err(refuse(ctx, Attempt::Other)),
    },
    own_keys: |ctx, window| match target(window) {
        Some(target) => target.own_keys(ctx),
        None => match facade(ctx, window)? {
            Some(facade) => facade.own_keys(ctx),
            None => Ok(Vec::new()),
        },
    },
    ..InternalMethods::ORDINARY
};

fn target(window: &Object) -> Option<Object> {
    window.data::<WindowProxy>()?.target.borrow().clone()
}

/// El objeto con lo que se puede ver de una ventana de otro origen. Lo hace la parte de JavaScript, y es de quien mira.
fn facade(ctx: &mut Context, window: &Object) -> JsResult<Option<Object>> {
    let Some(proxy) = window.data::<WindowProxy>() else { return Ok(None) };
    let facade = world(ctx).hook(ctx, "remoteWindow", &[proxy.frame.into()])?;
    Ok(facade.as_object().cloned())
}

fn remote_get(ctx: &mut Context, window: &Object, key: &PropertyKey) -> JsResult {
    let Some(name) = key.as_string() else {
        // Lo que miran la consola, las promesas y `concat`, para que no fallen solo por tener una ventana entre manos.
        let known = [WellKnownSymbol::ToStringTag, WellKnownSymbol::HasInstance, WellKnownSymbol::IsConcatSpreadable];
        let is_known = known.into_iter().any(|symbol| symbol.to_key(ctx) == *key);
        return if is_known { Ok(Value::Undefined) } else { Err(refuse(ctx, Attempt::Get(key))) };
    };
    if let Some(facade) = facade(ctx, window)?
        && facade.has_own_property(ctx, key)?
    {
        return facade.get(ctx, key);
    }
    let name = name.to_std_string();
    let child = window.data::<WindowProxy>().and_then(|proxy| {
        let tree = proxy.tree.upgrade()?;
        child_of(&*tree.frame(proxy.frame)?, &name)
    });
    match child {
        Some(child) => Ok(window_of(ctx, &child)),
        None if name == "then" => Ok(Value::Undefined),
        None => Err(refuse(ctx, Attempt::Get(key))),
    }
}

/// El marco de dentro con ese número o con ese nombre.
pub(super) fn child_of(frame: &Frame, name: &str) -> Option<Rc<Frame>> {
    let children = frame.children.borrow();
    if !name.is_empty() && name.len() < 6 && name.bytes().all(|b| b.is_ascii_digit()) {
        return children.get(name.parse::<usize>().ok()?).cloned();
    }
    children.iter().find(|child| !name.is_empty() && *child.name.borrow() == name).cloned()
}

/// Lo que se intentaba hacer con una ventana ajena, para contarlo como Chromium.
enum Attempt<'a> {
    Get(&'a PropertyKey),
    Set(&'a PropertyKey),
    Other,
}

fn refuse(ctx: &mut Context, attempt: Attempt<'_>) -> Value {
    let origin = world(ctx).place.origin.to_string();
    let name = |key: &PropertyKey| key.as_string().map(|name| name.to_std_string());
    let is_index = |name: &str| !name.is_empty() && name.bytes().all(|b| b.is_ascii_digit());
    let what = match attempt {
        Attempt::Get(key) => match name(key) {
            Some(name) if is_index(&name) => format!("Failed to read an indexed property [{name}] from 'Window': "),
            Some(name) => format!("Failed to read a named property '{name}' from 'Window': "),
            None => "Failed to read a named property from 'Window': ".to_owned(),
        },
        Attempt::Set(key) => match name(key) {
            Some(name) if is_index(&name) => format!("Failed to set an indexed property [{name}] on 'Window': "),
            Some(name) => format!("Failed to set a named property '{name}' on 'Window': "),
            None => "Failed to set a named property on 'Window': ".to_owned(),
        },
        Attempt::Other => String::new(),
    };
    let message = format!("{what}Blocked a frame with origin \"{origin}\" from accessing a cross-origin frame.");
    exception(ctx, "SecurityError", &message)
}

/// La ventana de un marco, para el mundo actual.
pub(super) fn window_of(ctx: &mut Context, frame: &Rc<Frame>) -> Value {
    let world = world(ctx);
    super::frames::ensure_document(ctx, &world, frame);
    let Some(agent) = world.place.agent.upgrade() else { return Value::Null };
    // La de la pestaña no cambia de documento, así que no necesita intermediario.
    if frame.parent.is_none()
        && let Some(living) = &*frame.living.borrow()
        && Rc::ptr_eq(&living.agent, &agent)
    {
        return living.realm.global().clone().into();
    }
    proxy(ctx, &agent, &world.place.tree, frame.id).into()
}

fn proxy(ctx: &mut Context, agent: &Agent, tree: &Rc<Tree>, frame: u32) -> Object {
    if let Some(window) = agent.windows.borrow().get(&frame) {
        return window.clone();
    }
    let window = ctx.new_instance(WindowProxy { frame, tree: Rc::downgrade(tree), target: RefCell::default() });
    // Si ya se ha quitado, no se guarda: nadie más va a preguntar por ella.
    if tree.frame(frame).is_some() {
        agent.windows.borrow_mut().insert(frame, window.clone());
    }
    window
}

/// Un marco tiene documento nuevo en el mundo actual: su ventana pasa a ser la de este, aquí y en los demás montones.
pub(crate) fn attach_window(ctx: &mut Context, tree: &Rc<Tree>, agent: &Rc<Agent>, frame: &Rc<Frame>) {
    if frame.parent.is_none() {
        return;
    }
    tree.forget_windows(frame.id, agent);
    let window = proxy(ctx, agent, tree, frame.id);
    let (global, realm): (Object, Realm) = (ctx.global(), ctx.realm());
    if let Some(proxy) = window.data::<WindowProxy>() {
        let old = proxy.target.borrow_mut().replace(global);
        drop(old);
    }
    window.set_home(&realm);
    ctx.set_global_this(window);
}

/// Deja una ventana sin objeto global: su documento es ahora de otro origen.
pub(crate) fn detach_window(window: &Object) {
    if let Some(proxy) = window.data::<WindowProxy>() {
        let old = proxy.target.borrow_mut().take();
        drop(old);
    }
}

/// Es una ventana con el documento de otro origen.
pub(super) fn is_remote(object: &Object) -> bool {
    object.is::<WindowProxy>() && target(object).is_none()
}

/// El objeto global que hay detrás de una ventana. Los demás objetos se quedan como están.
pub(super) fn behind(object: &Object) -> Object {
    target(object).unwrap_or_else(|| object.clone())
}
