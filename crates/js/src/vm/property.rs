//! Acceso a propiedades con cachés en línea.
//!
//! Cada `a.b` del programa tiene su [`PropCache`]. La primera vez se busca la propiedad y se apunta la forma del objeto y
//! dónde estaba; las siguientes, si la forma es la misma, se va directamente. Si estaba en un prototipo hace falta además
//! que no haya cambiado de estructura ninguno de los que hay por el camino ([`is_current`]).

use std::cell::{Cell, OnceCell, Ref};

use crate::binary::Element;
use crate::code::{CacheKind, CacheState, NO_SHAPE, PropCache};
use crate::key::PropertyKey;
use crate::object::{Flags, Object, Property, PropertyDescriptor, Slot};
use crate::shape::Attrs;
use crate::{Context, JsResult, JsString, Value};

/// Una propiedad propia, si la caché acierta.
#[inline(always)]
pub(super) fn cached_own<'a>(value: &'a Value, cache: &PropCache) -> Option<Ref<'a, Value>> {
    let Value::Object(object) = value else { return None };
    cached_slot(object, cache)
}

/// Lo mismo, cuando ya se sabe que es un objeto.
#[inline(always)]
pub(super) fn cached_slot<'a>(object: &'a Object, cache: &PropCache) -> Option<Ref<'a, Value>> {
    let state = cache.state.get();
    if object.shape_id() != state.shape || state.kind != CacheKind::Own {
        return None;
    }
    slot_value(object, state.slot)
}

/// Verdadero si los prototipos de `object` siguen como cuando se llenó una caché que tiene su forma.
#[inline(always)]
pub(super) fn is_current(ctx: &Context, object: &Object, cache: &Cell<CacheState>) -> bool {
    // Casi siempre no ha cambiado ninguno, ni suyo ni de nadie.
    cache.get().epoch == ctx.heap().proto_epoch.get() || renew(ctx, object, cache)
}

/// Ha cambiado algún prototipo desde entonces. Si no es de los suyos, lo apunta para no volver a mirarlo.
#[cold]
fn renew(ctx: &Context, object: &Object, cache: &Cell<CacheState>) -> bool {
    let renewed = renewed(ctx, object, cache.get());
    if let Some(state) = renewed {
        cache.set(state);
    }
    renewed.is_some()
}

#[cold]
fn renewed(ctx: &Context, object: &Object, state: CacheState) -> Option<CacheState> {
    object.inherits_as_in(state.epoch).then(|| CacheState { epoch: ctx.heap().proto_epoch.get(), ..state })
}

#[inline(always)]
fn slot_value(object: &Object, slot: u32) -> Option<Ref<'_, Value>> {
    // Una función que aún no ha creado sus propiedades tiene la forma pero no los huecos.
    Ref::filter_map(object.props().borrow(), |props| props.slots.get(slot as usize)?.value()).ok()
}

/// Lo que hay en `value.nombre` cuando no es una propiedad propia que esté en la caché. De paso, la llena.
#[inline(never)]
pub(super) fn find(ctx: &mut Context, value: &Value, cache: &PropCache) -> JsResult<Held> {
    let proto;
    let object = match value {
        Value::Object(object) => object,
        Value::Undefined | Value::Null | Value::Empty => return ctx.get_value(value, &cache.key).map(Held::Value),
        Value::String(text) if cache.key == ctx.names_ref().length => {
            return Ok(Held::Value(Value::from(text.len())));
        }
        _ => {
            proto = primitive_proto(ctx, value);
            &proto
        }
    };
    let known = cache.state.get();
    if object.shape_id() == known.shape
        && (known.kind == CacheKind::Own || is_current(ctx, object, &cache.state))
        && let Some(found) = held(object, known)
    {
        return Ok(found);
    }
    if let Some(state) = locate(ctx, object, &cache.key) {
        cache.state.set(state);
        // Si no, es una función que aún no ha creado sus propiedades.
        if let Some(found) = held(object, state) {
            return Ok(found);
        }
    }
    object.get_for(ctx, &cache.key, value).map(Held::Value)
}

/// `object[key]`, con una clave que no es un índice.
fn get_keyed(ctx: &mut Context, object: &Object, key: &PropertyKey) -> JsResult {
    let value = Value::Object(object.clone());
    match locate(ctx, object, key) {
        Some(state) => read_at(ctx, object, key, state, &value),
        None => object.get_for(ctx, key, &value),
    }
}

