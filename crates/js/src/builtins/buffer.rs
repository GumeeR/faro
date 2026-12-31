//! `ArrayBuffer` y `SharedArrayBuffer`.
//!
//! Aquí hay un solo hilo, así que el segundo se distingue del primero en poco más que en que no se puede separar ni encoger.

use std::rc::Rc;

use super::{install_species, relative_index, species_of_binary};
use crate::binary::{BufferData, DataViewData};
use crate::convert::MAX_SAFE_INTEGER;
use crate::object::Object;
use crate::{Args, Context, JsResult, Value};

pub(super) fn install(ctx: &mut Context) {
    let realm = ctx.realm();
    let i = realm.intrinsics();
    ctx.install_constructor(&i.array_buffer, &i.array_buffer_prototype, "ArrayBuffer", 1, |ctx, _, args| {
        construct(ctx, args, false)
    });
    ctx.define(&i.array_buffer).method("isView", 1, |_, _, args| {
        let is_view = |object: &Object| object.element_type().is_some() || object.is::<DataViewData>();
        Ok(Value::Bool(args.arg(0).as_object().is_some_and(is_view)))
    });
    install_species(ctx, &i.array_buffer);
    ctx.define(&i.array_buffer_prototype)
        .getter("byteLength", |ctx, this, _| {
            Ok(Value::from(receiver(ctx, this, false, "get ArrayBuffer.prototype.byteLength")?.1.len()))
        })
        .method("slice", 2, |ctx, this, args| slice(ctx, this, args, false))
        .getter("maxByteLength", |ctx, this, _| {
            let data = receiver(ctx, this, false, "get ArrayBuffer.prototype.maxByteLength")?.1;
            Ok(Value::from(data.max_length().filter(|_| !data.is_detached()).unwrap_or(data.len())))
        })
        .getter("resizable", |ctx, this, _| {
            let data = receiver(ctx, this, false, "get ArrayBuffer.prototype.resizable")?.1;
            Ok(Value::Bool(data.max_length().is_some()))
        })
        .method("resize", 1, |ctx, this, args| resize(ctx, this, args, false))
        .method("transfer", 0, |ctx, this, args| transfer(ctx, this, args, "ArrayBuffer.prototype.transfer", true))
        .method("transferToFixedLength", 0, |ctx, this, args| {
            transfer(ctx, this, args, "ArrayBuffer.prototype.transferToFixedLength", false)
        })
        .getter("detached", |ctx, this, _| {
            Ok(Value::Bool(receiver(ctx, this, false, "get ArrayBuffer.prototype.detached")?.1.is_detached()))
        })
        .tag("ArrayBuffer");
}

/// Va aparte porque V8 lo define después de todo lo demás.
pub(super) fn install_shared(ctx: &mut Context) {
    let realm = ctx.realm();
    let i = realm.intrinsics();
    let (shared, prototype) = (&i.shared_array_buffer, &i.shared_array_buffer_prototype);
    ctx.install_constructor(shared, prototype, "SharedArrayBuffer", 1, |ctx, _, args| construct(ctx, args, true));
    install_species(ctx, shared);
    ctx.define(prototype)
        .getter("byteLength", |ctx, this, _| {
            Ok(Value::from(receiver(ctx, this, true, "get SharedArrayBuffer.prototype.byteLength")?.1.len()))
        })
        .method("slice", 2, |ctx, this, args| slice(ctx, this, args, true))
        .getter("maxByteLength", |ctx, this, _| {
            let data = receiver(ctx, this, true, "get SharedArrayBuffer.prototype.maxByteLength")?.1;
            Ok(Value::from(data.max_length().unwrap_or(data.len())))
        })
        .getter("growable", |ctx, this, _| {
            let data = receiver(ctx, this, true, "get SharedArrayBuffer.prototype.growable")?.1;
            Ok(Value::Bool(data.max_length().is_some()))
        })
        .method("grow", 1, |ctx, this, args| resize(ctx, this, args, true))
        .tag("SharedArrayBuffer");
}

/// `this`, si es un búfer de la clase que toca.
fn receiver(ctx: &mut Context, this: &Value, is_shared: bool, method: &str) -> JsResult<(Object, Rc<BufferData>)> {
    if let Value::Object(object) = this
        && let Some(data) = object.data::<BufferData>().filter(|data| data.is_shared() == is_shared)
    {
        return Ok((object.clone(), data));
    }
    Err(incompatible(ctx, this, method))
}

/// El error de llamar a un método sobre otra cosa.
fn incompatible(ctx: &mut Context, this: &Value, method: &str) -> Value {
    let what = ctx.describe(this);
    ctx.type_error(format!("Method {method} called on incompatible receiver {what}"))
}

fn detached(ctx: &mut Context, method: &str) -> Value {
    ctx.type_error(format!("Cannot perform {method} on a detached ArrayBuffer"))
}

/// Octetos de una página de memoria.
const PAGE: u64 = 1 << 14;

