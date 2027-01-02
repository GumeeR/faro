//! `Promise`.
//!
//! El orden en que se ejecutan las reacciones se puede observar, así que cada paso crea exactamente las microtareas que dice la
//! norma. Lo que sí se ahorra son los objetos función que nadie llega a ver: una función asíncrona espera a una promesa sin
//! crear ninguno.

mod combine;

use std::cell::{Cell, RefCell};
use std::rc::Rc;

use combine::{Element, Kind, combine};

use super::iterator::AwaitedStep;
use super::species_constructor;
use crate::function::attached_object;
use crate::jobs::Job;
use crate::object::{NativeData, Object};
use crate::vm::coroutine;
use crate::{Args, Context, Forker, JsResult, Trace, Tracer, Value};

/// Contenido de una promesa.
pub(crate) struct PromiseData {
    state: RefCell<State>,
    /// Alguien ha pedido saber en qué queda.
    is_handled: Cell<bool>,
    /// Se rechazó sin que nadie la atendiera y ya se ha avisado.
    was_reported: Cell<bool>,
}

enum State {
    Pending(Vec<Reaction>),
    Fulfilled(Value),
    Rejected(Value),
}

/// En qué ha quedado una promesa.
///
/// ```
/// use faro_js::{Context, PromiseState};
///
/// let mut ctx = Context::new();
/// let promise = ctx.eval("Promise.resolve(7)").unwrap();
/// match ctx.promise_state(promise.as_object().unwrap()) {
///     Some(PromiseState::Fulfilled(value)) => assert_eq!(value.as_number(), Some(7.0)),
///     _ => unreachable!(),
/// }
/// ```
#[derive(Debug, Clone)]
pub enum PromiseState {
    /// Aún no se sabe.
    Pending,
    /// Cumplida, con su valor.
    Fulfilled(Value),
    /// Rechazada, con el motivo.
    Rejected(Value),
}

/// Lo que hay que hacer cuando se sepa en qué queda una promesa.
pub(crate) enum Reaction {
    /// `then`
    Then { on_fulfilled: Option<Object>, on_rejected: Option<Object>, next: Option<Capability> },
    /// Una promesa que hace lo mismo que esta.
    Forward(Object),
    /// Continuar una función detenida en un `await`.
    Await(Object),
    /// Contestar al `return` de un generador asíncrono.
    Return(Object),
    /// Contestar a un `for await` que recorre un iterador corriente.
    Step(AwaitedStep),
    /// De los módulos o del anfitrión.
    Native(Box<dyn FnOnce(&mut Context, Result<Value, Value>) -> JsResult<()>>),
}

/// Quién espera a una promesa. Es para contarlo en las trazas.
pub(crate) enum Waiter {
    /// Una función detenida en un `await`.
    Function(Object),
    /// Otra promesa.
    Promise(Object),
    /// `Promise.all` o parecido, que la tiene en el puesto `index` y ha dado a cambio `promise`.
    Combined { name: &'static str, index: usize, promise: Object },
}

/// `PromiseCapability`: una promesa y cómo resolverla.
#[derive(Clone)]
pub(crate) struct Capability {
    promise: Object,
    /// Las funciones que ha dado un constructor que no es `Promise`. Con él no hacen falta.
    functions: Option<(Object, Object)>,
}

impl Trace for Capability {
    fn trace(&self, tracer: &mut Tracer<'_>) {
        self.promise.trace(tracer);
        self.functions.trace(tracer);
    }
}

impl Trace for Reaction {
    fn trace(&self, tracer: &mut Tracer<'_>) {
        match self {
            Reaction::Then { on_fulfilled, on_rejected, next } => {
                on_fulfilled.trace(tracer);
                on_rejected.trace(tracer);
                next.trace(tracer);
            }
            Reaction::Forward(object) | Reaction::Await(object) | Reaction::Return(object) => object.trace(tracer),
            Reaction::Step(step) => step.trace(tracer),
            Reaction::Native(_) => {}
        }
    }
}

impl Trace for PromiseData {
    fn trace(&self, tracer: &mut Tracer<'_>) {
        match self.state.try_borrow().as_deref() {
            Ok(State::Pending(reactions)) => reactions.trace(tracer),
            Ok(State::Fulfilled(value) | State::Rejected(value)) => value.trace(tracer),
            Err(_) => {}
        }
    }
}

impl NativeData for PromiseData {
    fn class_name(&self) -> &'static str {
        "Promise"
    }