/// `key in object`, con una clave que no es un índice.
pub(super) fn has_keyed(ctx: &mut Context, object: &Object, key: &PropertyKey) -> JsResult<bool> {
    match locate(ctx, object, key) {
        Some(state) => Ok(state.kind != CacheKind::Absent),
        None => object.has_property(ctx, key),
    }
}

/// Lo que hay en el sitio de una propiedad: su valor, o la función que lo da.
pub(super) enum Held {
    Value(Value),
    Getter(Option<Object>),
}

impl Held {
    #[inline]
    fn read(self, ctx: &mut Context, receiver: &Value) -> JsResult {
        match self {
            Held::Value(value) => Ok(value),
            Held::Getter(Some(get)) => get.call(ctx, receiver, &[]),
            Held::Getter(None) => Ok(Value::Undefined),
        }
    }
}

#[inline(always)]
fn read_at(ctx: &mut Context, object: &Object, key: &PropertyKey, state: CacheState, receiver: &Value) -> JsResult {
    match held(object, state) {
        Some(found) => found.read(ctx, receiver),
        // Una función que aún no ha creado sus propiedades.
        None => object.get_for(ctx, key, receiver),
    }
}

/// Lo que hay donde dice una caché que se acaba de [comprobar](is_current).
#[inline]
fn held(object: &Object, state: CacheState) -> Option<Held> {
    match state.kind {
        CacheKind::Own => held_at(object, 0, state.slot),
        CacheKind::Inherited | CacheKind::TypedLength => held_at(object, state.hops, state.slot),
        CacheKind::Absent => Some(Held::Value(Value::Undefined)),
        CacheKind::Lexical | CacheKind::Add => None,
    }
}

fn held_at(object: &Object, hops: u8, slot: u32) -> Option<Held> {
    let props = object.props().borrow();
    if hops > 0 {
        return held_at(props.proto.as_ref()?, hops - 1, slot);
    }
    Some(match props.slots.get(slot as usize)? {
        Slot::Data(value) => Held::Value(value.clone()),
        Slot::Accessor(pair) => Held::Getter(pair.get.clone()),
    })
}

/// Busca una propiedad en un objeto y en sus prototipos, sin leerla. `None` si alguno es de los que hacen lo que quieren, o el nombre depende de algo más
/// que de la forma.
#[inline(always)]
fn locate(ctx: &Context, object: &Object, key: &PropertyKey) -> Option<CacheState> {
    if matches!(key, PropertyKey::Index(_)) {
        return None;
    }
    ctx.heap().lookups.find(ctx, object, key).or_else(|| search(ctx, object, key))
}

/// Lo mismo, cuando no se acaba de buscar.
#[inline(never)]
fn search(ctx: &Context, object: &Object, key: &PropertyKey) -> Option<CacheState> {
    // Con un nombre como `NaN`, lo que se encuentra depende de si hay un array con tipo por medio, y eso no lo dice la forma.
    if key.is_numeric() {
        return None;
    }
    let mut holder = object.clone();
    let mut hops = 0_u8;
    let (slot, kind) = loop {
        if holder.has_any_flag(Flags::UNCACHEABLE) || (holder.is_array() && *key == ctx.names_ref().length) {
            return None;
        }
        if holder.hides(key) {
            return None;
        }
        if let Some((at, _)) = holder.find_own(key) {
            let kind = match holder.props().borrow().slots.get(at) {
                _ if hops == 0 => CacheKind::Own,
                Some(slot) if is_typed_length(ctx, slot) => CacheKind::TypedLength,
                _ => CacheKind::Inherited,
            };
            break (at as u32, kind);
        }
        hops = hops.checked_add(1)?;
        let Some(proto) = holder.raw_proto() else { break (0, CacheKind::Absent) };
        holder = proto;
    };
    if kind != CacheKind::Own {
        object.watch_protos();
    }
    let heap = ctx.heap();
    let epoch = heap.proto_epoch.get();
    let state = CacheState { shape: object.cacheable_shape_id(), slot, hops, kind, epoch };
    heap.lookups.keep(key, state);
    Some(state)
}

/// Dónde se han encontrado las últimas propiedades, sea cual sea el sitio del programa que las pidió. La caché de cada sitio solo recuerda una forma, y en una
/// página de verdad por el mismo sitio pasan objetos de muchas.
#[derive(Default)]
pub(crate) struct Lookups(OnceCell<Box<[Cell<Lookup>]>>);

