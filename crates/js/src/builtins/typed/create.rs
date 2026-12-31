//! Los constructores y los métodos que dan otro array.

use super::{
    allocate, allocate_plain, create_species, create_with, current_length, mixed_types, optional_callback, put,
    receiver, species,
};
use crate::binary::{BufferData, ElementType, View};
use crate::builtins::relative_index;
use crate::object::{Object, new_typed_array};
use crate::{Args, Context, JsResult, Value};

/// `new Uint8Array(…)` y los demás. `T` es el puesto del tipo en [`ElementType::ALL`].
pub(super) fn construct<const T: usize>(ctx: &mut Context, _: &Value, args: &[Value]) -> JsResult {
    let element = ElementType::ALL[T];
    ctx.require_new(element.array_name())?;
    let Value::Object(source) = args.arg(0) else {
        let length = array_length(ctx, args.arg(0))?;
        let proto = ctx.prototype_of_new(element.prototype())?;
        return allocate(ctx, element, length, &proto).map(Value::Object);
    };
    let proto = ctx.prototype_of_new(element.prototype())?;
    if source.is::<BufferData>() {
        return over_buffer(ctx, element, &proto, source, args.arg(1), args.arg(2)).map(Value::Object);
    }
    if let Some(view) = source.owned_view() {
        let Some(length) = view.len() else {
            let message = "Cannot perform Construct on a detached or out-of-bounds ArrayBuffer";
            return Err(ctx.type_error(message));
        };
        if view.element().is_bigint() != element.is_bigint() {
            return Err(mixed_types(ctx));
        }
        let object = allocate(ctx, element, length as u64, &proto)?;
        if let Some(target) = object.view() {
            element.convert_from(&mut target.part_mut(0, length), view.element(), &view.part(0, length));
        }
        return Ok(Value::Object(object));
    }
    let key = ctx.names().symbol_iterator.clone();
    let method = source.get(ctx, &key)?;
    let who = "TypedArray's constructor";
    let items = match iteration_method(ctx, &method, who)? {
        Some(method) => list(ctx, args.arg(0), &method)?,
        None => {
            let length = ctx.length_of(source)?;
            let object = allocate(ctx, element, length, &proto)?;
            let target = object.owned_view().expect("se acaba de crear con ella");
            for index in 0..length as usize {
                ctx.tick()?;
                let item = source.get(ctx, index)?;
                put(ctx, &target, index, &item)?;
            }
            return Ok(Value::Object(object));
        }
    };
    let object = allocate(ctx, element, items.len() as u64, &proto)?;
    let target = object.owned_view().expect("se acaba de crear con ella");
    for (index, item) in items.iter().enumerate() {
        put(ctx, &target, index, item)?;
    }
    Ok(Value::Object(object))
}

/// `ToIndex` de una longitud.
fn array_length(ctx: &mut Context, length: &Value) -> JsResult<u64> {
    let index = Value::number(length.to_integer(ctx)?);
    index.to_index(ctx, "").map_err(|_| too_long(ctx, length))
}

fn too_long(ctx: &mut Context, length: &Value) -> Value {
    let length = ctx.describe(length);
    ctx.range_error(format!("Invalid typed array length: {length}"))
}

/// El método con el que se recorre lo que se copia, si lo tiene.
fn iteration_method(ctx: &mut Context, method: &Value, who: &str) -> JsResult<Option<Object>> {
    match method {
        Value::Undefined | Value::Null => Ok(None),
        Value::Object(method) if method.is_callable() => Ok(Some(method.clone())),
        _ => Err(ctx.type_error(format!(
            "{who} requires that the property of the first argument, items[Symbol.iterator], when exists, be a function"
        ))),
    }
}

/// Todos los elementos que da un iterador.
fn list(ctx: &mut Context, value: &Value, method: &Object) -> JsResult<Vec<Value>> {
    if let Value::Object(object) = value
        && *method == ctx.realm().intrinsics().array_values
        && ctx.iterates_plainly(object)
        && let Some(items) = object.packed_elements()
    {
        return Ok(items);
    }
    let mut iterator = ctx.iterator_from_method(value, method)?;
    let mut items = crate::memory::List::default();
    while let Some(item) = iterator.next(ctx)? {
        items.push(item);
    }
    Ok(items.take())
}

