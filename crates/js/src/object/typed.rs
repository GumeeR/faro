//! Los métodos internos de los arrays con tipo.
//!
//! Un texto que es la forma canónica de un número (`"3"`, `"-0"`, `"1.5"`, `"NaN"`) nunca es para ellos una propiedad corriente: o es un
//! elemento, o no existe, y no se mira en los prototipos.

use std::rc::Rc;

use super::internal::{
    ordinary_define_own_property, ordinary_delete, ordinary_get, ordinary_has_property, ordinary_set,
};
use super::{Flags, InternalMethods, Kind, NewObject, Object, Property, PropertyDescriptor};
use crate::binary::View;
use crate::gc::Heap;
use crate::key::PropertyKey;
use crate::number::{self, string_to_number};
use crate::shape::{Attrs, Integrity};
use crate::{Context, JsResult, Value};

static TYPED: InternalMethods = InternalMethods {
    prevent_extensions,
    get_own_property: |_, object, key| match position(key) {
        Position::Named => Ok(object.own(key)),
        Position::Nowhere => Ok(None),
        Position::At(index) => {
            let element = object.view().and_then(|view| view.load(index));
            Ok(element.map(|element| Property::data(element, Attrs::ALL)))
        }
    },
    define_own_property,
    has_property: |ctx, object, key| match position(key) {
        Position::Named => ordinary_has_property(ctx, object, key),
        Position::Nowhere => Ok(false),
        Position::At(index) => Ok(has_element(object, index)),
    },
    get: |ctx, object, key, receiver| match position(key) {
        Position::Named => ordinary_get(ctx, object, key, receiver),
        Position::Nowhere => Ok(Value::Undefined),
        Position::At(index) => Ok(object.view().map_or(Value::Undefined, |view| view.get(index))),
    },
    set,
    delete: |ctx, object, key| match position(key) {
        Position::Named => ordinary_delete(ctx, object, key),
        Position::Nowhere => Ok(true),
        Position::At(index) => Ok(!has_element(object, index)),
    },
    own_keys,
    ..InternalMethods::ORDINARY
};

/// Qué es una clave para un array con tipo.
enum Position {
    /// Una propiedad como las de cualquier objeto.
    Named,
    /// Un número que no puede ser el índice de un elemento.
    Nowhere,
    At(usize),
}

fn position(key: &PropertyKey) -> Position {
    match key {
        PropertyKey::Index(index) => Position::At(*index as usize),
        key if key.is_numeric() => Position::Nowhere,
        _ => Position::Named,
    }
}

impl PropertyKey {
    /// `CanonicalNumericIndexString`: verdadero si es la forma en que se escribe algún número.
    pub(crate) fn is_numeric(&self) -> bool {
        let atom = match self {
            PropertyKey::Index(_) => return true,
            PropertyKey::Symbol(_) => return false,
            PropertyKey::String(atom) => atom.as_string(),
        };
        // Casi ningún nombre empieza así.
        let Some(0x30..=0x39 | 0x2d | 0x49 | 0x4e) = atom.unit(0) else { return false };
        let text = atom.view();
        let n = string_to_number(text);
        number::to_js_string(n).view() == text || (n == 0.0 && n.is_sign_negative() && text.len() == 2)
    }
}

fn has_element(object: &Object, index: usize) -> bool {
    object.view().is_some_and(|view| view.load(index).is_some())
}

/// `TypedArraySetElement`. Escribir donde no hay nada no hace nada, pero el valor se convierte igual.
fn set_element(ctx: &mut Context, object: &Object, index: Option<usize>, value: &Value) -> JsResult<()> {
    let Some(element) = object.element_type() else { return Ok(()) };
    let bits = element.encode(ctx, value)?;
    if let (Some(index), Some(view)) = (index, object.view()) {
        view.store(index, bits);
    }
    Ok(())
}

fn set(ctx: &mut Context, object: &Object, key: &PropertyKey, value: Value, receiver: &Value) -> JsResult<bool> {
    let index = match position(key) {
        Position::Named => return ordinary_set(ctx, object, key, value, receiver),
        Position::Nowhere => None,
        Position::At(index) => Some(index),
    };
    if matches!(receiver, Value::Object(receiver) if receiver == object) {
        return set_element(ctx, object, index, &value).map(|()| true);
    }
    match index {
        Some(index) if has_element(object, index) => ordinary_set(ctx, object, key, value, receiver),
        _ => Ok(true),
    }
}

fn define_own_property(
    ctx: &mut Context,
    object: &Object,
    key: &PropertyKey,
    desc: PropertyDescriptor,
) -> JsResult<bool> {
    let index = match position(key) {
        Position::Named => return ordinary_define_own_property(ctx, object, key, desc),
        Position::Nowhere => return Ok(false),
        Position::At(index) => index,
    };
    let is_restricted = [desc.configurable, desc.enumerable, desc.writable].contains(&Some(false));
    if !has_element(object, index) || desc.is_accessor() || is_restricted {
        return Ok(false);
    }
    if let Some(value) = &desc.value {
        set_element(ctx, object, Some(index), value)?;
    }
    Ok(true)
}

/// Un array que puede ganar o perder elementos no se puede cerrar.
fn prevent_extensions(_: &mut Context, object: &Object) -> JsResult<bool> {
    let can_change = object.view().is_some_and(|view| {
        let data = view.data();
        view.is_tracking() || (data.max_length().is_some() && !data.is_shared())
    });
    if !can_change && !object.has_flag(Flags::NOT_EXTENSIBLE) {
        object.close(Integrity::Closed);
    }
    Ok(!can_change)
}

/// Memoria que puede acabar costando cada clave que se enumera, con su texto y su sitio en una lista.
const KEY_COST: u64 = 256;

fn own_keys(ctx: &mut Context, object: &Object) -> JsResult<Vec<PropertyKey>> {
    let length = object.view().and_then(|view| view.len()).unwrap_or(0);
    // Un elemento puede ocupar un octeto, y su clave, cientos: aunque el array quepa, sus claves pueden no caber.
    if ctx.reserve_bytes(length as u64 * KEY_COST).is_err() {
        return Err(ctx.range_error("Invalid array length"));
    }
    let mut keys: Vec<PropertyKey> = (0..length as u32).map(PropertyKey::Index).collect();
    keys.append(&mut object.stored_keys());
    Ok(keys)
}

/// Crea el array de una vista.
pub(crate) fn new_typed_array(heap: &Rc<Heap>, proto: &Object, view: View) -> Object {
    let mut new = NewObject::with_proto(heap, Some(proto));
    new.kind = Kind::Typed(view);
    new.methods = &TYPED;
    new.flags = Flags::EXOTIC_INDICES.with(Flags::INTEGER_INDEXED);
    new.alloc(heap)
}
