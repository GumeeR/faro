//! `Error` y sus variantes.

use crate::error::{stack_getter, stack_setter};
use crate::function::NativeCode;
use crate::object::{Kind, Object, Property};
use crate::realm::Intrinsics;
use crate::shape::Attrs;
use crate::vm::prototype_for;
use crate::{Args, Context, JsResult, JsString, NativeFn, Value};

type ProtoOf = fn(&Intrinsics) -> &Object;

/// Llamadas que se apuntan en la traza de un error, salvo que el programa diga otra cosa.
const STACK_TRACE_LIMIT: i32 = 10;

pub(super) fn install(ctx: &mut Context) {
    let realm = ctx.realm();
    let intrinsics = realm.intrinsics();
    ctx.fill_function(&intrinsics.stack_getter, JsString::empty(), 0, stack_getter);
    ctx.fill_function(&intrinsics.stack_setter, JsString::empty(), 1, stack_setter);
    ctx.install_constructor(&intrinsics.error, &intrinsics.error_prototype, "Error", 1, |ctx, _, args| {
        construct(ctx, args, |i| &i.error_prototype)
    });
    ctx.define(&intrinsics.error)
        .method("captureStackTrace", 2, capture_stack_trace)
        .method("isError", 1, |_, _, args| Ok(Value::Bool(Context::is_error(args.arg(0)))))
        .property("stackTraceLimit", Property::data(STACK_TRACE_LIMIT, Attrs::ALL));
    ctx.define(&intrinsics.error_prototype).value("name", "Error").value("message", "").intrinsic(
        "toString",
        &intrinsics.error_to_string,
        0,
        to_string,
    );
    let kinds: [(&str, &Object, NativeFn); 6] = [
        ("EvalError", &intrinsics.eval_error_prototype, |ctx, _, args| {
            construct(ctx, args, |i| &i.eval_error_prototype)
        }),
        ("RangeError", &intrinsics.range_error_prototype, |ctx, _, args| {
            construct(ctx, args, |i| &i.range_error_prototype)
        }),
        ("ReferenceError", &intrinsics.reference_error_prototype, |ctx, _, args| {
            construct(ctx, args, |i| &i.reference_error_prototype)
        }),
        ("SyntaxError", &intrinsics.syntax_error_prototype, |ctx, _, args| {
            construct(ctx, args, |i| &i.syntax_error_prototype)
        }),
        ("TypeError", &intrinsics.type_error_prototype, |ctx, _, args| {
            construct(ctx, args, |i| &i.type_error_prototype)
        }),
        ("URIError", &intrinsics.uri_error_prototype, |ctx, _, args| construct(ctx, args, |i| &i.uri_error_prototype)),
    ];
    for (name, prototype, call) in kinds {
        install_kind(ctx, name, prototype, 1, call);
    }
    install_kind(ctx, "AggregateError", &intrinsics.aggregate_error_prototype, 2, |ctx, _, args| {
        let error = create(ctx, args.arg(1), args.arg(2), |i| &i.aggregate_error_prototype)?;
        let errors = ctx.list_from_iterable(args.arg(0))?;
        let errors = ctx.new_array(errors);
        error.put_own(&ctx.names().errors, Property::data(errors, Attrs::HIDDEN));
        Ok(Value::Object(error))
    });
}

fn install_kind(ctx: &mut Context, name: &str, prototype: &Object, length: u32, call: NativeFn) {
    let realm = ctx.realm();
    let intrinsics = realm.intrinsics();
    prototype.set_raw_proto(Some(intrinsics.error_prototype.clone()));
    let constructor = ctx.new_object();
    ctx.install_constructor(&constructor, prototype, name, length, call);
    constructor.set_raw_proto(Some(intrinsics.error.clone()));
    ctx.define(prototype).value("name", name).value("message", "");
}

fn construct(ctx: &mut Context, args: &[Value], default: ProtoOf) -> JsResult {
    create(ctx, args.arg(0), args.arg(1), default).map(Value::Object)
}

fn create(ctx: &mut Context, message: &Value, options: &Value, default: ProtoOf) -> JsResult<Object> {
    let names = ctx.names();
    // Sin `new` hace lo mismo. En ese caso el prototipo sale de la propia función.
    let function = ctx.frames.last().and_then(|frame| frame.function.clone());
    let proto = match ctx.new_target() {
        Some(target) => prototype_for(ctx, &target, default)?,
        None => ctx.prototype_of_new(default)?,
    };
    let message = if message.is_undefined() { None } else { Some(message.to_js_string(ctx)?) };
    // La traza empieza por quien crea el error: ni este constructor ni los de las clases que lo extienden dicen nada.
    let is_real = |target: &Object| match &*target.kind() {
        Kind::Closure(_) => true,
        Kind::Native(native) => !matches!(native.code, NativeCode::Bound(_)),
        _ => false,
    };
    let class = ctx.new_target().filter(is_real);
    let error = ctx.new_error_object(&proto, class.or(function).as_ref());
    if let Some(message) = message {
        error.put_own(&names.message, Property::data(message, Attrs::HIDDEN));
    }
    if let Value::Object(options) = options
        && options.has_property(ctx, &names.cause)?
    {
        let cause = options.get(ctx, &names.cause)?;
        error.put_own(&names.cause, Property::data(cause, Attrs::HIDDEN));
    }
    Ok(error)
}

fn to_string(ctx: &mut Context, this: &Value, _: &[Value]) -> JsResult {
    match this {
        Value::Object(error) => header(ctx, error).map(Value::String),
        _ => {
            let what = ctx.describe(this);
            let message = format!("Method Error.prototype.toString called on incompatible receiver {what}");
            Err(ctx.type_error(message))
        }
    }
}

/// El nombre y el mensaje de un error: `TypeError: algo ha ido mal`.
///
/// # Errors
///
/// Lo que lance alguna de las dos propiedades.
pub(crate) fn header(ctx: &mut Context, error: &Object) -> JsResult<JsString> {
    let names = ctx.names();
    let read = |ctx: &mut Context, key, default: &str| match error.get(ctx, key)? {
        Value::Undefined => Ok(JsString::new(default)),
        value => value.to_js_string(ctx),
    };
    let name = read(ctx, &names.name, "Error")?;
    let message = read(ctx, &names.message, "")?;
    if name.is_empty() || message.is_empty() {
        return Ok(if name.is_empty() { message } else { name });
    }
    let text = name.concat(&JsString::new(": ")).and_then(|text| text.concat(&message));
    text.ok_or_else(|| ctx.string_too_long())
}

/// `Error.captureStackTrace(objeto, desde)`, de V8.
fn capture_stack_trace(ctx: &mut Context, _: &Value, args: &[Value]) -> JsResult {
    let Value::Object(object) = args.arg(0) else { return Err(ctx.type_error("invalid_argument")) };
    let own = ctx.frames.last().and_then(|frame| frame.function.clone());
    let skip = args.arg(1).as_callable().cloned().or(own);
    if !object.is_extensible(ctx)? {
        return Err(ctx.type_error("Cannot define property stack, object is not extensible"));
    }
    ctx.attach_stack(object, skip.as_ref());
    Ok(Value::Undefined)
}
