//! Funciones que se detienen a medias: generadores, funciones asíncronas y generadores asíncronos.
//!
//! Al detenerse, el marco y sus registros salen de la pila de la máquina y se guardan en un objeto. Para seguir, vuelven
//! a una pila nueva y la ejecución continúa en la instrucción siguiente. No hay hilos ni cambio de pila de Rust.

use std::cell::{Cell, RefCell};
use std::collections::VecDeque;

use super::{Frame, prototype_for, run};
use crate::builtins::promise;
use crate::code::Op;
use crate::memory::List;
use crate::object::{NativeData, Object};
use crate::{Context, JsResult, Trace, Tracer, Value};

/// Forma de continuar.
#[derive(Clone)]
pub(crate) enum Resume {
    Next(Value),
    Throw(Value),
    Return(Value),
}

/// En qué punto está.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum State {
    /// Creado, pero no ha ejecutado nada de su cuerpo.
    Start,
    /// Parado en un `yield`.
    Suspended,
    /// Ejecutándose, o esperando en un `await`.
    Running,
    /// Generador asíncrono terminado que espera el valor de un `return` antes de contestar.
    AwaitingReturn,
    Done,
}

/// Datos de un objeto generador, o del estado oculto de una función asíncrona.
pub(crate) struct Coroutine {
    pub(crate) is_async: bool,
    pub(crate) is_generator: bool,
    pub(crate) state: Cell<State>,
    saved: RefCell<Option<Box<Saved>>>,
    /// Lo último que ha entregado es ya un `{value, done}`: viene del iterador que recorre un `yield*`.
    is_raw: Cell<bool>,
    /// La función que ha creado un generador.
    function: Option<Object>,
    /// El resultado de una función asíncrona.
    promise: Option<Object>,
    /// Lo que se le ha pedido a un generador asíncrono y aún no ha contestado.
    queue: RefCell<VecDeque<Request>>,
}

/// Marco guardado, con sus registros.
struct Saved {
    frame: Frame,
    registers: List<Value>,
}

/// Petición a un generador asíncrono.
struct Request {
    how: Resume,
    promise: Object,
}

impl Trace for Resume {
    fn trace(&self, tracer: &mut Tracer<'_>) {
        let (Resume::Next(value) | Resume::Throw(value) | Resume::Return(value)) = self;
        value.trace(tracer);
    }
}

impl Trace for Coroutine {
    fn trace(&self, tracer: &mut Tracer<'_>) {
        self.function.trace(tracer);
        self.promise.trace(tracer);
        if let Ok(saved) = self.saved.try_borrow()
            && let Some(saved) = &*saved
        {
            saved.frame.trace(tracer);
            saved.registers.trace(tracer);
        }
        if let Ok(queue) = self.queue.try_borrow() {
            for request in &*queue {
                request.how.trace(tracer);
                request.promise.trace(tracer);
            }
        }
    }
}

impl NativeData for Coroutine {
    fn class_name(&self) -> &'static str {
        match (self.is_generator, self.is_async) {
            (true, true) => "AsyncGenerator",
            (true, false) => "Generator",
            _ => "AsyncFunction",
        }
    }
}

impl Coroutine {
    pub(super) fn generator(function: Option<Object>, is_async: bool) -> Coroutine {
        Coroutine {
            is_async,
            is_generator: true,
            state: Cell::new(State::Start),
            saved: RefCell::new(None),
            is_raw: Cell::new(false),
            function,
            promise: None,
            queue: RefCell::default(),
        }
    }

    fn async_function(promise: Object) -> Coroutine {
        Coroutine {
            is_generator: false,
            state: Cell::new(State::Running),
            promise: Some(promise),
            ..Coroutine::generator(None, true)
        }
    }

    /// La función que ha creado un generador.
    pub(crate) fn function(&self) -> Option<&Object> {
        self.function.as_ref()
    }

    /// Guarda un marco para seguir después.
    pub(super) fn save(&self, mut frame: Frame, registers: Vec<Value>) {
        // El marco no conserva a su dueño mientras está guardado en él: sería un ciclo sin necesidad.
        frame.owner = None;
        frame.base = 0;
        frame.is_entry = true;
        frame.is_detached = true;
        *self.saved.borrow_mut() = Some(Box::new(Saved { frame, registers: registers.into() }));
    }
}

