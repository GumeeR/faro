//! `Iterator`, sus ayudantes (`map`, `filter`, `take`…) y los iteradores de arrays y de cadenas.

use std::cell::{Cell, RefCell};

use super::promise;
use crate::JsString;
use crate::iteration::{IteratorRecord, closing_method};
use crate::object::{NativeData, Object};
use crate::{Args, Context, JsResult, Trace, Tracer, Value};

pub(super) fn install(ctx: &mut Context) {
    let realm = ctx.realm();
    let intrinsics = realm.intrinsics();
    ctx.install_constructor(&intrinsics.iterator, &intrinsics.iterator_prototype, "Iterator", 0, |ctx, _, _| {
        ctx.require_new("Iterator")?;
        if ctx.new_target().is_some_and(|target| target == ctx.realm().intrinsics().iterator) {
            return Err(ctx.type_error("Abstract class Iterator not directly constructable"));
        }
        let proto = ctx.prototype_of_new(|i| &i.iterator_prototype)?;
        Ok(Value::Object(ctx.new_object_with_proto(Some(&proto))))
    });
    ctx.define(&intrinsics.iterator).method("from", 1, from).method("concat", 0, concat);
    let iterator_key = ctx.names().symbol_iterator.clone();
    ctx.define(&intrinsics.iterator_prototype)
        .method("reduce", 1, reduce)
        .method("toArray", 0, |ctx, this, _| {
            let mut iterator = direct(ctx, this, "Iterator.prototype.toArray")?;
            let mut items = Vec::new();
            while let Some(item) = iterator.next(ctx)? {
                items.push(item);
            }
            Ok(Value::Object(ctx.new_array(items)))
        })
        .method("forEach", 1, |ctx, this, args| {
            visit(ctx, this, args, "Iterator.prototype.forEach", |_, _| None).map(Option::unwrap_or_default)
        })
        .method("some", 1, |ctx, this, args| {
            let stop = |_: &Value, result: &Value| result.to_boolean().then_some(Value::Bool(true));
            visit(ctx, this, args, "Iterator.prototype.some", stop).map(|found| found.unwrap_or(Value::Bool(false)))
        })
        .method("every", 1, |ctx, this, args| {
            let stop = |_: &Value, result: &Value| (!result.to_boolean()).then_some(Value::Bool(false));
            visit(ctx, this, args, "Iterator.prototype.every", stop).map(|found| found.unwrap_or(Value::Bool(true)))
        })
        .method("find", 1, |ctx, this, args| {
            let stop = |item: &Value, result: &Value| result.to_boolean().then(|| item.clone());
            visit(ctx, this, args, "Iterator.prototype.find", stop).map(Option::unwrap_or_default)
        })
        .method("map", 1, |ctx, this, args| helper(ctx, this, args, "Iterator.prototype.map", Helping::Map))
        .method("filter", 1, |ctx, this, args| helper(ctx, this, args, "Iterator.prototype.filter", Helping::Filter))
        .method("take", 1, |ctx, this, args| limited(ctx, this, args, "Iterator.prototype.take", Helping::Take))
        .method("drop", 1, |ctx, this, args| limited(ctx, this, args, "Iterator.prototype.drop", Helping::Drop))
        .method("flatMap", 1, |ctx, this, args| helper(ctx, this, args, "Iterator.prototype.flatMap", Helping::FlatMap))
        .method(&iterator_key, 0, |_, this, _| Ok(this.clone()));
    install_weird_properties(ctx);
    let dispose_key = ctx.names().symbol_dispose.clone();
    ctx.define(&intrinsics.iterator_prototype).method(&dispose_key, 0, |ctx, this, _| {
        close_if_possible(ctx, this, &[])?;
        Ok(Value::Undefined)
    });

    let array = &intrinsics.array_iterator_prototype;
    array.set_raw_proto(Some(intrinsics.iterator_prototype.clone()));
    ctx.define(array).intrinsic("next", &intrinsics.array_iterator_next, 0, next_of_array).tag("Array Iterator");
    let string = &intrinsics.string_iterator_prototype;
    string.set_raw_proto(Some(intrinsics.iterator_prototype.clone()));
    ctx.define(string).method("next", 0, next_of_string).tag("String Iterator");
    let helper = &intrinsics.iterator_helper_prototype;
    helper.set_raw_proto(Some(intrinsics.iterator_prototype.clone()));
    ctx.define(helper).method("next", 0, next_of_helper).method("return", 0, close_helper).tag("Iterator Helper");
    let wrap = &intrinsics.wrap_iterator_prototype;
    wrap.set_raw_proto(Some(intrinsics.iterator_prototype.clone()));
    ctx.define(wrap)
        .method("next", 0, |ctx, this, _| {
            let wrapped = ctx.this_data::<Wrapped>(this, "%WrapForValidIteratorPrototype%.next")?;
            let next = ctx.callable(&wrapped.0.next)?;
            next.call(ctx, &Value::Object(wrapped.0.iterator.clone()), &[])
        })
        .method("return", 0, |ctx, this, _| {
            let wrapped = ctx.this_data::<Wrapped>(this, "%WrapForValidIteratorPrototype%.return")?;
            let key = ctx.names().return_.clone();
            match wrapped.0.iterator.get_method(ctx, &key)? {
                Some(method) => method.call(ctx, &Value::Object(wrapped.0.iterator.clone()), &[]),
                None => Ok(ctx.iter_result_object(Value::Undefined, true)),
            }
        });
    let adapter = &intrinsics.async_from_sync_iterator_prototype;
    adapter.set_raw_proto(Some(intrinsics.async_iterator_prototype.clone()));
    ctx.define(adapter)
        .method("next", 1, |ctx, this, args| step_adapter(ctx, this, args, Step::Next))
        .method("return", 1, |ctx, this, args| step_adapter(ctx, this, args, Step::Return))
        .method("throw", 1, |ctx, this, args| step_adapter(ctx, this, args, Step::Throw))
        // El programa no puede llegar a este objeto, pero en las trazas se ve su clase.
        .tag("Async-from-Sync Iterator");
}

