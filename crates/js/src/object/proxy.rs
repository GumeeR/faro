//! `Proxy`: un objeto cuyos métodos internos los escribe JavaScript.
//!
//! La norma no se fía de lo que devuelven las trampas y comprueba que no contradigan al destino: una propiedad que en él
//! no se puede cambiar tampoco puede parecer otra cosa a través del `Proxy`.

use std::cell::RefCell;
use std::rc::Rc;

use super::{Flags, InternalMethods, NativeData, NewObject, Object, Property, PropertyDescriptor};
use crate::describe::peek_value;
use crate::key::PropertyKey;
use crate::{Context, Forker, JsResult, Trace, Tracer, Value};

/// Destino y manejador, o nada si se ha revocado.
pub(crate) struct ProxyData(RefCell<Option<(Object, Object)>>);

impl Trace for ProxyData {
    fn trace(&self, tracer: &mut Tracer<'_>) {
        self.0.trace(tracer);
    }
}

impl NativeData for ProxyData {
    fn class_name(&self) -> &'static str {
        "Proxy"
    }

    fn fork(&self, forker: &mut Forker) -> Option<Rc<dyn NativeData>> {
        let parts = self.0.borrow();
        let parts = parts.as_ref().map(|(target, handler)| (forker.object(target), forker.object(handler)));
        Some(Rc::new(ProxyData(RefCell::new(parts))))
    }
}

impl ProxyData {
    /// Destino y manejador.
    pub(crate) fn parts(&self, ctx: &mut Context, operation: &str) -> JsResult<(Object, Object)> {
        // Un `Proxy` de un `Proxy` de un `Proxy`… se recorre con la pila de Rust.
        ctx.check_native_stack()?;
        let parts = self.0.borrow().clone();
        parts.ok_or_else(|| ctx.type_error(format!("Cannot perform '{operation}' on a proxy that has been revoked")))
    }

    /// Destino y manejador, si no se ha revocado.
    pub(crate) fn peek(&self) -> Option<(Object, Object)> {
        self.0.borrow().clone()
    }

    pub(crate) fn revoke(&self) {
        let parts = self.0.take();
        drop(parts);
    }
}

static PROXY: InternalMethods = InternalMethods {
    get_prototype_of,
    set_prototype_of,
    is_extensible,
    prevent_extensions,
    get_own_property,
    define_own_property,
    has_property,
    get,
    set,
    delete,
    own_keys,
    call,
    construct,
};

/// `ProxyCreate`
pub(crate) fn new_proxy(ctx: &mut Context, target: &Value, handler: &Value) -> JsResult<Object> {
    let (Value::Object(target), Value::Object(handler)) = (target, handler) else {
        return Err(ctx.type_error("Cannot create proxy with a non-object as target or handler"));
    };
    let data = ProxyData(RefCell::new(Some((target.clone(), handler.clone()))));
    let mut new = NewObject::with_proto(ctx.heap(), None).data(data);
    new.methods = &PROXY;
    new.flags = Flags::OPAQUE.with(Flags::EXOTIC_NAMES).with(Flags::EXOTIC_INDICES);
    for flag in [Flags::CALLABLE, Flags::CONSTRUCTOR] {
        if target.has_flag(flag) {
            new.flags = new.flags.with(flag);
        }
    }
    Ok(new.alloc(ctx.heap()))
}

/// Una operación en curso: el destino, el manejador y la trampa, si la hay.
struct Operation {
    name: &'static str,
    target: Object,
    handler: Value,
    trap: Option<Object>,
}

impl Operation {
    fn start(ctx: &mut Context, proxy: &Object, name: &'static str) -> JsResult<Operation> {
        let Some(data) = proxy.data::<ProxyData>() else {
            return Err(ctx.type_error(format!("Cannot perform '{name}' on a proxy that has been revoked")));
        };
        let (target, handler) = data.parts(ctx, name)?;
        let trap = match handler.get(ctx, name)? {
            Value::Undefined | Value::Null => None,
            Value::Object(trap) if trap.is_callable() => Some(trap),
            other => {
                let (what, of) = (ctx.describe(&other), ctx.describe(&Value::Object(handler)));
                let message = format!("'{what}' returned for property '{name}' of object '{of}' is not a function");
                return Err(ctx.type_error(message));
            }
        };
        Ok(Operation { name, target, handler: Value::Object(handler), trap })
    }

    fn call(&self, ctx: &mut Context, trap: &Object, args: &[Value]) -> JsResult {
        let mut all = vec![Value::Object(self.target.clone())];
        all.extend_from_slice(args);
        trap.call(ctx, &self.handler, &all)
    }

    fn fail<T>(&self, ctx: &mut Context, message: impl std::fmt::Display) -> JsResult<T> {
        Err(ctx.type_error(format!("'{}' on proxy: {message}", self.name)))
    }
}

