//! `Boolean`.

use super::{Wrapper, unwrap_primitive};
use crate::{Args, Context, JsResult, Value};

pub(super) fn install(ctx: &mut Context) {
    let realm = ctx.realm();
    let intrinsics = realm.intrinsics();
    ctx.install_constructor(&intrinsics.boolean, &intrinsics.boolean_prototype, "Boolean", 1, |ctx, _, args| {
        let value = Value::Bool(args.arg(0).to_boolean());
        if ctx.new_target().is_none() {
            return Ok(value);
        }
        ctx.construct_with(|i| &i.boolean_prototype, Wrapper(value)).map(Value::Object)
    });
    intrinsics.boolean_prototype.set_data(Wrapper(Value::Bool(false)));
    ctx.define(&intrinsics.boolean_prototype)
        .method("toString", 0, |ctx, this, _| {
            let value = this_boolean(ctx, this, "toString")?;
            Ok(Value::String(value.primitive_to_string()))
        })
        .method("valueOf", 0, |ctx, this, _| this_boolean(ctx, this, "valueOf"));
}

fn this_boolean(ctx: &mut Context, this: &Value, method: &str) -> JsResult {
    match unwrap_primitive(this) {
        value @ Value::Bool(_) => Ok(value),
        _ => Err(ctx.type_error(format!("Boolean.prototype.{method} requires that 'this' be a Boolean"))),
    }
}