/// `constructor` y `Symbol.toStringTag` son aquí accesores que se comportan casi como propiedades: la norma lo hace así para no
/// romper páginas que asignaban a su propio iterador.
fn install_weird_properties(ctx: &mut Context) {
    let realm = ctx.realm();
    let proto = &realm.intrinsics().iterator_prototype;
    let names = ctx.names();
    ctx.define(proto)
        .accessor(
            &names.constructor,
            |ctx, _, _| Ok(Value::Object(ctx.realm().intrinsics().iterator.clone())),
            |ctx, this, args| {
                let key = ctx.names().constructor.clone();
                set_unless_home(ctx, this, &key, args.arg(0))
            },
        )
        .accessor(
            &names.symbol_to_string_tag,
            |_, _, _| Ok(Value::from("Iterator")),
            |ctx, this, args| {
                let key = ctx.names().symbol_to_string_tag.clone();
                set_unless_home(ctx, this, &key, args.arg(0))
            },
        );
}

/// Llama al `return` de un iterador, si lo tiene, y da lo que ha devuelto.
pub(super) fn close_if_possible(ctx: &mut Context, iterator: &Value, args: &[Value]) -> JsResult<Option<Value>> {
    let key = ctx.names().return_.clone();
    let method = closing_method(ctx, iterator, &key)?;
    method.map(|method| method.call(ctx, iterator, args)).transpose()
}

/// `SetterThatIgnoresPrototypeProperties`
fn set_unless_home(ctx: &mut Context, this: &Value, key: &crate::PropertyKey, value: &Value) -> JsResult {
    let Value::Object(object) = this else {
        let what = ctx.describe(this);
        return Err(ctx.type_error(format!("Iterator.prototype.{key} setter called on non-object {what}")));
    };
    if *object == ctx.realm().intrinsics().iterator_prototype {
        return Err(
            ctx.type_error(format!("Cannot assign to read only property '{key}' of object '[object Iterator]'"))
        );
    }
    if object.own_property(ctx, key)?.is_some() {
        object.set(ctx, key, value.clone())?;
    } else {
        object.create_data_property_or_throw(ctx, key, value.clone())?;
    }
    Ok(Value::Undefined)
}

/// El iterador que es `this`.
fn direct(ctx: &mut Context, this: &Value, method: &str) -> JsResult<IteratorRecord> {
    let object = receiver(ctx, this, method)?;
    IteratorRecord::direct(ctx, object)
}

fn receiver(ctx: &mut Context, this: &Value, method: &str) -> JsResult<Object> {
    match this {
        Value::Object(object) => Ok(object.clone()),
        _ => Err(ctx.type_error(format!("{method} called on non-object"))),
    }
}

