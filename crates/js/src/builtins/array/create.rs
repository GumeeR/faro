//! Los métodos que crean un array: los del constructor y los que no cambian el original.

use super::{MAX_LENGTH, Walk, comparator, get, receiver, set_length, sort_values};
use crate::builtins::sort::Short;
use crate::builtins::{promise, relative_index};
use crate::key::PropertyKey;
use crate::object::Object;
use crate::shape::Attrs;
use crate::{Args, Context, JsResult, Property, Value};

/// El array que está haciendo un método.
pub(super) struct Output {
    object: Object,
    /// Es un array corriente que nadie más ha visto todavía.
    is_fresh: bool,
}

impl Output {
    /// `ArrayCreate`
    fn fresh(ctx: &mut Context, length: u64) -> JsResult<Output> {
        check_array_length(ctx, length)?;
        Ok(Output { object: ctx.new_array(Vec::new()), is_fresh: true })
    }

    pub(super) fn is_fresh(&self) -> bool {
        self.is_fresh
    }

    /// Pone un elemento.
    #[inline]
    pub(super) fn put(&self, ctx: &mut Context, index: u64, value: Value) -> JsResult<()> {
        let value = match self.is_fresh {
            true => match self.object.push_element(index, value) {
                Ok(()) => return Ok(()),
                Err(value) => value,
            },
            false => value,
        };
        self.object.create_data_property_or_throw(ctx, index, value)
    }

    /// El resultado, si la norma no dice que haya que escribir `length`. Un array corriente la necesita de todos modos: los
    /// huecos del final no se han puesto.
    pub(super) fn with_length(self, length: u64) -> Value {
        if self.is_fresh {
            self.object.set_array_length(length as u32);
        }
        Value::Object(self.object)
    }

    /// El resultado, escribiendo `length`.
    pub(super) fn finish(self, ctx: &mut Context, length: u64) -> JsResult {
        if self.is_fresh {
            check_array_length(ctx, length)?;
            return Ok(self.with_length(length));
        }
        set_length(ctx, &self.object, length)?;
        Ok(Value::Object(self.object))
    }
}

fn check_array_length(ctx: &mut Context, length: u64) -> JsResult<()> {
    if length > u64::from(u32::MAX) { Err(ctx.range_error("Invalid array length")) } else { Ok(()) }
}

/// `ArraySpeciesCreate`
pub(super) fn species(ctx: &mut Context, original: &Object, length: u64) -> JsResult<Output> {
    if !ctx.is_array(&Value::Object(original.clone()))? {
        return Output::fresh(ctx, length);
    }
    let names = ctx.names();
    let mut constructor = original.get(ctx, &names.constructor)?;
    let realm = ctx.realm();
    if let Value::Object(object) = &constructor {
        // El `Array` de otro mundo es como si fuera el de este.
        let is_foreign = object.is_constructor() && {
            let other = ctx.function_realm(object)?;
            !other.ptr_eq(&realm) && other.intrinsics().array == *object
        };
        constructor = if is_foreign { Value::Null } else { object.get(ctx, &names.symbol_species)? };
        if matches!(constructor, Value::Null) {
            constructor = Value::Undefined;
        }
    }
    match constructor {
        Value::Undefined => Output::fresh(ctx, length),
        Value::Object(object) if object == realm.intrinsics().array => Output::fresh(ctx, length),
        Value::Object(object) if object.is_constructor() => {
            let object = object.construct(ctx, &[Value::number(length as f64)])?;
            Ok(Output { object, is_fresh: false })
        }
        _ => Err(ctx.type_error("object.constructor[Symbol.species] is not a constructor")),
    }
}

/// `new this(...)`, si `this` es un constructor, o un array corriente.
fn from_constructor(ctx: &mut Context, this: &Value, length: Option<u64>) -> JsResult<Output> {
    match this {
        Value::Object(constructor)
            if constructor.is_constructor() && *constructor != ctx.realm().intrinsics().array =>
        {
            let args: Vec<Value> = length.map(|n| Value::number(n as f64)).into_iter().collect();
            Ok(Output { object: constructor.construct(ctx, &args)?, is_fresh: false })
        }
        _ => Output::fresh(ctx, length.unwrap_or(0)),
    }
}

