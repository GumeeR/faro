//! Métodos internos: lo que la norma llama `[[Get]]`, `[[Set]]`, `[[DefineOwnProperty]]`…
//!
//! Cada objeto lleva un puntero a su tabla de [`InternalMethods`]. La mayoría comparte [`ORDINARY`]; un array, un `Proxy` o
//! un objeto del anfitrión tienen la suya, que solo cambia lo que hacen distinto. Todo lo que trabaja con objetos pasa por
//! la tabla, y así una clase nueva de objeto no obliga a tocar nada más.

use std::rc::Rc;

use super::proxy::refusal;
use super::{Flags, Namespace, Object, Property, PropertyDescriptor, new_prototype};
use crate::gc::Heap;
use crate::key::{PropertyKey, ToKey};
use crate::shape::{Attrs, Integrity};
use crate::{Context, JsResult, Value};

/// Tabla de métodos internos de una clase de objetos.
///
/// Para una clase nueva se parte de [`InternalMethods::ORDINARY`]:
///
/// ```
/// use faro_js::{Context, InternalMethods, JsResult, Object, PropertyKey};
///
/// fn no_delete(_: &mut Context, _: &Object, _: &PropertyKey) -> JsResult<bool> {
///     Ok(false)
/// }
/// static INDELIBLE: InternalMethods = InternalMethods { delete: no_delete, ..InternalMethods::ORDINARY };
/// ```
pub struct InternalMethods {
    /// `[[GetPrototypeOf]]`
    pub get_prototype_of: fn(&mut Context, &Object) -> JsResult<Option<Object>>,
    /// `[[SetPrototypeOf]]`: falso si no se permite.
    pub set_prototype_of: fn(&mut Context, &Object, Option<Object>) -> JsResult<bool>,
    /// `[[IsExtensible]]`
    pub is_extensible: fn(&mut Context, &Object) -> JsResult<bool>,
    /// `[[PreventExtensions]]`: falso si no se permite.
    pub prevent_extensions: fn(&mut Context, &Object) -> JsResult<bool>,
    /// `[[GetOwnProperty]]`
    pub get_own_property: fn(&mut Context, &Object, &PropertyKey) -> JsResult<Option<Property>>,
    /// `[[DefineOwnProperty]]`: falso si no se permite.
    pub define_own_property: fn(&mut Context, &Object, &PropertyKey, PropertyDescriptor) -> JsResult<bool>,
    /// `[[HasProperty]]`
    pub has_property: fn(&mut Context, &Object, &PropertyKey) -> JsResult<bool>,
    /// `[[Get]]`: el último argumento es el `this` de los `get`.
    pub get: fn(&mut Context, &Object, &PropertyKey, &Value) -> JsResult,
    /// `[[Set]]`: falso si no se permite. El último argumento es el objeto que recibe el valor.
    pub set: fn(&mut Context, &Object, &PropertyKey, Value, &Value) -> JsResult<bool>,
    /// `[[Delete]]`: falso si no se permite.
    pub delete: fn(&mut Context, &Object, &PropertyKey) -> JsResult<bool>,
    /// `[[OwnPropertyKeys]]`
    pub own_keys: fn(&mut Context, &Object) -> JsResult<Vec<PropertyKey>>,
    /// `[[Call]]`: recibe `this` y los argumentos. Solo se usa si el objeto se puede llamar.
    pub call: fn(&mut Context, &Object, &Value, &[Value]) -> JsResult,
    /// `[[Construct]]`: recibe los argumentos y `new.target`. Solo se usa si el objeto es un constructor.
    pub construct: fn(&mut Context, &Object, &[Value], &Object) -> JsResult<Object>,
}

impl InternalMethods {
    /// Los de los objetos corrientes.
    pub const ORDINARY: InternalMethods = InternalMethods {
        get_prototype_of: |_, object| Ok(object.raw_proto()),
        set_prototype_of: ordinary_set_prototype_of,
        is_extensible: |_, object| Ok(!object.has_flag(Flags::NOT_EXTENSIBLE)),
        prevent_extensions: |_, object| {
            if !object.has_flag(Flags::NOT_EXTENSIBLE) {
                object.close(Integrity::Closed);
            }
            Ok(true)
        },
        get_own_property: |_, object, key| Ok(object.own(key)),
        define_own_property: ordinary_define_own_property,
        has_property: ordinary_has_property,
        get: ordinary_get,
        set: ordinary_set,
        delete: ordinary_delete,
        own_keys: |_, object| Ok(object.stored_keys()),
        call: crate::function::call,
        construct: crate::function::construct,
    };
}

