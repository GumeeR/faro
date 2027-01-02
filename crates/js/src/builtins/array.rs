//! `Array`.
//!
//! Casi todos los métodos valen para cualquier objeto con `length`, y así están escritos: leen y escriben propiedades. Los que
//! más se usan tienen además un atajo para los arrays corrientes, que trabaja directamente con su lista de elementos.

mod create;
mod iterate;
mod modify;

use super::iterator::{ArrayWanted, iterate_array};
use super::{relative_index, sort};
use crate::memory::List;
use crate::object::{Flags, Object, Property};
use crate::shape::Attrs;
use crate::string::StringBuilder;
use crate::{Args, Context, JsResult, JsString, Value};

/// Mayor longitud de un objeto que se trata como un array.
const MAX_LENGTH: u64 = (1 << 53) - 1;

pub(super) fn install(ctx: &mut Context) {
    let realm = ctx.realm();
    let intrinsics = realm.intrinsics();
    ctx.install_constructor(&intrinsics.array, &intrinsics.array_prototype, "Array", 1, create::construct);
    // No llama a nadie: en una traza no aporta nada.
    intrinsics.array.set_flag(Flags::UNTRACED);
    ctx.define(&intrinsics.array)
        .method("isArray", 1, |ctx, _, args| ctx.is_array(args.arg(0)).map(Value::Bool))
        .method("from", 1, create::from)
        .method("fromAsync", 1, create::from_async)
        .method("of", 0, create::of);
    super::install_species(ctx, &intrinsics.array);
    let names = ctx.names();
    ctx.define(&intrinsics.array_prototype)
        .method("at", 1, at)
        .method("concat", 1, create::concat)
        .method("copyWithin", 2, modify::copy_within)
        .method("fill", 1, modify::fill)
        .method("find", 1, |ctx, this, args| iterate::find(ctx, this, args, "find", false).map(|found| found.1))
        .method("findIndex", 1, |ctx, this, args| {
            iterate::find(ctx, this, args, "findIndex", false).map(|found| found.0)
        })
        .method("findLast", 1, |ctx, this, args| iterate::find(ctx, this, args, "findLast", true).map(|found| found.1))
        .method("findLastIndex", 1, |ctx, this, args| {
            iterate::find(ctx, this, args, "findLastIndex", true).map(|found| found.0)
        })
        .method("lastIndexOf", 1, last_index_of)
        .method("pop", 0, modify::pop)
        .method("push", 1, modify::push)
        .method("reverse", 0, modify::reverse)
        .method("shift", 0, modify::shift)
        .method("unshift", 1, modify::unshift)
        .method("slice", 2, create::slice)
        .method("sort", 1, modify::sort)
        .method("splice", 2, modify::splice)
        .method("includes", 1, includes)
        .method("indexOf", 1, index_of)
        .method("join", 1, |ctx, this, args| {
            let (object, length) = receiver(ctx, this)?;
            let separator = match args.arg(0) {
                Value::Undefined => JsString::from_latin1(b","),
                other => other.to_js_string(ctx)?,
            };
            join(ctx, &object, length, &separator, None)
        })
        .method("keys", 0, |ctx, this, _| {
            let object = this.to_object(ctx)?;
            Ok(iterate_array(ctx, object, ArrayWanted::Keys))
        })
        .method("entries", 0, |ctx, this, _| {
            let object = this.to_object(ctx)?;
            Ok(iterate_array(ctx, object, ArrayWanted::Entries))
        })
        .intrinsic("values", &intrinsics.array_values, 0, |ctx, this, _| {
            let object = this.to_object(ctx)?;
            Ok(iterate_array(ctx, object, ArrayWanted::Values))
        })
        .method("forEach", 1, iterate::for_each)
        .method("filter", 1, iterate::filter)
        .method("flat", 0, create::flat)
        .method("flatMap", 1, create::flat_map)
        .method("map", 1, iterate::map)
        .method("every", 1, |ctx, this, args| iterate::test(ctx, this, args, "every", false))
        .method("some", 1, |ctx, this, args| iterate::test(ctx, this, args, "some", true))
        .method("reduce", 1, |ctx, this, args| iterate::reduce(ctx, this, args, "reduce", false))
        .method("reduceRight", 1, |ctx, this, args| iterate::reduce(ctx, this, args, "reduceRight", true))
        .method("toReversed", 0, create::to_reversed)
        .method("toSorted", 1, create::to_sorted)
        .method("toSpliced", 2, create::to_spliced)
        .method("with", 2, create::with)
        .method("toLocaleString", 0, |ctx, this, args| {
            let (object, length) = receiver(ctx, this)?;
            let localized = Some([args.arg(0).clone(), args.arg(1).clone()]);
            join(ctx, &object, length, &JsString::from_latin1(b","), localized)
        })
        .method("toString", 0, to_string)
        .alias(&names.symbol_iterator, "values");
    let hidden = ctx.new_object_with_proto(None);
    for name in [
        "at",
        "copyWithin",
        "entries",
        "fill",
        "find",
        "findIndex",
        "findLast",
        "findLastIndex",
        "flat",
        "flatMap",
        "includes",
        "keys",
        "toReversed",
        "toSorted",
        "toSpliced",
        "values",
    ] {
        ctx.define(&hidden).property(name, Property::data(true, Attrs::ALL));
    }
    ctx.define(&intrinsics.array_prototype)
        .property(&names.symbol_unscopables, Property::data(hidden, Attrs::READONLY));
}