    /// Si alguien la espera, no: lo que haya que hacer entonces puede ser cualquier cosa.
    fn fork(&self, forker: &mut Forker) -> Option<Rc<dyn NativeData>> {
        let state = match &*self.state.borrow() {
            State::Pending(reactions) if reactions.is_empty() => State::Pending(Vec::new()),
            State::Pending(_) => return None,
            State::Fulfilled(value) => State::Fulfilled(forker.value(value)),
            State::Rejected(value) => State::Rejected(forker.value(value)),
        };
        let (is_handled, was_reported) = (self.is_handled.clone(), self.was_reported.clone());
        Some(Rc::new(PromiseData { state: RefCell::new(state), is_handled, was_reported }))
    }
}

impl PromiseData {
    fn new() -> PromiseData {
        PromiseData {
            state: RefCell::new(State::Pending(Vec::new())),
            is_handled: Cell::new(false),
            was_reported: Cell::new(false),
        }
    }
}

// ---------------------------------------------------------------------- operaciones internas

/// Una promesa sin resolver.
pub(crate) fn new_pending(ctx: &mut Context) -> Object {
    let proto = ctx.current_realm().intrinsics().promise_prototype.clone();
    ctx.new_object_with(&proto, PromiseData::new())
}

/// Pone en cola las reacciones de una promesa que acaba de quedar resuelta.
fn settle(ctx: &mut Context, promise: &Object, result: Result<Value, Value>) {
    let Some(data) = promise.data::<PromiseData>() else { return };
    let state = match &result {
        Ok(value) => State::Fulfilled(value.clone()),
        Err(error) => State::Rejected(error.clone()),
    };
    // Una promesa solo se resuelve una vez.
    if !matches!(&*data.state.borrow(), State::Pending(_)) {
        return;
    }
    let State::Pending(reactions) = data.state.replace(state) else { return };
    if result.is_err() && !data.is_handled.get() {
        let realm = ctx.realm();
        ctx.jobs.note_rejection(promise, realm);
    }
    for reaction in reactions {
        let realm = ctx.realm();
        ctx.jobs.push(Job::Reaction(reaction, result.clone()), realm);
    }
}

/// Cumple una promesa con un valor, tal cual.
pub(crate) fn fulfill(ctx: &mut Context, promise: &Object, value: Value) {
    settle(ctx, promise, Ok(value));
}

/// Rechaza una promesa.
pub(crate) fn reject(ctx: &mut Context, promise: &Object, error: Value) {
    settle(ctx, promise, Err(error));
}

/// Resuelve una promesa: si el valor tiene `then`, quedará como quede él.
pub(crate) fn resolve(ctx: &mut Context, promise: &Object, value: Value) {
    let Value::Object(thenable) = &value else { return fulfill(ctx, promise, value) };
    if thenable == promise {
        let what = ctx.describe(&value);
        let error = ctx.type_error(format!("Chaining cycle detected for promise {what}"));
        return reject(ctx, promise, error);
    }
    let key = ctx.names().then.clone();
    match thenable.get(ctx, &key) {
        Err(error) => reject(ctx, promise, error),
        Ok(Value::Object(then)) if then.is_callable() => {
            let (promise, thenable) = (promise.clone(), thenable.clone());
            let realm = ctx.realm();
            ctx.jobs.push(Job::Thenable { promise, thenable, then }, realm);
        }
        Ok(_) => fulfill(ctx, promise, value),
    }
}

/// `NewPromiseResolveThenableJob`: hace que `promise` quede como quede `thenable`.
pub(crate) fn follow(ctx: &mut Context, promise: &Object, thenable: &Object, then: &Object) -> JsResult<()> {
    // Si es una promesa corriente, `then` no haría nada que se pueda ver salvo apuntar la reacción.
    if *then == ctx.realm().intrinsics().promise_then && is_plain(ctx, thenable) {
        subscribe(ctx, thenable, Reaction::Forward(promise.clone()));
        return Ok(());
    }
    let (resolve, reject) = resolving_functions(ctx, promise);
    let this = Value::Object(thenable.clone());
    let args = [Value::Object(resolve), Value::Object(reject.clone())];
    if let Err(error) = then.call(ctx, &this, &args) {
        if ctx.is_stopping {
            return Err(error);
        }
        reject.call(ctx, &Value::Undefined, &[error])?;
    }
    Ok(())
}