/// Lleva a los registros lo que se recibe al continuar. Devuelve la excepción que hay que lanzar, si es lo que toca.
pub(super) fn deliver(frame: &mut Frame, registers: &mut [Value], how: Resume) -> Option<Value> {
    let at = frame.pc as usize - 1;
    let op = frame.code.as_ref().and_then(|code| code.ops.get(at).copied());
    let (dst, value) = match (op, how) {
        (Some(Op::DelegateYield { base }), how) => {
            let (value, mode) = match how {
                Resume::Next(value) => (value, 0),
                Resume::Throw(value) => (value, 1),
                Resume::Return(value) => (value, 2),
            };
            registers[usize::from(base) + 3] = Value::Int(mode);
            (base + 2, value)
        }
        (_, Resume::Throw(error)) => return Some(error),
        (Some(Op::Yield { dst, to, .. }), Resume::Next(value)) => {
            frame.pc = (at as i64 + 1 + i64::from(to.get())) as u32;
            (dst, value)
        }
        (Some(Op::Yield { dst, .. } | Op::Await { dst, .. }), Resume::Next(value) | Resume::Return(value)) => {
            (dst, value)
        }
        _ => return None,
    };
    registers[usize::from(dst)] = value;
    None
}

/// Continúa la ejecución. Vuelve cuando se detiene otra vez o termina, con lo que haya entregado.
fn resume(ctx: &mut Context, object: &Object, data: &Coroutine, how: Resume) -> JsResult {
    ctx.check_native_stack()?;
    let Some(saved) = data.saved.borrow_mut().take() else { return Ok(Value::Undefined) };
    let Saved { mut frame, mut registers } = *saved;
    let mut registers = registers.take();
    data.state.set(State::Running);
    // Los que no estaban en uso no se guardaron.
    let size = frame.code.as_ref().map_or(0, |code| usize::from(code.registers));
    registers.resize(size.max(registers.len()), Value::Undefined);
    let error = deliver(&mut frame, &mut registers, how);
    frame.owner = Some(object.clone());
    let realm = frame.function_realm();
    let old_realm = realm.and_then(|realm| ctx.switch_realm(realm));
    ctx.frames.push(frame);
    let result = ctx.on_another_stack(|ctx| run(ctx, &mut registers, error));
    ctx.restore_realm(old_realm);
    if result.is_err() {
        data.state.set(State::Done);
    }
    result
}

/// Lo que contesta un generador a una petición.
pub(crate) enum Yielded {
    Value(Value),
    /// Un `{value, done}` ya hecho, que hay que entregar tal cual.
    Raw(Value),
    Done(Value),
}

/// Pide un valor a un generador. `Ok(None)` si ha terminado. `None` si no es un generador.
pub(crate) fn step(ctx: &mut Context, object: &Object) -> Option<JsResult<Option<Value>>> {
    let data = object.data::<Coroutine>()?;
    if !data.is_generator || data.is_async {
        return None;
    }
    Some(match resume_generator(ctx, object, &data, Resume::Next(Value::Undefined)) {
        Ok(Yielded::Value(value)) => Ok(Some(value)),
        Ok(Yielded::Raw(result)) => crate::iteration::iter_result(ctx, &result),
        Ok(Yielded::Done(_)) => Ok(None),
        Err(error) => Err(error),
    })
}

/// `next`, `throw` y `return` de un generador.
pub(crate) fn resume_generator(ctx: &mut Context, object: &Object, data: &Coroutine, how: Resume) -> JsResult<Yielded> {
    match (data.state.get(), how) {
        (State::Running | State::AwaitingReturn, _) => Err(ctx.type_error("Generator is already running")),
        (State::Start | State::Done, Resume::Throw(error)) => {
            discard(data);
            Err(error)
        }
        (State::Start | State::Done, Resume::Return(value)) => {
            discard(data);
            Ok(Yielded::Done(value))
        }
        (State::Done, Resume::Next(_)) => Ok(Yielded::Done(Value::Undefined)),
        (_, how) => {
            let value = resume(ctx, object, data, how)?;
            Ok(match (data.state.get(), data.is_raw.get()) {
                (State::Done, _) => Yielded::Done(value),
                (_, true) => Yielded::Raw(value),
                _ => Yielded::Value(value),
            })
        }
    }
}

