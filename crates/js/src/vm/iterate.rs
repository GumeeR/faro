//! Las instrucciones que recorren iteradores: `for…of`, `yield*`, `...lista` y la desestructuración.
//!
//! Un iterador ocupa tres registros: el objeto, su método `next` y una posición. Un array corriente no crea ninguno: se guarda
//! el propio array, el segundo registro queda vacío y el tercero dice por qué elemento va.

use super::registers::store;
use crate::builtins::iterator;
use crate::code::{Code, Op};
use crate::iteration::{IteratorRecord, closing_method, step_builtin};
pub(super) use crate::iteration::{check_result, is_done, iter_result};
use crate::key::PropertyKey;
use crate::object::Object;
use crate::{Context, JsResult, Value};

/// Lo que da avanzar un iterador.
pub(super) enum Step {
    Value(Value),
    Done,
    /// Hay que llamar a `next`, que está escrito en JavaScript. Los registros de la llamada ya están preparados.
    Call,
}

/// Un array que basta con ir leyendo. Lo que ejecutan varios mundos no usa el `Symbol.iterator` que haya puesto la página.
fn is_plain(ctx: &mut Context, code: &Code, array: &Object) -> bool {
    ctx.iterates_plainly(array) || code.source.is_shared.get() && ctx.is_own_array(array)
}

pub(super) fn get_iterator(
    ctx: &mut Context,
    code: &Code,
    regs: &mut [Value],
    dst: usize,
    src: usize,
    is_loop: bool,
) -> JsResult<()> {
    if is_loop
        && let Value::Object(array) = &regs[src]
        && is_plain(ctx, code, array)
    {
        let array = regs[src].clone();
        regs[dst] = array;
        regs[dst + 1] = Value::Empty;
        regs[dst + 2] = Value::Int(0);
        return Ok(());
    }
    let record = ctx.get_iterator(&regs[src])?;
    regs[dst] = Value::Object(record.iterator);
    regs[dst + 1] = record.next;
    Ok(())
}

pub(super) fn get_async_iterator(ctx: &mut Context, regs: &mut [Value], dst: usize, src: usize) -> JsResult<()> {
    let record = ctx.get_async_iterator(&regs[src])?;
    regs[dst] = Value::Object(record.iterator);
    regs[dst + 1] = record.next;
    Ok(())
}

/// Avanza el iterador que está en `regs[iter]`. `call` es la instrucción siguiente, la que llama a `next` si hace falta.
#[inline]
pub(super) fn next(ctx: &mut Context, regs: &mut [Value], iter: usize, call: Op) -> JsResult<Step> {
    let Value::Object(iterator) = &regs[iter] else { return Ok(Step::Done) };
    if regs[iter + 1].is_empty_marker() {
        let Value::Int(position) = regs[iter + 2] else { return Ok(Step::Done) };
        let index = position as u32;
        let value = match iterator.array_step(index) {
            Some(Some(value)) => value,
            Some(None) => iterator.get(ctx, index)?,
            None => return Ok(Step::Done),
        };
        regs[iter + 2] = Value::Int(position.wrapping_add(1));
        return Ok(Step::Value(value));
    }
    if let Some(step) = step_builtin(ctx, iterator, &regs[iter + 1]) {
        return step.map(|value| value.map_or(Step::Done, Step::Value));
    }
    if let Op::Call { func, .. } = call {
        let func = usize::from(func);
        regs[func] = regs[iter + 1].clone();
        regs[func + 1] = regs[iter].clone();
    }
    Ok(Step::Call)
}

/// Llama a `return`, si lo hay, y da lo que devuelva.
pub(super) fn close(ctx: &mut Context, iterator: &Value, next: &Value) -> JsResult<Option<Value>> {
    // Recorrer un array corriente no crea ningún iterador que haya que avisar.
    if next.is_empty_marker() {
        return Ok(None);
    }
    let key = ctx.names().return_.clone();
    match closing_method(ctx, iterator, &key)? {
        Some(method) => method.call(ctx, iterator, &[]).map(Some),
        None => Ok(None),
    }
}

/// `result.value`
pub(super) fn value_of(ctx: &mut Context, result: &Value) -> JsResult {
    let key = ctx.names().value.clone();
    ctx.get_value(result, &key)
}

/// Los elementos de `...value`.
pub(super) fn spread(ctx: &mut Context, code: &Code, value: &Value, is_last_argument: bool) -> JsResult<Vec<Value>> {
    ctx.tick()?;
    if let Value::Object(array) = value
        && is_plain(ctx, code, array)
        && let Some(items) = array.packed_elements()
    {
        return Ok(items);
    }
    if is_last_argument {
        if value.is_nullish() {
            let (what, kind) = (ctx.describe_operand(value), ctx.describe(value));
            return Err(ctx.type_error(format!("{what} is not iterable (cannot read property {kind})")));
        }
        let key = ctx.names().symbol_iterator.clone();
        if !ctx.get_value(value, &key)?.is_callable() {
            let message = "Spread syntax requires ...iterable[Symbol.iterator] to be a function";
            return Err(ctx.type_error(message));
        }
    }
    ctx.list_from_iterable(value)
}

