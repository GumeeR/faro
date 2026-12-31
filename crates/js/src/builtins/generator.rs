//! Los prototipos de los generadores, y los constructores de funciones que no son globales: `GeneratorFunction`,
//! `AsyncFunction` y `AsyncGeneratorFunction`.

use faro_js_syntax::DynamicKind;

use super::function::construct;
use super::iterator::close_if_possible;
use crate::JsString;
use crate::builtins::promise;
use crate::object::{Object, Property};
use crate::shape::Attrs;
use crate::vm::coroutine::{Coroutine, Resume, Yielded, enqueue, resume_generator};
use crate::{Args, Context, JsResult, NativeFn, Value};

pub(super) fn install(ctx: &mut Context) {
    let realm = ctx.realm();
    let intrinsics = realm.intrinsics();
    let kinds: [(&Object, &Object, &str, NativeFn); 3] = [
        (
            &intrinsics.generator_function,
            &intrinsics.generator_function_prototype,
            "GeneratorFunction",
            |ctx, _, args| construct(ctx, DynamicKind::Generator, args),
        ),
        (&intrinsics.async_function, &intrinsics.async_function_prototype, "AsyncFunction", |ctx, _, args| {
            construct(ctx, DynamicKind::Async, args)
        }),
        (
            &intrinsics.async_generator_function,
            &intrinsics.async_generator_function_prototype,
            "AsyncGeneratorFunction",
            |ctx, _, args| construct(ctx, DynamicKind::AsyncGenerator, args),
        ),
    ];
    for (constructor, prototype, name, call) in kinds {
        prototype.set_raw_proto(Some(intrinsics.function_prototype.clone()));
        let key = ctx.names().prototype.clone();
        let instances = match name {
            "GeneratorFunction" => Some(&intrinsics.generator_prototype),
            "AsyncGeneratorFunction" => Some(&intrinsics.async_generator_prototype),
            _ => None,
        };
        if let Some(instances) = instances {
            prototype.put_own(&key, Property::data(instances, Attrs::READONLY));
            ctx.define(instances).property("constructor", Property::data(prototype, Attrs::READONLY));
        }
        ctx.install_constructor(constructor, prototype, name, 1, call);
        constructor.set_raw_proto(Some(intrinsics.function.clone()));
        prototype.put_own(&ctx.names().constructor, Property::data(constructor, Attrs::READONLY));
        ctx.define(prototype).tag(name);
        // Solo se llega a ellos a través de una función de su clase.
        ctx.global().remove_own(&ctx.heap().key_from_str(name));
    }

    let generator = &intrinsics.generator_prototype;
    generator.set_raw_proto(Some(intrinsics.iterator_prototype.clone()));
    ctx.define(generator)
        .intrinsic("next", &intrinsics.generator_next, 1, |ctx, this, args| {
            step(ctx, this, "next", Resume::Next(args.arg(0).clone()))
        })
        .method("return", 1, |ctx, this, args| step(ctx, this, "return", Resume::Return(args.arg(0).clone())))
        .method("throw", 1, |ctx, this, args| step(ctx, this, "throw", Resume::Throw(args.arg(0).clone())))
        .tag("Generator");

    let generator = &intrinsics.async_generator_prototype;
    generator.set_raw_proto(Some(intrinsics.async_iterator_prototype.clone()));
    ctx.define(generator)
        .method("next", 1, |ctx, this, args| step_async(ctx, this, "next", Resume::Next(args.arg(0).clone())))
        .method("return", 1, |ctx, this, args| step_async(ctx, this, "return", Resume::Return(args.arg(0).clone())))
        .method("throw", 1, |ctx, this, args| step_async(ctx, this, "throw", Resume::Throw(args.arg(0).clone())))
        .tag("AsyncGenerator");
    ctx.fill_function(&intrinsics.async_iterator, JsString::new("[Symbol.asyncIterator]"), 0, |_, this, _| {
        Ok(this.clone())
    });
    let key = ctx.names().symbol_async_iterator.clone();
    let method = Property::data(&intrinsics.async_iterator, Attrs::HIDDEN);
    let base = &intrinsics.async_iterator_prototype;
    base.set_raw_proto(Some(intrinsics.object_prototype.clone()));
    base.put_own(&key, method);
    let key = ctx.names().symbol_async_dispose.clone();
    ctx.define(base).method(&key, 0, dispose);
}

/// `Symbol.asyncDispose` de los iteradores asíncronos: los cierra y da una promesa que se cumple cuando han terminado de cerrarse.
fn dispose(ctx: &mut Context, this: &Value, _: &[Value]) -> JsResult {
    let (promise, resolver) = ctx.new_promise();
    match close_if_possible(ctx, this, &[Value::Undefined]) {
        Ok(None) => resolver.resolve(ctx, Value::Undefined),
        Ok(Some(closing)) => ctx.when_settled(&closing, |ctx, outcome| {
            match outcome {
                Ok(_) => resolver.resolve(ctx, Value::Undefined),
                Err(error) => resolver.reject(ctx, error),
            }
            Ok(())
        }),
        Err(error) => resolver.reject(ctx, error),
    }
    Ok(Value::Object(promise))
}

fn step(ctx: &mut Context, this: &Value, method: &str, how: Resume) -> JsResult {
    let generator = this.as_object().and_then(|object| Some((object, object.data::<Coroutine>()?)));
    let Some((object, data)) = generator.filter(|(_, data)| data.is_generator && !data.is_async) else {
        let what = ctx.describe(this);
        let message = format!("Method [Generator].prototype.{method} called on incompatible receiver {what}");
        return Err(ctx.type_error(message));
    };
    Ok(match resume_generator(ctx, object, &data, how)? {
        Yielded::Raw(result) => result,
        Yielded::Value(value) => ctx.iter_result_object(value, false),
        Yielded::Done(value) => ctx.iter_result_object(value, true),
    })
}

fn step_async(ctx: &mut Context, this: &Value, method: &str, how: Resume) -> JsResult {
    let generator = this.as_object().and_then(|object| Some((object, object.data::<Coroutine>()?)));
    Ok(Value::Object(match generator.filter(|(_, data)| data.is_generator && data.is_async) {
        Some((object, data)) => enqueue(ctx, object, &data, how),
        // Un generador asíncrono no lanza: hasta este error llega por la promesa.
        None => {
            let what = ctx.describe(this);
            let message = format!("Method [AsyncGenerator].prototype.{method} called on incompatible receiver {what}");
            let error = ctx.type_error(message);
            let promise = promise::new_pending(ctx);
            promise::reject(ctx, &promise, error);
            promise
        }
    }))
}