/// Tabla de los objetos corrientes y de las funciones.
pub(crate) static ORDINARY: InternalMethods = InternalMethods::ORDINARY;

/// Tabla de `Object.prototype`, cuyo prototipo no se puede cambiar.
static IMMUTABLE_PROTOTYPE: InternalMethods = InternalMethods {
    set_prototype_of: |_, object, proto| Ok(object.raw_proto() == proto),
    ..InternalMethods::ORDINARY
};

/// Crea el que será `Object.prototype`.
pub(crate) fn new_immutable_prototype(heap: &Rc<Heap>) -> Object {
    let object = new_prototype(heap, None);
    object.0.methods.set(&IMMUTABLE_PROTOTYPE);
    object
}

/// `[[GetOwnProperty]]`, sin dar el rodeo por la tabla en los objetos corrientes.
#[inline]
fn own_property(ctx: &mut Context, object: &Object, key: &PropertyKey) -> JsResult<Option<Property>> {
    if std::ptr::eq(object.methods(), &ORDINARY) {
        Ok(object.own(key))
    } else {
        (object.methods().get_own_property)(ctx, object, key)
    }
}

/// Verdadero si lo que pase con esa clave lo dice este prototipo, sin que haya que seguir por los suyos.
#[inline]
fn decides(proto: &Object, key: &PropertyKey) -> bool {
    proto.has_flag(Flags::OPAQUE) || (proto.has_flag(Flags::INTEGER_INDEXED) && key.is_numeric()) || proto.hides(key)
}

fn ordinary_set_prototype_of(_: &mut Context, object: &Object, proto: Option<Object>) -> JsResult<bool> {
    if object.raw_proto() == proto {
        return Ok(true);
    }
    if object.has_flag(Flags::NOT_EXTENSIBLE) {
        return Ok(false);
    }
    let mut next = proto.clone();
    while let Some(ancestor) = next {
        if ancestor.ptr_eq(object) {
            return Ok(false);
        }
        // A partir de un `Proxy` la cadena puede cambiar en cada consulta: la norma deja de mirar.
        if !std::ptr::fn_addr_eq(ancestor.methods().get_prototype_of, ORDINARY.get_prototype_of) {
            break;
        }
        next = ancestor.raw_proto();
    }
    object.set_raw_proto(proto);
    Ok(true)
}

pub(super) fn ordinary_define_own_property(
    ctx: &mut Context,
    object: &Object,
    key: &PropertyKey,
    desc: PropertyDescriptor,
) -> JsResult<bool> {
    let current = own_property(ctx, object, key)?;
    let Some(property) = desc.apply(current, !object.has_flag(Flags::NOT_EXTENSIBLE)) else { return Ok(false) };
    object.put_own(key, property);
    Ok(true)
}

pub(super) fn ordinary_has_property(ctx: &mut Context, object: &Object, key: &PropertyKey) -> JsResult<bool> {
    let mut current = object.clone();
    loop {
        if own_property(ctx, &current, key)?.is_some() {
            return Ok(true);
        }
        let Some(proto) = current.raw_proto() else { return Ok(false) };
        if decides(&proto, key) {
            return (proto.methods().has_property)(ctx, &proto, key);
        }
        current = proto;
    }
}

pub(crate) fn ordinary_get(ctx: &mut Context, object: &Object, key: &PropertyKey, receiver: &Value) -> JsResult {
    let mut current = object.clone();
    loop {
        if let Some(property) = own_property(ctx, &current, key)? {
            return property.read(ctx, receiver);
        }
        let Some(proto) = current.raw_proto() else { return Ok(Value::Undefined) };
        if decides(&proto, key) {
            return (proto.methods().get)(ctx, &proto, key, receiver);
        }
        current = proto;
    }
}

