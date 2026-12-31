//! Los métodos que cambian el array, y los que devuelven una copia ya cambiada.

use super::{allocate_plain, current_length, missing_bits, mixed_types, receiver, remaining_length};
use crate::binary::{ElementType, View};
use crate::builtins::relative_index;
use crate::memory::List;
use crate::object::Object;
use crate::{Args, Context, JsResult, Value};

pub(super) fn fill(ctx: &mut Context, this: &Value, args: &[Value]) -> JsResult {
    let (object, view, length) = receiver(ctx, this, "fill")?;
    let bits = view.element().encode(ctx, args.arg(0))?;
    let start = relative_index(ctx, args.arg(1), length as u64, 0)? as usize;
    let end = relative_index(ctx, args.arg(2), length as u64, length as u64)? as usize;
    remaining_length(ctx, &view, "fill")?;
    view.element().fill(&mut view.part_mut(start, end), bits);
    Ok(Value::Object(object))
}

pub(super) fn copy_within(ctx: &mut Context, this: &Value, args: &[Value]) -> JsResult {
    let (object, view, length) = receiver(ctx, this, "copyWithin")?;
    let to = relative_index(ctx, args.arg(0), length as u64, 0)? as usize;
    let from = relative_index(ctx, args.arg(1), length as u64, 0)? as usize;
    let end = relative_index(ctx, args.arg(2), length as u64, length as u64)? as usize;
    let count = end.saturating_sub(from).min(length - to);
    if count > 0 {
        // Lo que haya quedado fuera ni se lee ni se escribe.
        let left = remaining_length(ctx, &view, "copyWithin")?;
        let count = count.min(left.saturating_sub(from.max(to)));
        let size = view.element().size();
        view.part_mut(0, left).copy_within(from.min(left) * size..(from.min(left) + count) * size, to.min(left) * size);
    }
    Ok(Value::Object(object))
}

pub(super) fn reverse(ctx: &mut Context, this: &Value, _: &[Value]) -> JsResult {
    let (object, view, length) = receiver(ctx, this, "reverse")?;
    reverse_bytes(&mut view.part_mut(0, length), view.element());
    Ok(Value::Object(object))
}

fn reverse_bytes(bytes: &mut [u8], element: ElementType) {
    match element.size() {
        1 => bytes.reverse(),
        2 => bytes.as_chunks_mut::<2>().0.reverse(),
        4 => bytes.as_chunks_mut::<4>().0.reverse(),
        _ => bytes.as_chunks_mut::<8>().0.reverse(),
    }
}

pub(super) fn set(ctx: &mut Context, this: &Value, args: &[Value]) -> JsResult {
    let Some(target) = this.as_object().and_then(Object::owned_view) else {
        return Err(ctx.type_error("this is not a typed array."));
    };
    let offset = args.arg(1).to_integer(ctx)?;
    let out_of_bounds = |ctx: &mut Context| Err(ctx.range_error("offset is out of bounds"));
    if offset < 0.0 {
        return out_of_bounds(ctx);
    }
    let length = current_length(ctx, &target, "set")?;
    let source = args.arg(0);
    if let Some(source) = source.as_object().and_then(Object::owned_view) {
        let count = current_length(ctx, &source, "set")?;
        if source.element().is_bigint() != target.element().is_bigint() {
            return Err(mixed_types(ctx));
        }
        if offset + count as f64 > length as f64 {
            return out_of_bounds(ctx);
        }
        copy(ctx, &source, count, &target, offset as usize)?;
        return Ok(Value::Undefined);
    }
    let source = source.to_object(ctx)?;
    let count = ctx.length_of(&source)?;
    if offset + count as f64 > length as f64 {
        return out_of_bounds(ctx);
    }
    let offset = offset as usize;
    // Lo más corriente: un array de números. Convertirlos no ejecuta nada.
    let copied = source.with_elements(|items| {
        let mut places = target.part_mut(offset, offset + items.len());
        let element = target.element();
        let mut places = places.chunks_exact_mut(element.size());
        items
            .iter()
            .take_while(|item| {
                let Some(bits) = element.encode_plain(item) else { return false };
                places.next().is_some_and(|place| element.store_bits(place, 0, bits))
            })
            .count()
    });
    for index in copied.unwrap_or(0)..count as usize {
        ctx.tick()?;
        let item = source.get(ctx, index)?;
        let bits = target.element().encode(ctx, &item)?;
        target.store(offset + index, bits);
    }
    Ok(Value::Undefined)
}