/// Cierra el iterador si un argumento no vale, que es lo que manda la norma.
fn callback_or_close(ctx: &mut Context, iterator: &Object, value: &Value) -> JsResult<Object> {
    match ctx.callable(value) {
        Ok(callback) => Ok(callback),
        Err(error) => close_unread(ctx, iterator, error),
    }
}

/// Cierra un iterador del que todavía no se ha leído `next`.
fn close_unread<T>(ctx: &mut Context, iterator: &Object, error: Value) -> JsResult<T> {
    IteratorRecord { iterator: iterator.clone(), next: Value::Undefined }.close(ctx, Err(error))
}

/// Llama a una función con cada elemento. Si `stop` da algo, cierra el iterador y termina con eso.
fn visit(
    ctx: &mut Context,
    this: &Value,
    args: &[Value],
    method: &str,
    stop: impl Fn(&Value, &Value) -> Option<Value>,
) -> JsResult<Option<Value>> {
    let object = receiver(ctx, this, method)?;
    let callback = callback_or_close(ctx, &object, args.arg(0))?;
    let mut iterator = IteratorRecord::direct(ctx, object)?;
    let mut index = 0.0;
    while let Some(item) = iterator.next(ctx)? {
        let result = callback.call(ctx, &Value::Undefined, &[item.clone(), Value::number(index)]);
        let result = match result {
            Ok(result) => result,
            Err(error) => return iterator.close(ctx, Err(error)),
        };
        if let Some(found) = stop(&item, &result) {
            return iterator.close(ctx, Ok(Some(found)));
        }
        index += 1.0;
    }
    Ok(None)
}

fn reduce(ctx: &mut Context, this: &Value, args: &[Value]) -> JsResult {
    let object = receiver(ctx, this, "Iterator.prototype.reduce")?;
    let callback = callback_or_close(ctx, &object, args.arg(0))?;
    let mut iterator = IteratorRecord::direct(ctx, object)?;
    let (mut total, mut index) = match args.get(1) {
        Some(initial) => (initial.clone(), 0.0),
        None => match iterator.next(ctx)? {
            Some(first) => (first, 1.0),
            None => return Err(ctx.type_error("Reduce of a done iterator with no initial value")),
        },
    };
    while let Some(item) = iterator.next(ctx)? {
        total = match callback.call(ctx, &Value::Undefined, &[total, item, Value::number(index)]) {
            Ok(total) => total,
            Err(error) => return iterator.close(ctx, Err(error)),
        };
        index += 1.0;
    }
    Ok(total)
}

// ---------------------------------------------------------------------- Iterator.from

/// Un iterador que no hereda de `Iterator.prototype`, envuelto en uno que sí.
struct Wrapped(IteratorRecord);

impl Trace for Wrapped {
    fn trace(&self, tracer: &mut Tracer<'_>) {
        self.0.trace(tracer);
    }
}

impl NativeData for Wrapped {
    fn class_name(&self) -> &'static str {
        "Wrap for Iterator"
    }
}

/// `GetIteratorFlattenable`. `method` es quien lo pide, para el mensaje.
fn flattenable(ctx: &mut Context, value: &Value, allow_strings: bool, method: &str) -> JsResult<IteratorRecord> {
    let is_allowed = value.is_object() || (allow_strings && matches!(value, Value::String(_)));
    let key = ctx.names().symbol_iterator.clone();
    let iterator = match value {
        _ if !is_allowed => Value::Undefined,
        value => match value.get_method(ctx, &key)? {
            None => value.clone(),
            Some(open) => open.call(ctx, value, &[])?,
        },
    };
    match iterator {
        Value::Object(iterator) => IteratorRecord::direct(ctx, iterator),
        _ => Err(ctx.type_error(format!("{method} called on non-object"))),
    }
}

fn from(ctx: &mut Context, _: &Value, args: &[Value]) -> JsResult {
    let record = flattenable(ctx, args.arg(0), true, "Iterator.from")?;
    let realm = ctx.realm();
    let intrinsics = realm.intrinsics();
    let mut current = record.iterator.prototype(ctx)?;
    while let Some(proto) = current {
        if proto == intrinsics.iterator_prototype {
            return Ok(Value::Object(record.iterator));
        }
        current = proto.prototype(ctx)?;
    }
    Ok(Value::Object(ctx.new_object_with(&intrinsics.wrap_iterator_prototype, Wrapped(record))))
}

