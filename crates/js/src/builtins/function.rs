//! `Function` y las funciones que tienen todas las funciones.

use std::rc::Rc;

use faro_js_syntax::DynamicKind;

use crate::describe::function_source;
use crate::function::{Bound, NativeCode, new_native};
use crate::object::{Flags, Object, Property, PropertyDescriptor, new_sloppy_arguments};
use crate::shape::Attrs;
use crate::vm::arith::ordinary_has_instance;
use crate::vm::{is_transparent, prototype_for};
use crate::{Args, Context, JsResult, JsString, Value};

/// Prepara `Function.prototype`, que también es una función: no hace nada y devuelve `undefined`.
pub(super) fn install_prototype(ctx: &mut Context) {
    let realm = ctx.realm();
    let proto = &realm.intrinsics().function_prototype;
    ctx.fill_function(proto, JsString::empty(), 0, |_, _, _| Ok(Value::Undefined));
    proto.set_raw_proto(Some(realm.intrinsics().object_prototype.clone()));
}

pub(super) fn install(ctx: &mut Context) {
    let realm = ctx.realm();
    let intrinsics = realm.intrinsics();
    ctx.install_constructor(&intrinsics.function, &intrinsics.function_prototype, "Function", 1, |ctx, _, args| {
        construct(ctx, DynamicKind::Normal, args)
    });
    // La norma pide que todos los `callee` prohibidos compartan una sola función, congelada.
    let forbidden = &intrinsics.throw_type_error;
    ctx.fill_function(forbidden, JsString::empty(), 0, |ctx, _, _| Err(hidden_call(ctx)));
    let names = ctx.names();
    for key in [&names.length, &names.name] {
        if let Some(Property::Data { value, .. }) = forbidden.own(key) {
            forbidden.put_own(key, Property::data(value, Attrs::NONE));
        }
    }
    forbidden.set_flag(Flags::NOT_EXTENSIBLE);
    let proto = &intrinsics.function_prototype;
    ctx.define(proto)
        .method("apply", 2, apply)
        .method("bind", 1, bind)
        .method("call", 1, call)
        .method("toString", 0, to_string)
        .accessor("arguments", arguments, ignore)
        .accessor("caller", caller, ignore);
    for name in ["apply", "call"] {
        if let Some(Property::Data { value: Value::Object(function), .. }) = proto.own(&ctx.heap().key_from_str(name)) {
            function.set_flag(Flags::UNTRACED);
        }
    }
    ctx.fill_function(
        &intrinsics.has_instance,
        JsString::new("[Symbol.hasInstance]"),
        1,
        |ctx, this, args| match this {
            Value::Object(constructor) => ordinary_has_instance(ctx, constructor, args.arg(0)).map(Value::Bool),
            _ => Ok(Value::Bool(false)),
        },
    );
    proto.put_own(&names.symbol_has_instance, Property::data(&intrinsics.has_instance, Attrs::NONE));
}

/// El error de preguntar por la llamada de una función que no se deja mirar.
fn hidden_call(ctx: &mut Context) -> Value {
    ctx.type_error(
        "'caller', 'callee', and 'arguments' properties may not be accessed on strict mode functions or the arguments \
         objects for calls to them",
    )
}

fn transparent_function<'a>(ctx: &mut Context, this: &'a Value) -> JsResult<&'a Object> {
    match this {
        Value::Object(function) if is_transparent(function) => Ok(function),
        _ => Err(hidden_call(ctx)),
    }
}

fn caller(ctx: &mut Context, this: &Value, _: &[Value]) -> JsResult {
    let function = transparent_function(ctx, this)?;
    Ok(ctx.caller_of(function).map_or(Value::Null, Value::Object))
}

fn arguments(ctx: &mut Context, this: &Value, _: &[Value]) -> JsResult {
    let function = transparent_function(ctx, this)?;
    Ok(match ctx.arguments_of(function) {
        Some(args) => Value::Object(new_sloppy_arguments(ctx, args, this.clone(), None, Vec::new())),
        None => Value::Null,
    })
}

