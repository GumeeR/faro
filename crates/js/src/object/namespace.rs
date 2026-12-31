//! Espacios de nombres de módulos: lo que da `import * as ns from "m"`.
//!
//! Sus propiedades son las exportaciones del módulo, en orden alfabético, y siempre muestran el valor actual de la
//! variable. No se puede cambiar nada desde fuera.

use std::cell::OnceCell;

use super::internal::{ordinary_delete, ordinary_get};
use super::{Flags, InternalMethods, NativeData, NewObject, Object, Property, PropertyDescriptor};
use crate::env::Env;
use crate::key::PropertyKey;
use crate::shape::{Attrs, Integrity};
use crate::{Context, JsResult, Trace, Tracer, Value};

/// Exportaciones de un módulo. Se rellenan después de crear el objeto, porque un módulo puede exportarse a sí mismo.
pub(crate) struct Namespace {
    exports: OnceCell<Vec<(PropertyKey, Export)>>,
}

impl Namespace {
    fn exports(&self) -> &[(PropertyKey, Export)] {
        self.exports.get().map_or(&[], Vec::as_slice)
    }
}

/// Dónde está lo que se exporta.
pub(crate) enum Export {
    /// Variable de un módulo.
    Binding(Env, u32),
    /// Otro espacio de nombres: `export * as a from "m"`.
    Namespace(Object),
}

impl Trace for Namespace {
    fn trace(&self, tracer: &mut Tracer<'_>) {
        for (_, export) in self.exports() {
            match export {
                Export::Binding(env, _) => tracer.env(env),
                Export::Namespace(object) => object.trace(tracer),
            }
        }
    }
}

impl NativeData for Namespace {
    fn class_name(&self) -> &'static str {
        "Module"
    }
}

static NAMESPACE: InternalMethods = InternalMethods {
    get_prototype_of: |_, _| Ok(None),
    set_prototype_of: |_, _, proto| Ok(proto.is_none()),
    is_extensible: |_, _| Ok(false),
    prevent_extensions: |_, _| Ok(true),
    get_own_property: |ctx, object, key| match export_value(ctx, object, key)? {
        Some(value) => Ok(Some(Property::data(value, Attrs::WRITABLE.with(Attrs::ENUMERABLE)))),
        None => Ok(object.own(key)),
    },
    define_own_property,
    has_property: |_, object, key| Ok(find(object, key).is_some() || object.has_own(key)),
    get: |ctx, object, key, receiver| match export_value(ctx, object, key)? {
        Some(value) => Ok(value),
        None => ordinary_get(ctx, object, key, receiver),
    },
    set: |_, _, _, _, _| Ok(false),
    delete: |ctx, object, key| {
        if key.is_symbol() { ordinary_delete(ctx, object, key) } else { Ok(find(object, key).is_none()) }
    },
    own_keys: |_, object| {
        let namespace = object.data::<Namespace>();
        let names = namespace.iter().flat_map(|ns| ns.exports().iter().map(|(key, _)| key.clone()));
        Ok(names.chain(object.stored_keys()).collect())
    },
    ..InternalMethods::ORDINARY
};

fn find(object: &Object, key: &PropertyKey) -> Option<usize> {
    object.data::<Namespace>()?.exports().iter().position(|(name, _)| name == key)
}

fn export_value(ctx: &mut Context, object: &Object, key: &PropertyKey) -> JsResult<Option<Value>> {
    let Some(namespace) = object.data::<Namespace>() else { return Ok(None) };
    let Some((_, export)) = namespace.exports().iter().find(|(name, _)| name == key) else { return Ok(None) };
    let value = match export {
        Export::Binding(env, slot) => env.get(*slot as usize),
        Export::Namespace(object) => Value::Object(object.clone()),
    };
    if value.is_empty_marker() {
        return Err(ctx.reference_error(format!("Cannot access '{key}' before initialization")));
    }
    Ok(Some(value))
}

/// Solo acepta redefinir una exportación exactamente como ya es.
fn define_own_property(
    ctx: &mut Context,
    object: &Object,
    key: &PropertyKey,
    desc: PropertyDescriptor,
) -> JsResult<bool> {
    let Some(value) = export_value(ctx, object, key)? else {
        return Ok(desc.apply(object.own(key), false).is_some());
    };
    Ok(!desc.is_accessor()
        && desc.configurable != Some(true)
        && desc.enumerable != Some(false)
        && desc.writable != Some(false)
        && desc.value.is_none_or(|new| new.same_value(&value)))
}

/// Crea un espacio de nombres vacío.
pub(crate) fn new_namespace(ctx: &mut Context) -> Object {
    let mut new = NewObject::with_proto(ctx.heap(), None).data(Namespace { exports: OnceCell::new() });
    new.methods = &NAMESPACE;
    new.flags = Flags::OPAQUE.with(Flags::EXOTIC_NAMES).with(Flags::EXOTIC_INDICES);
    let object = new.alloc(ctx.heap());
    object.put_own(&ctx.names().symbol_to_string_tag, Property::data("Module", Attrs::NONE));
    object.close(Integrity::Closed);
    object
}

/// Pone sus exportaciones, que se dan en cualquier orden.
pub(crate) fn fill_namespace(object: &Object, mut exports: Vec<(PropertyKey, Export)>) {
    exports.sort_by_key(|(name, _)| name.as_string());
    if let Some(namespace) = object.data::<Namespace>() {
        let _ = namespace.exports.set(exports);
    }
}