fn construct(ctx: &mut Context, args: &[Value], is_shared: bool) -> JsResult {
    ctx.require_new(if is_shared { "SharedArrayBuffer" } else { "ArrayBuffer" })?;
    let length = args.arg(0).to_index(ctx, "array buffer length")?;
    let max_length = match args.arg(1) {
        Value::Object(options) => match options.get(ctx, "maxByteLength")? {
            Value::Undefined => None,
            max => Some(max.to_index(ctx, "array buffer max length")?),
        },
        _ => None,
    };
    let proto = ctx.prototype_of_new(match is_shared {
        true => |i| &i.shared_array_buffer_prototype,
        false => |i| &i.array_buffer_prototype,
    })?;
    // V8 redondea el máximo a páginas enteras, y al hacerlo no puede pasarse.
    if max_length.is_some_and(|max| length > max || max > MAX_SAFE_INTEGER as u64 - PAGE) {
        return Err(ctx.range_error("Invalid array buffer max length"));
    }
    // El máximo no se reserva, pero si nunca va a caber es mejor decirlo ya.
    let reserved = ctx.reserve_bytes(max_length.unwrap_or(length))?;
    drop(reserved);
    let bytes = ctx.zeroed(length)?;
    let data = BufferData::new(bytes, max_length.map(|max| max as usize), is_shared);
    Ok(Value::Object(ctx.new_object_with(&proto, data)))
}

fn slice(ctx: &mut Context, this: &Value, args: &[Value], is_shared: bool) -> JsResult {
    let method = if is_shared { "SharedArrayBuffer.prototype.slice" } else { "ArrayBuffer.prototype.slice" };
    let (object, data) = receiver(ctx, this, is_shared, method)?;
    if data.is_detached() {
        return Err(detached(ctx, method));
    }
    let length = data.len() as u64;
    let start = relative_index(ctx, args.arg(0), length, 0)?;
    let end = relative_index(ctx, args.arg(1), length, length)?;
    let count = end.saturating_sub(start);
    if data.is_detached() {
        return Err(detached(ctx, method));
    }
    let realm = ctx.realm();
    let i = realm.intrinsics();
    let default = if is_shared { &i.shared_array_buffer } else { &i.array_buffer };
    let target = match species_of_binary(ctx, &object, default)? {
        Some(constructor) => {
            let target = constructor.construct(ctx, &[Value::number(count as f64)])?;
            let target = Value::Object(target);
            let (target, created) = receiver(ctx, &target, is_shared, method)?;
            if created.is_detached() {
                return Err(detached(ctx, method));
            }
            if target == object {
                return Err(ctx.type_error("ArrayBuffer subclass returned this from species constructor"));
            }
            if (created.len() as u64) < count {
                return Err(ctx.type_error("Derived ArrayBuffer constructor created a buffer which was too small"));
            }
            if data.is_detached() {
                return Err(detached(ctx, method));
            }
            target
        }
        None => {
            let bytes = ctx.zeroed(count)?;
            let proto = if is_shared { &i.shared_array_buffer_prototype } else { &i.array_buffer_prototype };
            ctx.new_object_with(proto, BufferData::new(bytes, None, is_shared))
        }
    };
    if let Some(created) = target.data::<BufferData>() {
        // Los argumentos o el constructor han podido encoger el original.
        let source = data.bytes();
        let start = (start as usize).min(source.len());
        let part = &source[start..(start + count as usize).min(source.len())];
        created.bytes_mut()[..part.len()].copy_from_slice(part);
    }
    Ok(Value::Object(target))
}

fn resize(ctx: &mut Context, this: &Value, args: &[Value], is_shared: bool) -> JsResult {
    let method = if is_shared { "SharedArrayBuffer.prototype.grow" } else { "ArrayBuffer.prototype.resize" };
    let (_, data) = receiver(ctx, this, is_shared, method)?;
    let Some(max) = data.max_length() else { return Err(incompatible(ctx, this, method)) };
    let length = args.arg(0).to_integer(ctx)?;
    if data.is_detached() {
        return Err(detached(ctx, method));
    }
    let least = if is_shared { data.len() } else { 0 };
    let is_valid = length >= least as f64 && length <= max as f64;
    if !is_valid || !data.resize(length as usize) {
        return Err(ctx.range_error(format!("{method}: Invalid length parameter")));
    }
    Ok(Value::Undefined)
}

/// Pasa los octetos a un búfer nuevo y deja este separado.
fn transfer(ctx: &mut Context, this: &Value, args: &[Value], method: &str, keeps_max: bool) -> JsResult {
    let (_, data) = receiver(ctx, this, false, method)?;
    let length = match args.arg(0) {
        Value::Undefined => data.len() as u64,
        length => {
            let length = length.to_integer(ctx)?;
            if length > MAX_SAFE_INTEGER {
                return Err(ctx.range_error(format!("{method}: Invalid length parameter")));
            }
            Value::number(length).to_index(ctx, "array buffer length")?
        }
    };
    if data.is_detached() {
        return Err(detached(ctx, method));
    }
    let max = data.max_length().filter(|_| keeps_max);
    if max.is_some_and(|max| length > max as u64) {
        return Err(ctx.range_error("Invalid array buffer length"));
    }
    let reserved = ctx.reserve_bytes(length.saturating_sub(data.len() as u64))?;
    drop(reserved);
    let mut bytes = data.detach();
    let length = length as usize;
    if length != bytes.len() {
        bytes.reserve_exact(length.saturating_sub(bytes.len()));
        bytes.resize(length, 0);
        bytes.shrink_to_fit();
    }
    let proto = ctx.realm().intrinsics().array_buffer_prototype.clone();
    Ok(Value::Object(ctx.new_object_with(&proto, BufferData::new(bytes, max, false))))
}
