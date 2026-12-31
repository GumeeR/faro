//! Objetos del anfitrión con acceso por índice o por nombre, como `NodeList`, `dataset` o `localStorage`.
//!
//! Son lo que Web IDL llama *legacy platform objects*, y aquí están sus algoritmos: quien define la clase solo dice cómo
//! se lee y se escribe un elemento.

use super::internal::{ordinary_delete, ordinary_set};
use super::{InternalMethods, Kind, NativeData, Object, Property, PropertyDescriptor};
use crate::key::PropertyKey;
use crate::shape::Attrs;
use crate::{Context, JsResult, JsString, Value};

/// Acceso por índice: `lista[0]`. Los índices válidos son siempre `0..length`.
pub struct IndexedAccess {
    /// Cuántos elementos hay.
    pub length: fn(&mut Context, &Object) -> JsResult<u32>,
    /// El elemento de un índice válido.
    pub get: fn(&mut Context, &Object, u32) -> JsResult,
    /// Escribe un elemento; el índice puede no existir aún. Sin ella, son de solo lectura.
    pub set: Option<fn(&mut Context, &Object, u32, &Value) -> JsResult<()>>,
}

/// Acceso por nombre: `dataset.color`. Las propiedades del objeto y de sus prototipos tienen preferencia, salvo que
/// [`overrides`](NamedAccess::overrides) diga lo contrario.
pub struct NamedAccess {
    /// Nombres que existen, en el orden en que se enumeran.
    pub names: fn(&mut Context, &Object) -> JsResult<Vec<JsString>>,
    /// El valor de un nombre, o `None` si no existe.
    pub get: fn(&mut Context, &Object, &JsString) -> JsResult<Option<Value>>,
    /// Escribe un nombre, exista o no. Sin ella, son de solo lectura.
    pub set: Option<fn(&mut Context, &Object, &JsString, &Value) -> JsResult<()>>,
    /// Nombres que atiende `set`. Los demás se escriben como en un objeto corriente: con el `set` que hereden o creando una propiedad.
    pub handles: fn(&JsString) -> bool,
    /// Borra un nombre que existe. Sin ella, no se pueden borrar.
    pub delete: Option<fn(&mut Context, &Object, &JsString) -> JsResult<()>>,
    /// Tapan a las propiedades del prototipo: `[LegacyOverrideBuiltIns]`.
    pub overrides: bool,
    /// Aparecen al enumerar. Es falso con `[LegacyUnenumerableNamedProperties]`.
    pub enumerable: bool,
}

/// Tabla de los objetos cuyos datos tienen acceso por índice o por nombre.
pub(crate) static HOST_METHODS: InternalMethods = InternalMethods {
    prevent_extensions: |_, _| Ok(false),
    get_own_property: |ctx, object, key| ctx.at_home(object, |ctx| own_property(ctx, object, key, false)),
    define_own_property: |ctx, object, key, desc| {
        ctx.at_home(object, |ctx| define_own_property(ctx, object, key, desc))
    },
    set: |ctx, object, key, value, receiver| ctx.at_home(object, |ctx| set(ctx, object, key, value, receiver)),
    delete: |ctx, object, key| ctx.at_home(object, |ctx| delete(ctx, object, key)),
    own_keys: |ctx, object| ctx.at_home(object, |ctx| own_keys(ctx, object)),
    ..InternalMethods::ORDINARY
};

struct Access {
    indexed: Option<&'static IndexedAccess>,
    named: Option<&'static NamedAccess>,
}

fn access(object: &Object) -> Access {
    match &*object.kind() {
        Kind::Data(data) => Access { indexed: data.indexed(), named: data.named() },
        _ => Access { indexed: None, named: None },
    }
}

fn own_property(ctx: &mut Context, object: &Object, key: &PropertyKey, skip_named: bool) -> JsResult<Option<Property>> {
    let access = access(object);
    if let (Some(indexed), &PropertyKey::Index(index)) = (access.indexed, key) {
        if index >= (indexed.length)(ctx, object)? {
            return Ok(object.own(key));
        }
        let attrs = Attrs::ENUMERABLE.with(Attrs::CONFIGURABLE).with(Attrs::WRITABLE.when(indexed.set.is_some()));
        return (indexed.get)(ctx, object, index).map(|value| Some(Property::Data { value, attrs }));
    }
    if !skip_named
        && let Some(named) = access.named
        && let Some(value) = visible_name(ctx, object, key, named)?
    {
        let attrs = Attrs::CONFIGURABLE
            .with(Attrs::ENUMERABLE.when(named.enumerable))
            .with(Attrs::WRITABLE.when(named.set.is_some()));
        return Ok(Some(Property::Data { value, attrs }));
    }
    Ok(object.own(key))
}