/// Verdadero si es una promesa de la que se sabe, sin ejecutar nada, que su constructor es el de siempre.
fn is_plain(ctx: &Context, promise: &Object) -> bool {
    let intrinsics = ctx.current_realm().intrinsics();
    let key = &ctx.names_ref().constructor;
    promise.is::<PromiseData>()
        && promise.raw_proto().as_ref() == Some(&intrinsics.promise_prototype)
        && !promise.has_own(key)
        && matches!(intrinsics.promise_prototype.own(key),
            Some(crate::Property::Data { value: Value::Object(constructor), .. }) if constructor == intrinsics.promise)
}

/// Apunta una reacción, o la pone ya en cola si la promesa está resuelta.
fn subscribe(ctx: &mut Context, promise: &Object, reaction: Reaction) {
    let Some(data) = promise.data::<PromiseData>() else { return };
    let was_handled = data.is_handled.replace(true);
    let result = match &mut *data.state.borrow_mut() {
        State::Pending(reactions) => return reactions.push(reaction),
        State::Fulfilled(value) => Ok(value.clone()),
        State::Rejected(error) => Err(error.clone()),
    };
    if result.is_err() && !was_handled {
        ctx.jobs.note_handled(promise, data.was_reported.get());
    }
    let realm = ctx.realm();
    ctx.jobs.push(Job::Reaction(reaction, result), realm);
}

/// `PromiseResolve(%Promise%, value)`: la propia promesa si ya lo es, o una nueva.
pub(crate) fn from_value(ctx: &mut Context, value: &Value) -> JsResult<Object> {
    if let Value::Object(object) = value
        && object.is::<PromiseData>()
    {
        let key = ctx.names().constructor.clone();
        let constructor = object.get(ctx, &key)?;
        if matches!(&constructor, Value::Object(c) if *c == ctx.realm().intrinsics().promise) {
            return Ok(object.clone());
        }
    }
    let promise = new_pending(ctx);
    resolve(ctx, &promise, value.clone());
    Ok(promise)
}

/// Hace que `owner`, una función detenida, continúe cuando se resuelva la promesa.
pub(crate) fn await_value(ctx: &mut Context, promise: &Object, owner: &Object) {
    subscribe(ctx, promise, Reaction::Await(owner.clone()));
}

/// Hace que un generador asíncrono terminado conteste a un `return` cuando se resuelva la promesa.
pub(crate) fn await_return(ctx: &mut Context, promise: &Object, generator: &Object) {
    subscribe(ctx, promise, Reaction::Return(generator.clone()));
}

/// Espera al valor que ha dado un iterador corriente en un `for await`.
pub(super) fn await_step(ctx: &mut Context, promise: &Object, step: AwaitedStep) {
    subscribe(ctx, promise, Reaction::Step(step));
}

/// Ejecuta algo cuando se sepa en qué queda la promesa. El recolector no ve lo que capture `action`.
pub(crate) fn on_settled(
    ctx: &mut Context,
    promise: &Object,
    action: impl FnOnce(&mut Context, Result<Value, Value>) -> JsResult<()> + 'static,
) {
    subscribe(ctx, promise, Reaction::Native(Box::new(action)));
}

/// Quién espera a una promesa sin resolver, si es uno solo.
pub(crate) fn waiter(promise: &Object) -> Option<Waiter> {
    let data = promise.data::<PromiseData>()?;
    let state = data.state.borrow();
    let State::Pending(reactions) = &*state else { return None };
    let [reaction] = reactions.as_slice() else { return None };
    match reaction {
        Reaction::Await(owner) => Some(Waiter::Function(owner.clone())),
        Reaction::Forward(next) => Some(Waiter::Promise(next.clone())),
        Reaction::Step(step) => Some(Waiter::Promise(step.promise().clone())),
        Reaction::Return(_) | Reaction::Native(_) => None,
        Reaction::Then { on_fulfilled, on_rejected, next } => {
            // Lo que se ha pasado a `then` puede ser una función del propio motor.
            let attached = |function: &Option<Object>| function.as_ref().and_then(attached_object);
            if let Some(target) =
                attached(on_fulfilled).and_then(|object| Some(object.data::<Resolving>()?.promise.clone()))
            {
                // `Promise.any` da la función que la resuelve, y lo que apunta los fallos va aparte.
                let element = attached(on_rejected).and_then(|object| object.data::<Element>()?.waiter());
                return Some(element.map_or(Waiter::Promise(target), Waiter::from));
            }
            let element = attached(on_fulfilled).and_then(|object| object.data::<Element>()?.waiter());
            element.map(Waiter::from).or_else(|| next.as_ref().map(|next| Waiter::Promise(next.promise.clone())))
        }
    }
}

