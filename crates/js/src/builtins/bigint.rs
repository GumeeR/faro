//! `BigInt`.

use faro_intl::Decimal;

use super::{locale, unwrap_primitive};
use crate::number;
use crate::{Args, BigInt, Context, Hint, JsResult, Value};

pub(super) fn install(ctx: &mut Context) {
    let realm = ctx.realm();
    let intrinsics = realm.intrinsics();
    ctx.install_constructor(&intrinsics.bigint, &intrinsics.bigint_prototype, "BigInt", 1, |ctx, _, args| {
        if ctx.new_target().is_some() {
            return Err(ctx.type_error("BigInt is not a constructor"));
        }
        let value = args.arg(0).to_primitive(ctx, Hint::Number)?;
        match value.as_number() {
            Some(n) => match BigInt::from_f64(n) {
                Some(big) => Ok(Value::BigInt(big)),
                None => {
                    let n = number::to_text(n);
                    Err(ctx.range_error(format!(
                        "The number {n} cannot be converted to a BigInt because it is not an integer"
                    )))
                }
            },
            None => value.to_bigint(ctx).map(Value::BigInt),
        }
    });
    ctx.define(&intrinsics.bigint)
        .method("asUintN", 2, |ctx, _, args| {
            let bits = width(ctx, args.arg(0))?;
            let n = args.arg(1).to_bigint(ctx)?;
            wrapped(ctx, n.as_uint_n(bits))
        })
        .method("asIntN", 2, |ctx, _, args| {
            let bits = width(ctx, args.arg(0))?;
            let n = args.arg(1).to_bigint(ctx)?;
            wrapped(ctx, n.as_int_n(bits))
        });
    ctx.define(&intrinsics.bigint_prototype)
        .method("toLocaleString", 0, |ctx, this, args| {
            let digits = this_bigint(ctx, this, "toLocaleString")?.to_string_radix(10);
            let reader = "BigInt.prototype.toLocaleString";
            locale::format_number(ctx, &Decimal::from_integer_text(&digits), args.arg(0), args.arg(1), reader)
        })
        .method("toString", 0, |ctx, this, args| {
            let n = this_bigint(ctx, this, "toString")?;
            let radix = if args.arg(0).is_undefined() { 10.0 } else { args.arg(0).to_integer(ctx)? };
            if !(2.0..=36.0).contains(&radix) {
                return Err(ctx.range_error("toString() radix argument must be between 2 and 36"));
            }
            Ok(Value::from(n.to_string_radix(radix as u32)))
        })
        .method("valueOf", 0, |ctx, this, _| this_bigint(ctx, this, "valueOf").map(Value::BigInt))
        .tag("BigInt");
}

fn width(ctx: &mut Context, value: &Value) -> JsResult<u64> {
    value.to_index(ctx, "value: not (convertible to) a safe integer")
}

fn wrapped(ctx: &mut Context, result: Result<BigInt, crate::BigIntError>) -> JsResult {
    result.map(Value::BigInt).map_err(|error| ctx.range_error(error.to_string()))
}

fn this_bigint(ctx: &mut Context, this: &Value, method: &str) -> JsResult<BigInt> {
    match unwrap_primitive(this) {
        Value::BigInt(n) => Ok(n),
        _ => Err(ctx.type_error(format!("BigInt.prototype.{method} requires that 'this' be a BigInt"))),
    }
}