/// El valor de un nombre si existe y ninguna propiedad de verdad lo tapa.
fn visible_name(ctx: &mut Context, object: &Object, key: &PropertyKey, named: &NamedAccess) -> JsResult<Option<Value>> {
    let Some(name) = key.as_string() else { return Ok(None) };
    // Primero lo barato: si una propiedad lo tapa, no hace falta preguntar al anfitrión.
    if object.has_own(key) || (!named.overrides && inherits(ctx, object, key)?) {
        return Ok(None);
    }
    (named.get)(ctx, object, &name)
}

fn inherits(ctx: &mut Context, object: &Object, key: &PropertyKey) -> JsResult<bool> {
    let mut proto = object.raw_proto();
    while let Some(current) = proto {
        if current.own_property(ctx, key)?.is_some() {
            return Ok(true);
        }
        proto = current.raw_proto();
    }
    Ok(false)
}

fn set(ctx: &mut Context, object: &Object, key: &PropertyKey, value: Value, receiver: &Value) -> JsResult<bool> {
    let access = access(object);
    if matches!(receiver, Value::Object(r) if r.ptr_eq(object)) {
        if let (Some(indexed), &PropertyKey::Index(index)) = (access.indexed, key)
            && let Some(set) = indexed.set
        {
            return set(ctx, object, index, &value).map(|()| true);
        }
        if let (Some(named), Some(name)) = (access.named, key.as_string())
            && let Some(set) = named.set
            && (named.handles)(&name)
        {
            return set(ctx, object, &name, &value).map(|()| true);
        }
    }
    // La norma ignora aquí los nombres: `lista.nombre = 1` crea una propiedad de verdad que los tapa.
    match own_property(ctx, object, key, true)? {
        Some(Property::Data { attrs, .. }) if !attrs.is_writable() => Ok(false),
        _ => ordinary_set(ctx, object, key, value, receiver),
    }
}

fn define_own_property(
    ctx: &mut Context,
    object: &Object,
    key: &PropertyKey,
    desc: PropertyDescriptor,
) -> JsResult<bool> {
    let access = access(object);
    if let (Some(indexed), &PropertyKey::Index(index)) = (access.indexed, key) {
        let (Some(set), Some(value), false) = (indexed.set, &desc.value, desc.is_accessor()) else { return Ok(false) };
        return set(ctx, object, index, value).map(|()| true);
    }
    if let (Some(named), Some(name)) = (access.named, key.as_string())
        && (named.overrides || !object.has_own(key))
        && (named.set.is_none() || (named.handles)(&name))
    {
        match (named.set, &desc.value) {
            (Some(set), Some(value)) if !desc.is_accessor() => {
                return set(ctx, object, &name, value).map(|()| true);
            }
            (Some(_), _) => return Ok(false),
            (None, _) if (named.get)(ctx, object, &name)?.is_some() => return Ok(false),
            (None, _) => {}
        }
    }
    let Some(property) = desc.apply(object.own(key), true) else { return Ok(false) };
    object.put_own(key, property);
    Ok(true)
}

fn delete(ctx: &mut Context, object: &Object, key: &PropertyKey) -> JsResult<bool> {
    let access = access(object);
    if let (Some(indexed), &PropertyKey::Index(index)) = (access.indexed, key) {
        return Ok(index >= (indexed.length)(ctx, object)?);
    }
    if let Some(named) = access.named
        && let Some(name) = key.as_string()
        && visible_name(ctx, object, key, named)?.is_some()
    {
        let Some(delete) = named.delete else { return Ok(false) };
        return delete(ctx, object, &name).map(|()| true);
    }
    ordinary_delete(ctx, object, key)
}

fn own_keys(ctx: &mut Context, object: &Object) -> JsResult<Vec<PropertyKey>> {
    let access = access(object);
    let mut keys = Vec::new();
    if let Some(indexed) = access.indexed {
        keys.extend((0..(indexed.length)(ctx, object)?).map(PropertyKey::Index));
    }
    if let Some(named) = access.named {
        for name in (named.names)(ctx, object)? {
            let key = ctx.heap().key(&name);
            if !keys.contains(&key) && visible_name(ctx, object, &key, named)?.is_some() {
                keys.push(key);
            }
        }
    }
    keys.extend(object.stored_keys());
    Ok(keys)
}

/// Verdadero si estos datos necesitan la tabla [`HOST_METHODS`].
pub(crate) fn needs_host_methods(data: &dyn NativeData) -> bool {
    data.indexed().is_some() || data.named().is_some()
}
