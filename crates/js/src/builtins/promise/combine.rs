//! `Promise.all`, `allSettled`, `any` y `race`.

use std::cell::{Cell, RefCell};

use super::{Capability, capability_of};
use crate::iteration::IteratorRecord;
use crate::key::PropertyKey;
use crate::object::{NativeData, Object};
use crate::{Args, Context, JsResult, Trace, Tracer, Value};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Kind {
    All,
    AllSettled,
    Any,
    Race,
}

impl Kind {
    fn name(self) -> &'static str {
        match self {
            Kind::All => "Promise.all",
            Kind::AllSettled => "Promise.allSettled",
            Kind::Any => "Promise.any",
            Kind::Race => "Promise.race",
        }
    }
}

/// Lo que comparten las funciones que esperan a cada elemento.
struct Combined {
    kind: Kind,
    capability: Capability,
    values: RefCell<Vec<Value>>,
    /// Elementos que faltan, contando el propio recorrido.
    remaining: Cell<usize>,
}

impl Trace for Combined {
    fn trace(&self, tracer: &mut Tracer<'_>) {
        self.capability.trace(tracer);
        self.values.trace(tracer);
    }
}

impl NativeData for Combined {
    fn class_name(&self) -> &'static str {
        "Combined"
    }
}

impl Combined {
    /// Apunta un resultado. Si era el último, resuelve la promesa.
    fn done(&self, ctx: &mut Context) -> JsResult<()> {
        self.remaining.set(self.remaining.get() - 1);
        if self.remaining.get() > 0 {
            return Ok(());
        }
        let values = self.values.take();
        let values = ctx.new_array(values);
        if self.kind != Kind::Any {
            return self.capability.settle(ctx, Ok(Value::Object(values)));
        }
        let realm = ctx.realm();
        let error = ctx.new_error(&realm.intrinsics().aggregate_error_prototype, "All promises were rejected");
        ctx.clear_stack(&error);
        let key = ctx.names().errors.clone();
        error.put_own(&key, crate::Property::data(values, crate::Attrs::HIDDEN));
        self.capability.settle(ctx, Err(Value::Object(error)))
    }
}

/// Un elemento de una combinación. Lo comparten sus dos funciones: solo cuenta la primera que se llame.
pub(super) struct Element {
    combined: Object,
    index: usize,
    is_done: Cell<bool>,
}

impl Element {
    /// Qué función espera a este elemento, qué puesto ocupa y la promesa que ha dado.
    pub(super) fn waiter(&self) -> Option<(&'static str, usize, Object)> {
        let combined = self.combined.data::<Combined>()?;
        Some((combined.kind.name(), self.index, combined.capability.promise.clone()))
    }
}

impl Trace for Element {
    fn trace(&self, tracer: &mut Tracer<'_>) {
        self.combined.trace(tracer);
    }
}

impl NativeData for Element {
    fn class_name(&self) -> &'static str {
        "Element"
    }
}

fn element_settled(ctx: &mut Context, element: &Object, value: &Value, status: Option<&str>) -> JsResult {
    let Some(data) = element.data::<Element>().filter(|data| !data.is_done.replace(true)) else {
        return Ok(Value::Undefined);
    };
    let Some(combined) = data.combined.data::<Combined>() else { return Ok(Value::Undefined) };
    let value = match status {
        None => value.clone(),
        Some(status) => {
            let object = ctx.new_object();
            object.set(ctx, "status", status)?;
            object.set(ctx, if status == "fulfilled" { "value" } else { "reason" }, value.clone())?;
            Value::Object(object)
        }
    };
    if let Some(place) = combined.values.borrow_mut().get_mut(data.index) {
        *place = value;
    }
    combined.done(ctx)?;
    Ok(Value::Undefined)
}

pub(super) fn combine(ctx: &mut Context, this: &Value, items: &Value, kind: Kind) -> JsResult {
    let capability = capability_of(ctx, this, kind.name())?;
    let Value::Object(constructor) = this else { return Ok(Value::Undefined) };
    let promise = capability.promise.clone();
    let result = combine_all(ctx, constructor, &capability, items, kind);
    if let Err(error) = result {
        if ctx.is_stopping {
            return Err(error);
        }
        capability.settle(ctx, Err(error))?;
    }
    Ok(Value::Object(promise))
}

fn combine_all(
    ctx: &mut Context,
    constructor: &Object,
    capability: &Capability,
    items: &Value,
    kind: Kind,
) -> JsResult<()> {
    let key = ctx.names().resolve.clone();
    let resolve = match constructor.get(ctx, &key)? {
        Value::Object(resolve) if resolve.is_callable() => resolve,
        _ => return Err(ctx.type_error("resolve is not a function")),
    };
    let mut iterator = ctx.get_iterator(items)?;
    let combined =
        Combined { kind, capability: capability.clone(), values: RefCell::default(), remaining: Cell::new(1) };
    let shared = ctx.new_object_with_data(combined);
    let Some(combined) = shared.data::<Combined>() else { return Ok(()) };
    let functions = capability.functions(ctx);
    let this = Value::Object(constructor.clone());
    let mut index = 0;
    while let Some(item) = iterator.next(ctx)? {
        let result = (|| {
            let next = resolve.call(ctx, &this, &[item])?;
            let callbacks = combined.callbacks(ctx, &shared, index, &functions);
            let then: PropertyKey = ctx.names().then.clone();
            let method = ctx.get_value(&next, &then)?;
            ctx.callable(&method)?.call(ctx, &next, &callbacks).map(drop)
        })();
        index += 1;
        if let Err(error) = result {
            return close(ctx, &iterator, error);
        }
    }
    if kind != Kind::Race {
        combined.done(ctx)?;
    }
    Ok(())
}

fn close(ctx: &mut Context, iterator: &IteratorRecord, error: Value) -> JsResult<()> {
    iterator.close(ctx, Err(error))
}

impl Combined {
    /// Las dos funciones que se pasan al `then` de un elemento.
    fn callbacks(
        &self,
        ctx: &mut Context,
        shared: &Object,
        index: usize,
        (resolve, reject): &(Object, Object),
    ) -> [Value; 2] {
        if self.kind == Kind::Race {
            return [Value::Object(resolve.clone()), Value::Object(reject.clone())];
        }
        self.values.borrow_mut().push(Value::Undefined);
        self.remaining.set(self.remaining.get() + 1);
        let element = Element { combined: shared.clone(), index, is_done: Cell::new(false) };
        let element = ctx.new_object_with_data(element);
        match self.kind {
            Kind::All => {
                let done = ctx.new_function_with("", 1, element, |ctx, element: &Object, _, args| {
                    element_settled(ctx, element, args.arg(0), None)
                });
                [Value::Object(done), Value::Object(reject.clone())]
            }
            Kind::Any => {
                let failed = ctx.new_function_with("", 1, element, |ctx, element: &Object, _, args| {
                    element_settled(ctx, element, args.arg(0), None)
                });
                [Value::Object(resolve.clone()), Value::Object(failed)]
            }
            _ => {
                let done = ctx.new_function_with("", 1, element.clone(), |ctx, element: &Object, _, args| {
                    element_settled(ctx, element, args.arg(0), Some("fulfilled"))
                });
                let failed = ctx.new_function_with("", 1, element, |ctx, element: &Object, _, args| {
                    element_settled(ctx, element, args.arg(0), Some("rejected"))
                });
                [Value::Object(done), Value::Object(failed)]
            }
        }
    }
}