/// El error de una operación que no se ha hecho porque la trampa ha dicho que no. `None` si no es cosa de un `Proxy`.
pub(crate) fn refusal(ctx: &mut Context, object: &Object, trap: &str, key: Option<&PropertyKey>) -> Option<Value> {
    let mut object = object.clone();
    loop {
        let (target, handler) = object.data::<ProxyData>()?.peek()?;
        // De un manejador que también es un `Proxy` no se puede saber si tiene la trampa sin ejecutar nada: casi siempre la tiene.
        let has_trap = handler.is::<ProxyData>()
            || !matches!(
                peek_value(&handler, &ctx.heap().key_from_str(trap)),
                None | Some(Value::Undefined | Value::Null)
            );
        if has_trap {
            let of = key.map(|key| format!(" for property '{key}'")).unwrap_or_default();
            return Some(ctx.type_error(format!("'{trap}' on proxy: trap returned falsish{of}")));
        }
        object = target;
    }
}

fn get_prototype_of(ctx: &mut Context, proxy: &Object) -> JsResult<Option<Object>> {
    let op = Operation::start(ctx, proxy, "getPrototypeOf")?;
    let Some(trap) = &op.trap else { return op.target.prototype(ctx) };
    let proto = match op.call(ctx, trap, &[])? {
        Value::Object(proto) => Some(proto),
        Value::Null => None,
        _ => return op.fail(ctx, "trap returned neither object nor null"),
    };
    if !op.target.is_extensible(ctx)? && op.target.prototype(ctx)? != proto {
        return op.fail(ctx, "proxy target is non-extensible but the trap did not return its actual prototype");
    }
    Ok(proto)
}

fn set_prototype_of(ctx: &mut Context, proxy: &Object, proto: Option<Object>) -> JsResult<bool> {
    let op = Operation::start(ctx, proxy, "setPrototypeOf")?;
    let Some(trap) = &op.trap else { return op.target.set_prototype(ctx, proto) };
    let value = proto.clone().map_or(Value::Null, Value::Object);
    if !op.call(ctx, trap, &[value])?.to_boolean() {
        return Ok(false);
    }
    if !op.target.is_extensible(ctx)? && op.target.prototype(ctx)? != proto {
        return op.fail(ctx, "trap returned truish for setting a new prototype on the non-extensible proxy target");
    }
    Ok(true)
}

fn is_extensible(ctx: &mut Context, proxy: &Object) -> JsResult<bool> {
    let op = Operation::start(ctx, proxy, "isExtensible")?;
    let Some(trap) = &op.trap else { return op.target.is_extensible(ctx) };
    let answer = op.call(ctx, trap, &[])?.to_boolean();
    let actual = op.target.is_extensible(ctx)?;
    if answer != actual {
        let message = format!("trap result does not reflect extensibility of proxy target (which is '{actual}')");
        return op.fail(ctx, message);
    }
    Ok(answer)
}

fn prevent_extensions(ctx: &mut Context, proxy: &Object) -> JsResult<bool> {
    let op = Operation::start(ctx, proxy, "preventExtensions")?;
    let Some(trap) = &op.trap else { return op.target.prevent_extensions(ctx) };
    let answer = op.call(ctx, trap, &[])?.to_boolean();
    if answer && op.target.is_extensible(ctx)? {
        return op.fail(ctx, "trap returned truish but the proxy target is extensible");
    }
    Ok(answer)
}

fn get_own_property(ctx: &mut Context, proxy: &Object, key: &PropertyKey) -> JsResult<Option<Property>> {
    let op = Operation::start(ctx, proxy, "getOwnPropertyDescriptor")?;
    let Some(trap) = &op.trap else { return op.target.own_property(ctx, key) };
    let answer = op.call(ctx, trap, &[key.to_value()])?;
    let current = op.target.own_property(ctx, key)?;
    if matches!(answer, Value::Undefined) {
        let Some(current) = current else { return Ok(None) };
        if !current.attrs().is_configurable() {
            let message =
                format!("trap returned undefined for property '{key}' which is non-configurable in the proxy target");
            return op.fail(ctx, message);
        }
        if !op.target.is_extensible(ctx)? {
            let message =
                format!("trap returned undefined for property '{key}' which exists in the non-extensible proxy target");
            return op.fail(ctx, message);
        }
        return Ok(None);
    }
    if !matches!(answer, Value::Object(_)) {
        return op.fail(ctx, format!("trap returned neither object nor undefined for property '{key}'"));
    }
    let extensible = op.target.is_extensible(ctx)?;
    let desc = PropertyDescriptor::from_object(ctx, &answer)?;
    // Lo que falte en el descriptor toma su valor por defecto.
    let Some(property) = desc.apply(None, true) else { return Ok(None) };
    if PropertyDescriptor::from(property.clone()).apply(current.clone(), extensible).is_none() {
        let message = format!(
            "trap returned descriptor for property '{key}' that is incompatible with the existing property in the \
             proxy target"
        );
        return op.fail(ctx, message);
    }
    if !property.attrs().is_configurable() {
        let current = current.map(|p| p.attrs()).filter(|a| !a.is_configurable());
        let Some(current) = current else {
            let message = format!(
                "trap reported non-configurability for property '{key}' which is either non-existent or configurable \
                 in the proxy target"
            );
            return op.fail(ctx, message);
        };
        if desc.writable == Some(false) && current.is_writable() {
            let message = format!(
                "trap reported non-configurable and non-writable for property '{key}' which is non-configurable, \
                 writable in the proxy target"
            );
            return op.fail(ctx, message);
        }
    }
    Ok(Some(property))
}

