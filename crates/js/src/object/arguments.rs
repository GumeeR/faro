//! El objeto `arguments`.
//!
//! En una función no estricta con parámetros sencillos, `arguments[0]` y el primer parámetro son **la misma variable**:
//! escribir en uno cambia el otro. Para que se pueda, el compilador guarda los parámetros de esas funciones en un ámbito, y
//! el objeto recuerda en qué hueco está cada uno.

use super::internal::{ordinary_define_own_property, ordinary_delete};
use super::{Flags, InternalMethods, Kind, NewObject, Object, Property, PropertyDescriptor, Slot};
use crate::env::Env;
use crate::key::PropertyKey;
use crate::memory::List;
use crate::shape::Attrs;
use crate::{Context, JsResult, Trace, Tracer, Value};

/// Datos de un objeto `arguments`.
///
/// Sus elementos están aquí mientras tengan los atributos corrientes. En cuanto uno tiene otros, pasan todos a [`Rare`](super::Rare).
#[repr(C)]
pub(crate) struct Arguments {
    /// Lo que no es la misma variable que ningún parámetro. Donde va uno que sí, hay un hueco.
    pub(super) items: List<Value>,
    mapped: Option<Box<Mapped>>,
}

/// Dónde están los parámetros enlazados.
struct Mapped {
    env: Env,
    /// Hueco de cada índice.
    slots: Vec<Option<u32>>,
}

impl Trace for Arguments {
    fn trace(&self, tracer: &mut Tracer<'_>) {
        self.items.trace(tracer);
        if let Some(mapped) = &self.mapped {
            tracer.env(&mapped.env);
        }
    }
}

/// Dónde está la variable de un índice enlazado.
fn place(object: &Object, key: &PropertyKey) -> Option<(Env, usize)> {
    let PropertyKey::Index(index) = key else { return None };
    let kind = object.kind();
    let Kind::Arguments(Arguments { mapped: Some(mapped), .. }) = &*kind else { return None };
    let slot = mapped.slots.get(*index as usize).copied().flatten()?;
    Some((mapped.env.clone(), slot as usize))
}

fn unmap(object: &Object, key: &PropertyKey) {
    if let PropertyKey::Index(index) = key
        && let Kind::Arguments(Arguments { mapped: Some(mapped), .. }) = &mut *object.kind_mut()
        && let Some(slot) = mapped.slots.get_mut(*index as usize)
    {
        *slot = None;
    }
}

static MAPPED: InternalMethods = InternalMethods {
    get_own_property: |_, object, key| Ok(own_property(object, key)),
    define_own_property,
    delete: |ctx, object, key| {
        let deleted = ordinary_delete(ctx, object, key)?;
        if deleted {
            unmap(object, key);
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
        if let Kind::Arguments(Arguments { mapped: Some(mapped), .. }) = &*object.kind() {
            indices.extend((0..).zip(&mapped.slots).filter(|(_, slot)| slot.is_some()).map(|(i, _)| i));
        }
        indices.sort_unstable();
        indices.dedup();
        Ok(indices.into_iter().map(PropertyKey::Index).chain(stored[split..].iter().cloned()).collect())
    },
    ..InternalMethods::ORDINARY
};

fn own_property(object: &Object, key: &PropertyKey) -> Option<Property> {
    let stored = object.own(key);
    let Some((env, slot)) = place(object, key) else { return stored };
    let attrs = stored.map_or(Attrs::ALL, |p| p.attrs());
    Some(Property::Data { value: env.get(slot), attrs })
}

fn define_own_property(
    ctx: &mut Context,
    object: &Object,
    key: &PropertyKey,
    desc: PropertyDescriptor,
) -> JsResult<bool> {
    let Some((env, slot)) = place(object, key) else {
        return ordinary_define_own_property(ctx, object, key, desc);
    };
    let current = own_property(object, key);
    let extensible = !object.has_flag(Flags::NOT_EXTENSIBLE);
    let Some(property) = desc.apply(current, extensible) else { return Ok(false) };
    let stays_mapped = !desc.is_accessor() && desc.writable != Some(false);
    if let Some(value) = &desc.value
        && !desc.is_accessor()
    {
        env.set(slot, value.clone());
    }
    if !stays_mapped {
        object.put_own(key, property);
        unmap(object, key);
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
    let env = env.filter(|_| slots.iter().any(Option::is_some)).cloned();
    let is_mapped = |index: usize| env.is_some() && slots.get(index).is_some_and(Option::is_some);
    let items = args.into_iter().enumerate();
    let items = items.map(|(index, value)| if is_mapped(index) { Value::Empty } else { value }).collect();
    let mapped = env.map(|env| Box::new(Mapped { env, slots }));
    new_arguments(ctx, length, items, mapped, Property::data(callee, Attrs::HIDDEN))
}

/// `arguments` de una función estricta o con parámetros que no son sencillos.
pub(crate) fn new_strict_arguments(ctx: &mut Context, args: Vec<Value>) -> Object {
    let length = args.len();
    let thrower = Some(ctx.current_realm().intrinsics().throw_type_error.clone());
    let callee = Property::Accessor { get: thrower.clone(), set: thrower, attrs: Attrs::NONE };
    new_arguments(ctx, length, args, None, callee)
}

fn new_arguments(
    ctx: &mut Context,
    length: usize,
    items: Vec<Value>,
    mapped: Option<Box<Mapped>>,
    callee: Property,
) -> Object {
    let realm = ctx.current_realm();
    let intrinsics = realm.intrinsics();
    let (callee, attrs) = callee.into_slot();
    let shape = realm.arguments_shape(attrs.is_accessor());
    let mut new = NewObject::ordinary(shape, Some(intrinsics.object_prototype.clone()));
    let iterator = Value::from(&intrinsics.array_values);
    new.slots = vec![Slot::Data(Value::from(length as u32)), Slot::Data(iterator), callee];
    if mapped.is_some() {
        new.methods = &MAPPED;
    }
    new.kind = Kind::Arguments(Arguments { items: items.into(), mapped });
    new.flags = Flags::EXOTIC_INDICES;
    new.alloc(ctx.heap())
}

/// Lo que hay en un objeto `arguments` al que nadie ha quitado ni añadido nada, para pasárselo a otra función sin leerlo propiedad a propiedad. `None` si no es
/// uno de esos.
pub(crate) fn untouched_arguments(ctx: &Context, object: &Object) -> Option<Vec<Value>> {
    let kind = object.kind();
    let Kind::Arguments(Arguments { items, mapped }) = &*kind else { return None };
    let (at, attrs) = object.find_own(&ctx.names_ref().length)?;
    let length = match object.props().borrow().slots.get(at) {
        Some(Slot::Data(Value::Int(length))) => *length as usize,
        _ => return None,
    };
    if attrs.is_accessor() || length != items.len() {
        return None;
    }
    let value = |(index, item): (usize, &Value)| match mapped {
        _ if !item.is_empty_marker() => Some(item.clone()),
        Some(mapped) => mapped.slots.get(index).copied().flatten().map(|slot| mapped.env.get(slot as usize)),
        None => None,
    };
    items.iter().enumerate().map(value).collect()
}
