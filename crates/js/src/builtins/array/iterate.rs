//! Los métodos que llaman a una función con cada elemento.

use super::create::species;
use super::{Walk, get, named_receiver};
use crate::object::Object;
use crate::{Args, Context, JsResult, Value};

/// `this`, su longitud y la función.
fn prepare(ctx: &mut Context, this: &Value, args: &[Value], method: &str) -> JsResult<(Object, u64, Object)> {
    let (object, length) = named_receiver(ctx, this, method)?;
    let callback = ctx.callable(args.arg(0))?;
    Ok((object, length, callback))
}

/// Llama a la función con un elemento, su índice y el array.
#[inline]
fn call(ctx: &mut Context, callback: &Object, receiver: &Value, item: Value, index: u64, object: &Object) -> JsResult {
    callback.call(ctx, receiver, &[item, Value::number(index as f64), Value::Object(object.clone())])
}

pub(super) fn for_each(ctx: &mut Context, this: &Value, args: &[Value]) -> JsResult {
    let (object, length, callback) = prepare(ctx, this, args, "forEach")?;
    let mut walk = Walk::forward(0, length);
    while let Some((index, item)) = walk.next(ctx, &object)? {
        call(ctx, &callback, args.arg(1), item, index, &object)?;
    }
    Ok(Value::Undefined)
}

pub(super) fn map(ctx: &mut Context, this: &Value, args: &[Value]) -> JsResult {
    let (object, length, callback) = prepare(ctx, this, args, "map")?;
    let output = species(ctx, &object, length)?;
    let mut walk = Walk::forward(0, length);
    while let Some((index, item)) = walk.next(ctx, &object)? {
        let item = call(ctx, &callback, args.arg(1), item, index, &object)?;
        output.put(ctx, index, item)?;
    }
    // Su longitud ya se dijo al crearlo.
    Ok(output.with_length(length))
}

pub(super) fn filter(ctx: &mut Context, this: &Value, args: &[Value]) -> JsResult {
    let (object, length, callback) = prepare(ctx, this, args, "filter")?;
    let output = species(ctx, &object, 0)?;
    let mut count = 0;
    let mut walk = Walk::forward(0, length);
    while let Some((index, item)) = walk.next(ctx, &object)? {
        if call(ctx, &callback, args.arg(1), item.clone(), index, &object)?.to_boolean() {
            output.put(ctx, count, item)?;
            count += 1;
        }
    }
    Ok(output.with_length(count))
}

/// `every` y `some`: termina en cuanto un resultado es `stop`.
pub(super) fn test(ctx: &mut Context, this: &Value, args: &[Value], method: &str, stop: bool) -> JsResult {
    let (object, length, callback) = prepare(ctx, this, args, method)?;
    let mut walk = Walk::forward(0, length);
    while let Some((index, item)) = walk.next(ctx, &object)? {
        if call(ctx, &callback, args.arg(1), item, index, &object)?.to_boolean() == stop {
            return Ok(Value::Bool(stop));
        }
    }
    Ok(Value::Bool(!stop))
}

/// Las cuatro búsquedas: devuelve el índice y el valor del primero que cumple. A diferencia de los demás métodos, no se
/// saltan los huecos.
pub(super) fn find(
    ctx: &mut Context,
    this: &Value,
    args: &[Value],
    method: &str,
    from_end: bool,
) -> JsResult<(Value, Value)> {
    let (object, length, callback) = prepare(ctx, this, args, method)?;
    for step in 0..length {
        let index = if from_end { length - 1 - step } else { step };
        let item = get(ctx, &object, index)?;
        if call(ctx, &callback, args.arg(1), item.clone(), index, &object)?.to_boolean() {
            return Ok((Value::number(index as f64), item));
        }
    }
    Ok((Value::Int(-1), Value::Undefined))
}

pub(super) fn reduce(ctx: &mut Context, this: &Value, args: &[Value], method: &str, from_end: bool) -> JsResult {
    let (object, length, callback) = prepare(ctx, this, args, method)?;
    let mut total = args.get(1).cloned();
    let mut walk = if from_end { Walk::backward(length) } else { Walk::forward(0, length) };
    while let Some((index, item)) = walk.next(ctx, &object)? {
        total = Some(match total {
            None => item,
            Some(total) => {
                let args = [total, item, Value::number(index as f64), Value::Object(object.clone())];
                callback.call(ctx, &Value::Undefined, &args)?
            }
        });
    }
    total.ok_or_else(|| ctx.type_error("Reduce of empty array with no initial value"))
}