/// Lo que hay que copiar para `f(...value)`: el mismo array, si es corriente y no tiene huecos, o uno nuevo.
pub(super) fn spread_last(ctx: &mut Context, code: &Code, value: &Value) -> JsResult {
    if let Value::Object(array) = value
        && is_plain(ctx, code, array)
        && array.packed_length().is_some()
    {
        ctx.tick()?;
        return Ok(value.clone());
    }
    let items = spread(ctx, code, value, true)?;
    Ok(Value::Object(ctx.new_array(items)))
}

/// Si en el primer registro hay un array corriente, reparte sus elementos por todos ellos.
pub(super) fn unpack(ctx: &mut Context, code: &Code, regs: &mut [Value]) -> bool {
    let Value::Object(array) = &regs[0] else { return false };
    if !is_plain(ctx, code, array) {
        return false;
    }
    // El primer registro es el del propio array.
    let array = array.clone();
    let kind = array.kind();
    let Some(dense) = kind.dense() else { return false };
    let items = dense.as_slice();
    let present = &items[..regs.len().min(items.len())];
    // Un hueco puede estar tapando una propiedad del prototipo.
    let is_whole = dense.length as usize == items.len() || present.len() == regs.len();
    if !is_whole || present.iter().any(Value::is_empty_marker) {
        return false;
    }
    let (first, rest) = regs.split_at_mut(present.len());
    first.iter_mut().zip(present).for_each(|(register, item)| store(register, item.clone()));
    rest.iter_mut().for_each(|register| store(register, Value::Undefined));
    true
}

// ---------------------------------------------------------------------- yield*

/// Un paso de `yield*`: pasa al iterador de dentro lo que se ha recibido. Falso si se ha pedido `return` y no lo tiene.
pub(super) fn delegate(ctx: &mut Context, regs: &mut [Value], is_async: bool) -> JsResult<bool> {
    let [iterator, next, received, mode, result] = regs else { return Ok(false) };
    let names = ctx.names();
    let value = match mode {
        Value::Int(NEXT) => match next {
            Value::Object(next) if next.is_callable() => next.call(ctx, iterator, std::slice::from_ref(received))?,
            other => return Err(ctx.not_callable(other)),
        },
        Value::Int(THROW) => match closing_method(ctx, iterator, &names.throw)? {
            Some(method) => method.call(ctx, iterator, std::slice::from_ref(received))?,
            None => {
                // Se cierra el iterador antes de quejarse. Si es asíncrono, además hay que esperar a que termine.
                let closed = close(ctx, iterator, next)?;
                match closed {
                    Some(closed) if is_async => {
                        *mode = Value::Int(CLOSING);
                        closed
                    }
                    Some(closed) => {
                        check_result(ctx, &closed)?;
                        return Err(no_throw(ctx));
                    }
                    None => return Err(no_throw(ctx)),
                }
            }
        },
        _ => match closing_method(ctx, iterator, &names.return_)? {
            Some(method) => method.call(ctx, iterator, std::slice::from_ref(received))?,
            None => return Ok(false),
        },
    };
    *result = value;
    Ok(true)
}

/// Formas de recibir algo en un `yield*`. La del `return` es cualquier otra.
const NEXT: i32 = 0;
const THROW: i32 = 1;
/// Se está cerrando un iterador que no tiene `throw`.
const CLOSING: i32 = 3;

fn no_throw(ctx: &mut Context) -> Value {
    ctx.type_error("The iterator does not provide a 'throw' method.")
}

/// Mira el resultado de un paso. Si el iterador de dentro ha terminado, deja su valor como lo recibido.
pub(super) fn delegate_done(ctx: &mut Context, regs: &mut [Value]) -> JsResult<bool> {
    let [_, _, received, mode, result] = regs else { return Ok(false) };
    if matches!(mode, Value::Int(CLOSING)) {
        check_result(ctx, result)?;
        return Err(no_throw(ctx));
    }
    if !is_done(ctx, result)? {
        return Ok(false);
    }
    *received = value_of(ctx, result)?;
    Ok(true)
}

impl Context {
    /// El iterador de `for await`: el de `Symbol.asyncIterator` o, si no lo hay, el corriente adaptado.
    pub(crate) fn get_async_iterator(&mut self, value: &Value) -> JsResult<IteratorRecord> {
        let names = self.names();
        if value.is_nullish() {
            return Err(self.unreadable(value, &names.symbol_async_iterator.to_value()));
        }
        if let Some(method) = self.iteration_method(value, &names.symbol_async_iterator)? {
            return self.async_iterator_from_method(value, &method);
        }
        match self.iteration_method(value, &names.symbol_iterator)? {
            Some(method) => {
                let record = self.iterator_from_method(value, &method)?;
                iterator::async_from_sync(self, record)
            }
            None => Err(self.not_async_iterable(&Value::Undefined)),
        }
    }

    fn iteration_method(&mut self, value: &Value, key: &PropertyKey) -> JsResult<Option<Object>> {
        let method = self.get_value(value, key)?;
        match method.as_callable() {
            Some(function) => Ok(Some(function.clone())),
            None if method.is_nullish() => Ok(None),
            None => Err(self.not_async_iterable(&method)),
        }
    }

    pub(crate) fn async_iterator_from_method(&mut self, value: &Value, method: &Object) -> JsResult<IteratorRecord> {
        match method.call(self, value, &[])? {
            Value::Object(iterator) => IteratorRecord::direct(self, iterator),
            _ => Err(self.type_error("Result of the Symbol.asyncIterator method is not an object")),
        }
    }
}