pub(super) fn ordinary_set(
    ctx: &mut Context,
    object: &Object,
    key: &PropertyKey,
    value: Value,
    receiver: &Value,
) -> JsResult<bool> {
    let mut current = object.clone();
    let found = loop {
        if let Some(property) = own_property(ctx, &current, key)? {
            break Some(property);
        }
        let Some(proto) = current.raw_proto() else { break None };
        if decides(&proto, key) {
            return (proto.methods().set)(ctx, &proto, key, value, receiver);
        }
        current = proto;
    };
    match &found {
        Some(Property::Accessor { set: Some(set), .. }) => set.call(ctx, receiver, &[value]).map(|_| true),
        Some(Property::Accessor { set: None, .. }) => Ok(false),
        Some(Property::Data { attrs, .. }) if !attrs.is_writable() => Ok(false),
        // La que se ha encontrado es la suya.
        Some(Property::Data { .. }) if matches!(receiver, Value::Object(r) if r.ptr_eq(&current)) => {
            (current.methods().define_own_property)(ctx, &current, key, PropertyDescriptor::value(value))
        }
        _ => receive(ctx, receiver, key, value),
    }
}

/// Lo que hace quien recibe el valor cuando lo que hereda no tiene nada que decir: cambia su propiedad o la crea.
pub(super) fn receive(ctx: &mut Context, receiver: &Value, key: &PropertyKey, value: Value) -> JsResult<bool> {
    let Value::Object(receiver) = receiver else { return Ok(false) };
    match own_property_of_receiver(ctx, receiver, key)? {
        Some(Property::Data { attrs, .. }) if attrs.is_writable() => {
            (receiver.methods().define_own_property)(ctx, receiver, key, PropertyDescriptor::value(value))
        }
        Some(_) => Ok(false),
        None => receiver.create_data_property(ctx, key, value),
    }
}

/// Quien recibe el valor puede ser cualquier objeto (con `Reflect.set`), así que siempre se pasa por su tabla.
fn own_property_of_receiver(ctx: &mut Context, object: &Object, key: &PropertyKey) -> JsResult<Option<Property>> {
    (object.methods().get_own_property)(ctx, object, key)
}

pub(super) fn ordinary_delete(ctx: &mut Context, object: &Object, key: &PropertyKey) -> JsResult<bool> {
    match own_property(ctx, object, key)? {
        None => Ok(true),
        Some(property) if property.attrs().is_configurable() => {
            object.remove_own(key);
            Ok(true)
        }
        Some(_) => Ok(false),
    }
}

/// Operaciones que pueden ejecutar JavaScript, y por tanto fallar con cualquier valor.
impl Object {
    /// `objeto[clave]`
    ///
    /// # Errors
    ///
    /// Lo que lance un `get` o un `Proxy`.
    pub fn get(&self, ctx: &mut Context, key: impl ToKey) -> JsResult {
        let key = key.to_key(ctx);
        (self.methods().get)(ctx, self, &key, &Value::Object(self.clone()))
    }

    /// `[[Get]]` con otro `this` para los `get`.
    pub(crate) fn get_for(&self, ctx: &mut Context, key: &PropertyKey, receiver: &Value) -> JsResult {
        (self.methods().get)(ctx, self, key, receiver)
    }

    /// `objeto[clave] = valor` en modo estricto.
    ///
    /// # Errors
    ///
    /// Un `TypeError` si la propiedad no se puede escribir, o lo que lance un `set` o un `Proxy`.
    pub fn set(&self, ctx: &mut Context, key: impl ToKey, value: impl Into<Value>) -> JsResult<()> {
        let key = key.to_key(ctx);
        if self.try_set(ctx, &key, value.into())? { Ok(()) } else { Err(self.readonly_error(ctx, &key)) }
    }

    /// `[[Set]]` sobre sí mismo: falso si no se permite.
    pub(crate) fn try_set(&self, ctx: &mut Context, key: &PropertyKey, value: Value) -> JsResult<bool> {
        (self.methods().set)(ctx, self, key, value, &Value::Object(self.clone()))
    }

    /// El error de V8 al escribir en una propiedad que solo tiene función para leerla. Nombra al objeto en el que está, que puede
    /// ser un prototipo.
    pub(crate) fn no_setter_error(&self, ctx: &mut Context, key: &PropertyKey) -> Option<Value> {
        let (holder, Property::Accessor { set: None, .. }) = ordinary_lookup(ctx, self, key)? else { return None };
        let what = ctx.describe(&Value::Object(holder));
        Some(ctx.type_error(format!("Cannot set property {key} of {what} which has only a getter")))
    }

