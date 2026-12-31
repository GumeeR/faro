//! `%TypedArray%` y los doce arrays con tipo.
//!
//! Los métodos trabajan con la [`View`] del array, no con sus propiedades. Todos siguen el mismo orden: comprobar que el array está dentro de
//! su búfer, convertir los argumentos y volver a mirar cuánto queda, porque esa conversión ha podido ejecutar JavaScript.

mod base64;
mod create;
mod iterate;
mod modify;
mod search;

use super::iterator::{ArrayWanted, iterate_array};
use super::species_of_binary;
use crate::binary::{ElementType, View};
use crate::convert::MAX_SAFE_INTEGER;
use crate::object::{Object, Property, new_typed_array};
use crate::shape::Attrs;
use crate::{Context, JsResult, NativeFn, Value};

/// Los constructores, en el orden de [`ElementType::ALL`].
const CONSTRUCTORS: [NativeFn; 12] = [
    create::construct::<0>,
    create::construct::<1>,
    create::construct::<2>,
    create::construct::<3>,
    create::construct::<4>,
    create::construct::<5>,
    create::construct::<6>,
    create::construct::<7>,
    create::construct::<8>,
    create::construct::<9>,
    create::construct::<10>,
    create::construct::<11>,
];

pub(super) fn install(ctx: &mut Context) {
    install_base(ctx);
    let realm = ctx.realm();
    let i = realm.intrinsics();
    for (element, construct) in ElementType::ALL.into_iter().zip(CONSTRUCTORS) {
        let (constructor, prototype) = (element.constructor(i), element.prototype()(i));
        prototype.set_raw_proto(Some(i.typed_array_prototype.clone()));
        ctx.install_constructor(constructor, prototype, element.array_name(), 3, construct);
        constructor.set_raw_proto(Some(i.typed_array.clone()));
        let size = Property::data(element.size(), Attrs::NONE);
        ctx.define(constructor).property("BYTES_PER_ELEMENT", size.clone());
        ctx.define(prototype).property("BYTES_PER_ELEMENT", size);
    }
    base64::install(ctx);
}

