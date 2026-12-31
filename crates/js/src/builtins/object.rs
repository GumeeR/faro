//! `Object`.

use crate::error::ErrorData;
use crate::key::PropertyKey;
use crate::object::{Object, Property, PropertyDescriptor, refusal};
use crate::shape::{Attrs, Integrity};
use crate::{Args, Context, JsResult, JsString, Value};

pub(super) fn install(ctx: &mut Context) {
    let realm = ctx.realm();
    let intrinsics = realm.intrinsics();
    ctx.install_constructor(&intrinsics.object, &intrinsics.object_prototype, "Object", 1, construct);
    ctx.define(&intrinsics.object)
        .method("assign", 2, assign)
        .method("getOwnPropertyDescriptor", 2, get_own_property_descriptor)
        .method("getOwnPropertyDescriptors", 1, get_own_property_descriptors)
        .method("getOwnPropertyNames", 1, |ctx, _, args| own_keys(ctx, args.arg(0), false))
        .method("getOwnPropertySymbols", 1, |ctx, _, args| own_keys(ctx, args.arg(0), true))
        .method("hasOwn", 2, |ctx, _, args| {
            let object = args.arg(0).to_object(ctx)?;
            let key = args.arg(1).to_property_key(ctx)?;
            object.has_own_property(ctx, &key).map(Value::Bool)
        })
        .method("is", 2, |_, _, args| Ok(Value::Bool(args.arg(0).same_value(args.arg(1)))))
        .method("preventExtensions", 1, prevent_extensions)
        .method("seal", 1, |ctx, _, args| set_integrity(ctx, args.arg(0), Integrity::Sealed))
        .method("create", 2, create)
        .method("defineProperties", 2, |ctx, _, args| {
            let Value::Object(object) = args.arg(0) else {
                return Err(ctx.type_error("Object.defineProperties called on non-object"));
            };
            define_all(ctx, object, args.arg(1))?;
            Ok(args.arg(0).clone())
        })
        .method("defineProperty", 3, define_property)
        .method("freeze", 1, |ctx, _, args| set_integrity(ctx, args.arg(0), Integrity::Frozen))
        .method("getPrototypeOf", 1, |ctx, _, args| {
            let object = args.arg(0).to_object(ctx)?;
            Ok(object.prototype(ctx)?.map_or(Value::Null, Value::Object))
        })
        .method("setPrototypeOf", 2, |ctx, _, args| {
            if args.arg(0).is_nullish() {
                return Err(ctx.type_error("Object.setPrototypeOf called on null or undefined"));
            }
            let proto = prototype_argument(ctx, args.arg(1))?;
            if let Value::Object(object) = args.arg(0) {
                set_prototype(ctx, object, proto)?;
            }
            Ok(args.arg(0).clone())
        })
        .method("isExtensible", 1, |ctx, _, args| match args.arg(0) {
            Value::Object(object) => object.is_extensible(ctx).map(Value::Bool),
            _ => Ok(Value::Bool(false)),
        })
        .method("isFrozen", 1, |ctx, _, args| test_integrity(ctx, args.arg(0), Integrity::Frozen))
        .method("isSealed", 1, |ctx, _, args| test_integrity(ctx, args.arg(0), Integrity::Sealed))
        .method("keys", 1, |ctx, _, args| list_enumerable(ctx, args.arg(0), Wanted::Keys))
        .method("entries", 1, |ctx, _, args| list_enumerable(ctx, args.arg(0), Wanted::Entries))
        .method("fromEntries", 1, from_entries)
        .method("values", 1, |ctx, _, args| list_enumerable(ctx, args.arg(0), Wanted::Values))
        .method("groupBy", 2, group_by);
    ctx.define(&intrinsics.object_prototype)
        .method("__defineGetter__", 2, |ctx, this, args| define_accessor(ctx, this, args, true))
        .method("__defineSetter__", 2, |ctx, this, args| define_accessor(ctx, this, args, false))
        .method("hasOwnProperty", 1, |ctx, this, args| {
            let key = args.arg(0).to_property_key(ctx)?;
            this.to_object(ctx)?.has_own_property(ctx, &key).map(Value::Bool)
        })
        .method("__lookupGetter__", 1, |ctx, this, args| lookup_accessor(ctx, this, args.arg(0), true))
        .method("__lookupSetter__", 1, |ctx, this, args| lookup_accessor(ctx, this, args.arg(0), false))
        .method("isPrototypeOf", 1, is_prototype_of)
        .method("propertyIsEnumerable", 1, |ctx, this, args| {
            let key = args.arg(0).to_property_key(ctx)?;
            let property = this.to_object(ctx)?.own_property(ctx, &key)?;
            Ok(Value::Bool(property.is_some_and(|p| p.attrs().is_enumerable())))
        })
        .intrinsic("toString", &intrinsics.object_to_string, 0, to_string)
        .method("valueOf", 0, |ctx, this, _| this.to_object(ctx).map(Value::Object))
        .accessor("__proto__", get_proto, set_proto)
        .method("toLocaleString", 0, |ctx, this, _| {
            let key = ctx.names().to_string.clone();
            let method = ctx.get_value(this, &key)?;
            ctx.callable(&method)?.call(ctx, this, &[])
        });
}