/// Escribir en `caller` o en `arguments` no hace nada.
fn ignore(ctx: &mut Context, this: &Value, _: &[Value]) -> JsResult {
    transparent_function(ctx, this).map(|_| Value::Undefined)
}

/// `new Function(…)` y las variantes que no son globales.
pub(super) fn construct(ctx: &mut Context, kind: DynamicKind, args: &[Value]) -> JsResult {
    let function = ctx.dynamic_function(kind, args)?;
    // `class F extends Function` da funciones con su propio prototipo.
    if let Some(new_target) = ctx.new_target() {
        let proto = prototype_for(
            ctx,
            &new_target,
            match kind {
                DynamicKind::Normal => |i| &i.function_prototype,
                DynamicKind::Generator => |i| &i.generator_function_prototype,
                DynamicKind::Async => |i| &i.async_function_prototype,
                DynamicKind::AsyncGenerator => |i| &i.async_generator_function_prototype,
            },
        )?;
        if function.raw_proto().as_ref() != Some(&proto) {
            function.materialize();
            function.set_raw_proto(Some(proto));
        }
    }
    Ok(Value::Object(function))
}

fn this_function(ctx: &mut Context, this: &Value, method: &str) -> JsResult<Object> {
    match this {
        Value::Object(function) if function.is_callable() => Ok(function.clone()),
        other => Err(ctx.not_applicable(other, method)),
    }
}

pub(crate) fn call(ctx: &mut Context, this: &Value, args: &[Value]) -> JsResult {
    let function = this_function(ctx, this, "Function.prototype.call")?;
    function.call(ctx, args.arg(0), args.get(1..).unwrap_or_default())
}

pub(crate) fn apply(ctx: &mut Context, this: &Value, args: &[Value]) -> JsResult {
    let function = this_function(ctx, this, "Function.prototype.apply")?;
    let list = if args.arg(1).is_nullish() { Vec::new() } else { ctx.list_from_array_like(args.arg(1))? };
    function.call(ctx, args.arg(0), &list)
}

fn bind(ctx: &mut Context, this: &Value, args: &[Value]) -> JsResult {
    let Some(target) = this.as_callable().cloned() else {
        return Err(ctx.type_error("Bind must be called on a function"));
    };
    let names = ctx.names();
    let extra = args.get(1..).unwrap_or_default().to_vec();
    let mut length = 0.0;
    if target.has_own_property(ctx, &names.length)?
        && let Some(n) = target.get(ctx, &names.length)?.as_number()
    {
        length = if n.is_infinite() { n.max(0.0) } else { (n.trunc() - extra.len() as f64).max(0.0) };
    }
    let name = match target.get(ctx, &names.name)? {
        Value::String(name) => name,
        _ => JsString::empty(),
    };
    let name = JsString::new("bound ").concat(&name).unwrap_or(name);
    let is_constructor = target.is_constructor();
    let proto = target.prototype(ctx)?;
    let code = NativeCode::Bound(Rc::new(Bound { target, this: args.arg(0).clone(), args: extra.into() }));
    let bound = new_native(ctx.current_realm(), name, 0, code, is_constructor);
    bound.set_flag(Flags::UNTRACED);
    bound.materialize();
    if bound.raw_proto() != proto {
        bound.set_raw_proto(proto);
    }
    let length = PropertyDescriptor::value(Value::number(if length.is_nan() { 0.0 } else { length }));
    bound.define_property(ctx, &names.length, length)?;
    Ok(Value::Object(bound))
}

fn to_string(ctx: &mut Context, this: &Value, _: &[Value]) -> JsResult {
    match this {
        Value::Object(function) if function.is_callable() => Ok(Value::from(function_source(function))),
        _ => Err(ctx.type_error("Function.prototype.toString requires that 'this' be a Function")),
    }
}
