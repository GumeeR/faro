//! `Number`.

use faro_intl::Decimal;

use super::{Wrapper, locale, unwrap_primitive};
use crate::convert::MAX_SAFE_INTEGER;
use crate::number;
use crate::object::Property;
use crate::shape::Attrs;
use crate::{Args, Context, JsResult, Value};

pub(super) fn install(ctx: &mut Context) {
    let realm = ctx.realm();
    let intrinsics = realm.intrinsics();
    ctx.install_constructor(&intrinsics.number, &intrinsics.number_prototype, "Number", 1, |ctx, _, args| {
        let value = match args.first() {
            None => Value::Int(0),
            Some(value) => match value.to_numeric(ctx)? {
                Value::BigInt(n) => Value::number(n.to_f64()),
                other => other,
            },
        };
        if ctx.new_target().is_none() {
            return Ok(value);
        }
        ctx.construct_with(|i| &i.number_prototype, Wrapper(value)).map(Value::Object)
    });
    ctx.define(&intrinsics.number)
        .method("isFinite", 1, |_, _, args| check(args.arg(0), f64::is_finite))
        .method("isInteger", 1, |_, _, args| check(args.arg(0), is_integer))
        .method("isNaN", 1, |_, _, args| check(args.arg(0), f64::is_nan))
        .method("isSafeInteger", 1, |_, _, args| check(args.arg(0), |n| is_integer(n) && n.abs() <= MAX_SAFE_INTEGER));
    let constants = [
        ("MAX_VALUE", f64::MAX),
        // El menor número positivo, que es desnormalizado. `f64::MIN_POSITIVE` es otra cosa.
        ("MIN_VALUE", 5e-324),
        ("NaN", f64::NAN),
        ("NEGATIVE_INFINITY", f64::NEG_INFINITY),
        ("POSITIVE_INFINITY", f64::INFINITY),
        ("MAX_SAFE_INTEGER", MAX_SAFE_INTEGER),
        ("MIN_SAFE_INTEGER", -MAX_SAFE_INTEGER),
        ("EPSILON", f64::EPSILON),
    ];
    for (name, value) in constants {
        ctx.define(&intrinsics.number).property(name, Property::data(value, Attrs::NONE));
    }
    intrinsics.number_prototype.set_data(Wrapper(Value::Int(0)));
    ctx.define(&intrinsics.number_prototype)
        .method("toExponential", 1, to_exponential)
        .method("toFixed", 1, to_fixed)
        .method("toPrecision", 1, to_precision)
        .method("toString", 1, to_string)
        .method("valueOf", 0, |ctx, this, _| this_number(ctx, this, "valueOf").map(Value::number))
        .method("toLocaleString", 0, |ctx, this, args| {
            let n = this_number(ctx, this, "toLocaleString")?;
            locale::format_number(ctx, &Decimal::from(n), args.arg(0), args.arg(1), "Number.prototype.toLocaleString")
        });
}

fn check(value: &Value, accept: fn(f64) -> bool) -> JsResult {
    Ok(Value::Bool(value.as_number().is_some_and(accept)))
}

fn is_integer(n: f64) -> bool {
    n.is_finite() && n.trunc() == n
}

fn this_number(ctx: &mut Context, this: &Value, method: &str) -> JsResult<f64> {
    let value = unwrap_primitive(this);
    value
        .as_number()
        .ok_or_else(|| ctx.type_error(format!("Number.prototype.{method} requires that 'this' be a Number")))
}

fn to_string(ctx: &mut Context, this: &Value, args: &[Value]) -> JsResult {
    let n = this_number(ctx, this, "toString")?;
    let radix = if args.arg(0).is_undefined() { 10.0 } else { args.arg(0).to_integer(ctx)? };
    if !(2.0..=36.0).contains(&radix) {
        return Err(ctx.range_error("toString() radix argument must be between 2 and 36"));
    }
    Ok(Value::String(if radix == 10.0 {
        number::to_js_string(n)
    } else {
        number::to_radix(n, radix as u32).as_str().into()
    }))
}

/// El número de cifras pedido, si está entre `min` y 100.
fn digits(ctx: &mut Context, value: f64, min: f64, message: &str) -> JsResult<usize> {
    if (min..=100.0).contains(&value) { Ok(value as usize) } else { Err(ctx.range_error(message)) }
}

fn to_fixed(ctx: &mut Context, this: &Value, args: &[Value]) -> JsResult {
    let n = this_number(ctx, this, "toFixed")?;
    let count = args.arg(0).to_integer(ctx)?;
    let count = digits(ctx, count, 0.0, "toFixed() digits argument must be between 0 and 100")?;
    Ok(Value::from(number::to_fixed(n, count)))
}

fn to_exponential(ctx: &mut Context, this: &Value, args: &[Value]) -> JsResult {
    let n = this_number(ctx, this, "toExponential")?;
    let count = args.arg(0).to_integer(ctx)?;
    if !n.is_finite() {
        return Ok(Value::String(number::to_js_string(n)));
    }
    let count = digits(ctx, count, 0.0, "toExponential() argument must be between 0 and 100")?;
    let count = (!args.arg(0).is_undefined()).then_some(count);
    Ok(Value::from(number::to_exponential(n, count)))
}

fn to_precision(ctx: &mut Context, this: &Value, args: &[Value]) -> JsResult {
    let n = this_number(ctx, this, "toPrecision")?;
    if args.arg(0).is_undefined() {
        return Ok(Value::String(number::to_js_string(n)));
    }
    let count = args.arg(0).to_integer(ctx)?;
    if !n.is_finite() {
        return Ok(Value::String(number::to_js_string(n)));
    }
    let count = digits(ctx, count, 1.0, "toPrecision() argument must be between 1 and 100")?;
    Ok(Value::from(number::to_precision(n, count)))
}