// ---------------------------------------------------------------------- el constructor

pub(super) fn construct(ctx: &mut Context, _: &Value, args: &[Value]) -> JsResult {
    let proto = ctx.prototype_of_new(|i| &i.array_prototype)?;
    if let [only] = args
        && let Some(n) = only.as_number()
    {
        let length = n as u32;
        if f64::from(length) != n {
            return Err(ctx.range_error("Invalid array length"));
        }
        let array = ctx.new_array_with(proto, Vec::new());
        array.set_array_length(length);
        return Ok(Value::Object(array));
    }
    Ok(Value::Object(ctx.new_array_with(proto, args.to_vec())))
}

pub(super) fn of(ctx: &mut Context, this: &Value, args: &[Value]) -> JsResult {
    let output = from_constructor(ctx, this, Some(args.len() as u64))?;
    for (index, item) in (0..).zip(args) {
        output.put(ctx, index, item.clone())?;
    }
    output.finish(ctx, args.len() as u64)
}

/// La función de `from`, si la hay.
fn mapper(ctx: &mut Context, value: &Value) -> JsResult<Option<Object>> {
    if value.is_undefined() { Ok(None) } else { ctx.callable(value).map(Some) }
}

pub(super) fn from(ctx: &mut Context, this: &Value, args: &[Value]) -> JsResult {
    let (items, receiver) = (args.arg(0), args.arg(2));
    if items.is_nullish() {
        return Err(ctx.not_iterable(items));
    }
    let callback = mapper(ctx, args.arg(1))?;
    let key = ctx.names().symbol_iterator.clone();
    let method = match ctx.get_value(items, &key)? {
        Value::Undefined | Value::Null => None,
        Value::Object(method) if method.is_callable() => Some(method),
        _ => {
            return Err(ctx.type_error(
                "%Array%.from requires that the property of the first argument, items[Symbol.iterator], when exists, be \
                 a function",
            ));
        }
    };
    let Some(method) = method else {
        let source = items.to_object(ctx)?;
        let length = ctx.length_of(&source)?;
        let output = from_constructor(ctx, this, Some(length))?;
        for index in 0..length {
            let mut item = get(ctx, &source, index)?;
            if let Some(callback) = &callback {
                item = callback.call(ctx, receiver, &[item, Value::number(index as f64)])?;
            }
            output.put(ctx, index, item)?;
        }
        return output.finish(ctx, length);
    };
    let output = from_constructor(ctx, this, None)?;
    let mut iterator = ctx.iterator_from_method(items, &method)?;
    let mut index = 0;
    while let Some(item) = iterator.next(ctx)? {
        let item = match &callback {
            None => Ok(item),
            Some(callback) => callback.call(ctx, receiver, &[item, Value::number(index as f64)]),
        };
        if let Err(error) = item.and_then(|item| output.put(ctx, index, item)) {
            return iterator.close(ctx, Err(error));
        }
        index += 1;
    }
    output.finish(ctx, index)
}

/// Lo que hace `Array.fromAsync` cuando ya sabe qué recorrer. Es una función asíncrona, y escribirla como tal es más claro (y más
/// seguro) que hacer a mano su máquina de estados. Recibe de Rust lo que no debe depender de que el programa haya cambiado
/// los objetos predefinidos.
const FROM_ASYNC: &str = "(async function (source, length, target, map, receiver, call, put) {
    let index = 0;
    if (length < 0) {
        for await (const item of source) {
            put(target, index, map ? await call(map, receiver, item, index) : item);
            index++;
        }
    } else {
        for (; index < length; index++) {
            const item = await source[index];
            put(target, index, map ? await call(map, receiver, item, index) : item);
        }
    }
    target.length = index;
    return target;
})";