/// Da por terminado un generador que no va a ejecutar nada más.
fn discard(data: &Coroutine) {
    data.state.set(State::Done);
    let saved = data.saved.take();
    drop(saved);
}

/// El prototipo del generador que crea la función del marco `top`.
pub(super) fn generator_prototype(ctx: &mut Context, top: usize) -> JsResult<Object> {
    let is_async = ctx.frames[top].is_async();
    let Some(function) = ctx.frames[top].function.clone() else {
        return Err(ctx.type_error("Generator has no function"));
    };
    prototype_for(ctx, &function, if is_async { |i| &i.async_generator_prototype } else { |i| &i.generator_prototype })
}

/// Objeto oculto que representa la ejecución de una función asíncrona, con la promesa de su resultado.
pub(crate) fn new_async_function(ctx: &mut Context) -> Object {
    let promise = promise::new_pending(ctx);
    ctx.new_object_with_data(Coroutine::async_function(promise))
}

/// La promesa que se resolverá cuando siga una función asíncrona, o con lo próximo que entregue un generador asíncrono.
pub(crate) fn promise_of(owner: &Object) -> Option<Object> {
    let data = owner.data::<Coroutine>()?;
    let requested = || data.queue.borrow().front().map(|request| request.promise.clone());
    data.promise.clone().or_else(requested)
}

/// Mira el marco guardado de una función detenida.
pub(crate) fn with_frame<T>(owner: &Object, look: impl FnOnce(&Frame) -> T) -> Option<T> {
    let data = owner.data::<Coroutine>()?;
    let saved = data.saved.borrow();
    saved.as_ref().map(|saved| look(&saved.frame))
}

/// Guarda un marco que se detiene en un `await`. Devuelve lo que recibe quien llamó a la función: la primera vez, su promesa.
pub(super) fn suspend_await(
    ctx: &mut Context,
    mut frame: Frame,
    registers: Vec<Value>,
    promise: &Object,
    is_detached: bool,
) -> Value {
    let Some(owner) = frame.owner.take() else { return Value::Undefined };
    let Some(data) = owner.data::<Coroutine>() else { return Value::Undefined };
    data.save(frame, registers);
    promise::await_value(ctx, promise, &owner);
    if is_detached { Value::Undefined } else { Value::from(data.promise.as_ref()) }
}

/// Guarda un marco que se detiene en un `yield`.
pub(super) fn suspend_yield(owner: &Object, frame: Frame, registers: Vec<Value>, is_raw: bool) {
    if let Some(data) = owner.data::<Coroutine>() {
        data.save(frame, registers);
        data.is_raw.set(is_raw);
        data.state.set(State::Suspended);
    }
}

/// Una función que se puede detener ha llegado a su `return`. Devuelve lo que recibe quien la puso en marcha.
pub(super) fn finish(ctx: &mut Context, owner: &Object, value: Value, is_detached: bool) -> Value {
    let Some(data) = owner.data::<Coroutine>() else { return value };
    data.state.set(State::Done);
    match (data.is_generator, data.is_async) {
        (true, false) => value,
        (true, true) => {
            answer(ctx, &data, Ok(value), true);
            drain(ctx, owner, &data);
            Value::Undefined
        }
        _ => settle(ctx, &data, Ok(value), is_detached),
    }
}

/// Una función que se puede detener ha fallado. Si es asíncrona, el error va a su promesa y quien la puso en marcha recibe lo
/// que se devuelve; si no, `None`: el error sigue su camino.
pub(super) fn fail(ctx: &mut Context, owner: &Object, error: &Value, is_detached: bool) -> Option<Value> {
    let data = owner.data::<Coroutine>()?;
    data.state.set(State::Done);
    if !data.is_async {
        return None;
    }
    if data.is_generator {
        answer(ctx, &data, Err(error.clone()), true);
        drain(ctx, owner, &data);
        return Some(Value::Undefined);
    }
    Some(settle(ctx, &data, Err(error.clone()), is_detached))
}

/// Cumple o rechaza la promesa de una función asíncrona.
fn settle(ctx: &mut Context, data: &Coroutine, result: Result<Value, Value>, is_detached: bool) -> Value {
    let Some(promise) = &data.promise else { return Value::Undefined };
    match result {
        Ok(value) => promise::resolve(ctx, promise, value),
        Err(error) => promise::reject(ctx, promise, error),
    }
    if is_detached { Value::Undefined } else { Value::Object(promise.clone()) }
}

