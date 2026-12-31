//! Los métodos que cambian el array.

use super::create::species;
use super::{MAX_LENGTH, comparator, element, get, put, receiver, set_length, sort_values};
use crate::builtins::relative_index;
use crate::builtins::sort::Short;
use crate::object::Object;
use crate::{Args, Context, JsResult, Value};

pub(super) fn push(ctx: &mut Context, this: &Value, args: &[Value]) -> JsResult {
    if let Value::Object(array) = this
        && let Some(length) = array.with_dense(|dense| {
            args.iter().for_each(|item| dense.push(item.clone()));
            dense.len()
        })
    {
        return Ok(Value::from(length));
    }
    let (object, length) = receiver(ctx, this)?;
    let total = length + args.len() as u64;
    if total > MAX_LENGTH {
        return Err(ctx.type_error(format!(
            "Pushing {} elements on an array-like of length {length} is disallowed, as the total surpasses 2**53-1",
            args.len()
        )));
    }
    for (index, item) in (length..).zip(args) {
        object.set(ctx, index, item)?;
    }
    set_length(ctx, &object, total)?;
    Ok(Value::number(total as f64))
}

pub(super) fn pop(ctx: &mut Context, this: &Value, _: &[Value]) -> JsResult {
    if let Value::Object(array) = this
        && let Some(last) = array.with_dense(|dense| dense.pop())
    {
        return Ok(match last {
            None | Some(Value::Empty) => Value::Undefined,
            Some(last) => last,
        });
    }
    let (object, length) = receiver(ctx, this)?;
    let Some(last) = length.checked_sub(1) else {
        set_length(ctx, &object, 0)?;
        return Ok(Value::Undefined);
    };
    let item = get(ctx, &object, last)?;
    object.delete_property_or_throw(ctx, last)?;
    set_length(ctx, &object, last)?;
    Ok(item)
}

pub(super) fn shift(ctx: &mut Context, this: &Value, _: &[Value]) -> JsResult {
    if let Value::Object(array) = this
        && let Some(first) = array.with_dense(|dense| dense.shift())
    {
        return Ok(match first {
            None | Some(Value::Empty) => Value::Undefined,
            Some(first) => first,
        });
    }
    let (object, length) = receiver(ctx, this)?;
    if length == 0 {
        set_length(ctx, &object, 0)?;
        return Ok(Value::Undefined);
    }
    let first = get(ctx, &object, 0)?;
    for index in 1..length {
        let item = element(ctx, &object, index)?;
        put(ctx, &object, index - 1, item)?;
    }
    object.delete_property_or_throw(ctx, length - 1)?;
    set_length(ctx, &object, length - 1)?;
    Ok(first)
}

pub(super) fn unshift(ctx: &mut Context, this: &Value, args: &[Value]) -> JsResult {
    if let Value::Object(array) = this
        && let Some(length) = array.with_dense(|dense| {
            dense.splice(0, 0, args);
            dense.len()
        })
    {
        return Ok(Value::from(length));
    }
    let (object, length) = receiver(ctx, this)?;
    let count = args.len() as u64;
    if count > 0 {
        if length + count > MAX_LENGTH {
            return Err(ctx.type_error("Invalid array length"));
        }
        for index in (0..length).rev() {
            let item = element(ctx, &object, index)?;
            put(ctx, &object, index + count, item)?;
        }
        for (index, item) in (0..).zip(args) {
            object.set(ctx, index as u64, item)?;
        }
    }
    set_length(ctx, &object, length + count)?;
    Ok(Value::number((length + count) as f64))
}

pub(super) fn reverse(ctx: &mut Context, this: &Value, _: &[Value]) -> JsResult {
    let (object, length) = receiver(ctx, this)?;
    if object.with_dense(|dense| dense.as_mut_slice().reverse()).is_some() {
        return Ok(Value::Object(object));
    }
    for low in 0..length / 2 {
        let high = length - 1 - low;
        // El orden de las lecturas y las escrituras es el de la norma.
        let first = element(ctx, &object, low)?;
        let last = element(ctx, &object, high)?;
        if first.is_none() && last.is_none() {
            continue;
        }
        put(ctx, &object, low, last)?;
        put(ctx, &object, high, first)?;
    }
    Ok(Value::Object(object))
}

pub(super) fn fill(ctx: &mut Context, this: &Value, args: &[Value]) -> JsResult {
    let (object, length) = receiver(ctx, this)?;
    let start = relative_index(ctx, args.arg(1), length, 0)?;
    let end = relative_index(ctx, args.arg(2), length, length)?;
    if start < end && fill_dense(&object, start as usize, end as usize, args.arg(0)) {
        return Ok(Value::Object(object));
    }
    for index in start..end {
        ctx.tick()?;
        object.set(ctx, index, args.arg(0))?;
    }
    Ok(Value::Object(object))
}