    /// El error de V8 al escribir donde no se puede.
    pub(crate) fn readonly_error(&self, ctx: &mut Context, key: &PropertyKey) -> Value {
        for trap in ["set", "defineProperty"] {
            if let Some(error) = refusal(ctx, self, trap, Some(key)) {
                return error;
            }
        }
        // El espacio de nombres de un módulo no deja escribir nada, ni siquiera a través de quien lo tenga por prototipo.
        let mut chain = std::iter::successors(Some(self.clone()), Object::raw_proto);
        if let Some(namespace) = chain.find(Object::is::<Namespace>) {
            let what = ctx.describe(&Value::Object(namespace));
            return ctx.type_error(format!("Cannot assign to property '{key}' of {what}"));
        }
        let value = Value::Object(self.clone());
        let (kind, what) = (value.type_of(), ctx.describe(&value));
        if self.hides(key) {
            return match self.raw_proto().and_then(|proto| ordinary_lookup(ctx, &proto, key)) {
                Some((_, Property::Accessor { .. })) => {
                    ctx.type_error(format!("Cannot set property {key} of {what} which has only a getter"))
                }
                Some((_, Property::Data { .. })) => ctx.type_error(format!("Cannot redefine property: {key}")),
                None => {
                    let class = what.trim_start_matches("#<").trim_end_matches('>');
                    let why = "Named property setter is not supported.";
                    ctx.type_error(format!("Failed to set a named property '{key}' on '{class}': {why}"))
                }
            };
        }
        let readonly = format!("Cannot assign to read only property '{key}' of {kind} '{what}'");
        if let Some(error) = self.no_setter_error(ctx, key) {
            return error;
        }
        match (self.methods().get_own_property)(ctx, self, key) {
            Err(error) => error,
            // `length = 0` se ha parado en un elemento que no se puede borrar.
            Ok(Some(_)) if self.is_array() && *key == ctx.names().length && !self.has_flag(Flags::FIXED_LENGTH) => {
                let last = self.array_length().saturating_sub(1);
                ctx.type_error(format!("Cannot delete property '{last}' of {what}"))
            }
            Ok(Some(_)) => ctx.type_error(readonly),
            Ok(None) => match ordinary_lookup(ctx, self, key) {
                Some((_, property)) if !property.attrs().is_writable() => ctx.type_error(readonly),
                _ if self.has_flag(Flags::FIXED_LENGTH)
                    && !self.has_flag(Flags::NOT_EXTENSIBLE)
                    && matches!(key, PropertyKey::Index(_)) =>
                {
                    ctx.type_error(format!("Cannot assign to read only property 'length' of object '{what}'"))
                }
                _ => ctx.type_error(format!("Cannot add property {key}, object is not extensible")),
            },
        }
    }

    /// `clave in objeto`
    ///
    /// # Errors
    ///
    /// Lo que lance un `Proxy`.
    pub fn has_property(&self, ctx: &mut Context, key: impl ToKey) -> JsResult<bool> {
        let key = key.to_key(ctx);
        (self.methods().has_property)(ctx, self, &key)
    }

    /// `Object.hasOwn(objeto, clave)`
    ///
    /// # Errors
    ///
    /// Lo que lance un `Proxy`.
    pub fn has_own_property(&self, ctx: &mut Context, key: impl ToKey) -> JsResult<bool> {
        let key = key.to_key(ctx);
        Ok(self.own_property(ctx, &key)?.is_some())
    }

    /// `Object.getOwnPropertyDescriptor(objeto, clave)`
    ///
    /// # Errors
    ///
    /// Lo que lance un `Proxy`.
    pub fn own_property(&self, ctx: &mut Context, key: impl ToKey) -> JsResult<Option<Property>> {
        let key = key.to_key(ctx);
        own_property(ctx, self, &key)
    }