pub(super) fn from_async(ctx: &mut Context, this: &Value, args: &[Value]) -> JsResult {
    let result = start_from_async(ctx, this, args);
    match result {
        Ok(promise) => Ok(promise),
        Err(error) if ctx.is_stopping => Err(error),
        Err(error) => {
            let promise = promise::new_pending(ctx);
            promise::reject(ctx, &promise, error);
            Ok(Value::Object(promise))
        }
    }
}

fn source_method(ctx: &mut Context, items: &Value, key: &PropertyKey, name: &str) -> JsResult<Option<Object>> {
    let method = ctx.get_value(items, key)?;
    match method.as_callable() {
        Some(function) => Ok(Some(function.clone())),
        None if method.is_nullish() => Ok(None),
        None => Err(ctx.type_error(format!(
            "Array.fromAsync requires that the property of the first argument, items[{name}], when exists, be a function"
        ))),
    }
}

fn start_from_async(ctx: &mut Context, this: &Value, args: &[Value]) -> JsResult {
    let (items, receiver) = (args.arg(0), args.arg(2));
    let callback = match args.arg(1) {
        Value::Undefined => None,
        Value::Object(function) if function.is_callable() => Some(function.clone()),
        other => {
            let what = ctx.describe(other);
            return Err(ctx.type_error(format!("{what} is not a function")));
        }
    };
    let names = ctx.names();
    let async_method = source_method(ctx, items, &names.symbol_async_iterator, "Symbol.asyncIterator")?;
    let sync_method = match async_method {
        None => source_method(ctx, items, &names.symbol_iterator, "Symbol.iterator")?,
        Some(_) => None,
    };
    let is_iterable = async_method.is_some() || sync_method.is_some();
    let (source, length, output) = if is_iterable {
        let output = from_constructor(ctx, this, None)?;
        let iterator = match (async_method, sync_method) {
            (Some(method), _) => ctx.async_iterator_from_method(items, &method)?.iterator,
            (None, Some(method)) => {
                let record = ctx.iterator_from_method(items, &method)?;
                crate::builtins::iterator::async_from_sync(ctx, record)?.iterator
            }
            (None, None) => unreachable!("se acaba de comprobar que tiene uno"),
        };
        // Un objeto que solo sabe dar ese iterador.
        let give = ctx.new_function_with("", 0, iterator, |_, iterator: &Object, _, _| Ok(Value::from(iterator)));
        let source = ctx.new_object_with_proto(None);
        source.put_own(&names.symbol_async_iterator, Property::data(give, Attrs::ALL));
        (source, Value::Int(-1), output)
    } else {
        let source = items.to_object(ctx)?;
        let length = ctx.length_of(&source)?;
        (source, Value::number(length as f64), from_constructor(ctx, this, Some(length))?)
    };
    let call = ctx.new_function("", 4, |ctx, _, args| match args.arg(0) {
        Value::Object(function) => function.call(ctx, args.arg(1), &args[2..]),
        other => Err(ctx.not_callable(other)),
    });
    let put = ctx.new_function("", 3, |ctx, _, args| {
        let Value::Object(target) = args.arg(0) else { return Ok(Value::Undefined) };
        let key = args.arg(1).to_property_key(ctx)?;
        target.create_data_property_or_throw(ctx, &key, args.arg(2))?;
        Ok(Value::Undefined)
    });
    let run = ctx.helper(FROM_ASYNC)?;
    let args = [
        Value::Object(source),
        length,
        Value::Object(output.object),
        Value::from(callback),
        receiver.clone(),
        Value::Object(call),
        Value::Object(put),
    ];
    run.call(ctx, &Value::Undefined, &args)
}

// ---------------------------------------------------------------------- copias

/// Parte de un array: desde dónde y cuántos.
fn range(ctx: &mut Context, args: &[Value], length: u64) -> JsResult<(u64, u64)> {
    let start = relative_index(ctx, args.arg(0), length, 0)?;
    let end = relative_index(ctx, args.arg(1), length, length)?;
    Ok((start, end.saturating_sub(start)))
}