/// Rellena de una vez un array corriente, también si se acaba de crear con `new Array(n)` y aún no tiene elementos.
fn fill_dense(object: &Object, start: usize, end: usize, value: &Value) -> bool {
    /// A partir de aquí se rellena de uno en uno, para que se pueda interrumpir.
    const MAX_AT_ONCE: usize = 1 << 24;
    end <= MAX_AT_ONCE && object.make_dense(end) && {
        let filled =
            object.with_dense(|dense| dense.as_mut_slice().get_mut(start..end).map(|part| part.fill(value.clone())));
        filled.flatten().is_some()
    }
}

pub(super) fn copy_within(ctx: &mut Context, this: &Value, args: &[Value]) -> JsResult {
    let (object, length) = receiver(ctx, this)?;
    let to = relative_index(ctx, args.arg(0), length, 0)?;
    let from = relative_index(ctx, args.arg(1), length, 0)?;
    let end = relative_index(ctx, args.arg(2), length, length)?;
    let count = end.saturating_sub(from).min(length - to);
    // Si se solapan, hay que empezar por el lado que no pisa lo que falta por copiar.
    let backwards = from < to && to < from + count;
    for step in 0..count {
        let offset = if backwards { count - 1 - step } else { step };
        let item = element(ctx, &object, from + offset)?;
        put(ctx, &object, to + offset, item)?;
    }
    Ok(Value::Object(object))
}

pub(super) fn sort(ctx: &mut Context, this: &Value, args: &[Value]) -> JsResult {
    let comparator = comparator(ctx, args.arg(0))?;
    let (object, length) = receiver(ctx, this)?;
    let mut items = Vec::new();
    for index in 0..length {
        items.extend(element(ctx, &object, index)?);
    }
    let count = items.len() as u64;
    let items = sort_values(ctx, items, comparator.as_ref(), Short::Insertion)?;
    // La función que compara puede haber cambiado el array: se escribe lo ordenado y se borra lo que sobraba.
    let mut items = Some(items);
    let is_done = count == length
        && object
            .with_dense(|dense| {
                let same = dense.len() as u64 == length;
                if same && let Some(items) = items.take() {
                    dense.as_mut_slice().clone_from_slice(&items);
                }
                same
            })
            .unwrap_or(false);
    if !is_done {
        for (index, item) in (0..).zip(items.unwrap_or_default()) {
            object.set(ctx, index as u64, item)?;
        }
        for index in count..length {
            ctx.tick()?;
            object.delete_property_or_throw(ctx, index)?;
        }
    }
    Ok(Value::Object(object))
}

pub(super) fn splice(ctx: &mut Context, this: &Value, args: &[Value]) -> JsResult {
    let (object, length) = receiver(ctx, this)?;
    let start = relative_index(ctx, args.arg(0), length, 0)?;
    let removed = match args.len() {
        0 => 0,
        1 => length - start,
        _ => args.arg(1).to_integer(ctx)?.clamp(0.0, (length - start) as f64) as u64,
    };
    let new = args.get(2..).unwrap_or_default();
    let count = new.len() as u64;
    if length - removed + count > MAX_LENGTH {
        return Err(ctx.type_error("Invalid array length"));
    }
    let output = species(ctx, &object, removed)?;
    if output.is_fresh()
        && let Some(old) = object.with_dense(|dense| {
            // Puede haber cambiado al convertir los argumentos.
            (dense.len() as u64 == length).then(|| dense.splice(start as usize, removed as usize, new))
        })
        && let Some(old) = old
    {
        return Ok(Value::Object(ctx.new_array(old)));
    }
    for index in 0..removed {
        if let Some(item) = element(ctx, &object, start + index)? {
            output.put(ctx, index, item)?;
        }
    }
    let result = output.finish(ctx, removed)?;
    if count < removed {
        for index in start..length - removed {
            let item = element(ctx, &object, index + removed)?;
            put(ctx, &object, index + count, item)?;
        }
        for index in (length - removed + count..length).rev() {
            object.delete_property_or_throw(ctx, index)?;
        }
    } else if count > removed {
        for index in (start..length - removed).rev() {
            let item = element(ctx, &object, index + removed)?;
            put(ctx, &object, index + count, item)?;
        }
    }
    for (index, item) in (start..).zip(new) {
        object.set(ctx, index, item)?;
    }
    set_length(ctx, &object, length - removed + count)?;
    Ok(result)
}
