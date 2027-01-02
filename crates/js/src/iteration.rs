//! El protocolo de iteración visto desde Rust.

use crate::builtins::{iterator, map, regexp, set};
use crate::key::PropertyKey;
use crate::memory::List;
use crate::object::{Flags, Object, Slot};
use crate::realm::Realm;
use crate::vm::coroutine;
use crate::{Context, JsResult, Value};

/// Iterador en marcha: el objeto y su método `next`, que la norma lee una sola vez.
///
/// ```
/// use faro_js::Context;
///
/// let mut ctx = Context::new();
/// let set = ctx.eval("new Set([1, 2, 1])").unwrap();
/// let mut iterator = ctx.get_iterator(&set).unwrap();
/// let mut items = Vec::new();
/// while let Some(item) = iterator.next(&mut ctx).unwrap() {
///     items.push(item.as_number().unwrap());
/// }
/// assert_eq!(items, [1.0, 2.0]);
/// ```
#[derive(Clone)]
pub struct IteratorRecord {
    pub(crate) iterator: Object,
    pub(crate) next: Value,
}

impl IteratorRecord {
    /// `GetIteratorDirect`: lee `next` de un objeto que ya es un iterador.
    pub(crate) fn direct(ctx: &mut Context, iterator: Object) -> JsResult<IteratorRecord> {
        let key = ctx.names().next.clone();
        let next = iterator.get(ctx, &key)?;
        Ok(IteratorRecord { iterator, next })
    }

    /// El siguiente elemento, o `None` si ya no quedan.
    ///
    /// # Errors
    ///
    /// Lo que lance el iterador. Después de un error no hay que cerrarlo.
    #[allow(clippy::should_implement_trait)]
    pub fn next(&mut self, ctx: &mut Context) -> JsResult<Option<Value>> {
        ctx.tick()?;
        if let Some(step) = step_builtin(ctx, &self.iterator, &self.next) {
            return step;
        }
        let result = self.advance(ctx)?;
        iter_result(ctx, &result)
    }

    /// Llama a `next` y devuelve su resultado sin mirarlo.
    fn advance(&self, ctx: &mut Context) -> JsResult {
        let this = Value::Object(self.iterator.clone());
        match &self.next {
            Value::Object(next) if next.is_callable() => next.call(ctx, &this, &[]),
            other => {
                let what = ctx.describe(other);
                Err(ctx.type_error(format!("{what} is not a function")))
            }
        }
    }

    /// `IteratorClose`: avisa al iterador de que no se van a pedir más elementos. Si `completion` ya es un error, es el que
    /// se devuelve aunque cerrar también falle.
    ///
    /// # Errors
    ///
    /// El de `completion` o, si no lo hay, el que dé el iterador al cerrarse.
    pub fn close<T>(&self, ctx: &mut Context, completion: JsResult<T>) -> JsResult<T> {
        let key = ctx.names().return_.clone();
        let iterator = Value::Object(self.iterator.clone());
        let closed = match closing_method(ctx, &iterator, &key) {
            Ok(None) => return completion,
            Ok(Some(method)) => method.call(ctx, &iterator, &[]),
            Err(error) => Err(error),
        };
        let value = completion?;
        check_result(ctx, &closed?)?;
        Ok(value)
    }
}

/// El método `return` o `throw` de un iterador, si lo tiene. Lo que no es una función da el mismo error que llamarlo.
pub(crate) fn closing_method(ctx: &mut Context, iterator: &Value, key: &PropertyKey) -> JsResult<Option<Object>> {
    match ctx.get_value(iterator, key)? {
        Value::Undefined | Value::Null => Ok(None),
        Value::Object(method) if method.is_callable() => Ok(Some(method)),
        other => Err(ctx.not_a_function(&other)),
    }
}

/// Lee un resultado de `next`: el valor, o `None` si ha terminado.
pub(crate) fn iter_result(ctx: &mut Context, result: &Value) -> JsResult<Option<Value>> {
    if is_done(ctx, result)? {
        return Ok(None);
    }
    let key = ctx.names().value.clone();
    ctx.get_value(result, &key).map(Some)
}