/// Copia entre dos arrays, que pueden estar en el mismo búfer.
fn copy(ctx: &mut Context, source: &View, count: usize, target: &View, at: usize) -> JsResult<()> {
    let element = target.element();
    if !source.shares_buffer(target) {
        element.convert_from(&mut target.part_mut(at, at + count), source.element(), &source.part(0, count));
        return Ok(());
    }
    if element.has_same_bytes(source.element()) {
        let (from, to) = (source.offset(), target.offset() + at * element.size());
        target.data().bytes_mut().copy_within(from..from + count * element.size(), to);
        return Ok(());
    }
    // Con tamaños distintos no hay un orden que valga: se parte de una copia.
    let reserved = ctx.reserve_bytes((count * source.element().size()) as u64)?;
    let original = source.part(0, count).to_vec();
    element.convert_from(&mut target.part_mut(at, at + count), source.element(), &original);
    drop(reserved);
    Ok(())
}

// ---------------------------------------------------------------------- ordenar

/// La función que compara, si la hay.
fn comparator(ctx: &mut Context, value: &Value) -> JsResult<Option<Object>> {
    match value {
        Value::Undefined => Ok(None),
        Value::Object(function) if function.is_callable() => Ok(Some(function.clone())),
        other => {
            let what = ctx.describe(other);
            Err(ctx.type_error(format!("The comparison function must be either a function or undefined: {what}")))
        }
    }
}

pub(super) fn sort(ctx: &mut Context, this: &Value, args: &[Value]) -> JsResult {
    let comparator = comparator(ctx, args.arg(0))?;
    let (object, view, length) = receiver(ctx, this, "sort")?;
    sort_view(ctx, &view, length, comparator.as_ref())?;
    Ok(Value::Object(object))
}

pub(super) fn to_sorted(ctx: &mut Context, this: &Value, args: &[Value]) -> JsResult {
    let comparator = comparator(ctx, args.arg(0))?;
    let (_, view, length) = receiver(ctx, this, "toSorted")?;
    let (target, output) = duplicate(ctx, &view, length)?;
    sort_view(ctx, &output, length, comparator.as_ref())?;
    Ok(Value::Object(target))
}

/// Un array nuevo del mismo tipo con los mismos elementos.
fn duplicate(ctx: &mut Context, view: &View, length: usize) -> JsResult<(Object, View)> {
    let (target, output) = allocate_plain(ctx, view.element(), length)?;
    output.part_mut(0, length).copy_from_slice(&view.part(0, length));
    Ok((target, output))
}

fn sort_view(ctx: &mut Context, view: &View, length: usize, comparator: Option<&Object>) -> JsResult<()> {
    if length < 2 {
        return Ok(());
    }
    let element = view.element();
    let Some(comparator) = comparator else {
        let reserved = ctx.reserve_bytes((length * element.size()) as u64)?;
        sort_numbers(&mut view.part_mut(0, length), element);
        drop(reserved);
        return Ok(());
    };
    let reserved = ctx.reserve_bytes(2 * (length * size_of::<Value>()) as u64)?;
    drop(reserved);
    let mut items: List<Value> = (0..length).map(|index| view.get(index)).collect::<Vec<_>>().into();
    let mut spare: List<Value> = items.to_vec().into();
    merge_sort(ctx, &mut spare, &mut items, comparator)?;
    // La función ha podido encoger el búfer: lo que ya no cabe se pierde.
    for (index, item) in items.iter().enumerate() {
        view.store(index, element.encode_plain(item).unwrap_or(0));
    }
    Ok(())
}