impl From<(&'static str, usize, Object)> for Waiter {
    fn from((name, index, promise): (&'static str, usize, Object)) -> Waiter {
        Waiter::Combined { name, index, promise }
    }
}

/// El motivo del rechazo de una promesa que nadie atiende. La marca como avisada.
pub(crate) fn take_unhandled(promise: &Object) -> Option<Value> {
    let data = promise.data::<PromiseData>()?;
    if data.is_handled.get() {
        return None;
    }
    data.was_reported.set(true);
    match &*data.state.borrow() {
        State::Rejected(error) => Some(error.clone()),
        _ => None,
    }
}

/// Ejecuta una reacción.
pub(crate) fn react(ctx: &mut Context, reaction: Reaction, result: Result<Value, Value>) -> JsResult<()> {
    match reaction {
        Reaction::Await(owner) => coroutine::resume_await(ctx, &owner, result),
        Reaction::Return(generator) => coroutine::return_settled(ctx, &generator, result),
        Reaction::Forward(promise) => match result {
            Ok(value) => resolve(ctx, &promise, value),
            Err(error) => reject(ctx, &promise, error),
        },
        Reaction::Step(step) => step.settled(ctx, result),
        Reaction::Native(action) => return action(ctx, result),
        Reaction::Then { on_fulfilled, on_rejected, next } => {
            let (handler, value) = match &result {
                Ok(value) => (on_fulfilled, value),
                Err(error) => (on_rejected, error),
            };
            let outcome = match handler {
                Some(handler) => {
                    ctx.jobs.settling =
                        next.as_ref().filter(|next| next.functions.is_none()).map(|next| next.promise.clone());
                    let outcome = handler.call(ctx, &Value::Undefined, std::slice::from_ref(value));
                    ctx.jobs.settling = None;
                    outcome
                }
                None => result,
            };
            if ctx.is_stopping {
                return outcome.map(drop);
            }
            if let Some(next) = next {
                return next.settle(ctx, outcome);
            }
        }
    }
    Ok(())
}

impl Capability {
    fn settle(&self, ctx: &mut Context, outcome: JsResult) -> JsResult<()> {
        match (&self.functions, outcome) {
            (None, Ok(value)) => resolve(ctx, &self.promise, value),
            (None, Err(error)) => reject(ctx, &self.promise, error),
            (Some((resolve, _)), Ok(value)) => drop(resolve.call(ctx, &Value::Undefined, &[value])?),
            (Some((_, reject)), Err(error)) => drop(reject.call(ctx, &Value::Undefined, &[error])?),
        }
        Ok(())
    }

    /// Las dos funciones, que se crean si hace falta enseñárselas al programa.
    fn functions(&self, ctx: &mut Context) -> (Object, Object) {
        self.functions.clone().unwrap_or_else(|| resolving_functions(ctx, &self.promise))
    }

    /// `NewPromiseCapability`. `None` es el constructor de siempre.
    fn new(ctx: &mut Context, constructor: Option<&Object>) -> JsResult<Capability> {
        let Some(constructor) = constructor.filter(|c| **c != ctx.current_realm().intrinsics().promise) else {
            return Ok(Capability { promise: new_pending(ctx), functions: None });
        };
        let holder = ctx.new_object_with_data(Executor(RefCell::default()));
        let executor = ctx.new_function_with("", 2, holder.clone(), |ctx, holder: &Object, _, args| {
            let Some(data) = holder.data::<Executor>() else { return Ok(Value::Undefined) };
            let taken = !data.0.borrow().0.is_undefined() || !data.0.borrow().1.is_undefined();
            if taken {
                return Err(ctx.type_error("Promise executor has already been invoked with non-undefined arguments"));
            }
            *data.0.borrow_mut() = (args.arg(0).clone(), args.arg(1).clone());
            Ok(Value::Undefined)
        });
        let promise = constructor.construct(ctx, &[Value::Object(executor)])?;
        let functions = holder.data::<Executor>().map(|data| data.0.take()).unwrap_or_default();
        match functions {
            (Value::Object(resolve), Value::Object(reject)) if resolve.is_callable() && reject.is_callable() => {
                Ok(Capability { promise, functions: Some((resolve, reject)) })
            }
            _ => Err(ctx.type_error("Promise resolve or reject function is not callable")),
        }
    }
}

/// Lo que recibe el ejecutor de una promesa que no es de la clase `Promise`.
struct Executor(RefCell<(Value, Value)>);

impl Trace for Executor {
    fn trace(&self, tracer: &mut Tracer<'_>) {
        self.0.trace(tracer);
    }
}

impl NativeData for Executor {
    fn class_name(&self) -> &'static str {
        "Executor"
    }
}