/// Continúa lo que se detuvo en un `await`, cuando ya se sabe en qué ha quedado la promesa.
pub(crate) fn resume_await(ctx: &mut Context, object: &Object, result: Result<Value, Value>) {
    let Some(data) = object.data::<Coroutine>() else { return };
    let how = match result {
        Ok(value) => Resume::Next(value),
        Err(error) => Resume::Throw(error),
    };
    // Los errores ya han ido a parar a la promesa.
    let _ = resume(ctx, object, &data, how);
}

// ---------------------------------------------------------------------- generadores asíncronos

/// `next`, `throw` y `return` de un generador asíncrono. Siempre devuelve una promesa.
pub(crate) fn enqueue(ctx: &mut Context, object: &Object, data: &Coroutine, how: Resume) -> Object {
    let promise = promise::new_pending(ctx);
    let state = data.state.get();
    match (&how, state) {
        (Resume::Next(_), State::Done) => {
            let result = ctx.iter_result_object(Value::Undefined, true);
            promise::resolve(ctx, &promise, result);
            return promise;
        }
        (Resume::Throw(error), State::Start | State::Done) => {
            discard(data);
            promise::reject(ctx, &promise, error.clone());
            return promise;
        }
        _ => {}
    }
    data.queue.borrow_mut().push_back(Request { how: how.clone(), promise: promise.clone() });
    match (how, state) {
        (Resume::Return(_), State::Start | State::Done) => {
            discard(data);
            await_return(ctx, object, data);
        }
        (how, State::Start | State::Suspended) => {
            // Los errores ya han ido a parar a la promesa de la petición.
            let _ = resume(ctx, object, data, how);
        }
        _ => {}
    }
    promise
}

/// Contesta a la petición más antigua.
fn answer(ctx: &mut Context, data: &Coroutine, result: Result<Value, Value>, done: bool) {
    let request = data.queue.borrow_mut().pop_front();
    let Some(request) = request else { return };
    match result {
        Ok(value) => {
            let result = ctx.iter_result_object(value, done);
            promise::resolve(ctx, &request.promise, result);
        }
        Err(error) => promise::reject(ctx, &request.promise, error),
    }
}

/// Un generador asíncrono entrega un valor. Si ya hay otra petición esperando, sigue sin detenerse y devuelve cómo.
pub(super) fn async_yield(ctx: &mut Context, owner: &Object, value: Value) -> Option<Resume> {
    let data = owner.data::<Coroutine>()?;
    answer(ctx, &data, Ok(value), false);
    let next = data.queue.borrow().front().map(|request| request.how.clone());
    if next.is_none() {
        data.state.set(State::Suspended);
    }
    next
}

/// Contesta a lo que quede pendiente en un generador asíncrono terminado.
fn drain(ctx: &mut Context, object: &Object, data: &Coroutine) {
    loop {
        let next = data.queue.borrow().front().map(|request| request.how.clone());
        match next {
            None => {
                data.state.set(State::Done);
                return;
            }
            Some(Resume::Return(_)) => return await_return(ctx, object, data),
            Some(Resume::Next(_)) => answer(ctx, data, Ok(Value::Undefined), true),
            Some(Resume::Throw(error)) => answer(ctx, data, Err(error), true),
        }
    }
}

/// `return` sobre un generador asíncrono que ya no va a ejecutar nada: antes de contestar se espera el valor.
fn await_return(ctx: &mut Context, object: &Object, data: &Coroutine) {
    data.state.set(State::AwaitingReturn);
    let value = match data.queue.borrow().front() {
        Some(Request { how: Resume::Return(value), .. }) => value.clone(),
        _ => Value::Undefined,
    };
    match promise::from_value(ctx, &value) {
        Ok(promise) => promise::await_return(ctx, &promise, object),
        Err(error) => {
            answer(ctx, data, Err(error), true);
            drain(ctx, object, data);
        }
    }
}

/// Ya se sabe en qué ha quedado el valor que esperaba [`await_return`].
pub(crate) fn return_settled(ctx: &mut Context, object: &Object, result: Result<Value, Value>) {
    let Some(data) = object.data::<Coroutine>() else { return };
    answer(ctx, &data, result, true);
    drain(ctx, object, &data);
}