fn define_own_property(
    ctx: &mut Context,
    proxy: &Object,
    key: &PropertyKey,
    desc: PropertyDescriptor,
) -> JsResult<bool> {
    let op = Operation::start(ctx, proxy, "defineProperty")?;
    let Some(trap) = &op.trap else { return op.target.define_property(ctx, key, desc) };
    let argument = Value::Object(desc.to_object(ctx));
    if !op.call(ctx, trap, &[key.to_value(), argument])?.to_boolean() {
        return Ok(false);
    }
    let current = op.target.own_property(ctx, key)?;
    let extensible = op.target.is_extensible(ctx)?;
    let closes = desc.configurable == Some(false);
    let Some(current) = current else {
        if !extensible {
            let message =
                format!("trap returned truish for adding property '{key}'  to the non-extensible proxy target");
            return op.fail(ctx, message);
        }
        return if closes { op.fail(ctx, never_closed(key)) } else { Ok(true) };
    };
    let old = current.attrs();
    if desc.apply(Some(current.clone()), extensible).is_none() {
        let message = format!(
            "trap returned truish for adding property '{key}'  that is incompatible with the existing property in the \
             proxy target"
        );
        return op.fail(ctx, message);
    }
    if closes && old.is_configurable() {
        return op.fail(ctx, never_closed(key));
    }
    if matches!(current, Property::Data { .. })
        && !old.is_configurable()
        && old.is_writable()
        && desc.writable == Some(false)
    {
        let message = format!(
            "trap returned truish for defining non-configurable property '{key}' which cannot be non-writable, unless \
             there exists a corresponding non-configurable, non-writable own property of the target object."
        );
        return op.fail(ctx, message);
    }
    Ok(true)
}

fn never_closed(key: &PropertyKey) -> String {
    format!(
        "trap returned truish for defining non-configurable property '{key}' which is either non-existent or \
         configurable in the proxy target"
    )
}

fn has_property(ctx: &mut Context, proxy: &Object, key: &PropertyKey) -> JsResult<bool> {
    let op = Operation::start(ctx, proxy, "has")?;
    let Some(trap) = &op.trap else { return op.target.has_property(ctx, key) };
    let answer = op.call(ctx, trap, &[key.to_value()])?.to_boolean();
    if !answer && let Some(current) = op.target.own_property(ctx, key)? {
        if !current.attrs().is_configurable() {
            let message = format!(
                "trap returned falsish for property '{key}' which exists in the proxy target as non-configurable"
            );
            return op.fail(ctx, message);
        }
        if !op.target.is_extensible(ctx)? {
            let message = format!("trap returned falsish for property '{key}' but the proxy target is not extensible");
            return op.fail(ctx, message);
        }
    }
    Ok(answer)
}

fn get(ctx: &mut Context, proxy: &Object, key: &PropertyKey, receiver: &Value) -> JsResult {
    let op = Operation::start(ctx, proxy, "get")?;
    let Some(trap) = &op.trap else { return op.target.get_for(ctx, key, receiver) };
    let answer = op.call(ctx, trap, &[key.to_value(), receiver.clone()])?;
    match op.target.own_property(ctx, key)? {
        Some(Property::Data { value, attrs })
            if !attrs.is_configurable() && !attrs.is_writable() && !answer.same_value(&value) =>
        {
            let (expected, got) = (ctx.describe(&value), ctx.describe(&answer));
            let message = format!(
                "property '{key}' is a read-only and non-configurable data property on the proxy target but the proxy \
                 did not return its actual value (expected '{expected}' but got '{got}')"
            );
            op.fail(ctx, message)
        }
        Some(Property::Accessor { get: None, attrs, .. })
            if !attrs.is_configurable() && !matches!(answer, Value::Undefined) =>
        {
            let got = ctx.describe(&answer);
            let message = format!(
                "property '{key}' is a non-configurable accessor property on the proxy target and does not have a \
                 getter function, but the trap did not return 'undefined' (got '{got}')"
            );
            op.fail(ctx, message)
        }
        _ => Ok(answer),
    }
}