#[derive(Clone, Copy)]
struct Lookup {
    /// La dirección de la clave. Mientras exista un objeto con esa forma la clave sigue viva, así que no puede ser ya la de otra. La de una propiedad que no
    /// existe solo la mantiene la tabla de átomos: al limpiarla se olvida todo esto.
    key: usize,
    state: CacheState,
}

impl Lookups {
    const SIZE: usize = 1024;
    const NOTHING: Lookup =
        Lookup { key: 0, state: CacheState { shape: NO_SHAPE, slot: 0, hops: 0, epoch: 0, kind: CacheKind::Own } };

    fn place(&self, shape: u64, key: usize) -> &Cell<Lookup> {
        let all = self.0.get_or_init(|| vec![Cell::new(Self::NOTHING); Self::SIZE].into());
        let mixed = (shape ^ (key as u64 >> 4)).wrapping_mul(0x9e37_79b9_7f4a_7c15);
        &all[(mixed >> 54) as usize % Self::SIZE]
    }

    #[inline]
    fn find(&self, ctx: &Context, object: &Object, key: &PropertyKey) -> Option<CacheState> {
        let (shape, key) = (object.shape_id(), key.address());
        let place = self.place(shape, key);
        let Lookup { key: kept, state } = place.get();
        if kept != key || state.shape != shape {
            return None;
        }
        if state.kind == CacheKind::Own || state.epoch == ctx.heap().proto_epoch.get() {
            return Some(state);
        }
        let state = renewed(ctx, object, state)?;
        place.set(Lookup { key, state });
        Some(state)
    }

    fn keep(&self, key: &PropertyKey, state: CacheState) {
        // Un símbolo que nadie tiene puede morir en cualquier momento.
        if state.kind != CacheKind::Absent || !key.is_symbol() {
            self.place(state.shape, key.address()).set(Lookup { key: key.address(), state });
        }
    }

    pub(crate) fn clear(&self) {
        self.0.get().into_iter().flatten().for_each(|place| place.set(Self::NOTHING));
    }
}

/// Verdadero si es la función de acceso `length` de los arrays con tipo.
fn is_typed_length(ctx: &Context, slot: &Slot) -> bool {
    match Property::from_slot(slot, Attrs::NONE) {
        Property::Accessor { get: Some(get), .. } => get == ctx.current_realm().intrinsics().typed_array_length,
        _ => false,
    }
}

/// Prototipo del que lee sus propiedades un primitivo.
pub(super) fn primitive_proto(ctx: &Context, value: &Value) -> Object {
    let intrinsics = ctx.current_realm().intrinsics();
    match value {
        Value::String(_) => &intrinsics.string_prototype,
        Value::Bool(_) => &intrinsics.boolean_prototype,
        Value::Symbol(_) => &intrinsics.symbol_prototype,
        Value::BigInt(_) => &intrinsics.bigint_prototype,
        _ => &intrinsics.number_prototype,
    }
    .clone()
}

/// `length` de un array con tipo, si la caché dice que es la suya.
#[inline(always)]
pub(super) fn typed_length(ctx: &Context, object: &Value, cache: &PropCache) -> Option<usize> {
    let Value::Object(object) = object else { return None };
    let state = cache.state.get();
    if state.kind != CacheKind::TypedLength
        || object.shape_id() != state.shape
        || !is_current(ctx, object, &cache.state)
    {
        return None;
    }
    // Un objeto corriente que hereda de `Uint8Array.prototype` puede tener la misma forma.
    Some(object.view()?.len().unwrap_or(0))
}

fn remember_own(cache: &PropCache, object: &Object, slot: usize) {
    let shape = object.cacheable_shape_id();
    cache.state.set(CacheState { shape, slot: slot as u32, hops: 0, kind: CacheKind::Own, epoch: 0 });
}

/// Escribe si la caché acierta. Si no, devuelve el valor para seguir por el camino lento.
#[inline(always)]
pub(super) fn cached_set(ctx: &Context, object: &Object, cache: &PropCache, value: Value) -> Result<(), Value> {
    let state = cache.state.get();
    if object.shape_id() != state.shape {
        return Err(value);
    }
    match state.kind {
        CacheKind::Own => {
            let mut props = object.props().borrow_mut();
            let Some(Slot::Data(place)) = props.slots.get_mut(state.slot as usize) else { return Err(value) };
            let old = std::mem::replace(place, value);
            drop(props);
            drop(old);
            Ok(())
        }
        CacheKind::Add => cached_add(ctx, object, cache, state, value),
        _ => Err(value),
    }
}