// ---------------------------------------------------------------------- ayudantes

/// Qué hace un ayudante con lo que recibe.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Helping {
    Map,
    Filter,
    Take,
    Drop,
    FlatMap,
    Concat,
}

/// Lo que devuelve `map`, `filter`… Es un iterador que pide elementos a otro solo cuando se los piden a él.
struct Helper {
    kind: Helping,
    source: RefCell<Option<IteratorRecord>>,
    callback: Option<Object>,
    /// En `concat`, lo que falta por recorrer: cada valor con su método.
    rest: RefCell<Vec<(Value, Value)>>,
    /// En `flatMap`, el iterador que se está aplanando.
    inner: RefCell<Option<IteratorRecord>>,
    /// Elementos que faltan por tomar o por saltar.
    remaining: Cell<f64>,
    count: Cell<f64>,
    state: Cell<HelperState>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum HelperState {
    Fresh,
    Suspended,
    Running,
    Done,
}

impl Trace for IteratorRecord {
    fn trace(&self, tracer: &mut Tracer<'_>) {
        self.iterator.trace(tracer);
        self.next.trace(tracer);
    }
}

impl Trace for Helper {
    fn trace(&self, tracer: &mut Tracer<'_>) {
        self.source.trace(tracer);
        self.callback.trace(tracer);
        self.rest.trace(tracer);
        self.inner.trace(tracer);
    }
}

impl NativeData for Helper {
    fn class_name(&self) -> &'static str {
        "Iterator Helper"
    }
}

fn new_helper(
    ctx: &mut Context,
    kind: Helping,
    source: Option<IteratorRecord>,
    callback: Option<Object>,
    remaining: f64,
    rest: Vec<(Value, Value)>,
) -> Value {
    let proto = ctx.realm().intrinsics().iterator_helper_prototype.clone();
    Value::Object(ctx.new_object_with(
        &proto,
        Helper {
            kind,
            source: RefCell::new(source),
            callback,
            rest: RefCell::new(rest),
            inner: RefCell::default(),
            remaining: Cell::new(remaining),
            count: Cell::new(0.0),
            state: Cell::new(HelperState::Fresh),
        },
    ))
}

fn helper(ctx: &mut Context, this: &Value, args: &[Value], method: &str, kind: Helping) -> JsResult {
    let object = receiver(ctx, this, method)?;
    let callback = callback_or_close(ctx, &object, args.arg(0))?;
    let source = IteratorRecord::direct(ctx, object)?;
    Ok(new_helper(ctx, kind, Some(source), Some(callback), 0.0, Vec::new()))
}

fn limited(ctx: &mut Context, this: &Value, args: &[Value], method: &str, kind: Helping) -> JsResult {
    let object = receiver(ctx, this, method)?;
    let limit = match args.arg(0).to_number(ctx) {
        Ok(limit) => limit,
        Err(error) => return close_unread(ctx, &object, error),
    };
    if limit.is_nan() || limit.trunc() < 0.0 {
        let what = ctx.describe(args.arg(0));
        let error = ctx.range_error(format!("{what} must be positive"));
        return close_unread(ctx, &object, error);
    }
    let source = IteratorRecord::direct(ctx, object)?;
    Ok(new_helper(ctx, kind, Some(source), None, limit.trunc(), Vec::new()))
}

/// `Iterator.concat`: comprueba todos los argumentos al principio, pero no pide los iteradores hasta que hacen falta.
fn concat(ctx: &mut Context, _: &Value, args: &[Value]) -> JsResult {
    let key = ctx.names().symbol_iterator.clone();
    let mut rest = Vec::with_capacity(args.len());
    for item in args {
        if !item.is_object() {
            let what = ctx.describe(item);
            return Err(ctx.type_error(format!("{what} is not an object")));
        }
        let Some(method) = item.get_method(ctx, &key)? else { return Err(ctx.not_iterable(item)) };
        rest.push((item.clone(), Value::Object(method)));
    }
    rest.reverse();
    Ok(new_helper(ctx, Helping::Concat, None, None, 0.0, rest))
}