/// Una promesa y si ya se ha usado alguna de sus dos funciones.
struct Resolving {
    promise: Object,
    is_done: Cell<bool>,
}

impl Trace for Resolving {
    fn trace(&self, tracer: &mut Tracer<'_>) {
        self.promise.trace(tracer);
    }
}

impl NativeData for Resolving {
    fn class_name(&self) -> &'static str {
        "Resolving"
    }

    fn fork(&self, forker: &mut Forker) -> Option<Rc<dyn NativeData>> {
        Some(Rc::new(Resolving { promise: forker.object(&self.promise), is_done: self.is_done.clone() }))
    }
}

/// `CreateResolvingFunctions`. Las dos comparten si ya se ha llamado a alguna.
fn resolving_functions(ctx: &mut Context, promise: &Object) -> (Object, Object) {
    let shared = ctx.new_object_with_data(Resolving { promise: promise.clone(), is_done: Cell::new(false) });
    let first = shared.clone();
    let make = |ctx: &mut Context, shared, call| ctx.library_function("", 1, shared, call);
    let resolve_function = make(ctx, first, |ctx, shared: &Object, _, args| {
        if let Some(data) = shared.data::<Resolving>().filter(|data| !data.is_done.replace(true)) {
            resolve(ctx, &data.promise, args.arg(0).clone());
        }
        Ok(Value::Undefined)
    });
    let reject_function = make(ctx, shared, |ctx, shared: &Object, _, args| {
        if let Some(data) = shared.data::<Resolving>().filter(|data| !data.is_done.replace(true)) {
            reject(ctx, &data.promise, args.arg(0).clone());
        }
        Ok(Value::Undefined)
    });
    (resolve_function, reject_function)
}

/// Resuelve desde Rust una promesa creada con [`Context::new_promise`]. Solo cuenta la primera vez que se usa.
pub struct PromiseResolver {
    promise: Object,
}

impl PromiseResolver {
    /// La promesa.
    pub fn promise(&self) -> &Object {
        &self.promise
    }

    /// La resuelve: si el valor es otra promesa, quedará como quede ella.
    pub fn resolve(self, ctx: &mut Context, value: impl Into<Value>) {
        resolve(ctx, &self.promise, value.into());
    }

    /// La rechaza.
    pub fn reject(self, ctx: &mut Context, error: Value) {
        reject(ctx, &self.promise, error);
    }
}

impl Context {
    /// Una promesa que se resolverá desde Rust. Es lo que devuelve algo como `fetch`: la promesa va a JavaScript y el
    /// `PromiseResolver` se guarda hasta que llega la respuesta.
    ///
    /// ```
    /// use faro_js::Context;
    ///
    /// let mut ctx = Context::new();
    /// let (promise, resolver) = ctx.new_promise();
    /// ctx.global().set(&mut ctx, "answer", promise).unwrap();
    /// ctx.eval("answer.then(v => globalThis.got = v)").unwrap();
    /// resolver.resolve(&mut ctx, 42);
    /// ctx.run_jobs();
    /// assert_eq!(ctx.eval("got").unwrap().as_number(), Some(42.0));
    /// ```
    pub fn new_promise(&mut self) -> (Object, PromiseResolver) {
        let promise = new_pending(self);
        (promise.clone(), PromiseResolver { promise })
    }

    /// En qué ha quedado una promesa, o `None` si no lo es.
    pub fn promise_state(&self, object: &Object) -> Option<PromiseState> {
        let data = object.data::<PromiseData>()?;
        Some(match &*data.state.borrow() {
            State::Pending(_) => PromiseState::Pending,
            State::Fulfilled(value) => PromiseState::Fulfilled(value.clone()),
            State::Rejected(error) => PromiseState::Rejected(error.clone()),
        })
    }