fn install_base(ctx: &mut Context) {
    let realm = ctx.realm();
    let i = realm.intrinsics();
    ctx.fill_constructor(&i.typed_array, "TypedArray", 0, |ctx, _, _| {
        Err(ctx.type_error("Abstract class TypedArray not directly constructable"))
    });
    ctx.define(&i.typed_array)
        .property("prototype", Property::data(&i.typed_array_prototype, Attrs::NONE))
        .method("of", 0, create::of)
        .method("from", 1, create::from);
    super::install_species(ctx, &i.typed_array);
    i.typed_array_prototype.set_raw_proto(Some(i.object_prototype.clone()));

    fn iterator(ctx: &mut Context, this: &Value, method: &str, wanted: ArrayWanted) -> JsResult {
        let (object, ..) = receiver(ctx, this, method)?;
        Ok(iterate_array(ctx, object, wanted))
    }
    ctx.fill_function(&i.typed_array_length, "get length".into(), 0, |ctx, this, _| {
        Ok(Value::from(any_view(ctx, this, "get TypedArray.prototype.length")?.len().unwrap_or(0)))
    });
    let length = Property::Accessor { get: Some(i.typed_array_length.clone()), set: None, attrs: Attrs::CONFIGURABLE };
    let names = ctx.names();
    let to_string = i.array_prototype.own(&names.to_string).expect("los arrays se instalan antes");
    ctx.define(&i.typed_array_prototype)
        .value("constructor", &i.typed_array)
        .getter("buffer", |ctx, this, _| {
            Ok(Value::from(any_view(ctx, this, "get %TypedArray%.prototype.buffer")?.buffer()))
        })
        .getter("byteLength", |ctx, this, _| {
            let view = any_view(ctx, this, "get TypedArray.prototype.byteLength")?;
            Ok(Value::from(view.len().unwrap_or(0) * view.element().size()))
        })
        .getter("byteOffset", |ctx, this, _| {
            let view = any_view(ctx, this, "get TypedArray.prototype.byteOffset")?;
            Ok(Value::from(view.len().map_or(0, |_| view.offset())))
        })
        .property("length", length)
        .method("entries", 0, |ctx, this, _| iterator(ctx, this, "entries", ArrayWanted::Entries))
        .method("keys", 0, |ctx, this, _| iterator(ctx, this, "keys", ArrayWanted::Keys))
        .method("values", 0, |ctx, this, _| iterator(ctx, this, "values", ArrayWanted::Values))
        .method("at", 1, search::at)
        .method("copyWithin", 2, modify::copy_within)
        .method("every", 1, |ctx, this, args| iterate::test(ctx, this, args, "every", false))
        .method("fill", 1, modify::fill)
        .method("filter", 1, iterate::filter)
        .method("find", 1, |ctx, this, args| iterate::find(ctx, this, args, "find", false).map(|found| found.1))
        .method("findIndex", 1, |ctx, this, args| {
            iterate::find(ctx, this, args, "findIndex", false).map(|found| found.0)
        })
        .method("findLast", 1, |ctx, this, args| iterate::find(ctx, this, args, "findLast", true).map(|found| found.1))
        .method("findLastIndex", 1, |ctx, this, args| {
            iterate::find(ctx, this, args, "findLastIndex", true).map(|found| found.0)
        })
        .method("forEach", 1, iterate::for_each)
        .method("includes", 1, search::includes)
        .method("indexOf", 1, search::index_of)
        .method("join", 1, search::join)
        .method("lastIndexOf", 1, search::last_index_of)
        .method("map", 1, iterate::map)
        .method("reverse", 0, modify::reverse)
        .method("reduce", 1, |ctx, this, args| iterate::reduce(ctx, this, args, "reduce", false))
        .method("reduceRight", 1, |ctx, this, args| iterate::reduce(ctx, this, args, "reduceRight", true))
        .method("set", 1, modify::set)
        .method("slice", 2, create::slice)
        .method("some", 1, |ctx, this, args| iterate::test(ctx, this, args, "some", true))
        .method("sort", 1, modify::sort)
        .method("subarray", 2, create::subarray)
        .method("toReversed", 0, modify::to_reversed)
        .method("toSorted", 1, modify::to_sorted)
        .method("with", 2, modify::with)
        .method("toLocaleString", 0, search::to_locale_string)
        .property("toString", to_string)
        .getter(&names.symbol_to_string_tag, |_, this, _| {
            Ok(Value::from(this.as_object().and_then(Object::element_type).map(ElementType::array_name)))
        })
        .alias(&names.symbol_iterator, "values");
}

/// Métodos que V8 nombra en el error de llamarlos sobre otra cosa. De los demás solo dice que no es un array con tipo.
const NAMED_IN_ERRORS: [&str; 8] =
    ["at", "join", "slice", "sort", "subarray", "toReversed", "toSorted", "toLocaleString"];

/// La vista de `this`, esté o no dentro de su búfer.
fn any_view(ctx: &mut Context, this: &Value, method: &str) -> JsResult<View> {
    match this.as_object().and_then(Object::owned_view) {
        Some(view) => Ok(view),
        None => {
            let what = ctx.describe(this);
            Err(ctx.type_error(format!("Method {method} called on incompatible receiver {what}")))
        }
    }
}

/// `ValidateTypedArray` con `this`: el array, su vista y cuántos elementos tiene. `method` va sin `%TypedArray%.prototype`.
fn receiver(ctx: &mut Context, this: &Value, method: &str) -> JsResult<(Object, View, usize)> {
    let Some((object, view)) = this.as_object().and_then(|object| Some((object, object.owned_view()?))) else {
        if NAMED_IN_ERRORS.contains(&method) {
            return any_view(ctx, this, &format!("%TypedArray%.prototype.{method}")).map(|_| unreachable!());
        }
        return Err(ctx.type_error("this is not a typed array."));
    };
    let length = match method {
        // De estos dos, V8 lo dice de otra manera.
        "reduce" | "keys" => view.len().ok_or_else(|| {
            ctx.type_error(format!("Cannot perform %TypedArray%.prototype.{method} on a detached ArrayBuffer"))
        })?,
        _ => current_length(ctx, &view, method)?,
    };
    Ok((object.clone(), view, length))
}

/// Cuántos elementos quedan, o un error si el array se ha salido de su búfer.
fn current_length(ctx: &mut Context, view: &View, method: &str) -> JsResult<usize> {
    view.len().ok_or_else(|| {
        let where_ = "on a detached or out-of-bounds ArrayBuffer";
        ctx.type_error(format!("Cannot perform %TypedArray%.prototype.{method} {where_}"))
    })
}