/// Ordena sin preguntar a nadie: por las claves de los elementos, que son enteros.
fn sort_numbers(bytes: &mut [u8], element: ElementType) {
    let size = element.size();
    let load = |item: &[u8]| element.sort_key(element.load_bits(item, 0).unwrap_or(0));
    let store = |place: &mut [u8], key: u64| element.store_bits(place, 0, element.bits_of_key(key));
    if size <= 2 {
        // Hay tan pocos valores que basta con contarlos.
        let mut counts = vec![0_usize; 1 << (8 * size)];
        bytes.chunks_exact(size).for_each(|item| counts[load(item) as usize] += 1);
        let keys = counts.iter().enumerate().flat_map(|(key, count)| std::iter::repeat_n(key as u64, *count));
        bytes.chunks_exact_mut(size).zip(keys).for_each(|(place, key)| _ = store(place, key));
    } else if size == 4 {
        let mut keys: Vec<u32> = bytes.chunks_exact(size).map(|item| load(item) as u32).collect();
        keys.sort_unstable();
        bytes.chunks_exact_mut(size).zip(keys).for_each(|(place, key)| _ = store(place, u64::from(key)));
    } else {
        let mut keys: Vec<u64> = bytes.chunks_exact(size).map(load).collect();
        keys.sort_unstable();
        bytes.chunks_exact_mut(size).zip(keys).for_each(|(place, key)| _ = store(place, key));
    }
}

/// Ordena por mezclas `target`, que al empezar es igual que `source`. Es la ordenación de V8 para estos arrays, que no es la de los
/// demás: se hacen las mismas comparaciones y en el mismo orden, que con una función incoherente cambia el resultado.
fn merge_sort(ctx: &mut Context, source: &mut [Value], target: &mut [Value], comparator: &Object) -> JsResult<()> {
    let middle = source.len() / 2;
    let (source_left, source_right) = source.split_at_mut(middle);
    let (target_left, target_right) = target.split_at_mut(middle);
    // En cada nivel se cambian los papeles, y así no hay que copiar nada.
    if source_left.len() > 1 {
        merge_sort(ctx, target_left, source_left, comparator)?;
    }
    if source_right.len() > 1 {
        merge_sort(ctx, target_right, source_right, comparator)?;
    }
    let (mut left, mut right) = (source_left.iter().peekable(), source_right.iter().peekable());
    for place in target.iter_mut() {
        let takes_left = match (left.peek(), right.peek()) {
            (Some(a), Some(b)) => {
                let args = [(*a).clone(), (*b).clone()];
                let order = comparator.call(ctx, &Value::Undefined, &args)?.to_number(ctx)?;
                // `NaN` cuenta como que son iguales.
                order <= 0.0 || order.is_nan()
            }
            (left, _) => left.is_some(),
        };
        let next = if takes_left { left.next() } else { right.next() };
        place.clone_from(next.expect("hay tantos sitios como elementos"));
    }
    Ok(())
}

// ---------------------------------------------------------------------- las versiones que no modifican

pub(super) fn to_reversed(ctx: &mut Context, this: &Value, _: &[Value]) -> JsResult {
    let (_, view, length) = receiver(ctx, this, "toReversed")?;
    let (target, output) = duplicate(ctx, &view, length)?;
    reverse_bytes(&mut output.part_mut(0, length), output.element());
    Ok(Value::Object(target))
}

pub(super) fn with(ctx: &mut Context, this: &Value, args: &[Value]) -> JsResult {
    let (_, view, length) = receiver(ctx, this, "with")?;
    let index = args.arg(0).to_integer(ctx)?;
    let index = if index < 0.0 { length as f64 + index } else { index };
    let element = view.element();
    let bits = element.encode(ctx, args.arg(1))?;
    // Convertir el valor ha podido encoger el búfer.
    if index < 0.0 || index >= view.len().unwrap_or(0) as f64 {
        return Err(ctx.range_error("Invalid typed array index"));
    }
    let (target, output) = allocate_plain(ctx, element, length)?;
    let left = view.len().unwrap_or(0);
    if left < length {
        let bits = missing_bits(ctx, element)?;
        element.fill(&mut output.part_mut(left, length), bits);
    }
    output.part_mut(0, left).copy_from_slice(&view.part(0, length));
    output.store(index as usize, bits);
    Ok(Value::Object(target))
}
