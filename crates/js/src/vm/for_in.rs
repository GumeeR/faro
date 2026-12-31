//! `for…in`.
//!
//! Al empezar se apuntan los nombres enumerables del objeto y de sus prototipos, y en cada vuelta solo se comprueba que el
//! nombre siga ahí. La norma deja a cada motor decidir qué pasa con lo que se añade durante el recorrido; esto es lo que
//! hacen V8 y los demás: no sale.

use faro_base::hash::HashSet;
use std::cell::RefCell;

use crate::key::PropertyKey;
use crate::object::{NativeData, Object, ProxyData};
use crate::{Context, JsResult, Trace, Tracer, Value};

/// Prototipos que se recorren como mucho. Solo un `Proxy` puede fabricar una cadena que no acabe.
const MAX_LEVELS: usize = 100_000;

/// Un recorrido en marcha.
struct ForIn {
    object: Object,
    names: RefCell<std::vec::IntoIter<PropertyKey>>,
}

impl Trace for ForIn {
    fn trace(&self, tracer: &mut Tracer<'_>) {
        self.object.trace(tracer);
    }
}

impl NativeData for ForIn {
    fn class_name(&self) -> &'static str {
        "ForInIterator"
    }
}

/// Un nombre y si es enumerable.
type Name = (PropertyKey, bool);

/// Prepara el recorrido de `value`.
pub(super) fn start(ctx: &mut Context, value: &Value) -> JsResult {
    // `for (x in null)` no da ninguna vuelta.
    if value.is_nullish() {
        return Ok(Value::Undefined);
    }
    let object = value.to_object(ctx)?;
    let mut levels = Vec::new();
    let mut holder = Some(object.clone());
    while let Some(current) = holder {
        ctx.tick()?;
        if levels.len() == MAX_LEVELS {
            return Err(ctx.stack_overflow());
        }
        levels.push(own_names(ctx, &current)?);
        holder = current.prototype(ctx)?;
    }
    let names = RefCell::new(merge(levels).into_iter());
    Ok(Value::Object(ctx.new_object_with_data(ForIn { object, names })))
}

/// El siguiente nombre, o `None` si no quedan.
pub(super) fn next(ctx: &mut Context, iterator: &Value) -> JsResult<Option<Value>> {
    let Some(data) = iterator.as_object().and_then(Object::data::<ForIn>) else { return Ok(None) };
    loop {
        let name = data.names.borrow_mut().next();
        let Some(name) = name else { return Ok(None) };
        if is_still_there(ctx, &data.object, &name)? {
            return Ok(Some(name.to_value()));
        }
    }
}

fn own_names(ctx: &mut Context, object: &Object) -> JsResult<Vec<Name>> {
    // A un `Proxy` se le pregunta por cada nombre al llegar a él, no ahora.
    let is_proxy = object.is::<ProxyData>();
    let mut names = Vec::new();
    for key in object.own_keys(ctx)? {
        if key.is_symbol() {
            continue;
        }
        let is_enumerable = is_proxy || object.own_property(ctx, &key)?.is_some_and(|p| p.attrs().is_enumerable());
        names.push((key, is_enumerable));
    }
    Ok(names)
}

/// Junta los nombres de todos los niveles. Cada uno sale una vez, y el que no es enumerable tapa a los iguales de más arriba.
fn merge(levels: Vec<Vec<Name>>) -> Vec<PropertyKey> {
    // Los prototipos corrientes no tienen nada enumerable: casi nunca hay que buscar repetidos.
    let has_inherited = levels.iter().skip(1).flatten().any(|(_, is_enumerable)| *is_enumerable);
    let mut seen = HashSet::default();
    let mut merged = Vec::new();
    for (key, is_enumerable) in levels.into_iter().flatten() {
        let is_new = !has_inherited || seen.insert(key.clone());
        if is_enumerable && is_new {
            merged.push(key);
        }
    }
    merged
}

fn is_still_there(ctx: &mut Context, object: &Object, name: &PropertyKey) -> JsResult<bool> {
    let mut holder = Some(object.clone());
    while let Some(current) = holder {
        ctx.tick()?;
        if let Some(property) = current.own_property(ctx, name)? {
            return Ok(!current.is::<ProxyData>() || property.attrs().is_enumerable());
        }
        holder = current.prototype(ctx)?;
    }
    Ok(false)
}