/// Verdadero si un resultado de `next` dice que no quedan más.
pub(crate) fn is_done(ctx: &mut Context, result: &Value) -> JsResult<bool> {
    let key = ctx.names().done.clone();
    Ok(check_result(ctx, result)?.get(ctx, &key)?.to_boolean())
}

/// Lo que devuelven los métodos de un iterador tiene que ser un objeto.
pub(crate) fn check_result<'a>(ctx: &mut Context, result: &'a Value) -> JsResult<&'a Object> {
    match result {
        Value::Object(result) => Ok(result),
        other => {
            let what = ctx.describe(other);
            Err(ctx.type_error(format!("Iterator result {what} is not an object")))
        }
    }
}

/// Avanza un iterador predefinido sin crear el objeto `{value, done}`. `None` si no lo es o si le han cambiado `next`.
pub(crate) fn step_builtin(ctx: &mut Context, iterator: &Object, next: &Value) -> Option<JsResult<Option<Value>>> {
    let Value::Object(next) = next else { return None };
    let realm = ctx.realm();
    let intrinsics = realm.intrinsics();
    if *next == intrinsics.array_iterator_next {
        iterator::step_array(ctx, iterator)
    } else if *next == intrinsics.map_iterator_next {
        map::step(ctx, iterator)
    } else if *next == intrinsics.set_iterator_next {
        set::step(ctx, iterator)
    } else if *next == intrinsics.regexp_string_iterator_next {
        regexp::step_string_iterator(ctx, iterator)
    } else if *next == intrinsics.generator_next {
        coroutine::step(ctx, iterator)
    } else {
        None
    }
}

impl Context {
    /// `valor[Symbol.iterator]()`
    ///
    /// # Errors
    ///
    /// Un `TypeError` si no se puede recorrer, o lo que lance su código.
    pub fn get_iterator(&mut self, value: &Value) -> JsResult<IteratorRecord> {
        let key = self.names().symbol_iterator.clone();
        let method = if value.is_nullish() { Value::Undefined } else { self.get_value(value, &key)? };
        match method.as_callable() {
            Some(method) => self.iterator_from_method(value, method),
            None => Err(self.not_iterable(value)),
        }
    }

    pub(crate) fn iterator_from_method(&mut self, value: &Value, method: &Object) -> JsResult<IteratorRecord> {
        match method.call(self, value, &[])? {
            Value::Object(iterator) => IteratorRecord::direct(self, iterator),
            _ => Err(self.type_error("Result of the Symbol.iterator method is not an object")),
        }
    }

    /// Recorre un valor. Si `visit` falla, cierra el iterador y devuelve ese error.
    ///
    /// # Errors
    ///
    /// Lo que lancen el iterador o `visit`.
    pub fn iterate(
        &mut self,
        value: &Value,
        mut visit: impl FnMut(&mut Context, Value) -> JsResult<()>,
    ) -> JsResult<()> {
        let mut iterator = self.get_iterator(value)?;
        while let Some(item) = iterator.next(self)? {
            if let Err(error) = visit(self, item) {
                return iterator.close(self, Err(error));
            }
        }
        Ok(())
    }

    /// Los elementos de un valor que se puede recorrer.
    ///
    /// # Errors
    ///
    /// Lo que lance el iterador.
    pub fn list_from_iterable(&mut self, value: &Value) -> JsResult<Vec<Value>> {
        if let Value::Object(object) = value
            && self.iterates_plainly(object)
            && let Some(items) = object.packed_elements()
        {
            return Ok(items);
        }
        let mut iterator = self.get_iterator(value)?;
        let mut items = List::default();
        while let Some(item) = iterator.next(self)? {
            items.push(item);
        }
        Ok(items.take())
    }