    /// `Reflect.defineProperty(objeto, clave, descriptor)`: falso si no se permite.
    ///
    /// # Errors
    ///
    /// Lo que lance un `Proxy`.
    pub fn define_property(
        &self,
        ctx: &mut Context,
        key: impl ToKey,
        desc: impl Into<PropertyDescriptor>,
    ) -> JsResult<bool> {
        let key = key.to_key(ctx);
        (self.methods().define_own_property)(ctx, self, &key, desc.into())
    }

    /// `Object.defineProperty(objeto, clave, descriptor)`
    ///
    /// # Errors
    ///
    /// Un `TypeError` si no se permite, o lo que lance un `Proxy`.
    pub fn define_property_or_throw(
        &self,
        ctx: &mut Context,
        key: impl ToKey,
        desc: impl Into<PropertyDescriptor>,
    ) -> JsResult<()> {
        let key = key.to_key(ctx);
        if (self.methods().define_own_property)(ctx, self, &key, desc.into())? {
            return Ok(());
        }
        if let Some(error) = refusal(ctx, self, "defineProperty", Some(&key)) {
            return Err(error);
        }
        let is_element = self.has_flag(Flags::INTEGER_INDEXED) && key.is_numeric();
        let exists = is_element || own_property(ctx, self, &key)?.is_some();
        Err(ctx.type_error(if exists {
            format!("Cannot redefine property: {key}")
        } else {
            format!("Cannot define property {key}, object is not extensible")
        }))
    }

    /// `CreateDataProperty`: crea una propiedad corriente aunque el prototipo tenga un `set`. Falso si no se permite.
    ///
    /// # Errors
    ///
    /// Lo que lance un `Proxy`.
    pub fn create_data_property(&self, ctx: &mut Context, key: impl ToKey, value: impl Into<Value>) -> JsResult<bool> {
        self.define_property(ctx, key, PropertyDescriptor::data(value.into(), Attrs::ALL))
    }

    /// Igual que [`create_data_property`](Object::create_data_property), con un error si no se permite.
    ///
    /// # Errors
    ///
    /// Un `TypeError` si no se permite, o lo que lance un `Proxy`.
    pub fn create_data_property_or_throw(
        &self,
        ctx: &mut Context,
        key: impl ToKey,
        value: impl Into<Value>,
    ) -> JsResult<()> {
        self.define_property_or_throw(ctx, key, PropertyDescriptor::data(value.into(), Attrs::ALL))
    }

    /// `Reflect.deleteProperty(objeto, clave)`: falso si no se permite.
    ///
    /// # Errors
    ///
    /// Lo que lance un `Proxy`.
    pub fn delete_property(&self, ctx: &mut Context, key: impl ToKey) -> JsResult<bool> {
        let key = key.to_key(ctx);
        (self.methods().delete)(ctx, self, &key)
    }

    /// `delete objeto[clave]` en modo estricto.
    ///
    /// # Errors
    ///
    /// Un `TypeError` si no se permite, o lo que lance un `Proxy`.
    pub fn delete_property_or_throw(&self, ctx: &mut Context, key: impl ToKey) -> JsResult<()> {
        let key = key.to_key(ctx);
        if (self.methods().delete)(ctx, self, &key)? {
            return Ok(());
        }
        if let Some(error) = refusal(ctx, self, "deleteProperty", Some(&key)) {
            return Err(error);
        }
        let what = ctx.describe(&Value::Object(self.clone()));
        Err(ctx.type_error(format!("Cannot delete property '{key}' of {what}")))
    }

    /// `Object.keys(objeto)`: los nombres enumerables propios, sin símbolos.
    pub(crate) fn enumerable_names(&self, ctx: &mut Context) -> JsResult<Vec<PropertyKey>> {
        if self.is_plain() {
            return Ok(self.stored_enumerable_names());
        }
        let mut names = Vec::new();
        for key in self.own_keys(ctx)?.into_iter().filter(|key| !key.is_symbol()) {
            if own_property(ctx, self, &key)?.is_some_and(|property| property.attrs().is_enumerable()) {
                names.push(key);
            }
        }
        Ok(names)
    }

    /// `Reflect.ownKeys(objeto)`
    ///
    /// # Errors
    ///
    /// Lo que lance un `Proxy`.
    pub fn own_keys(&self, ctx: &mut Context) -> JsResult<Vec<PropertyKey>> {
        (self.methods().own_keys)(ctx, self)
    }

