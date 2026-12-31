//! Los objetos `String`: cada unidad del texto es una propiedad con índice que no se puede cambiar.

use super::internal::ordinary_define_own_property;
use super::{Flags, InternalMethods, NewObject, Object, Property};
use crate::builtins::Wrapper;
use crate::key::PropertyKey;
use crate::shape::Attrs;
use crate::{Context, JsString, Value};

static STRING: InternalMethods = InternalMethods {
    get_own_property: |_, object, key| Ok(unit_property(object, key).or_else(|| object.own(key))),
    define_own_property: |ctx, object, key, desc| match unit_property(object, key) {
        // Solo vale «redefinirla» como ya es.
        Some(current) => Ok(desc.apply(Some(current), false).is_some()),
        None => ordinary_define_own_property(ctx, object, key, desc),
    },
    own_keys: |_, object| {
        let len = text(object).map_or(0, |t| t.len());
        let mut keys: Vec<PropertyKey> = (0..len as u32).map(PropertyKey::Index).collect();
        keys.append(&mut object.stored_keys());
        Ok(keys)
    },
    ..InternalMethods::ORDINARY
};

fn text(object: &Object) -> Option<JsString> {
    match &object.data::<Wrapper>()?.0 {
        Value::String(text) => Some(text.clone()),
        _ => None,
    }
}

fn unit_property(object: &Object, key: &PropertyKey) -> Option<Property> {
    let PropertyKey::Index(index) = key else { return None };
    let unit = text(object)?.unit(*index as usize)?;
    Some(Property::data(JsString::from_unit(unit), Attrs::ENUMERABLE))
}

/// `new String(text)`, con el prototipo dado.
pub(crate) fn new_string_object(ctx: &mut Context, text: JsString, proto: &Object) -> Object {
    let length = text.len() as u32;
    let mut new = NewObject::with_proto(ctx.heap(), Some(proto)).data(Wrapper(Value::String(text)));
    new.methods = &STRING;
    new.flags = Flags::EXOTIC_INDICES;
    let object = new.alloc(ctx.heap());
    object.put_own(&ctx.names().length, Property::data(length, Attrs::NONE));
    object
}