/// `InitializeTypedArrayFromArrayBuffer`
fn over_buffer(
    ctx: &mut Context,
    element: ElementType,
    proto: &Object,
    buffer: &Object,
    offset: &Value,
    length: &Value,
) -> JsResult<Object> {
    let (name, size) = (element.array_name(), element.size() as u64);
    let index = Value::number(offset.to_integer(ctx)?);
    let outside = |ctx: &mut Context| {
        let offset = ctx.describe(offset);
        ctx.range_error(format!("Start offset {offset} is outside the bounds of the buffer"))
    };
    let Ok(start) = index.to_index(ctx, "") else { return Err(outside(ctx)) };
    if !start.is_multiple_of(size) {
        return Err(ctx.range_error(format!("start offset of {name} should be a multiple of {size}")));
    }
    let count = match length {
        Value::Undefined => None,
        length => Some(array_length(ctx, length)?),
    };
    let data = buffer.data::<BufferData>().expect("lo ha mirado quien llama");
    if data.is_detached() {
        return Err(ctx.type_error("Cannot perform Construct on a detached ArrayBuffer"));
    }
    let total = data.len() as u64;
    let count = match count {
        None if start > total && (data.max_length().is_some() || total.is_multiple_of(size)) => {
            return Err(outside(ctx));
        }
        None if data.max_length().is_some() => None,
        None if !total.is_multiple_of(size) => {
            return Err(ctx.range_error(format!("byte length of {name} should be a multiple of {size}")));
        }
        None => Some((total - start) / size),
        Some(count) if count.saturating_mul(size).saturating_add(start) > total => return Err(too_long(ctx, length)),
        Some(count) => Some(count),
    };
    let view = View::new(buffer, element, start as usize, count.map(|count| count as usize));
    Ok(new_typed_array(ctx.heap(), proto, view.expect("se acaba de ver que es un búfer")))
}

/// El array en el que escriben `from` y `of`.
fn create_from(ctx: &mut Context, constructor: &Object, length: usize, method: &str) -> JsResult<(Object, View)> {
    let realm = ctx.realm();
    match ElementType::ALL.into_iter().find(|element| element.constructor(realm.intrinsics()) == constructor) {
        Some(element) => allocate_plain(ctx, element, length),
        None => create_with(ctx, constructor, &[Value::from(length)], Some(length), method),
    }
}

/// `this`, si es un constructor.
fn constructor(ctx: &mut Context, this: &Value) -> JsResult<Object> {
    match this {
        Value::Object(constructor) if constructor.is_constructor() => Ok(constructor.clone()),
        _ => {
            let what = ctx.describe(this);
            Err(ctx.type_error(format!("{what} is not a constructor")))
        }
    }
}

pub(super) fn of(ctx: &mut Context, this: &Value, args: &[Value]) -> JsResult {
    let constructor = constructor(ctx, this)?;
    let (object, view) = create_from(ctx, &constructor, args.len(), "%TypedArray%.of")?;
    for (index, item) in args.iter().enumerate() {
        put(ctx, &view, index, item)?;
    }
    Ok(Value::Object(object))
}

