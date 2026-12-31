//! El objeto `arguments`.
//!
//! En una función no estricta con parámetros sencillos, `arguments[0]` y el primer parámetro son **la misma variable**:
//! escribir en uno cambia el otro. Para que se pueda, el compilador guarda los parámetros de esas funciones en un ámbito, y
//! el objeto recuerda en qué hueco está cada uno.

use std::cell::RefCell;

use super::internal::{ordinary_define_own_property, ordinary_delete};
use super::{
    Dense, Elements, Flags, InternalMethods, Kind, NativeData, NewObject, Object, Property, PropertyDescriptor,
};
use crate::env::Env;
use crate::key::PropertyKey;
use crate::shape::Attrs;
use crate::{Context, JsResult, Trace, Tracer, Value};

/// Datos de un objeto `arguments`.
pub(crate) struct ArgumentsMap {
    /// Dónde están los parámetros, si alguno sigue enlazado.
    env: Option<Env>,
    /// Hueco de cada índice enlazado. En los elementos del objeto hay un hueco en su lugar, salvo que alguien le haya
    /// cambiado los atributos.
    slots: RefCell<Vec<Option<u32>>>,
}

impl Trace for ArgumentsMap {
    fn trace(&self, tracer: &mut Tracer<'_>) {
        if let Some(env) = &self.env {
            tracer.env(env);
        }
    }
}

impl NativeData for ArgumentsMap {
    fn class_name(&self) -> &'static str {
        "Arguments"
    }
}

impl ArgumentsMap {
    fn slot(&self, key: &PropertyKey) -> Option<(&Env, u32)> {
        let PropertyKey::Index(index) = key else { return None };
        let slot = self.slots.borrow().get(*index as usize).copied().flatten()?;
        self.env.as_ref().map(|env| (env, slot))
    }

    fn unmap(&self, key: &PropertyKey) {
        if let PropertyKey::Index(index) = key
            && let Some(slot) = self.slots.borrow_mut().get_mut(*index as usize)
        {
            *slot = None;
        }
    }
}

static MAPPED: InternalMethods = InternalMethods {
    get_own_property: |_, object, key| Ok(own_property(object, key)),
    define_own_property,
    delete: |ctx, object, key| {
        let deleted = ordinary_delete(ctx, object, key)?;
        if deleted && let Some(map) = object.data::<ArgumentsMap>() {
            map.unmap(key);
        }
        Ok(deleted)
    },
    own_keys: |_, object| {
        let stored = object.stored_keys();
        let split = stored.iter().position(|k| !matches!(k, PropertyKey::Index(_))).unwrap_or(stored.len());
        let mut indices: Vec<u32> = stored[..split]
            .iter()
            .filter_map(|k| if let PropertyKey::Index(i) = k { Some(*i) } else { None })
            .collect();
        if let Some(map) = object.data::<ArgumentsMap>() {
            indices.extend((0..).zip(map.slots.borrow().iter()).filter(|(_, slot)| slot.is_some()).map(|(i, _)| i));
        }
        indices.sort_unstable();
        indices.dedup();
        Ok(indices.into_iter().map(PropertyKey::Index).chain(stored[split..].iter().cloned()).collect())
    },
    ..InternalMethods::ORDINARY
};

fn own_property(object: &Object, key: &PropertyKey) -> Option<Property> {
    let stored = object.own(key);
    let map = object.data::<ArgumentsMap>();
    let Some((env, slot)) = map.as_deref().and_then(|map| map.slot(key)) else { return stored };
    let attrs = stored.map_or(Attrs::ALL, |p| p.attrs());
    Some(Property::Data { value: env.get(slot as usize), attrs })
}

fn define_own_property(
    ctx: &mut Context,
    object: &Object,
    key: &PropertyKey,
    desc: PropertyDescriptor,
) -> JsResult<bool> {
    let map = object.data::<ArgumentsMap>();
    let Some((env, slot)) = map.as_deref().and_then(|map| map.slot(key)) else {
        return ordinary_define_own_property(ctx, object, key, desc);
    };
    let current = own_property(object, key);
    let extensible = !object.has_flag(Flags::NOT_EXTENSIBLE);
    let Some(property) = desc.apply(current, extensible) else { return Ok(false) };
    let stays_mapped = !desc.is_accessor() && desc.writable != Some(false);
    if let Some(value) = &desc.value
        && !desc.is_accessor()
    {
        env.set(slot as usize, value.clone());
    }
    if !stays_mapped {
        object.put_own(key, property);
        if let Some(map) = &map {
            map.unmap(key);
        }
    } else if property.attrs() != Attrs::ALL {
        object.put_own(key, property);
    }
    Ok(true)
}

/// `arguments` de una función no estricta con parámetros sencillos. Si alguno está enlazado, `env` es el ámbito donde están y
/// `slots` el hueco de cada uno.
pub(crate) fn new_sloppy_arguments(
    ctx: &mut Context,
    args: Vec<Value>,
    callee: Value,
    env: Option<&Env>,
    slots: Vec<Option<u32>>,
) -> Object {
    let length = args.len();
    let mapped = env.is_some() && slots.iter().any(Option::is_some);
    let items = args
        .into_iter()
        .enumerate()
        .map(|(i, value)| if mapped && slots.get(i).is_some_and(Option::is_some) { Value::Empty } else { value })
        .collect();
    let env = env.filter(|_| mapped).cloned();
    let data = ArgumentsMap { env, slots: RefCell::new(slots) };
    let object = new_arguments(ctx, items, data, if mapped { &MAPPED } else { &InternalMethods::ORDINARY });
    let names = ctx.names();
    let iterator = ctx.realm().intrinsics().array_values.clone();
    object.put_own(&names.length, Property::data(length as u32, Attrs::HIDDEN));
    object.put_own(&names.symbol_iterator, Property::data(iterator, Attrs::HIDDEN));
    object.put_own(&names.callee, Property::data(callee, Attrs::HIDDEN));
    object
}

/// `arguments` de una función estricta o con parámetros que no son sencillos.
pub(crate) fn new_strict_arguments(ctx: &mut Context, args: Vec<Value>) -> Object {
    let length = args.len();
    let data = ArgumentsMap { env: None, slots: RefCell::default() };
    let object = new_arguments(ctx, args, data, &InternalMethods::ORDINARY);
    let names = ctx.names();
    let realm = ctx.realm();
    let iterator = realm.intrinsics().array_values.clone();
    let thrower = Some(realm.intrinsics().throw_type_error.clone());
    object.put_own(&names.length, Property::data(length as u32, Attrs::HIDDEN));
    object.put_own(&names.symbol_iterator, Property::data(iterator, Attrs::HIDDEN));
    object.put_own(&names.callee, Property::Accessor { get: thrower.clone(), set: thrower, attrs: Attrs::NONE });
    object
}

fn new_arguments(
    ctx: &mut Context,
    items: Vec<Value>,
    data: ArgumentsMap,
    methods: &'static InternalMethods,
) -> Object {
    let proto = ctx.realm().intrinsics().object_prototype.clone();
    let mut new = NewObject::with_proto(ctx.heap(), Some(&proto));
    new.kind = Kind::Data(std::rc::Rc::new(data));
    new.elements = Elements::Dense(Dense::from(items));
    new.methods = methods;
    new.flags = Flags::EXOTIC_INDICES;
    new.alloc(ctx.heap())
}
