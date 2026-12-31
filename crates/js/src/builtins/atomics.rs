//! `Atomics`.
//!
//! Con un solo hilo, todo lo que hace un programa ya es atómico: solo quedan las comprobaciones. `wait` no se puede usar, como en el hilo
//! principal de un navegador, porque nadie podría despertar a quien espera. `waitAsync` sí: lo despierta `notify`.

use super::promise;
use crate::binary::{ElementType, View, Waiter};
use crate::{Args, Context, JsResult, Value};

pub(super) fn install(ctx: &mut Context) {
    let atomics = ctx.new_object();
    ctx.define(&atomics)
        .method("load", 2, load)
        .method("store", 3, store)
        .method("add", 3, |ctx, _, args| update(ctx, args, "Atomics.add", u64::wrapping_add))
        .method("sub", 3, |ctx, _, args| update(ctx, args, "Atomics.sub", u64::wrapping_sub))
        .method("and", 3, |ctx, _, args| update(ctx, args, "Atomics.and", |a, b| a & b))
        .method("or", 3, |ctx, _, args| update(ctx, args, "Atomics.or", |a, b| a | b))
        .method("xor", 3, |ctx, _, args| update(ctx, args, "Atomics.xor", |a, b| a ^ b))
        .method("exchange", 3, |ctx, _, args| update(ctx, args, "Atomics.exchange", |_, b| b))
        .method("compareExchange", 4, compare_exchange)
        .method("isLockFree", 1, |ctx, _, args| {
            Ok(Value::Bool([1.0, 2.0, 4.0, 8.0].contains(&args.arg(0).to_integer(ctx)?)))
        })
        .method("wait", 4, |ctx, _, args| {
            waiting_place(ctx, args, true)?;
            Err(ctx.type_error("Atomics.wait cannot be called in this context"))
        })
        .method("waitAsync", 4, wait_async)
        .method("notify", 3, notify)
        .method("pause", 0, |ctx, _, args| match args.arg(0) {
            Value::Undefined | Value::Int(_) => Ok(Value::Undefined),
            Value::Number(n) if n.trunc() == *n => Ok(Value::Undefined),
            _ => Err(ctx.type_error("Atomics.pause argument must be undefined or an integer")),
        })
        .tag("Atomics");
    ctx.publish("Atomics", atomics);
}

/// Un array de enteros y la posición que se pide.
fn place(ctx: &mut Context, args: &[Value], method: &str) -> JsResult<(View, usize)> {
    let view = args.arg(0).as_object().and_then(crate::Object::owned_view);
    let is_integer = |view: &View| !view.element().is_float() && view.element() != ElementType::Uint8Clamped;
    let Some(view) = view.filter(is_integer) else {
        let what = ctx.describe(args.arg(0));
        return Err(ctx.type_error(format!("{what} is not an integer typed array.")));
    };
    let length = length(ctx, &view, method)?;
    let index = index(ctx, args.arg(1), length)?;
    Ok((view, index))
}

fn length(ctx: &mut Context, view: &View, method: &str) -> JsResult<usize> {
    view.len().ok_or_else(|| lost(ctx, method))
}

fn lost(ctx: &mut Context, method: &str) -> Value {
    ctx.type_error(format!("Cannot perform {method} on a detached or out-of-bounds ArrayBuffer"))
}

/// Vuelve a comprobar que el elemento existe, después de convertir los argumentos.
fn recheck(ctx: &mut Context, view: &View, index: usize, method: &str) -> JsResult<()> {
    if view.load(index).is_some() { Ok(()) } else { Err(lost(ctx, method)) }
}

fn index(ctx: &mut Context, value: &Value, length: usize) -> JsResult<usize> {
    let index = value.to_integer(ctx)?;
    if index >= 0.0 && index < length as f64 {
        return Ok(index as usize);
    }
    Err(ctx.range_error("Invalid atomic access index"))
}

fn read(view: &View, index: usize) -> u64 {
    view.element().load_bits(&view.part(index, index + 1), 0).unwrap_or(0)
}

fn load(ctx: &mut Context, _: &Value, args: &[Value]) -> JsResult {
    let (view, index) = place(ctx, args, "Atomics.load")?;
    recheck(ctx, &view, index, "Atomics.load")?;
    Ok(view.element().decode(read(&view, index)))
}