fn next_of_helper(ctx: &mut Context, this: &Value, _: &[Value]) -> JsResult {
    let helper = ctx.this_data::<Helper>(this, "Iterator Helper.prototype.next")?;
    match helper.state.get() {
        HelperState::Running => return Err(ctx.type_error("Generator is already running")),
        HelperState::Done => return Ok(ctx.iter_result_object(Value::Undefined, true)),
        HelperState::Fresh | HelperState::Suspended => helper.state.set(HelperState::Running),
    }
    let result = helper.advance(ctx);
    let is_over = !matches!(result, Ok(Some(_)));
    helper.state.set(if is_over { HelperState::Done } else { HelperState::Suspended });
    let value = result?;
    Ok(ctx.iter_result_object(value.unwrap_or_default(), is_over))
}

fn close_helper(ctx: &mut Context, this: &Value, _: &[Value]) -> JsResult {
    let helper = ctx.this_data::<Helper>(this, "Iterator Helper.prototype.return")?;
    let was = helper.state.get();
    if was == HelperState::Running {
        return Err(ctx.type_error("Generator is already running"));
    }
    if was != HelperState::Done {
        helper.state.set(HelperState::Running);
        let inner = helper.inner.take();
        let source = helper.source.take();
        let closed = inner.map_or(Ok(()), |inner| inner.close(ctx, Ok(())));
        let closed = match source {
            Some(source) => source.close(ctx, closed),
            None => closed,
        };
        helper.state.set(HelperState::Done);
        closed?;
    }
    Ok(ctx.iter_result_object(Value::Undefined, true))
}

impl Helper {
    fn source(&self, ctx: &mut Context) -> JsResult<Option<Value>> {
        let record = self.source.borrow().clone();
        match record {
            Some(mut source) => source.next(ctx),
            None => Ok(None),
        }
    }

    /// Llama a la función con un elemento. Si falla, cierra el iterador de origen.
    fn apply(&self, ctx: &mut Context, item: &Value) -> JsResult {
        let count = self.count.get();
        self.count.set(count + 1.0);
        let Some(callback) = &self.callback else { return Ok(Value::Undefined) };
        let result = callback.call(ctx, &Value::Undefined, &[item.clone(), Value::number(count)]);
        result.or_else(|error| self.close_source(ctx, Err(error)))
    }

    fn close_source<T>(&self, ctx: &mut Context, completion: JsResult<T>) -> JsResult<T> {
        let source = self.source.take();
        match source {
            Some(source) => source.close(ctx, completion),
            None => completion,
        }
    }

    fn advance(&self, ctx: &mut Context) -> JsResult<Option<Value>> {
        match self.kind {
            Helping::Map => match self.source(ctx)? {
                Some(item) => self.apply(ctx, &item).map(Some),
                None => Ok(None),
            },
            Helping::Filter => {
                while let Some(item) = self.source(ctx)? {
                    if self.apply(ctx, &item)?.to_boolean() {
                        return Ok(Some(item));
                    }
                }
                Ok(None)
            }
            Helping::Take => {
                let remaining = self.remaining.get();
                if remaining == 0.0 {
                    return self.close_source(ctx, Ok(None));
                }
                self.remaining.set(remaining - 1.0);
                self.source(ctx)
            }
            Helping::Drop => {
                while self.remaining.get() > 0.0 {
                    self.remaining.set(self.remaining.get() - 1.0);
                    if self.source(ctx)?.is_none() {
                        return Ok(None);
                    }
                }
                self.source(ctx)
            }
            Helping::FlatMap => self.advance_flat(ctx),
            Helping::Concat => self.advance_concat(ctx),
        }
    }

    fn advance_flat(&self, ctx: &mut Context) -> JsResult<Option<Value>> {
        loop {
            let inner = self.inner.borrow().clone();
            if let Some(mut inner) = inner {
                match inner.next(ctx) {
                    Ok(Some(item)) => return Ok(Some(item)),
                    Ok(None) => drop(self.inner.take()),
                    Err(error) => return self.close_source(ctx, Err(error)),
                }
            }
            let Some(item) = self.source(ctx)? else { return Ok(None) };
            let mapped = self.apply(ctx, &item)?;
            match flattenable(ctx, &mapped, false, "Iterator.prototype.flatMap") {
                Ok(inner) => *self.inner.borrow_mut() = Some(inner),
                Err(error) => return self.close_source(ctx, Err(error)),
            }
        }
    }