    /// Ejecuta algo, en una microtarea, cuando se sepa en qué queda un valor. Si no es una promesa, queda en sí mismo.
    ///
    /// ```
    /// use faro_js::Context;
    /// use std::{cell::Cell, rc::Rc};
    ///
    /// let mut ctx = Context::new();
    /// let promise = ctx.eval("(async () => 20 + 1)()").unwrap();
    /// let result = Rc::new(Cell::new(0.0));
    /// let place = result.clone();
    /// ctx.when_settled(&promise, move |_, outcome| {
    ///     place.set(outcome.unwrap().as_number().unwrap());
    ///     Ok(())
    /// });
    /// ctx.run_jobs();
    /// assert_eq!(result.get(), 21.0);
    /// ```
    pub fn when_settled(
        &mut self,
        value: &Value,
        action: impl FnOnce(&mut Context, Result<Value, Value>) -> JsResult<()> + 'static,
    ) {
        match from_value(self, value) {
            Ok(promise) => on_settled(self, &promise, action),
            Err(error) => self.queue_job(move |ctx| action(ctx, Err(error))),
        }
    }
}

// ---------------------------------------------------------------------- Promise

pub(super) fn install(ctx: &mut Context) {
    let realm = ctx.realm();
    let intrinsics = realm.intrinsics();
    ctx.install_constructor(&intrinsics.promise, &intrinsics.promise_prototype, "Promise", 1, construct);
    ctx.define(&intrinsics.promise)
        .method("all", 1, |ctx, this, args| combine(ctx, this, args.arg(0), Kind::All))
        .method("allSettled", 1, |ctx, this, args| combine(ctx, this, args.arg(0), Kind::AllSettled))
        .method("any", 1, |ctx, this, args| combine(ctx, this, args.arg(0), Kind::Any))
        .method("race", 1, |ctx, this, args| combine(ctx, this, args.arg(0), Kind::Race))
        .method("resolve", 1, |ctx, this, args| {
            let Value::Object(constructor) = this else {
                return Err(ctx.type_error("PromiseResolve called on non-object"));
            };
            promise_resolve(ctx, constructor, args.arg(0)).map(Value::Object)
        })
        .method("reject", 1, |ctx, this, args| {
            let capability = capability_of(ctx, this, "PromiseReject")?;
            capability.settle(ctx, Err(args.arg(0).clone()))?;
            Ok(Value::Object(capability.promise))
        })
        .method("withResolvers", 0, with_resolvers)
        .method("try", 1, |ctx, this, args| {
            let capability = capability_of(ctx, this, "Promise.try")?;
            let outcome = match args.arg(0) {
                Value::Object(callback) if callback.is_callable() => {
                    callback.call(ctx, &Value::Undefined, args.get(1..).unwrap_or_default())
                }
                other => Err(ctx.not_callable(other)),
            };
            if ctx.is_stopping {
                return outcome;
            }
            capability.settle(ctx, outcome)?;
            Ok(Value::Object(capability.promise))
        });
    super::install_species(ctx, &intrinsics.promise);
    ctx.define(&intrinsics.promise_prototype)
        .intrinsic("then", &intrinsics.promise_then, 2, then)
        .method("catch", 1, |ctx, this, args| {
            let key = ctx.names().then.clone();
            let then = ctx.get_value(this, &key)?;
            ctx.callable(&then)?.call(ctx, this, &[Value::Undefined, args.arg(0).clone()])
        })
        .method("finally", 1, finally)
        .tag("Promise");
}

fn construct(ctx: &mut Context, _: &Value, args: &[Value]) -> JsResult {
    if ctx.new_target().is_none() {
        return Err(ctx.type_error("Promise constructor cannot be invoked without 'new'"));
    }
    let Some(executor) = args.arg(0).as_callable().cloned() else {
        let what = ctx.describe(args.arg(0));
        return Err(ctx.type_error(format!("Promise resolver {what} is not a function")));
    };
    let promise = ctx.construct_with(|i| &i.promise_prototype, PromiseData::new())?;
    let (resolve, reject) = resolving_functions(ctx, &promise);
    let functions = [Value::Object(resolve), Value::Object(reject.clone())];
    if let Err(error) = executor.call(ctx, &Value::Undefined, &functions) {
        if ctx.is_stopping {
            return Err(error);
        }
        reject.call(ctx, &Value::Undefined, &[error])?;
    }
    Ok(Value::Object(promise))
}

