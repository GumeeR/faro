//! `Reflect`: los métodos internos de los objetos, como funciones.

use super::object::prototype_argument;
use crate::function::{Forward, make_forward};
use crate::key::PropertyKey;
use crate::object::{Flags, Object, Property, PropertyDescriptor};
use crate::{Args, Context, JsResult, Value};

pub(super) fn install(ctx: &mut Context) {
    let reflect = ctx.new_object();
    ctx.define(&reflect)
        .method("defineProperty", 3, |ctx, _, args| {
            let object = target(ctx, args, "defineProperty")?;
            let key = args.arg(1).to_property_key(ctx)?;
            let desc = PropertyDescriptor::from_object(ctx, args.arg(2))?;
            object.define_property(ctx, &key, desc).map(Value::Bool)
        })
        .method("deleteProperty", 2, |ctx, _, args| {
            let object = target(ctx, args, "deleteProperty")?;
            let key = args.arg(1).to_property_key(ctx)?;
            object.delete_property(ctx, &key).map(Value::Bool)
        })
        .method("apply", 3, apply)
        .method("construct", 2, construct)
        .method("get", 2, |ctx, _, args| {
            let object = target(ctx, args, "get")?;
            let key = args.arg(1).to_property_key(ctx)?;
            object.get_for(ctx, &key, args.get(2).unwrap_or(args.arg(0)))
        })
        .method("getOwnPropertyDescriptor", 2, |ctx, _, args| {
            let object = target(ctx, args, "getOwnPropertyDescriptor")?;
            let key = args.arg(1).to_property_key(ctx)?;
            let property = object.own_property(ctx, &key)?;
            Ok(property.map_or(Value::Undefined, |p| Value::Object(PropertyDescriptor::from(p).to_object(ctx))))
        })
        .method("getPrototypeOf", 1, |ctx, _, args| {
            let object = target(ctx, args, "getPrototypeOf")?;
            Ok(object.prototype(ctx)?.map_or(Value::Null, Value::Object))
        })
        .method("has", 2, |ctx, _, args| {
            let object = target(ctx, args, "has")?;
            let key = args.arg(1).to_property_key(ctx)?;
            object.has_property(ctx, &key).map(Value::Bool)
        })
        .method("isExtensible", 1, |ctx, _, args| {
            target(ctx, args, "isExtensible")?.is_extensible(ctx).map(Value::Bool)
        })
        .method("ownKeys", 1, |ctx, _, args| {
            let keys = target(ctx, args, "ownKeys")?.own_keys(ctx)?;
            Ok(Value::Object(ctx.new_array(keys.iter().map(PropertyKey::to_value).collect())))
        })
        .method("preventExtensions", 1, |ctx, _, args| {
            target(ctx, args, "preventExtensions")?.prevent_extensions(ctx).map(Value::Bool)
        })
        .method("set", 3, |ctx, _, args| {
            let object = target(ctx, args, "set")?;
            let key = args.arg(1).to_property_key(ctx)?;
            let receiver = args.get(3).unwrap_or(args.arg(0));
            (object.methods().set)(ctx, &object, &key, args.arg(2).clone(), receiver).map(Value::Bool)
        })
        .method("setPrototypeOf", 2, |ctx, _, args| {
            let object = target(ctx, args, "setPrototypeOf")?;
            let proto = prototype_argument(ctx, args.arg(1))?;
            object.set_prototype(ctx, proto).map(Value::Bool)
        })
        .tag("Reflect");
    make_forward(ctx, &reflect, "apply", Forward::Reflect);
    if let Some(Property::Data { value: Value::Object(construct), .. }) =
        reflect.own(&ctx.heap().key_from_str("construct"))
    {
        construct.set_flag(Flags::UNTRACED);
    }
    ctx.publish("Reflect", reflect);
}

pub(crate) fn apply(ctx: &mut Context, _: &Value, args: &[Value]) -> JsResult {
    let Some(function) = args.arg(0).as_callable().cloned() else {
        return Err(ctx.not_applicable(args.arg(0), "Function.prototype.apply"));
    };
    let list = ctx.list_from_array_like(args.arg(2))?;
    function.call(ctx, args.arg(1), &list)
}

fn target(ctx: &mut Context, args: &[Value], method: &str) -> JsResult<Object> {
    match args.arg(0) {
        Value::Object(object) => Ok(object.clone()),
        _ => Err(ctx.type_error(format!("Reflect.{method} called on non-object"))),
    }
}

fn constructor(ctx: &mut Context, value: &Value) -> JsResult<Object> {
    match value {
        Value::Object(object) if object.is_constructor() => Ok(object.clone()),
        other => {
            let what = ctx.describe(other);
            Err(ctx.type_error(format!("{what} is not a constructor")))
        }
    }
}

fn construct(ctx: &mut Context, _: &Value, args: &[Value]) -> JsResult {
    let function = constructor(ctx, args.arg(0))?;
    let new_target = match args.get(2) {
        Some(value) => constructor(ctx, value)?,
        None => function.clone(),
    };
    let list = ctx.list_from_array_like(args.arg(1))?;
    function.construct_with(ctx, &list, &new_target).map(Value::Object)
}