fn construct(ctx: &mut Context, _: &Value, args: &[Value]) -> JsResult {
    let realm = ctx.realm();
    if ctx.new_target().is_some_and(|target| target != realm.intrinsics().object) {
        let proto = ctx.prototype_of_new(|intrinsics| &intrinsics.object_prototype)?;
        return Ok(Value::Object(ctx.new_object_with_proto(Some(&proto))));
    }
    match args.arg(0) {
        Value::Undefined | Value::Null => Ok(Value::Object(ctx.new_object())),
        value => value.to_object(ctx).map(Value::Object),
    }
}

fn assign(ctx: &mut Context, _: &Value, args: &[Value]) -> JsResult {
    let target = args.arg(0).to_object(ctx)?;
    for source in args.iter().skip(1).filter(|source| !source.is_nullish()) {
        let source = source.to_object(ctx)?;
        for key in source.own_keys(ctx)? {
            ctx.tick()?;
            if source.own_property(ctx, &key)?.is_some_and(|p| p.attrs().is_enumerable()) {
                let value = source.get(ctx, &key)?;
                target.set(ctx, &key, value)?;
            }
        }
    }
    Ok(Value::Object(target))
}

fn get_own_property_descriptor(ctx: &mut Context, _: &Value, args: &[Value]) -> JsResult {
    let object = args.arg(0).to_object(ctx)?;
    let key = args.arg(1).to_property_key(ctx)?;
    let property = object.own_property(ctx, &key)?;
    Ok(property.map_or(Value::Undefined, |p| Value::Object(PropertyDescriptor::from(p).to_object(ctx))))
}

fn get_own_property_descriptors(ctx: &mut Context, _: &Value, args: &[Value]) -> JsResult {
    let object = args.arg(0).to_object(ctx)?;
    let result = ctx.new_object();
    for key in object.own_keys(ctx)? {
        ctx.tick()?;
        if let Some(property) = object.own_property(ctx, &key)? {
            let desc = PropertyDescriptor::from(property).to_object(ctx);
            result.create_data_property(ctx, &key, desc)?;
        }
    }
    Ok(Value::Object(result))
}

fn own_keys(ctx: &mut Context, value: &Value, symbols: bool) -> JsResult {
    let keys = value.to_object(ctx)?.own_keys(ctx)?;
    let keys = keys.iter().filter(|key| key.is_symbol() == symbols).map(PropertyKey::to_value).collect();
    Ok(Value::Object(ctx.new_array(keys)))
}

fn prevent_extensions(ctx: &mut Context, _: &Value, args: &[Value]) -> JsResult {
    if let Value::Object(object) = args.arg(0) {
        close(ctx, object)?;
    }
    Ok(args.arg(0).clone())
}

fn close(ctx: &mut Context, object: &Object) -> JsResult<()> {
    if object.prevent_extensions(ctx)? {
        return Ok(());
    }
    let refused = refusal(ctx, object, "preventExtensions", None);
    Err(refused.unwrap_or_else(|| ctx.type_error("Cannot prevent extensions")))
}

/// Un prototipo: un objeto, o `None` si es `null`.
pub(super) fn prototype_argument(ctx: &mut Context, value: &Value) -> JsResult<Option<Object>> {
    match value {
        Value::Object(object) => Ok(Some(object.clone())),
        Value::Null => Ok(None),
        other => {
            let what = ctx.describe(other);
            Err(ctx.type_error(format!("Object prototype may only be an Object or null: {what}")))
        }
    }
}