pub(super) fn from(ctx: &mut Context, this: &Value, args: &[Value]) -> JsResult {
    let constructor = constructor(ctx, this)?;
    let (source, receiver) = (args.arg(0), args.arg(2));
    let callback = optional_callback(ctx, args.arg(1))?;
    if source.is_nullish() {
        return Err(ctx.not_iterable(source));
    }
    let key = ctx.names().symbol_iterator.clone();
    let method = ctx.get_value(source, &key)?;
    let name = "%TypedArray%.from";
    let mapped = |ctx: &mut Context, item: Value, index: usize| match &callback {
        Some(callback) => callback.call(ctx, receiver, &[item, Value::from(index)]),
        None => Ok(item),
    };
    if let Some(method) = iteration_method(ctx, &method, name)? {
        let items = list(ctx, source, &method)?;
        let (object, view) = create_from(ctx, &constructor, items.len(), name)?;
        for (index, item) in items.into_iter().enumerate() {
            let item = mapped(ctx, item, index)?;
            put(ctx, &view, index, &item)?;
        }
        return Ok(Value::Object(object));
    }
    let source = source.to_object(ctx)?;
    let length = ctx.length_of(&source)?;
    let reserved = ctx.reserve_bytes(length)?;
    drop(reserved);
    let (object, view) = create_from(ctx, &constructor, length as usize, name)?;
    for index in 0..length as usize {
        ctx.tick()?;
        let item = source.get(ctx, index)?;
        let item = mapped(ctx, item, index)?;
        put(ctx, &view, index, &item)?;
    }
    Ok(Value::Object(object))
}

pub(super) fn slice(ctx: &mut Context, this: &Value, args: &[Value]) -> JsResult {
    let (object, view, length) = receiver(ctx, this, "slice")?;
    let start = relative_index(ctx, args.arg(0), length as u64, 0)? as usize;
    let end = relative_index(ctx, args.arg(1), length as u64, length as u64)? as usize;
    let count = end.saturating_sub(start);
    let (target, output) = create_species(ctx, &object, view.element(), count, "slice")?;
    if count == 0 {
        return Ok(Value::Object(target));
    }
    if output.element().is_bigint() != view.element().is_bigint() {
        return Err(mixed_types(ctx));
    }
    let end = end.min(current_length(ctx, &view, "slice")?);
    copy(&view, start, end, &output);
    Ok(Value::Object(target))
}

/// Copia los elementos que hay entre `start` y `end` al principio de otro array.
fn copy(source: &View, start: usize, end: usize, target: &View) {
    let count = end.saturating_sub(start);
    if source.shares_buffer(target) {
        // La norma copia de uno en uno y hacia delante, así que lo que se pisa se vuelve a leer ya cambiado.
        for index in 0..count {
            if let Some(element) = source.load(start + index) {
                let bits = target.element().encode_plain(&Value::from(element));
                target.store(index, bits.unwrap_or(0));
            }
        }
        return;
    }
    let from = source.part(start, end);
    let mut to = target.part_mut(0, count);
    let count = (from.len() / source.element().size()).min(to.len() / target.element().size());
    let (from, to) = (&from[..count * source.element().size()], &mut to[..count * target.element().size()]);
    target.element().convert_from(to, source.element(), from);
}

pub(super) fn subarray(ctx: &mut Context, this: &Value, args: &[Value]) -> JsResult {
    let view = super::any_view(ctx, this, "%TypedArray%.prototype.subarray")?;
    let Value::Object(object) = this else { return Ok(Value::Undefined) };
    let length = view.len().unwrap_or(0) as u64;
    let start = relative_index(ctx, args.arg(0), length, 0)?;
    // Sin final, el que nace de un array que sigue a su búfer también lo sigue.
    let count = match args.arg(1) {
        Value::Undefined if view.is_tracking() => Value::Undefined,
        end => Value::number(relative_index(ctx, end, length, length)?.saturating_sub(start) as f64),
    };
    let element = view.element();
    let offset = Value::from(view.offset() + start as usize * element.size());
    let Some(constructor) = species(ctx, object, element)? else {
        let proto = element.prototype()(ctx.realm().intrinsics()).clone();
        return over_buffer(ctx, element, &proto, view.buffer(), &offset, &count).map(Value::Object);
    };
    let args = [Value::from(view.buffer()), offset, count];
    // La norma pide que los dos sean de números o los dos de `BigInt`, pero V8 no lo comprueba.
    let (target, _) = create_with(ctx, &constructor, &args, None, "%TypedArray%.prototype.subarray")?;
    Ok(Value::Object(target))
}