    fn advance_concat(&self, ctx: &mut Context) -> JsResult<Option<Value>> {
        loop {
            if self.source.borrow().is_none() {
                let Some((value, method)) = self.rest.borrow_mut().pop() else { return Ok(None) };
                let method = ctx.callable(&method)?;
                let record = ctx.iterator_from_method(&value, &method)?;
                *self.source.borrow_mut() = Some(record);
            }
            if let Some(item) = self.source(ctx)? {
                return Ok(Some(item));
            }
            drop(self.source.take());
        }
    }
}

// ---------------------------------------------------------------------- arrays

/// Qué entrega un iterador de array.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum ArrayWanted {
    Keys,
    Values,
    Entries,
}

/// Iterador de un array, o de cualquier objeto con `length`.
pub(crate) struct ArrayIterator {
    target: RefCell<Option<Object>>,
    index: Cell<u64>,
    wanted: ArrayWanted,
}

impl Trace for ArrayIterator {
    fn trace(&self, tracer: &mut Tracer<'_>) {
        self.target.trace(tracer);
    }
}

impl NativeData for ArrayIterator {
    fn class_name(&self) -> &'static str {
        "Array Iterator"
    }
}

/// `CreateArrayIterator`
pub(crate) fn iterate_array(ctx: &mut Context, target: Object, wanted: ArrayWanted) -> Value {
    let proto = ctx.realm().intrinsics().array_iterator_prototype.clone();
    let data = ArrayIterator { target: RefCell::new(Some(target)), index: Cell::new(0), wanted };
    Value::Object(ctx.new_object_with(&proto, data))
}

/// Avanza un iterador de array sin crear `{value, done}`.
pub(crate) fn step_array(ctx: &mut Context, iterator: &Object) -> Option<JsResult<Option<Value>>> {
    let data = iterator.data::<ArrayIterator>()?;
    Some(data.advance(ctx))
}

impl ArrayIterator {
    fn advance(&self, ctx: &mut Context) -> JsResult<Option<Value>> {
        let target = self.target.borrow().clone();
        let Some(target) = target else { return Ok(None) };
        let index = self.index.get();
        let length = match target.view().map(|view| view.len()) {
            None => ctx.length_of(&target)?,
            Some(Some(length)) => length as u64,
            Some(None) => {
                return Err(ctx.type_error(
                    "Cannot perform Array Iterator.prototype.next on a detached or out-of-bounds ArrayBuffer",
                ));
            }
        };
        if index >= length {
            let old = self.target.take();
            drop(old);
            return Ok(None);
        }
        self.index.set(index + 1);
        if self.wanted == ArrayWanted::Keys {
            return Ok(Some(Value::number(index as f64)));
        }
        let value = target.get(ctx, index)?;
        Ok(Some(match self.wanted {
            ArrayWanted::Entries => Value::Object(ctx.new_array_of([Value::number(index as f64), value].into_iter())),
            _ => value,
        }))
    }
}

fn next_of_array(ctx: &mut Context, this: &Value, _: &[Value]) -> JsResult {
    let iterator = ctx.this_data::<ArrayIterator>(this, "Array Iterator.prototype.next")?;
    let value = iterator.advance(ctx)?;
    let done = value.is_none();
    Ok(ctx.iter_result_object(value.unwrap_or_default(), done))
}

// ---------------------------------------------------------------------- cadenas

/// Iterador de los caracteres de una cadena.
pub(crate) struct StringIterator {
    text: JsString,
    at: Cell<usize>,
}

crate::no_trace!(StringIterator);

impl NativeData for StringIterator {
    fn class_name(&self) -> &'static str {
        "String Iterator"
    }
}

pub(super) fn iterate_string(ctx: &mut Context, text: JsString) -> Value {
    let proto = ctx.realm().intrinsics().string_iterator_prototype.clone();
    Value::Object(ctx.new_object_with(&proto, StringIterator { text, at: Cell::new(0) }))
}

fn next_of_string(ctx: &mut Context, this: &Value, _: &[Value]) -> JsResult {
    let iterator = ctx.this_data::<StringIterator>(this, "String Iterator.prototype.next")?;
    let at = iterator.at.get();
    match iterator.text.view().code_point_at(at) {
        Some((_, units)) => {
            iterator.at.set(at + units);
            let piece = iterator.text.substring(at, at + units);
            Ok(ctx.iter_result_object(Value::String(piece), false))
        }
        None => Ok(ctx.iter_result_object(Value::Undefined, true)),
    }
}

// ---------------------------------------------------------------------- de síncrono a asíncrono