#[inline]
fn cached_add(ctx: &Context, object: &Object, cache: &PropCache, state: CacheState, value: Value) -> Result<(), Value> {
    // Si es prototipo de otro, el cambio invalida cachés: eso lo hace el camino lento.
    if !is_current(ctx, object, &cache.state)
        || object.has_flag(Flags::PROTOTYPE)
        || object.props().borrow().slots.len() != state.slot as usize
    {
        return Err(value);
    }
    match &*cache.next.borrow() {
        Some(next) => {
            object.extend(next, value);
            Ok(())
        }
        None => Err(value),
    }
}

/// `target.nombre = value` cuando la caché no acierta. Si lo que hay es una función para escribirla, no hace nada y la devuelve: la llama quien sabe hacerlo
/// sin anidar otro intérprete.
#[inline(never)]
pub(super) fn set(
    ctx: &mut Context,
    target: &Value,
    cache: &PropCache,
    value: Value,
    strict: bool,
) -> JsResult<Option<Object>> {
    let key = &cache.key;
    let Value::Object(object) = target else {
        return set_on_primitive(ctx, target, key, value, strict).map(|()| None);
    };
    let is_simple = !object.has_any_flag(Flags::UNCACHEABLE) && !(object.is_array() && *key == ctx.names_ref().length);
    if is_simple && !key.is_numeric() && !object.hides(key) {
        if let Some((at, attrs)) = object.find_own(key) {
            if attrs.is_writable() && !attrs.is_accessor() {
                match &value {
                    // Sin caché, para pasar siempre por aquí: lo que se pone en `F.prototype` va a ser el prototipo de otros.
                    Value::Object(proto) if object.is_callable() && *key == ctx.names_ref().prototype => {
                        proto.mark_prototype();
                    }
                    _ => remember_own(cache, object, at),
                }
                object.write_slot(at, value);
                return Ok(None);
            }
            if let Some(setter) = setter_at(object, at) {
                return Ok(Some(setter));
            }
        } else {
            match missing(object, key) {
                Missing::Add => {
                    add(ctx, object, cache, value);
                    return Ok(None);
                }
                Missing::Setter(setter) => return Ok(Some(setter)),
                Missing::Other => {}
            }
        }
    }
    if object.try_set(ctx, key, value)? || !strict { Ok(None) } else { Err(object.readonly_error(ctx, key)) }
}

/// La función para escribir la propiedad que está en un puesto, si es de las que tienen.
fn setter_at(object: &Object, slot: usize) -> Option<Object> {
    match object.props().borrow().slots.get(slot)? {
        Slot::Accessor(pair) => pair.set.clone(),
        Slot::Data(_) => None,
    }
}

/// Qué pasa al asignar a una propiedad que el objeto no tiene.
enum Missing {
    /// Se crea sin más: se puede ampliar y ningún prototipo tiene algo que decir.
    Add,
    /// Hereda una función para escribirla.
    Setter(Object),
    Other,
}

fn missing(object: &Object, key: &PropertyKey) -> Missing {
    let can_add = || if object.has_flag(Flags::NOT_EXTENSIBLE) { Missing::Other } else { Missing::Add };
    let mut current = object.raw_proto();
    while let Some(proto) = current {
        if proto.has_any_flag(Flags::UNCACHEABLE) || proto.hides(key) {
            return Missing::Other;
        }
        if let Some((at, attrs)) = proto.find_own(key) {
            if attrs.is_accessor() {
                return setter_at(&proto, at).map_or(Missing::Other, Missing::Setter);
            }
            return if attrs.is_writable() { can_add() } else { Missing::Other };
        }
        current = proto.raw_proto();
    }
    can_add()
}

/// Añade una propiedad corriente y apunta la transición.
fn add(ctx: &Context, object: &Object, cache: &PropCache, value: Value) {
    object.materialize();
    let shape = object.shape_id();
    let slot = object.props().borrow().slots.len();
    object.put_own(&cache.key, Property::Data { value, attrs: Attrs::ALL });
    let next = object.props().borrow().shape.clone();
    if shape != 0 && !next.is_dictionary() {
        object.watch_protos();
        let epoch = ctx.heap().proto_epoch.get();
        cache.state.set(CacheState { shape, slot: slot as u32, hops: 0, kind: CacheKind::Add, epoch });
        let old = cache.next.replace(Some(next));
        drop(old);
    }
}