pub(super) fn slice(ctx: &mut Context, this: &Value, args: &[Value]) -> JsResult {
    let (object, length) = receiver(ctx, this)?;
    let (start, count) = range(ctx, args, length)?;
    let output = species(ctx, &object, count)?;
    if output.is_fresh
        // Puede haberse acortado al convertir los argumentos.
        && let Some(Some(items)) =
            object.with_elements(|items| items.get(start as usize..(start + count) as usize).map(<[Value]>::to_vec))
        && let Some(()) = output.object.with_dense(|dense| dense.extend(items))
    {
        return Ok(Value::Object(output.object));
    }
    let mut walk = Walk::forward(start, start + count);
    while let Some((index, item)) = walk.next(ctx, &object)? {
        output.put(ctx, index - start, item)?;
    }
    output.finish(ctx, count)
}

/// `IsConcatSpreadable`
fn is_spreadable(ctx: &mut Context, value: &Value) -> JsResult<bool> {
    let Value::Object(object) = value else { return Ok(false) };
    let key = ctx.names().symbol_is_concat_spreadable.clone();
    match object.get(ctx, &key)? {
        Value::Undefined => ctx.is_array(value),
        other => Ok(other.to_boolean()),
    }
}

pub(super) fn concat(ctx: &mut Context, this: &Value, args: &[Value]) -> JsResult {
    if this.is_nullish() {
        return Err(ctx.type_error("Array.prototype.concat called on null or undefined"));
    }
    let object = this.to_object(ctx)?;
    let output = species(ctx, &object, 0)?;
    let first = Value::Object(object);
    let mut total = 0;
    for item in std::iter::once(&first).chain(args) {
        ctx.tick()?;
        let Value::Object(source) = item else {
            append(ctx, &output, &mut total, item)?;
            continue;
        };
        if !is_spreadable(ctx, item)? {
            append(ctx, &output, &mut total, item)?;
            continue;
        }
        let length = ctx.length_of(source)?;
        if total + length > MAX_LENGTH {
            return Err(ctx.type_error("Invalid array length"));
        }
        if output.is_fresh
            && let Some(items) = source.with_elements(<[Value]>::to_vec)
            && output.object.with_dense(|dense| dense.extend(items)).is_some()
        {
            total += length;
            continue;
        }
        let mut walk = Walk::forward(0, length);
        while let Some((index, item)) = walk.next(ctx, source)? {
            output.put(ctx, total + index, item)?;
        }
        total += length;
        // Si acababa en huecos, lo siguiente tiene que ir detrás de ellos.
        if output.is_fresh {
            check_array_length(ctx, total)?;
            output.object.set_array_length(total as u32);
        }
    }
    output.finish(ctx, total)
}

fn append(ctx: &mut Context, output: &Output, total: &mut u64, item: &Value) -> JsResult<()> {
    if *total >= MAX_LENGTH {
        return Err(ctx.type_error("Invalid array length"));
    }
    output.put(ctx, *total, item.clone())?;
    *total += 1;
    Ok(())
}

// ---------------------------------------------------------------------- flat

pub(super) fn flat(ctx: &mut Context, this: &Value, args: &[Value]) -> JsResult {
    let (object, length) = receiver(ctx, this)?;
    let depth = if args.arg(0).is_undefined() { 1.0 } else { args.arg(0).to_integer(ctx)? };
    let output = species(ctx, &object, 0)?;
    let mut count = 0;
    flatten(ctx, &output, &mut count, &object, length, depth)?;
    Ok(output.with_length(count))
}

fn flatten(
    ctx: &mut Context,
    output: &Output,
    count: &mut u64,
    source: &Object,
    length: u64,
    depth: f64,
) -> JsResult<()> {
    ctx.check_native_stack()?;
    ctx.tick()?;
    let mut walk = Walk::forward(0, length);
    while let Some((_, item)) = walk.next(ctx, source)? {
        flatten_item(ctx, output, count, item, depth)?;
    }
    Ok(())
}

fn flatten_item(ctx: &mut Context, output: &Output, count: &mut u64, item: Value, depth: f64) -> JsResult<()> {
    if depth > 0.0
        && ctx.is_array(&item)?
        && let Value::Object(inner) = &item
    {
        let length = ctx.length_of(inner)?;
        return flatten(ctx, output, count, inner, length, depth - 1.0);
    }
    if *count >= MAX_LENGTH {
        return Err(ctx.type_error("Invalid array length"));
    }
    output.put(ctx, *count, item)?;
    *count += 1;
    Ok(())
}