/// Un iterador corriente recorrido con `for await`.
struct Adapter(IteratorRecord);

impl Trace for Adapter {
    fn trace(&self, tracer: &mut Tracer<'_>) {
        self.0.trace(tracer);
    }
}

impl NativeData for Adapter {
    fn class_name(&self) -> &'static str {
        "Async-from-Sync Iterator"
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Step {
    Next,
    Return,
    Throw,
}

/// `CreateAsyncFromSyncIterator`
pub(crate) fn async_from_sync(ctx: &mut Context, record: IteratorRecord) -> JsResult<IteratorRecord> {
    let proto = ctx.realm().intrinsics().async_from_sync_iterator_prototype.clone();
    let adapter = ctx.new_object_with(&proto, Adapter(record));
    IteratorRecord::direct(ctx, adapter)
}

fn step_adapter(ctx: &mut Context, this: &Value, args: &[Value], step: Step) -> JsResult {
    let adapter = ctx.this_data::<Adapter>(this, "%AsyncFromSyncIteratorPrototype%")?;
    let promise = promise::new_pending(ctx);
    if let Err(error) = adapter.step(ctx, args, step, &promise) {
        promise::reject(ctx, &promise, error);
    }
    Ok(Value::Object(promise))
}

impl Adapter {
    fn step(&self, ctx: &mut Context, args: &[Value], step: Step, promise: &Object) -> JsResult<()> {
        let names = ctx.names();
        let source = Value::Object(self.0.iterator.clone());
        let given = &args[..args.len().min(1)];
        let result = match step {
            Step::Next => ctx.callable(&self.0.next)?.call(ctx, &source, given)?,
            Step::Return => match closing_method(ctx, &source, &names.return_)? {
                Some(method) => method.call(ctx, &source, given)?,
                None => {
                    let result = ctx.iter_result_object(args.arg(0).clone(), true);
                    promise::resolve(ctx, promise, result);
                    return Ok(());
                }
            },
            Step::Throw => match closing_method(ctx, &source, &names.throw)? {
                Some(method) => method.call(ctx, &source, given)?,
                None => {
                    let error = ctx.type_error("The iterator does not provide a 'throw' method.");
                    return self.0.close(ctx, Err(error));
                }
            },
        };
        let Value::Object(result) = &result else {
            let what = ctx.describe(&result);
            return Err(ctx.type_error(format!("Iterator result {what} is not an object")));
        };
        let done = result.get(ctx, &names.done)?.to_boolean();
        let value = result.get(ctx, &names.value)?;
        // Si el valor es una promesa rechazada, el iterador tiene que enterarse de que no se va a seguir.
        let closes = !done && step != Step::Return;
        let waited = match promise::from_value(ctx, &value) {
            Ok(waited) => waited,
            Err(error) if closes => return self.0.close(ctx, Err(error)),
            Err(error) => return Err(error),
        };
        let source = closes.then(|| self.0.clone());
        promise::await_step(ctx, &waited, AwaitedStep { promise: promise.clone(), source, done });
        Ok(())
    }
}

/// Un paso de un iterador corriente recorrido con `for await`, a la espera de que se resuelva el valor que ha dado.
pub(crate) struct AwaitedStep {
    /// La promesa que ha recibido quien pidió el paso.
    promise: Object,
    /// El iterador, si hay que cerrarlo en caso de que el valor sea un rechazo.
    source: Option<IteratorRecord>,
    done: bool,
}

impl Trace for AwaitedStep {
    fn trace(&self, tracer: &mut Tracer<'_>) {
        self.promise.trace(tracer);
        if let Some(source) = &self.source {
            source.iterator.trace(tracer);
            source.next.trace(tracer);
        }
    }
}

impl AwaitedStep {
    pub(super) fn promise(&self) -> &Object {
        &self.promise
    }

    pub(super) fn settled(self, ctx: &mut Context, outcome: Result<Value, Value>) {
        match (outcome, self.source) {
            (Ok(value), _) => {
                let result = ctx.iter_result_object(value, self.done);
                promise::resolve(ctx, &self.promise, result);
            }
            (Err(error), None) => promise::reject(ctx, &self.promise, error),
            (Err(error), Some(source)) => {
                let error = source.close::<()>(ctx, Err(error.clone())).err().unwrap_or(error);
                promise::reject(ctx, &self.promise, error);
            }
        }
    }
}