/// Crea una propiedad propia corriente, sin mirar los prototipos: un campo de una clase o parte de un objeto literal.
#[inline(never)]
pub(super) fn init(ctx: &mut Context, target: &Value, cache: &PropCache, value: Value) -> JsResult<()> {
    let Value::Object(object) = target else { return Ok(()) };
    let special = Flags::UNCACHEABLE.with(Flags::NOT_EXTENSIBLE).with(Flags::INTEGER_INDEXED);
    let is_simple = !object.has_any_flag(special) && !object.is_array() && !object.hides(&cache.key);
    if is_simple && object.find_own(&cache.key).is_none() {
        add(ctx, object, cache, value);
        return Ok(());
    }
    object.create_data_property_or_throw(ctx, &cache.key, value)
}

/// Como [`init`], con una clave calculada.
#[inline(never)]
pub(super) fn init_element(ctx: &mut Context, target: &Value, key: &Value, value: Value) -> JsResult<()> {
    let Value::Object(object) = target else { return Ok(()) };
    let key = key.to_property_key(ctx)?;
    check_static_name(ctx, object, &key)?;
    object.create_data_property_or_throw(ctx, &key, value)
}

fn set_on_primitive(ctx: &mut Context, target: &Value, key: &PropertyKey, value: Value, strict: bool) -> JsResult<()> {
    if target.is_nullish() || target.is_empty_marker() {
        return Err(ctx.unwritable(target, &key.to_value()));
    }
    // Un `set` heredado sí se ejecuta, con el primitivo como `this`.
    let proto = primitive_proto(ctx, target);
    if (proto.methods().set)(ctx, &proto, key, value, target)? || !strict {
        return Ok(());
    }
    if let Some(error) = proto.no_setter_error(ctx, key) {
        return Err(error);
    }
    let (kind, what) = (target.type_of(), ctx.describe(target));
    if matches!(target, Value::String(text) if own_string_property(ctx, text, key)) {
        return Err(ctx.type_error(format!("Cannot assign to read only property '{key}' of string '{what}'")));
    }
    Err(ctx.type_error(format!("Cannot create property '{key}' on {kind} '{what}'")))
}

fn own_string_property(ctx: &Context, text: &JsString, key: &PropertyKey) -> bool {
    match key {
        PropertyKey::Index(index) => (*index as usize) < text.len(),
        key => *key == ctx.names_ref().length,
    }
}

/// `object[key]`, si es un elemento de un array.
#[inline(always)]
pub(super) fn dense_element<'a>(object: &'a Value, key: &Value) -> Option<Ref<'a, Value>> {
    let (Value::Object(object), Value::Int(index)) = (object, key) else { return None };
    Ref::filter_map(object.kind(), |kind| kind.listed(*index as u32 as usize)).ok()
}

/// Un elemento de un array con tipo, si existe. Va aparte de [`dense_element`] porque aquí no hay ningún [`Value`] guardado.
#[inline(always)]
pub(super) fn typed_element(object: &Value, key: &Value) -> Option<Element> {
    let Value::Object(object) = object else { return None };
    if !object.has_flag(Flags::INTEGER_INDEXED) {
        return None;
    }
    object.view()?.load(typed_index(key)?)
}

/// El índice que es una clave, si es un número entero. Uno negativo da uno al que no llega ningún búfer.
#[inline(always)]
fn typed_index(key: &Value) -> Option<usize> {
    match *key {
        Value::Int(index) => Some(index as usize),
        Value::Number(index) if f64::from(index as u32) == index => Some(index as u32 as usize),
        _ => None,
    }
}

/// `object[key] = value` en un array con tipo, si no hace falta convertir el valor ejecutando JavaScript. Falso si no se ha hecho.
#[inline(always)]
pub(super) fn set_typed_element(object: &Value, key: &Value, value: &Value) -> bool {
    let Value::Object(object) = object else { return false };
    if !object.has_flag(Flags::INTEGER_INDEXED) {
        return false;
    }
    let (Some(view), Some(index)) = (object.view(), typed_index(key)) else { return false };
    let Some(bits) = view.element().encode_plain(value) else { return false };
    // Escribir fuera no hace nada, y tampoco es un error.
    view.store(index, bits);
    true
}