pub(super) fn flat_map(ctx: &mut Context, this: &Value, args: &[Value]) -> JsResult {
    let (object, length) = receiver(ctx, this)?;
    let callback = ctx.callable(args.arg(0))?;
    let output = species(ctx, &object, 0)?;
    let mut count = 0;
    let mut walk = Walk::forward(0, length);
    while let Some((index, item)) = walk.next(ctx, &object)? {
        let args_of = [item, Value::number(index as f64), Value::Object(object.clone())];
        let mapped = callback.call(ctx, args.arg(1), &args_of)?;
        flatten_item(ctx, &output, &mut count, mapped, 1.0)?;
    }
    Ok(output.with_length(count))
}

// ---------------------------------------------------------------------- las versiones que no modifican

/// Todos los elementos, con los huecos convertidos en `undefined`.
fn all(ctx: &mut Context, object: &Object, length: u64) -> JsResult<Vec<Value>> {
    check_array_length(ctx, length)?;
    if let Some(items) = object.packed_elements() {
        return Ok(items);
    }
    (0..length).map(|index| get(ctx, object, index)).collect()
}

pub(super) fn to_reversed(ctx: &mut Context, this: &Value, _: &[Value]) -> JsResult {
    let (object, length) = receiver(ctx, this)?;
    check_array_length(ctx, length)?;
    let items: Vec<Value> = match object.packed_elements() {
        Some(mut items) => {
            items.reverse();
            items
        }
        // El orden en que se leen se puede observar.
        None => (0..length).rev().map(|index| get(ctx, &object, index)).collect::<JsResult<_>>()?,
    };
    Ok(Value::Object(ctx.new_array(items)))
}

pub(super) fn to_sorted(ctx: &mut Context, this: &Value, args: &[Value]) -> JsResult {
    let comparator = comparator(ctx, args.arg(0))?;
    let (object, length) = receiver(ctx, this)?;
    let items = all(ctx, &object, length)?;
    let items = sort_values(ctx, items, comparator.as_ref(), Short::Runs)?;
    Ok(Value::Object(ctx.new_array(items)))
}

pub(super) fn to_spliced(ctx: &mut Context, this: &Value, args: &[Value]) -> JsResult {
    let (object, length) = receiver(ctx, this)?;
    let start = relative_index(ctx, args.arg(0), length, 0)?;
    let skipped = match args.len() {
        0 => 0,
        1 => length - start,
        _ => args.arg(1).to_integer(ctx)?.clamp(0.0, (length - start) as f64) as u64,
    };
    let new = args.get(2..).unwrap_or_default();
    let total = length - skipped + new.len() as u64;
    if total > MAX_LENGTH {
        return Err(ctx.type_error("Invalid array length"));
    }
    check_array_length(ctx, total)?;
    let mut items = Vec::new();
    for index in 0..start {
        items.push(get(ctx, &object, index)?);
    }
    items.extend_from_slice(new);
    for index in start + skipped..length {
        items.push(get(ctx, &object, index)?);
    }
    Ok(Value::Object(ctx.new_array(items)))
}

pub(super) fn with(ctx: &mut Context, this: &Value, args: &[Value]) -> JsResult {
    let (object, length) = receiver(ctx, this)?;
    let relative = args.arg(0).to_integer(ctx)?;
    let index = if relative < 0.0 { length as f64 + relative } else { relative };
    if index < 0.0 || index >= length as f64 {
        let given = ctx.describe(args.arg(0));
        return Err(ctx.range_error(format!("Invalid index : {given}")));
    }
    check_array_length(ctx, length)?;
    let mut items = Vec::new();
    for at in 0..length {
        // El elemento que se cambia no se lee.
        items.push(if at == index as u64 { args.arg(1).clone() } else { get(ctx, &object, at)? });
    }
    Ok(Value::Object(ctx.new_array(items)))
}
