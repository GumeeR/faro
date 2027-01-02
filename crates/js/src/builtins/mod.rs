//! Los objetos predefinidos, uno por archivo.
//!
//! Todos siguen la misma pauta: una función `install` que define los miembros con [`Context::define`], en el orden en que los
//! enumera V8, y debajo una función de Rust por cada uno. Los objetos que el motor necesita encontrar siempre, aunque el
//! programa cambie los globales, están en [`Intrinsics`](crate::realm::Intrinsics): existen vacíos desde el principio y aquí
//! se llenan.

mod array;
mod atomics;
mod bigint;
mod boolean;
mod buffer;
pub(crate) mod console;
mod data_view;
mod date;
pub(crate) mod error;
pub(crate) mod function;
mod generator;
mod global;
mod intl;
pub(crate) mod iterator;
pub(crate) mod json;
mod locale;
pub(crate) mod map;
mod math;
mod number;
mod object;
pub(crate) mod promise;
mod proxy;
pub(crate) mod reflect;
pub(crate) mod regexp;
pub(crate) mod set;
mod sort;
mod string;
mod symbol;
mod table;
pub(crate) mod typed;
pub(crate) mod weak;

use std::rc::Rc;

use crate::object::{NativeData, Object};
use crate::{Context, Forker, JsResult, Trace, Tracer, Value};

/// Llena un mundo recién creado.
pub(crate) fn install(ctx: &mut Context) {
    // `Function.prototype` va antes que ninguna función: todas heredan de él.
    function::install_prototype(ctx);
    object::install(ctx);
    function::install(ctx);
    error::install(ctx);
    iterator::install(ctx);
    generator::install(ctx);
    array::install(ctx);
    string::install(ctx);
    regexp::install(ctx);
    number::install(ctx);
    boolean::install(ctx);
    symbol::install(ctx);
    bigint::install(ctx);
    math::install(ctx);
    date::install(ctx);
    promise::install(ctx);
    map::install(ctx);
    set::install(ctx);
    weak::install(ctx);
    buffer::install(ctx);
    atomics::install(ctx);
    typed::install(ctx);
    data_view::install(ctx);
    json::install(ctx);
    proxy::install(ctx);
    reflect::install(ctx);
    intl::install(ctx);
    global::install(ctx);
    console::install(ctx);
    buffer::install_shared(ctx);
}

/// Primitivo metido en un objeto, como `new Number(1)`.
pub(crate) struct Wrapper(pub(crate) Value);

impl Trace for Wrapper {
    fn trace(&self, tracer: &mut Tracer<'_>) {
        self.0.trace(tracer);
    }
}

impl NativeData for Wrapper {
    fn class_name(&self) -> &'static str {
        match self.0 {
            Value::String(_) => "String",
            Value::Bool(_) => "Boolean",
            Value::Symbol(_) => "Symbol",
            Value::BigInt(_) => "BigInt",
            _ => "Number",
        }
    }

    fn fork(&self, forker: &mut Forker) -> Option<Rc<dyn NativeData>> {
        Some(Rc::new(Wrapper(forker.value(&self.0))))
    }
}

/// El primitivo que es `this`, o el que lleva dentro si es un objeto que lo envuelve.
fn unwrap_primitive(this: &Value) -> Value {
    match this {
        Value::Object(object) => object.data::<Wrapper>().map_or(Value::Undefined, |wrapper| wrapper.0.clone()),
        _ => this.clone(),
    }
}

/// Posición que puede contar desde el final: `-1` es la última. Se queda dentro de `0..=length`.
fn relative_index(ctx: &mut Context, value: &Value, length: u64, default: u64) -> JsResult<u64> {
    if value.is_undefined() {
        return Ok(default);
    }
    let n = value.to_integer(ctx)?;
    Ok(if n < 0.0 { (length as f64 + n).max(0.0) as u64 } else { n.min(length as f64) as u64 })
}

/// `Constructor[Symbol.species]`: qué constructor usan sus métodos para crear el resultado.
fn install_species(ctx: &mut Context, constructor: &Object) {
    let key = ctx.names().symbol_species.clone();
    ctx.define(constructor).getter(&key, |_, this, _| Ok(this.clone()));
}

/// `SpeciesConstructor`: el constructor que debe crear los objetos derivados de `object`, o `None` si es el de siempre.
fn species_constructor(ctx: &mut Context, object: &Object, default: &Object) -> JsResult<Option<Object>> {
    let names = ctx.names();
    let constructor = match object.get(ctx, &names.constructor)? {
        Value::Undefined => return Ok(None),
        Value::Object(constructor) => constructor,
        _ => return Err(ctx.type_error("The .constructor property is not an object")),
    };
    species_of(ctx, &constructor, default)
}

/// Lo mismo para los búferes y los arrays con tipo, que en V8 dan otro mensaje.
fn species_of_binary(ctx: &mut Context, object: &Object, default: &Object) -> JsResult<Option<Object>> {
    let key = ctx.names().constructor.clone();
    match object.get(ctx, &key)? {
        Value::Undefined => Ok(None),
        Value::Object(constructor) => species_of(ctx, &constructor, default),
        _ => Err(ctx.type_error("The .constructor property is not an object")),
    }
}

/// Lo mismo, cuando ya se sabe cuál es su `constructor`.
fn species_of(ctx: &mut Context, constructor: &Object, default: &Object) -> JsResult<Option<Object>> {
    let key = ctx.names().symbol_species.clone();
    match constructor.get(ctx, &key)? {
        Value::Undefined | Value::Null => Ok(None),
        Value::Object(species) if species == *default => Ok(None),
        Value::Object(species) if species.is_constructor() => Ok(Some(species)),
        _ => Err(ctx.type_error("object.constructor[Symbol.species] is not a constructor")),
    }
}