fn set_prototype(ctx: &mut Context, object: &Object, proto: Option<Object>) -> JsResult<()> {
    if object.set_prototype(ctx, proto.clone())? {
        return Ok(());
    }
    // El mensaje de V8 habla de una propiedad que no hay.
    let key = ctx.names().type_undefined.clone();
    if let Some(error) = refusal(ctx, object, "setPrototypeOf", Some(&key)) {
        return Err(error);
    }
    let what = ctx.describe(&Value::Object(object.clone()));
    let message = if object.is_extensible(ctx)? {
        if *object == ctx.realm().intrinsics().object_prototype {
            "Immutable prototype object 'Object.prototype' cannot have their prototype set".to_owned()
        } else {
            "Cyclic __proto__ value".to_owned()
        }
    } else {
        format!("{what} is not extensible")
    };
    Err(ctx.type_error(message))
}

fn create(ctx: &mut Context, _: &Value, args: &[Value]) -> JsResult {
    let proto = prototype_argument(ctx, args.arg(0))?;
    let object = ctx.new_object_with_proto(proto.as_ref());
    if !args.arg(1).is_undefined() {
        define_all(ctx, &object, args.arg(1))?;
    }
    Ok(Value::Object(object))
}

/// `ObjectDefineProperties`: lee todas las descripciones antes de definir nada.
fn define_all(ctx: &mut Context, object: &Object, descriptions: &Value) -> JsResult<()> {
    let descriptions = descriptions.to_object(ctx)?;
    let mut all = Vec::new();
    for key in descriptions.own_keys(ctx)? {
        ctx.tick()?;
        if descriptions.own_property(ctx, &key)?.is_some_and(|p| p.attrs().is_enumerable()) {
            let desc = descriptions.get(ctx, &key)?;
            all.push((key, PropertyDescriptor::from_object(ctx, &desc)?));
        }
    }
    for (key, desc) in all {
        define(ctx, object, &key, desc)?;
    }
    Ok(())
}

/// Define una propiedad o lanza el error que da `Object.defineProperty`, que para un elemento que no existe es otro que el de los demás.
fn define(ctx: &mut Context, object: &Object, key: &PropertyKey, desc: PropertyDescriptor) -> JsResult<()> {
    if object.element_type().is_some() && key.is_numeric() && !object.has_property(ctx, key)? {
        return Err(ctx.type_error("Invalid typed array index"));
    }
    object.define_property_or_throw(ctx, key, desc)
}

fn define_property(ctx: &mut Context, _: &Value, args: &[Value]) -> JsResult {
    let Value::Object(object) = args.arg(0) else {
        return Err(ctx.type_error("Object.defineProperty called on non-object"));
    };
    let key = args.arg(1).to_property_key(ctx)?;
    let desc = PropertyDescriptor::from_object(ctx, args.arg(2))?;
    define(ctx, object, &key, desc)?;
    Ok(args.arg(0).clone())
}

fn set_integrity(ctx: &mut Context, value: &Value, level: Integrity) -> JsResult {
    let Value::Object(object) = value else { return Ok(value.clone()) };
    if object.is_plain() {
        object.close(level);
        return Ok(value.clone());
    }
    if let Some(length) = object.view().map(|view| view.len()) {
        let verb = if level == Integrity::Frozen { "freeze" } else { "seal" };
        if !object.prevent_extensions(ctx)? {
            return Err(ctx.type_error(format!("Cannot {verb}")));
        }
        if length.is_some_and(|length| length > 0) {
            return Err(ctx.type_error(format!("Cannot {verb} array buffer views with elements")));
        }
    }
    close(ctx, object)?;
    for key in object.own_keys(ctx)? {
        let mut desc = PropertyDescriptor { configurable: Some(false), ..PropertyDescriptor::default() };
        if level == Integrity::Frozen {
            match object.own_property(ctx, &key)? {
                None => continue,
                Some(Property::Data { .. }) => desc.writable = Some(false),
                Some(Property::Accessor { .. }) => {}
            }
        }
        object.define_property_or_throw(ctx, &key, desc)?;
    }
    Ok(value.clone())
}