/// `this` como objeto, y su longitud.
fn receiver(ctx: &mut Context, this: &Value) -> JsResult<(Object, u64)> {
    let object = this.to_object(ctx)?;
    let length = ctx.length_of(&object)?;
    Ok((object, length))
}

/// Igual, para los métodos que en V8 dicen su nombre si `this` no es nada.
fn named_receiver(ctx: &mut Context, this: &Value, method: &str) -> JsResult<(Object, u64)> {
    if this.is_nullish() {
        return Err(ctx.type_error(format!("Array.prototype.{method} called on null or undefined")));
    }
    receiver(ctx, this)
}

/// `Get(object, index)`
#[inline]
fn get(ctx: &mut Context, object: &Object, index: u64) -> JsResult {
    if let Some(value) = dense_element(object, index) {
        return Ok(value);
    }
    ctx.tick()?;
    object.get(ctx, index)
}

/// El elemento `index`, o `None` si es un hueco.
#[inline]
fn element(ctx: &mut Context, object: &Object, index: u64) -> JsResult<Option<Value>> {
    if let Some(value) = dense_element(object, index) {
        return Ok(Some(value));
    }
    ctx.tick()?;
    let key = ctx.heap().index_key(index);
    if object.has_property(ctx, &key)? { object.get(ctx, &key).map(Some) } else { Ok(None) }
}

/// Recorrido de los elementos que existen, hacia delante o hacia atrás.
struct Walk {
    from: u64,
    to: u64,
    backwards: bool,
}

impl Walk {
    fn forward(from: u64, to: u64) -> Walk {
        Walk { from, to, backwards: false }
    }

    fn backward(to: u64) -> Walk {
        Walk { from: 0, to, backwards: true }
    }

    /// El siguiente, con su índice. Lo que cambie en el array durante el recorrido se ve, como manda la norma.
    // Dentro de cada bucle siempre: si no, unas veces lo está y otras no, según lo que haya cambiado en otro sitio, y se nota.
    #[inline(always)]
    fn next(&mut self, ctx: &mut Context, object: &Object) -> JsResult<Option<(u64, Value)>> {
        while self.from < self.to {
            let index = if self.backwards { self.to - 1 } else { self.from };
            match self.backwards {
                true => self.to = index,
                false => self.from = index + 1,
            }
            if let Some(item) = element(ctx, object, index)? {
                return Ok(Some((index, item)));
            }
            match self.backwards {
                true => self.to = object.end_of_stored(self.to),
                false => self.from = object.next_stored(self.from),
            }
        }
        Ok(None)
    }
}