/// `object[key]`
#[inline(never)]
pub(super) fn get_element(ctx: &mut Context, object: &Value, key: &Value) -> JsResult {
    if let (Value::String(text), &Value::Int(index)) = (object, key)
        && let Some(unit) = usize::try_from(index).ok().and_then(|index| text.unit(index))
    {
        return Ok(Value::String(JsString::from_unit(unit)));
    }
    if object.is_nullish() {
        // La norma falla antes de convertir la clave.
        return Err(ctx.unreadable(object, key));
    }
    let key = key.to_property_key(ctx)?;
    match object {
        Value::Object(object) if !matches!(key, PropertyKey::Index(_)) => get_keyed(ctx, object, &key),
        _ => ctx.get_value(object, &key),
    }
}

/// `object[key] = value`, si es un elemento que ya existe o el siguiente de un array. Si no, devuelve el valor.
#[inline(always)]
pub(super) fn fast_set_element(object: &Value, key: &Value, value: Value) -> Result<(), Value> {
    let (Value::Object(object), Value::Int(index)) = (object, key) else { return Err(value) };
    // Los datos de una función que se está ejecutando están prestados.
    if object.has_any_flag(Flags::EXOTIC_INDICES.with(Flags::FROZEN).with(Flags::CALLABLE)) {
        return Err(value);
    }
    let mut kind = object.kind_mut();
    let index = *index as u32 as usize;
    let Some(dense) = kind.dense_mut() else { return Err(value) };
    let stored = dense.len();
    if let Some(place) = dense.get_mut(index)
        && !place.is_empty_marker()
    {
        let old = std::mem::replace(place, value);
        drop(kind);
        drop(old);
        return Ok(());
    }
    // Un elemento nuevo: el siguiente a los que hay o un hueco. Los prototipos podrían tener algo que decir.
    if index > stored
        || !object.is_array()
        || object.has_any_flag(Flags::NOT_EXTENSIBLE.with(Flags::FIXED_LENGTH).with(Flags::PROTOTYPE))
        || !object.inherits_no_elements()
    {
        return Err(value);
    }
    match dense.get_mut(index) {
        Some(hole) => *hole = value,
        None => dense.push(value),
    }
    dense.length = dense.length.max(index as u32 + 1);
    Ok(())
}

/// `object[key] = value`
#[inline(never)]
pub(super) fn set_element(ctx: &mut Context, target: &Value, key: &Value, value: Value, strict: bool) -> JsResult<()> {
    let Value::Object(object) = target else {
        if target.is_nullish() {
            return Err(ctx.unwritable(target, key));
        }
        let key = key.to_property_key(ctx)?;
        return set_on_primitive(ctx, target, &key, value, strict);
    };
    if let Value::Int(index) = *key
        && let Ok(index) = u32::try_from(index)
        && object.is_simple_element(index)
    {
        ctx.tick()?;
        object.put_own(&PropertyKey::Index(index), Property::data(value, Attrs::ALL));
        return Ok(());
    }
    let key = key.to_property_key(ctx)?;
    // Escribir lejos en un array puede obligar a rellenar millones de huecos.
    ctx.tick()?;
    let Err(value) = set_keyed(ctx, object, &key, value) else { return Ok(()) };
    if object.try_set(ctx, &key, value)? || !strict { Ok(()) } else { Err(object.readonly_error(ctx, &key)) }
}

/// `object[key] = value`, con una clave que no es un índice, si basta con cambiar un valor o añadirlo. Si no, lo devuelve.
fn set_keyed(ctx: &Context, object: &Object, key: &PropertyKey, value: Value) -> Result<(), Value> {
    if matches!(key, PropertyKey::Index(_)) {
        return Err(value);
    }
    match locate(ctx, object, key) {
        // Lo que se pone en `F.prototype` va a ser el prototipo de otros.
        Some(state) if state.kind == CacheKind::Own => {
            if object.is_callable() && *key == ctx.names_ref().prototype {
                return Err(value);
            }
            object.rewrite(state.slot as usize, value)
        }
        Some(state) if state.kind == CacheKind::Absent && !object.has_flag(Flags::NOT_EXTENSIBLE) => {
            object.append(key, value);
            Ok(())
        }
        _ => Err(value),
    }
}

/// `delete object[key]`
pub(super) fn delete(ctx: &mut Context, target: &Value, key: &Value, strict: bool) -> JsResult<bool> {
    if target.is_nullish() {
        return Err(ctx.type_error("Cannot convert undefined or null to object"));
    }
    let object = target.to_object(ctx)?;
    let key = key.to_property_key(ctx)?;
    if strict {
        object.delete_property_or_throw(ctx, &key)?;
        return Ok(true);
    }
    object.delete_property(ctx, &key)
}