fn test_integrity(ctx: &mut Context, value: &Value, level: Integrity) -> JsResult {
    let Value::Object(object) = value else { return Ok(Value::Bool(true)) };
    if object.is_extensible(ctx)? {
        return Ok(Value::Bool(false));
    }
    // V8 da por cerrados los elementos de un array con tipo aunque se diga que se pueden configurar.
    let ignores_elements = level == Integrity::Sealed && object.element_type().is_some();
    for key in object.own_keys(ctx)? {
        if ignores_elements && matches!(key, PropertyKey::Index(_)) {
            continue;
        }
        if let Some(property) = object.own_property(ctx, &key)? {
            let is_writable = matches!(property, Property::Data { .. }) && property.attrs().is_writable();
            if property.attrs().is_configurable() || (level == Integrity::Frozen && is_writable) {
                return Ok(Value::Bool(false));
            }
        }
    }
    Ok(Value::Bool(true))
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Wanted {
    Keys,
    Values,
    Entries,
}

fn list_enumerable(ctx: &mut Context, value: &Value, wanted: Wanted) -> JsResult {
    let object = value.to_object(ctx)?;
    if wanted == Wanted::Keys {
        let names = object.enumerable_names(ctx)?.iter().map(PropertyKey::to_value).collect();
        return Ok(Value::Object(ctx.new_array(names)));
    }
    let mut items = Vec::new();
    for key in object.own_keys(ctx)?.into_iter().filter(|key| !key.is_symbol()) {
        ctx.tick()?;
        if object.own_property(ctx, &key)?.is_none_or(|p| !p.attrs().is_enumerable()) {
            continue;
        }
        let value = object.get(ctx, &key)?;
        items.push(match wanted {
            Wanted::Entries => Value::Object(ctx.new_array_of([key.to_value(), value].into_iter())),
            _ => value,
        });
    }
    Ok(Value::Object(ctx.new_array(items)))
}

/// Recorre pares `[clave, valor]`. Lo usan también los constructores de `Map` y `WeakMap`.
pub(super) fn for_each_entry(
    ctx: &mut Context,
    entries: &Value,
    mut visit: impl FnMut(&mut Context, Value, Value) -> JsResult<()>,
) -> JsResult<()> {
    ctx.iterate(entries, |ctx, entry| {
        let Value::Object(pair) = &entry else {
            let what = ctx.describe(&entry);
            return Err(ctx.type_error(format!("Iterator value {what} is not an entry object")));
        };
        let (key, value) = (pair.get(ctx, 0_u32)?, pair.get(ctx, 1_u32)?);
        visit(ctx, key, value)
    })
}

fn from_entries(ctx: &mut Context, _: &Value, args: &[Value]) -> JsResult {
    if args.arg(0).is_nullish() {
        return Err(ctx.type_error("undefined is not iterable"));
    }
    let object = ctx.new_object();
    for_each_entry(ctx, args.arg(0), |ctx, key, value| {
        let key = key.to_property_key(ctx)?;
        object.create_data_property_or_throw(ctx, &key, value)
    })?;
    Ok(Value::Object(object))
}

/// `GroupBy`, sin decidir cómo se comparan las claves: eso lo hace `add`.
pub(super) fn group_into(
    ctx: &mut Context,
    args: &[Value],
    name: &str,
    mut add: impl FnMut(&mut Context, Value, Value) -> JsResult<()>,
) -> JsResult<()> {
    let items = args.arg(0);
    if items.is_nullish() {
        return Err(ctx.type_error(format!("{name} called on null or undefined")));
    }
    let Some(callback) = args.arg(1).as_callable().cloned() else {
        let what = ctx.describe(args.arg(1));
        return Err(ctx.type_error(format!("{what} is not a function")));
    };
    let mut index = 0.0;
    ctx.iterate(items, |ctx, item| {
        let key = callback.call(ctx, &Value::Undefined, &[item.clone(), Value::number(index)])?;
        index += 1.0;
        add(ctx, key, item)
    })
}

fn group_by(ctx: &mut Context, _: &Value, args: &[Value]) -> JsResult {
    let mut groups: Vec<(PropertyKey, Vec<Value>)> = Vec::new();
    let mut places = faro_base::hash::HashMap::default();
    group_into(ctx, args, "Object.groupBy", |ctx, key, item| {
        let key = key.to_property_key(ctx)?;
        let at = *places.entry(key.clone()).or_insert_with(|| {
            groups.push((key, Vec::new()));
            groups.len() - 1
        });
        groups[at].1.push(item);
        Ok(())
    })?;
    let result = ctx.new_object_with_proto(None);
    for (key, items) in groups {
        let items = ctx.new_array(items);
        result.put_own(&key, Property::data(items, Attrs::ALL));
    }
    Ok(Value::Object(result))
}

fn define_accessor(ctx: &mut Context, this: &Value, args: &[Value], is_getter: bool) -> JsResult {
    let object = this.to_object(ctx)?;
    let Some(function) = args.arg(1).as_callable().cloned() else {
        let name = if is_getter { "__defineGetter__" } else { "__defineSetter__" };
        return Err(ctx.type_error(format!("Object.prototype.{name}: Expecting function")));
    };
    let key = args.arg(0).to_property_key(ctx)?;
    let function = Some(Some(function));
    let (get, set) = if is_getter { (function, None) } else { (None, function) };
    let desc = PropertyDescriptor { get, set, enumerable: Some(true), configurable: Some(true), ..Default::default() };
    object.define_property_or_throw(ctx, &key, desc)?;
    Ok(Value::Undefined)
}

fn lookup_accessor(ctx: &mut Context, this: &Value, key: &Value, is_getter: bool) -> JsResult {
    let key = key.to_property_key(ctx)?;
    let mut current = Some(this.to_object(ctx)?);
    while let Some(object) = current {
        match object.own_property(ctx, &key)? {
            Some(Property::Accessor { get, set, .. }) => return Ok(Value::from(if is_getter { get } else { set })),
            Some(Property::Data { .. }) => return Ok(Value::Undefined),
            None => current = object.prototype(ctx)?,
        }
    }
    Ok(Value::Undefined)
}

fn is_prototype_of(ctx: &mut Context, this: &Value, args: &[Value]) -> JsResult {
    let Value::Object(value) = args.arg(0) else { return Ok(Value::Bool(false)) };
    let object = this.to_object(ctx)?;
    let mut current = value.prototype(ctx)?;
    while let Some(proto) = current {
        if proto == object {
            return Ok(Value::Bool(true));
        }
        current = proto.prototype(ctx)?;
    }
    Ok(Value::Bool(false))
}

fn to_string(ctx: &mut Context, this: &Value, _: &[Value]) -> JsResult {
    let object = match this {
        Value::Undefined => return Ok(Value::from("[object Undefined]")),
        Value::Null => return Ok(Value::from("[object Null]")),
        value => value.to_object(ctx)?,
    };
    let builtin = if ctx.is_array_for(&object, "Object.prototype.toString")? {
        "Array"
    } else if object.is_callable() {
        "Function"
    } else if object.is::<ErrorData>() {
        "Error"
    } else {
        match object.class_name() {
            name @ ("Arguments" | "Boolean" | "Number" | "String" | "Date" | "RegExp") => name,
            _ => "Object",
        }
    };
    let key = ctx.names().symbol_to_string_tag.clone();
    let tag = match object.get(ctx, &key)? {
        Value::String(tag) => tag,
        _ => JsString::new(builtin),
    };
    let text = JsString::new("[object ").concat(&tag).and_then(|text| text.concat(&JsString::new("]")));
    text.map(Value::String).ok_or_else(|| ctx.string_too_long())
}

fn get_proto(ctx: &mut Context, this: &Value, _: &[Value]) -> JsResult {
    let object = this.to_object(ctx)?;
    Ok(object.prototype(ctx)?.map_or(Value::Null, Value::Object))
}

fn set_proto(ctx: &mut Context, this: &Value, args: &[Value]) -> JsResult {
    if this.is_nullish() {
        return Err(ctx.type_error("Object.prototype.__proto__ called on null or undefined"));
    }
    let proto = match args.arg(0) {
        Value::Object(proto) => Some(proto.clone()),
        Value::Null => None,
        _ => return Ok(Value::Undefined),
    };
    if let Value::Object(object) = this {
        set_prototype(ctx, object, proto)?;
    }
    Ok(Value::Undefined)
}