#[inline]
fn dense_element(object: &Object, index: u64) -> Option<Value> {
    object.dense_element(u32::try_from(index).ok()?)
}

/// Escribe un elemento, o lo borra si no hay nada que escribir.
fn put(ctx: &mut Context, object: &Object, index: u64, value: Option<Value>) -> JsResult<()> {
    match value {
        Some(value) => object.set(ctx, index, value),
        None => object.delete_property_or_throw(ctx, index),
    }
}

fn set_length(ctx: &mut Context, object: &Object, length: u64) -> JsResult<()> {
    let key = ctx.names().length.clone();
    object.set(ctx, &key, Value::number(length as f64))
}

fn at(ctx: &mut Context, this: &Value, args: &[Value]) -> JsResult {
    let (object, length) = receiver(ctx, this)?;
    let index = args.arg(0).to_integer(ctx)?;
    let index = if index < 0.0 { length as f64 + index } else { index };
    if index < 0.0 || index >= length as f64 { Ok(Value::Undefined) } else { get(ctx, &object, index as u64) }
}

/// Falso si, al convertir los argumentos, alguien ha cambiado el tamaño de un array que medía `length`.
fn is_unchanged(items: &[Value], length: u64) -> bool {
    items.len() as u64 == length
}

fn index_of(ctx: &mut Context, this: &Value, args: &[Value]) -> JsResult {
    let (object, length) = named_receiver(ctx, this, "indexOf")?;
    let (wanted, start) = (args.arg(0), relative_index(ctx, args.arg(1), length, 0)?);
    let found = object.with_elements(|items| {
        let position = || items.iter().enumerate().skip(start as usize).find(|(_, item)| item.strict_equals(wanted));
        is_unchanged(items, length).then(|| position().map(|(at, _)| at))
    });
    if let Some(Some(found)) = found {
        return Ok(found.map_or(Value::Int(-1), Value::from));
    }
    let mut walk = Walk::forward(start, length);
    while let Some((index, item)) = walk.next(ctx, &object)? {
        if item.strict_equals(wanted) {
            return Ok(Value::number(index as f64));
        }
    }
    Ok(Value::Int(-1))
}

fn last_index_of(ctx: &mut Context, this: &Value, args: &[Value]) -> JsResult {
    let (object, length) = receiver(ctx, this)?;
    // Aquí un `undefined` explícito es un 0, no «desde el final».
    let end = match args.get(1) {
        None => length,
        Some(from) => {
            let from = from.to_integer(ctx)?;
            if from < 0.0 {
                (length as f64 + from + 1.0).max(0.0) as u64
            } else {
                (from + 1.0).min(length as f64) as u64
            }
        }
    };
    let mut walk = Walk::backward(end);
    while let Some((index, item)) = walk.next(ctx, &object)? {
        if item.strict_equals(args.arg(0)) {
            return Ok(Value::number(index as f64));
        }
    }
    Ok(Value::Int(-1))
}

fn includes(ctx: &mut Context, this: &Value, args: &[Value]) -> JsResult {
    let (object, length) = receiver(ctx, this)?;
    let (wanted, start) = (args.arg(0), relative_index(ctx, args.arg(1), length, 0)?);
    let matches = |item: &Value| item.same_value_zero(wanted) || (item.is_empty_marker() && wanted.is_undefined());
    let found = object
        .with_elements(|items| is_unchanged(items, length).then(|| items.iter().skip(start as usize).any(matches)));
    if let Some(Some(found)) = found {
        return Ok(Value::Bool(found));
    }
    for index in start..length {
        if get(ctx, &object, index)?.same_value_zero(wanted) {
            return Ok(Value::Bool(true));
        }
    }
    Ok(Value::Bool(false))
}