/// `super[key]`: busca a partir del prototipo del objeto del método, con el `this` actual.
pub(super) fn get_super(ctx: &mut Context, home: &Value, this: &Value, key: &Value) -> JsResult {
    let proto = super_base(ctx, home)?;
    let key = key.to_property_key(ctx)?;
    match proto {
        Some(proto) => match locate(ctx, &proto, &key) {
            Some(state) => read_at(ctx, &proto, &key, state, this),
            None => proto.get_for(ctx, &key, this),
        },
        None => Err(ctx.unreadable(&Value::Null, &key.to_value())),
    }
}

pub(super) fn set_super(
    ctx: &mut Context,
    home: &Value,
    this: &Value,
    key: &Value,
    value: Value,
    strict: bool,
) -> JsResult<()> {
    let proto = super_base(ctx, home)?;
    let key = key.to_property_key(ctx)?;
    let Some(proto) = proto else {
        return Err(ctx.unwritable(&Value::Null, &key.to_value()));
    };
    if (proto.methods().set)(ctx, &proto, &key, value, this)? || !strict {
        return Ok(());
    }
    match this {
        Value::Object(object) => Err(object.readonly_error(ctx, &key)),
        _ => Err(ctx.type_error(format!("Cannot assign to read only property '{key}' of object"))),
    }
}

fn super_base(ctx: &mut Context, home: &Value) -> JsResult<Option<Object>> {
    match home {
        Value::Object(home) => home.prototype(ctx),
        _ => Ok(None),
    }
}

// ---------------------------------------------------------------------- nombres privados

fn private_key(name: &Value) -> Option<PropertyKey> {
    match name {
        Value::Symbol(symbol) => Some(PropertyKey::Symbol(symbol.clone())),
        _ => None,
    }
}

/// `object.#x`
#[inline(never)]
pub(super) fn get_private(ctx: &mut Context, target: &Value, name: &Value) -> JsResult {
    let found = match (target, private_key(name)) {
        (Value::Object(object), Some(key)) => object.own(&key),
        _ => None,
    };
    let text = |ctx: &Context| ctx.describe_private(name);
    Err(match found {
        Some(Property::Data { value, .. }) => return Ok(value),
        Some(Property::Accessor { get: Some(get), .. }) => return get.call(ctx, target, &[]),
        Some(Property::Accessor { get: None, .. }) => {
            let name = text(ctx).0;
            ctx.type_error(format!("'{name}' was defined without a getter"))
        }
        None if text(ctx).1.as_deref() == Some("") => ctx.type_error("Illegal invocation"),
        None if target.is_nullish() => {
            let name = Value::from(text(ctx).0);
            ctx.unreadable(target, &name)
        }
        None => match text(ctx) {
            (_, Some(owner)) => ctx.type_error(format!("Receiver must be {owner}")),
            (name, None) => ctx
                .type_error(format!("Cannot read private member {name} from an object whose class did not declare it")),
        },
    })
}

/// `object.#x = value`
#[inline(never)]
pub(super) fn set_private(ctx: &mut Context, target: &Value, name: &Value, value: Value) -> JsResult<()> {
    let found = match (target, private_key(name)) {
        (Value::Object(object), Some(key)) => object.own(&key).map(|property| (object, key, property)),
        _ => None,
    };
    let text = |ctx: &Context| ctx.describe_private(name);
    Err(match found {
        Some((object, key, Property::Data { attrs, .. })) if attrs.is_writable() => {
            object.put_own(&key, Property::Data { value, attrs });
            return Ok(());
        }
        Some((_, _, Property::Accessor { set: Some(set), .. })) => return set.call(ctx, target, &[value]).map(drop),
        Some((_, _, Property::Data { .. })) => {
            let name = text(ctx).0;
            ctx.type_error(format!("Private method '{name}' is not writable"))
        }
        Some((_, _, Property::Accessor { set: None, .. })) => {
            let name = text(ctx).0;
            ctx.type_error(format!("'{name}' was defined without a setter"))
        }
        None if text(ctx).1.as_deref() == Some("") => ctx.type_error("Illegal invocation"),
        None if target.is_nullish() => {
            let name = Value::from(text(ctx).0);
            ctx.unwritable(target, &name)
        }
        None => match text(ctx) {
            (_, Some(owner)) => ctx.type_error(format!("Receiver must be {owner}")),
            (name, None) => ctx
                .type_error(format!("Cannot write private member {name} to an object whose class did not declare it")),
        },
    })
}