fn capability_of(ctx: &mut Context, constructor: &Value, method: &str) -> JsResult<Capability> {
    match constructor {
        Value::Object(constructor) if constructor.is_constructor() => Capability::new(ctx, Some(constructor)),
        Value::Object(_) => Err(ctx.not_a_constructor(constructor)),
        _ => Err(ctx.type_error(format!("{method} called on non-object"))),
    }
}

/// `PromiseResolve`
fn promise_resolve(ctx: &mut Context, constructor: &Object, value: &Value) -> JsResult<Object> {
    if let Value::Object(object) = value
        && object.is::<PromiseData>()
    {
        let key = ctx.names().constructor.clone();
        if matches!(object.get(ctx, &key)?, Value::Object(own) if own == *constructor) {
            return Ok(object.clone());
        }
    }
    let capability = capability_of(ctx, &Value::Object(constructor.clone()), "PromiseResolve")?;
    capability.settle(ctx, Ok(value.clone()))?;
    Ok(capability.promise)
}

fn with_resolvers(ctx: &mut Context, this: &Value, _: &[Value]) -> JsResult {
    let capability = capability_of(ctx, this, "Promise.withResolvers")?;
    let (resolve, reject) = capability.functions(ctx);
    let result = ctx.new_object();
    result.set(ctx, "promise", capability.promise)?;
    result.set(ctx, "resolve", resolve)?;
    result.set(ctx, "reject", reject)?;
    Ok(Value::Object(result))
}

fn then(ctx: &mut Context, this: &Value, args: &[Value]) -> JsResult {
    let Some(promise) = this.as_object().filter(|object| object.is::<PromiseData>()) else {
        let what = ctx.describe(this);
        return Err(ctx.type_error(format!("Method Promise.prototype.then called on incompatible receiver {what}")));
    };
    let default = ctx.current_realm().intrinsics().promise.clone();
    let constructor = species_constructor(ctx, promise, &default)?;
    let next = Capability::new(ctx, constructor.as_ref())?;
    let result = next.promise.clone();
    let reaction = Reaction::Then {
        on_fulfilled: args.arg(0).as_callable().cloned(),
        on_rejected: args.arg(1).as_callable().cloned(),
        next: Some(next),
    };
    subscribe(ctx, promise, reaction);
    Ok(Value::Object(result))
}

/// Lo que recuerdan las funciones de `finally`: lo que hay que ejecutar y con qué constructor.
type Finalizer = (Object, Object);

fn finally(ctx: &mut Context, this: &Value, args: &[Value]) -> JsResult {
    let Value::Object(promise) = this else {
        return Err(ctx.type_error("Promise.prototype.finally called on non-object"));
    };
    let default = ctx.current_realm().intrinsics().promise.clone();
    let constructor = species_constructor(ctx, promise, &default)?.unwrap_or(default);
    let callbacks = match args.arg(0).as_callable() {
        None => [args.arg(0).clone(), args.arg(0).clone()],
        Some(action) => {
            let data: Finalizer = (action.clone(), constructor);
            let on_fulfilled = ctx.library_function("", 1, data.clone(), |ctx, data: &Finalizer, _, args| {
                let promise = run_finalizer(ctx, data)?;
                let value = args.arg(0).clone();
                let give = ctx.new_function_with("", 0, value, |_, value: &Value, _, _| Ok(value.clone()));
                let key = ctx.names().then.clone();
                promise.invoke(ctx, &key, &[Value::Object(give)])
            });
            let on_rejected = ctx.library_function("", 1, data, |ctx, data: &Finalizer, _, args| {
                let promise = run_finalizer(ctx, data)?;
                let error = args.arg(0).clone();
                let throw = ctx.new_function_with("", 0, error, |_, error: &Value, _, _| Err(error.clone()));
                let key = ctx.names().then.clone();
                promise.invoke(ctx, &key, &[Value::Object(throw)])
            });
            [Value::Object(on_fulfilled), Value::Object(on_rejected)]
        }
    };
    let key = ctx.names().then.clone();
    promise.invoke(ctx, &key, &callbacks)
}

fn run_finalizer(ctx: &mut Context, (action, constructor): &Finalizer) -> JsResult<Object> {
    let result = action.call(ctx, &Value::Undefined, &[])?;
    promise_resolve(ctx, constructor, &result)
}
