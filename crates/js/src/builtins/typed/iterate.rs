//! Los métodos que llaman a una función con cada elemento.

use super::{create_species, missing_bits, put, receiver};
use crate::binary::View;
use crate::memory::List;
use crate::object::Object;
use crate::{Args, Context, JsResult, Value};

/// Lo que necesitan todos: el array y la función.
struct Walk<'a> {
    object: Object,
    view: View,
    length: usize,
    callback: Object,
    receiver: &'a Value,
}

impl<'a> Walk<'a> {
    fn new(ctx: &mut Context, this: &Value, args: &'a [Value], method: &str) -> JsResult<Walk<'a>> {
        let (object, view, length) = receiver(ctx, this, method)?;
        let callback = match args.arg(0) {
            Value::Object(callback) if callback.is_callable() => callback.clone(),
            other if method == "map" => {
                let what = ctx.describe(other);
                return Err(ctx.type_error(format!("{what} is not a function")));
            }
            other => return Err(ctx.not_a_function(other)),
        };
        Ok(Walk { object, view, length, callback, receiver: args.arg(1) })
    }

    /// Llama a la función con un elemento. Si ya no existe, recibe `undefined`.
    #[inline]
    fn call(&self, ctx: &mut Context, index: usize) -> JsResult<(Value, Value)> {
        let item = self.view.get(index);
        let args = [item.clone(), Value::from(index), Value::Object(self.object.clone())];
        Ok((self.callback.call(ctx, self.receiver, &args)?, item))
    }
}

pub(super) fn for_each(ctx: &mut Context, this: &Value, args: &[Value]) -> JsResult {
    let walk = Walk::new(ctx, this, args, "forEach")?;
    for index in 0..walk.length {
        walk.call(ctx, index)?;
    }
    Ok(Value::Undefined)
}

pub(super) fn map(ctx: &mut Context, this: &Value, args: &[Value]) -> JsResult {
    let walk = Walk::new(ctx, this, args, "map")?;
    let (target, output) = create_species(ctx, &walk.object, walk.view.element(), walk.length, "map")?;
    for index in 0..walk.length {
        let (mapped, _) = walk.call(ctx, index)?;
        put(ctx, &output, index, &mapped)?;
    }
    Ok(Value::Object(target))
}

pub(super) fn filter(ctx: &mut Context, this: &Value, args: &[Value]) -> JsResult {
    let walk = Walk::new(ctx, this, args, "filter")?;
    let element = walk.view.element();
    let (mut kept, mut has_lost) = (List::default(), false);
    for index in 0..walk.length {
        let (is_kept, item) = walk.call(ctx, index)?;
        if is_kept.to_boolean() {
            // Un elemento que ya no existía ha llegado como `undefined`.
            has_lost |= item.is_undefined();
            let bits = element.encode_plain(&item).unwrap_or(element.encode_number(f64::NAN));
            kept.extend_from_slice(&bits.to_le_bytes()[..element.size()]);
        }
    }
    let count = kept.len() / element.size();
    let (target, output) = create_species(ctx, &walk.object, element, count, "filter")?;
    if has_lost {
        missing_bits(ctx, output.element())?;
    }
    if output.element().is_bigint() != element.is_bigint() && count > 0 {
        // Como convertir el primero, que es donde falla.
        let first = element.load(&kept, 0).map_or(Value::Undefined, Value::from);
        put(ctx, &output, 0, &first)?;
    }
    let mut places = output.part_mut(0, count);
    let count = (places.len() / output.element().size()).min(count);
    let places = &mut places[..count * output.element().size()];
    output.element().convert_from(places, element, &kept[..count * element.size()]);
    Ok(Value::Object(target))
}

/// `every` y `some`: termina en cuanto un resultado es `stop`.
pub(super) fn test(ctx: &mut Context, this: &Value, args: &[Value], method: &str, stop: bool) -> JsResult {
    let walk = Walk::new(ctx, this, args, method)?;
    for index in 0..walk.length {
        if walk.call(ctx, index)?.0.to_boolean() == stop {
            return Ok(Value::Bool(stop));
        }
    }
    Ok(Value::Bool(!stop))
}

/// Las cuatro búsquedas: devuelve el índice y el valor del primero que cumple.
pub(super) fn find(
    ctx: &mut Context,
    this: &Value,
    args: &[Value],
    method: &str,
    from_end: bool,
) -> JsResult<(Value, Value)> {
    let walk = Walk::new(ctx, this, args, method)?;
    for step in 0..walk.length {
        let index = if from_end { walk.length - 1 - step } else { step };
        let (is_found, item) = walk.call(ctx, index)?;
        if is_found.to_boolean() {
            return Ok((Value::from(index), item));
        }
    }
    Ok((Value::Int(-1), Value::Undefined))
}

pub(super) fn reduce(ctx: &mut Context, this: &Value, args: &[Value], method: &str, from_end: bool) -> JsResult {
    let walk = Walk::new(ctx, this, args, method)?;
    let mut total = args.get(1).cloned();
    for step in 0..walk.length {
        let index = if from_end { walk.length - 1 - step } else { step };
        let item = walk.view.get(index);
        total = Some(match total {
            None => item,
            Some(total) => {
                let args = [total, item, Value::from(index), Value::Object(walk.object.clone())];
                walk.callback.call(ctx, &Value::Undefined, &args)?
            }
        });
    }
    total.ok_or_else(|| ctx.type_error("Reduce of empty array with no initial value"))
}