    /// Verdadero si es un array que se recorre como se espera: nadie ha cambiado `Symbol.iterator` ni el iterador de los
    /// arrays. Entonces basta con ir leyendo sus elementos.
    pub(crate) fn iterates_plainly(&mut self, object: &Object) -> bool {
        if !object.is_array() {
            return false;
        }
        // Casi siempre se acaba de comprobar, y nada ha cambiado.
        let realm = self.current_realm();
        let intrinsics = realm.intrinsics();
        {
            let props = object.props().borrow();
            if props.proto.as_ref() != Some(&intrinsics.array_prototype)
                || (props.shape.count() > 0 && props.shape.lookup(&self.names_ref().symbol_iterator).is_some())
            {
                return false;
            }
        }
        self.arrays_iterate_plainly()
    }

    /// Lo mismo, de un array recién hecho.
    pub(crate) fn arrays_iterate_plainly(&mut self) -> bool {
        let realm = self.current_realm();
        let epoch = self.heap().proto_epoch.get();
        let mut state = realm.inner().array_iteration.get();
        if state.slots.is_none() || state.epoch != epoch {
            let realm = self.realm();
            let protos = [&realm.intrinsics().array_prototype, &realm.intrinsics().array_iterator_prototype];
            let is_same = state.slots.is_some() && protos.iter().all(|proto| proto.changed_at() <= state.epoch);
            if !is_same {
                protos.iter().for_each(|proto| proto.watch());
                state.slots = self.find_array_iteration(&realm);
            }
            state.epoch = epoch;
            realm.inner().array_iteration.set(state);
        }
        let Some((iterator, next)) = state.slots else { return false };
        let intrinsics = self.current_realm().intrinsics();
        let holds = |object: &Object, slot: u32, expected: &Object| {
            matches!(object.props().borrow().slots.get(slot as usize),
                Some(Slot::Data(Value::Object(value))) if value == expected)
        };
        holds(&intrinsics.array_prototype, iterator, &intrinsics.array_values)
            && holds(&intrinsics.array_iterator_prototype, next, &intrinsics.array_iterator_next)
    }

    /// Un array del motor sin un iterador propio, lo haya cambiado o no la página: el de siempre, o uno que lleve copiados sus métodos.
    pub(crate) fn is_own_array(&self, object: &Object) -> bool {
        let intrinsics = self.current_realm().intrinsics();
        let iterator = &self.names_ref().symbol_iterator;
        object.is_array()
            && !object.has_own(iterator)
            && object.raw_proto().is_some_and(|proto| {
                proto == intrinsics.array_prototype
                    || proto.find_own(iterator).is_some_and(|(at, _)| {
                        matches!(proto.props().borrow().slots.get(at),
                            Some(Slot::Data(Value::Object(values))) if *values == intrinsics.array_values)
                    })
            })
    }

    /// Busca las propiedades de las que depende. Si alguien ha añadido un `return` a los iteradores de array, no son
    /// corrientes: habría que llamarlo al salir de un bucle.
    fn find_array_iteration(&mut self, realm: &Realm) -> Option<(u32, u32)> {
        let names = self.names();
        let intrinsics = realm.intrinsics();
        let slot = |object: &Object, key: &PropertyKey| object.find_own(key).map(|(at, _)| at as u32);
        let mut current = Some(intrinsics.array_iterator_prototype.clone());
        while let Some(object) = current {
            if object.has_any_flag(Flags::UNCACHEABLE) || object.has_own(&names.return_) {
                return None;
            }
            current = object.raw_proto();
        }
        Some((
            slot(&intrinsics.array_prototype, &names.symbol_iterator)?,
            slot(&intrinsics.array_iterator_prototype, &names.next)?,
        ))
    }

    /// `{value, done}`
    pub(crate) fn iter_result_object(&mut self, value: Value, done: bool) -> Value {
        let realm = self.realm();
        let shape = realm.iter_result_shape();
        let proto = realm.intrinsics().object_prototype.clone();
        let mut new = crate::object::NewObject::ordinary(shape, Some(proto));
        new.slots.extend([Slot::Data(value), Slot::Data(Value::Bool(done))]);
        Value::Object(new.alloc(self.heap()))
    }
}