fn store(ctx: &mut Context, _: &Value, args: &[Value]) -> JsResult {
    let (view, index) = place(ctx, args, "Atomics.store")?;
    // Devuelve el número entero que se le ha dado, no lo que se ha guardado.
    let value = match view.element().is_bigint() {
        true => Value::BigInt(args.arg(2).to_bigint(ctx)?),
        false => Value::number(args.arg(2).to_integer(ctx)?),
    };
    recheck(ctx, &view, index, "Atomics.store")?;
    let bits = view.element().encode(ctx, &value)?;
    view.store(index, bits);
    Ok(value)
}

fn update(ctx: &mut Context, args: &[Value], method: &str, change: fn(u64, u64) -> u64) -> JsResult {
    let (view, index) = place(ctx, args, method)?;
    let operand = view.element().encode(ctx, args.arg(2))?;
    recheck(ctx, &view, index, method)?;
    let old = read(&view, index);
    view.store(index, change(old, operand));
    Ok(view.element().decode(old))
}

fn compare_exchange(ctx: &mut Context, _: &Value, args: &[Value]) -> JsResult {
    let (view, index) = place(ctx, args, "Atomics.compareExchange")?;
    let expected = view.element().encode(ctx, args.arg(2))?;
    let replacement = view.element().encode(ctx, args.arg(3))?;
    // V8 dice aquí el nombre de otra función.
    recheck(ctx, &view, index, "Atomics.store")?;
    let old = read(&view, index);
    if old == expected {
        view.store(index, replacement);
    }
    Ok(view.element().decode(old))
}

/// El sitio en el que se espera o al que se avisa.
fn waiting_place(ctx: &mut Context, args: &[Value], is_waiting: bool) -> JsResult<(View, usize)> {
    let view = args.arg(0).as_object().and_then(crate::Object::owned_view);
    let can_wait = |view: &View| matches!(view.element(), ElementType::Int32 | ElementType::BigInt64);
    let Some(view) = view.filter(can_wait) else {
        let what = ctx.describe(args.arg(0));
        return Err(ctx.type_error(format!("{what} is not an int32 or BigInt64 typed array.")));
    };
    let method = if is_waiting { "Atomics.wait" } else { "Atomics.notify" };
    let length = length(ctx, &view, method)?;
    if is_waiting && !view.data().is_shared() {
        let what = ctx.describe(args.arg(0));
        return Err(ctx.type_error(format!("{what} is not a shared typed array.")));
    }
    let index = index(ctx, args.arg(1), length)?;
    Ok((view, index))
}

fn octet(view: &View, index: usize) -> usize {
    view.offset() + index * view.element().size()
}

/// Si hay que esperar, la promesa solo se cumple con un `notify`: el motor no tiene reloj, así que el plazo no se vence nunca.
fn wait_async(ctx: &mut Context, _: &Value, args: &[Value]) -> JsResult {
    let (view, index) = waiting_place(ctx, args, true)?;
    let expected = view.element().encode(ctx, args.arg(2))?;
    let timeout = args.arg(3).to_number(ctx)?;
    let (is_async, value) = if read(&view, index) != expected {
        (false, Value::from("not-equal"))
    } else if timeout <= 0.0 {
        (false, Value::from("timed-out"))
    } else {
        let promise = promise::new_pending(ctx);
        view.data().wait(Waiter { at: octet(&view, index), promise: promise.clone() });
        (true, Value::Object(promise))
    };
    let result = ctx.new_object();
    result.set(ctx, "async", is_async)?;
    result.set(ctx, "value", value)?;
    Ok(Value::Object(result))
}

fn notify(ctx: &mut Context, _: &Value, args: &[Value]) -> JsResult {
    let (view, index) = waiting_place(ctx, args, false)?;
    let count = match args.arg(2) {
        Value::Undefined => f64::INFINITY,
        count => count.to_integer(ctx)?.max(0.0),
    };
    let woken = view.data().wake(octet(&view, index), count);
    let total = woken.len();
    for promise in woken {
        promise::resolve(ctx, &promise, Value::from("ok"));
    }
    Ok(Value::from(total))
}