/// `#x in object`
pub(super) fn has_private(ctx: &mut Context, target: &Value, name: &Value) -> JsResult<bool> {
    match (target, private_key(name)) {
        (Value::Object(object), Some(key)) => Ok(object.has_own(&key)),
        _ => {
            let (name, what) = (ctx.describe_private(name).0, ctx.describe(target));
            Err(ctx.type_error(format!("Cannot use 'in' operator to search for '{name}' in {what}")))
        }
    }
}

/// Añade un campo privado. Que ya lo tenga es un error: pasa si un constructor devuelve dos veces el mismo objeto.
#[inline(never)]
pub(super) fn add_private(ctx: &mut Context, target: &Value, name: &Value, value: Value) -> JsResult<()> {
    let (Value::Object(object), Some(key)) = (target, private_key(name)) else { return Ok(()) };
    if object.has_own(&key) {
        let name = ctx.describe_private(name).0;
        return Err(ctx.type_error(format!("Cannot initialize {name} twice on the same object")));
    }
    object.put_own(&key, Property::Data { value, attrs: Attrs::WRITABLE });
    Ok(())
}

/// Añade un método privado, o la mitad de un acceso.
pub(super) fn add_private_method(
    ctx: &mut Context,
    target: &Value,
    name: &Value,
    kind: crate::code::MethodKind,
    func: &Value,
) -> JsResult<()> {
    use crate::code::MethodKind::{ClassGetter, ClassSetter, ObjectGetter, ObjectSetter};
    let (Value::Object(object), Some(key), Value::Object(func)) = (target, private_key(name), func) else {
        return Ok(());
    };
    let current = object.own(&key);
    let property = match (kind, current) {
        (ClassGetter | ObjectGetter, Some(Property::Accessor { get: None, set, attrs })) => {
            Property::Accessor { get: Some(func.clone()), set, attrs }
        }
        (ClassSetter | ObjectSetter, Some(Property::Accessor { get, set: None, attrs })) => {
            Property::Accessor { get, set: Some(func.clone()), attrs }
        }
        (_, Some(_)) => {
            let owner = ctx.describe_private(name).1.unwrap_or_default();
            let class = owner.trim_start_matches("an instance of ");
            let message = format!("Cannot initialize private methods of {class} twice on the same object");
            return Err(ctx.type_error(message));
        }
        (ClassGetter | ObjectGetter, None) => {
            Property::Accessor { get: Some(func.clone()), set: None, attrs: Attrs::NONE }
        }
        (ClassSetter | ObjectSetter, None) => {
            Property::Accessor { get: None, set: Some(func.clone()), attrs: Attrs::NONE }
        }
        (_, None) => Property::Data { value: Value::Object(func.clone()), attrs: Attrs::NONE },
    };
    object.put_own(&key, property);
    Ok(())
}

/// `prototype` ya está en la clase y no se puede cambiar. El analizador no puede saberlo si el nombre se calcula.
fn check_static_name(ctx: &mut Context, object: &Object, key: &PropertyKey) -> JsResult<()> {
    if object.has_flag(Flags::CLASS) && *key == ctx.names().prototype {
        return Err(ctx.type_error("Classes may not have a static property named 'prototype'"));
    }
    Ok(())
}

/// Define un método, un `get` o un `set` en un objeto literal o en una clase.
pub(super) fn define_method(
    ctx: &mut Context,
    target: &Value,
    key: &Value,
    kind: crate::code::MethodKind,
    func: &Value,
) -> JsResult<()> {
    use crate::code::MethodKind::{ClassGetter, ClassMethod, ClassSetter, ObjectGetter, ObjectMethod, ObjectSetter};
    let (Value::Object(object), Value::Object(func)) = (target, func) else { return Ok(()) };
    let key = key.to_property_key(ctx)?;
    check_static_name(ctx, object, &key)?;
    let enumerable = Some(matches!(kind, ObjectMethod | ObjectGetter | ObjectSetter));
    let empty = PropertyDescriptor { enumerable, configurable: Some(true), ..PropertyDescriptor::default() };
    let desc = match kind {
        ObjectMethod | ClassMethod => {
            PropertyDescriptor { value: Some(Value::Object(func.clone())), writable: Some(true), ..empty }
        }
        ObjectGetter | ClassGetter => PropertyDescriptor { get: Some(Some(func.clone())), ..empty },
        ObjectSetter | ClassSetter => PropertyDescriptor { set: Some(Some(func.clone())), ..empty },
    };
    object.define_property_or_throw(ctx, &key, desc)
}