    /// `Object.getPrototypeOf(objeto)`
    ///
    /// # Errors
    ///
    /// Lo que lance un `Proxy`.
    pub fn prototype(&self, ctx: &mut Context) -> JsResult<Option<Object>> {
        (self.methods().get_prototype_of)(ctx, self)
    }

    /// `Reflect.setPrototypeOf(objeto, prototipo)`: falso si no se permite.
    ///
    /// # Errors
    ///
    /// Lo que lance un `Proxy`.
    pub fn set_prototype(&self, ctx: &mut Context, proto: Option<Object>) -> JsResult<bool> {
        (self.methods().set_prototype_of)(ctx, self, proto)
    }

    /// `Object.isExtensible(objeto)`
    ///
    /// # Errors
    ///
    /// Lo que lance un `Proxy`.
    pub fn is_extensible(&self, ctx: &mut Context) -> JsResult<bool> {
        (self.methods().is_extensible)(ctx, self)
    }

    /// `Reflect.preventExtensions(objeto)`: falso si no se permite.
    ///
    /// # Errors
    ///
    /// Lo que lance un `Proxy`.
    pub fn prevent_extensions(&self, ctx: &mut Context) -> JsResult<bool> {
        (self.methods().prevent_extensions)(ctx, self)
    }

    /// Llama a la función.
    ///
    /// # Errors
    ///
    /// Un `TypeError` si no es una función, o lo que ella lance.
    pub fn call(&self, ctx: &mut Context, this: &Value, args: &[Value]) -> JsResult {
        if !self.is_callable() {
            let what = ctx.describe(&Value::Object(self.clone()));
            return Err(ctx.type_error(format!("{what} is not a function")));
        }
        (self.methods().call)(ctx, self, this, args)
    }

    /// `new objeto(...args)`
    ///
    /// # Errors
    ///
    /// Un `TypeError` si no es un constructor, o lo que él lance.
    pub fn construct(&self, ctx: &mut Context, args: &[Value]) -> JsResult<Object> {
        self.construct_with(ctx, args, self)
    }

    /// `Reflect.construct(objeto, args, new_target)`
    ///
    /// # Errors
    ///
    /// Un `TypeError` si no es un constructor, o lo que él lance.
    pub fn construct_with(&self, ctx: &mut Context, args: &[Value], new_target: &Object) -> JsResult<Object> {
        if !self.is_constructor() {
            let what = ctx.describe(&Value::Object(self.clone()));
            return Err(ctx.type_error(format!("{what} is not a constructor")));
        }
        (self.methods().construct)(ctx, self, args, new_target)
    }

    /// `GetMethod`: la propiedad, que tiene que ser una función, o `None` si es `undefined` o `null`.
    ///
    /// # Errors
    ///
    /// Un `TypeError` si es otra cosa, o lo que lance leerla.
    pub fn get_method(&self, ctx: &mut Context, key: impl ToKey) -> JsResult<Option<Object>> {
        let key = key.to_key(ctx);
        Value::Object(self.clone()).get_method(ctx, &key)
    }

    /// `objeto[clave](...args)`
    ///
    /// # Errors
    ///
    /// Un `TypeError` si no es una función, o lo que ella lance.
    pub fn invoke(&self, ctx: &mut Context, key: impl ToKey, args: &[Value]) -> JsResult {
        let key = key.to_key(ctx);
        let this = Value::Object(self.clone());
        match self.get(ctx, &key)? {
            Value::Object(function) if function.is_callable() => function.call(ctx, &this, args),
            _ => {
                let what = ctx.describe(&this);
                Err(ctx.type_error(format!("{what}.{key} is not a function")))
            }
        }
    }
}

/// Busca una propiedad por la cadena de prototipos sin ejecutar nada que no sea un objeto exótico propio del motor.
fn ordinary_lookup(ctx: &mut Context, object: &Object, key: &PropertyKey) -> Option<(Object, Property)> {
    let mut current = Some(object.clone());
    while let Some(object) = current.filter(|o| !o.has_flag(Flags::OPAQUE)) {
        if let Ok(Some(property)) = own_property(ctx, &object, key) {
            return Some((object, property));
        }
        current = object.raw_proto();
    }
    None
}