/// Une los elementos. Con `localized`, los argumentos de `toLocaleString`, cada uno se escribe con el suyo. Un array que se contiene a sí mismo aporta un texto vacío.
fn join(
    ctx: &mut Context,
    object: &Object,
    length: u64,
    separator: &JsString,
    localized: Option<[Value; 2]>,
) -> JsResult {
    // Si solo con los separadores ya no cabe, no hace falta mirar los elementos.
    if length.saturating_sub(1).saturating_mul(separator.len() as u64) > JsString::MAX_LENGTH as u64 {
        return Err(ctx.string_too_long());
    }
    if ctx.joining.contains(object) {
        return Ok(Value::from(JsString::empty()));
    }
    ctx.check_native_stack()?;
    ctx.joining.enter(object, ());
    let result = join_items(ctx, object, length, separator, localized.as_ref());
    ctx.joining.leave();
    ctx.finish_string(result?).map(Value::String)
}

fn join_items(
    ctx: &mut Context,
    object: &Object,
    length: u64,
    separator: &JsString,
    localized: Option<&[Value; 2]>,
) -> JsResult<StringBuilder> {
    let mut out = StringBuilder::new();
    for index in 0..length {
        if index > 0 {
            out.push_js(separator);
        }
        if out.is_full() {
            break;
        }
        let item = get(ctx, object, index)?;
        if item.is_nullish() {
            continue;
        }
        let text = if let Some(args) = localized {
            let method = ctx.get_value(&item, &ctx.heap().key_from_str("toLocaleString"))?;
            ctx.callable(&method)?.call(ctx, &item, args)?.to_js_string(ctx)?
        } else {
            item.to_js_string(ctx)?
        };
        out.push_js(&text);
    }
    Ok(out)
}

fn to_string(ctx: &mut Context, this: &Value, _: &[Value]) -> JsResult {
    let object = this.to_object(ctx)?;
    let key = ctx.names().join.clone();
    let this = Value::Object(object.clone());
    match object.get(ctx, &key)? {
        Value::Object(join) if join.is_callable() => join.call(ctx, &this, &[]),
        _ => {
            let method = ctx.realm().intrinsics().object_to_string.clone();
            method.call(ctx, &this, &[])
        }
    }
}

/// `SortCompare`. Sin función, compara los textos.
fn compare(ctx: &mut Context, comparator: Option<&Object>, a: &Value, b: &Value) -> JsResult<f64> {
    match comparator {
        Some(comparator) => {
            let order = comparator.call(ctx, &Value::Undefined, &[a.clone(), b.clone()])?.to_number(ctx)?;
            Ok(if order.is_nan() { 0.0 } else { order })
        }
        None => {
            let (a, b) = (a.to_js_string(ctx)?, b.to_js_string(ctx)?);
            Ok(f64::from(a.cmp(&b) as i8))
        }
    }
}

/// `SortIndexedProperties`, con los valores ya leídos. `undefined` va siempre al final, sin preguntar a la función.
fn sort_values(
    ctx: &mut Context,
    items: Vec<Value>,
    comparator: Option<&Object>,
    short: sort::Short,
) -> JsResult<Vec<Value>> {
    let total = items.len();
    // La función que compara puede volver a ordenar, y así muchas veces: lo que se está ordenando tiene que contar.
    let items: Vec<Value> = items.into_iter().filter(|item| !item.is_undefined()).collect();
    let mut items = List::from(items);
    if comparator.is_none() && items.iter().all(|item| !matches!(item, Value::Object(_) | Value::Symbol(_))) {
        // Convertir un primitivo en texto no tiene efectos: basta con hacerlo una vez.
        let mut keyed: Vec<(JsString, Value)> =
            items.take().into_iter().map(|value| (value.primitive_to_string(), value)).collect();
        keyed.sort_by(|a, b| a.0.cmp(&b.0));
        items.extend(keyed.into_iter().map(|(_, value)| value));
    } else {
        let mut order = List::from((0..items.len() as sort::Item).collect::<Vec<_>>());
        let by_value = &mut |ctx: &mut Context, a, b| compare(ctx, comparator, &items[a as usize], &items[b as usize]);
        sort::sort(ctx, &mut order, short, by_value)?;
        let sorted: Vec<Value> = order.iter().map(|&at| items[at as usize].clone()).collect();
        items = sorted.into();
    }
    let mut items = items.take();
    items.resize(total, Value::Undefined);
    Ok(items)
}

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