/// Igual, después de convertir los argumentos.
fn remaining_length(ctx: &mut Context, view: &View, method: &str) -> JsResult<usize> {
    view.len().ok_or_else(|| {
        let why = if view.data().is_detached() { "on a detached" } else { "out-of-bounds of the" };
        ctx.type_error(format!("Cannot perform %TypedArray%.prototype.{method} {why} ArrayBuffer"))
    })
}

/// Lo que da leer un elemento que ya no existe y volver a guardarlo: `NaN` si es un número.
///
/// # Errors
///
/// Un `TypeError` si es un `BigInt`.
fn missing_bits(ctx: &mut Context, element: ElementType) -> JsResult<u64> {
    element.encode(ctx, &Value::Undefined)
}

fn mixed_types(ctx: &mut Context) -> Value {
    ctx.type_error("Cannot mix BigInt and other types, use explicit conversions")
}

/// `AllocateTypedArray` con una longitud: un array a cero sobre un búfer suyo.
fn allocate(ctx: &mut Context, element: ElementType, length: u64, proto: &Object) -> JsResult<Object> {
    let bytes = length.saturating_mul(element.size() as u64);
    if bytes > MAX_SAFE_INTEGER as u64 {
        return Err(ctx.range_error(format!("Invalid typed array length: {length}")));
    }
    let bytes = ctx.zeroed(bytes)?;
    let object = ctx.new_typed_array(element, bytes);
    let view = object.owned_view().expect("se acaba de crear con ella");
    Ok(new_typed_array(ctx.heap(), proto, view))
}

/// Un array corriente de este tipo, del mundo actual.
fn allocate_plain(ctx: &mut Context, element: ElementType, length: usize) -> JsResult<(Object, View)> {
    let bytes = ctx.zeroed(length as u64 * element.size() as u64)?;
    let object = ctx.new_typed_array(element, bytes);
    let view = object.owned_view().expect("se acaba de crear con ella");
    Ok((object, view))
}

/// `TypedArrayCreateFromConstructor`: lo que da un constructor cualquiera, si es un array con tipo en el que caben `length` elementos.
fn create_with(
    ctx: &mut Context,
    constructor: &Object,
    args: &[Value],
    length: Option<usize>,
    method: &str,
) -> JsResult<(Object, View)> {
    let object = constructor.construct(ctx, args)?;
    let Some(view) = object.owned_view() else {
        let what = ctx.describe(&Value::Object(object));
        return Err(ctx.type_error(format!("Method {method} called on incompatible receiver {what}")));
    };
    let Some(actual) = view.len() else {
        return Err(ctx.type_error(format!("Cannot perform {method} on a detached or out-of-bounds ArrayBuffer")));
    };
    if length.is_some_and(|length| actual < length) {
        return Err(ctx.type_error("Derived TypedArray constructor created an array which was too small"));
    }
    Ok((object, view))
}

/// El constructor que debe crear lo que salga de `object`, o `None` si es el de su tipo.
fn species(ctx: &mut Context, object: &Object, element: ElementType) -> JsResult<Option<Object>> {
    let realm = ctx.realm();
    species_of_binary(ctx, object, element.constructor(realm.intrinsics()))
}

/// `TypedArraySpeciesCreate` con una longitud.
fn create_species(
    ctx: &mut Context,
    object: &Object,
    element: ElementType,
    length: usize,
    method: &str,
) -> JsResult<(Object, View)> {
    let Some(constructor) = species(ctx, object, element)? else { return allocate_plain(ctx, element, length) };
    let args = [Value::from(length)];
    let method = format!("%TypedArray%.prototype.{method}");
    create_with(ctx, &constructor, &args, Some(length), &method)
}

/// La función de un argumento, si la hay.
fn optional_callback(ctx: &mut Context, value: &Value) -> JsResult<Option<Object>> {
    match value {
        Value::Undefined => Ok(None),
        Value::Object(function) if function.is_callable() => Ok(Some(function.clone())),
        other => Err(ctx.not_a_function(other)),
    }
}

/// Escribe en un array que ha podido crear el programa, con la conversión que toque.
fn put(ctx: &mut Context, view: &View, index: usize, value: &Value) -> JsResult<()> {
    let bits = view.element().encode(ctx, value)?;
    view.store(index, bits);
    Ok(())
}