fn set(ctx: &mut Context, proxy: &Object, key: &PropertyKey, value: Value, receiver: &Value) -> JsResult<bool> {
    let op = Operation::start(ctx, proxy, "set")?;
    let Some(trap) = &op.trap else { return (op.target.methods().set)(ctx, &op.target, key, value, receiver) };
    if !op.call(ctx, trap, &[key.to_value(), value.clone(), receiver.clone()])?.to_boolean() {
        return Ok(false);
    }
    match op.target.own_property(ctx, key)? {
        Some(Property::Data { value: current, attrs })
            if !attrs.is_configurable() && !attrs.is_writable() && !value.same_value(&current) =>
        {
            let message = format!(
                "trap returned truish for property '{key}' which exists in the proxy target as a non-configurable and \
                 non-writable data property with a different value"
            );
            op.fail(ctx, message)
        }
        Some(Property::Accessor { set: None, attrs, .. }) if !attrs.is_configurable() => {
            let message = format!(
                "trap returned truish for property '{key}' which exists in the proxy target as a non-configurable and \
                 non-writable accessor property without a setter"
            );
            op.fail(ctx, message)
        }
        _ => Ok(true),
    }
}

fn delete(ctx: &mut Context, proxy: &Object, key: &PropertyKey) -> JsResult<bool> {
    let op = Operation::start(ctx, proxy, "deleteProperty")?;
    let Some(trap) = &op.trap else { return op.target.delete_property(ctx, key) };
    if !op.call(ctx, trap, &[key.to_value()])?.to_boolean() {
        return Ok(false);
    }
    if let Some(current) = op.target.own_property(ctx, key)? {
        if !current.attrs().is_configurable() {
            let message =
                format!("trap returned truish for property '{key}' which is non-configurable in the proxy target");
            return op.fail(ctx, message);
        }
        if !op.target.is_extensible(ctx)? {
            let message = format!("trap returned truish for property '{key}' but the proxy target is non-extensible");
            return op.fail(ctx, message);
        }
    }
    Ok(true)
}

fn own_keys(ctx: &mut Context, proxy: &Object) -> JsResult<Vec<PropertyKey>> {
    let op = Operation::start(ctx, proxy, "ownKeys")?;
    let Some(trap) = &op.trap else { return op.target.own_keys(ctx) };
    let answer = op.call(ctx, trap, &[])?;
    let mut keys = Vec::new();
    for item in ctx.list_from_array_like(&answer)? {
        if !matches!(item, Value::String(_) | Value::Symbol(_)) {
            let what = ctx.describe(&item);
            return Err(ctx.type_error(format!("{what} is not a valid property name")));
        }
        keys.push(item.to_property_key(ctx)?);
    }
    let mut remaining: faro_base::hash::HashSet<&PropertyKey> = keys.iter().collect();
    if remaining.len() != keys.len() {
        return op.fail(ctx, "trap returned duplicate entries");
    }
    let extensible = op.target.is_extensible(ctx)?;
    for key in op.target.own_keys(ctx)? {
        let must_appear =
            !extensible || op.target.own_property(ctx, &key)?.is_some_and(|p| !p.attrs().is_configurable());
        if !remaining.remove(&key) && must_appear {
            return op.fail(ctx, format!("trap result did not include '{key}'"));
        }
    }
    if !extensible && !remaining.is_empty() {
        return op.fail(ctx, "trap returned extra keys but proxy target is non-extensible");
    }
    Ok(keys)
}

fn call(ctx: &mut Context, proxy: &Object, this: &Value, args: &[Value]) -> JsResult {
    let op = Operation::start(ctx, proxy, "apply")?;
    let Some(trap) = &op.trap else { return op.target.call(ctx, this, args) };
    let list = Value::Object(ctx.new_array(args.to_vec()));
    op.call(ctx, trap, &[this.clone(), list])
}

fn construct(ctx: &mut Context, proxy: &Object, args: &[Value], new_target: &Object) -> JsResult<Object> {
    let op = Operation::start(ctx, proxy, "construct")?;
    let Some(trap) = &op.trap else { return op.target.construct_with(ctx, args, new_target) };
    let list = Value::Object(ctx.new_array(args.to_vec()));
    match op.call(ctx, trap, &[list, Value::Object(new_target.clone())])? {
        Value::Object(object) => Ok(object),
        other => {
            let what = ctx.describe(&other);
            op.fail(ctx, format!("trap returned non-object ('{what}')"))
        }
    }
}
