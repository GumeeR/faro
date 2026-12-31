//! `Intl.NumberFormat`.

use faro_intl::{Decimal, Notation, NumberFormat, NumberStyle, ResolvedDigits, UseGrouping};

use super::{
    bound, create, finish_legacy, install_service, optional, parts, prototype_of, put, receiver, to_decimal,
    unwrap_legacy,
};
use crate::builtins::locale::{check, number_format};
use crate::object::Object;
use crate::{Args, Context, JsResult, Value};

pub(super) fn install(ctx: &mut Context, intl: &Object) {
    install_service::<NumberFormat>(ctx, intl, 0, |ctx, this, args| {
        let prototype = prototype_of::<NumberFormat>(ctx)?;
        let format = number_format(ctx, args.arg(0), args.arg(1), "Intl.NumberFormat")?;
        let object = create(ctx, &prototype, format);
        finish_legacy::<NumberFormat>(ctx, this, object)
    });
    let realm = ctx.realm();
    ctx.define(&realm.intrinsics().intl_number_format_prototype)
        .method("resolvedOptions", 0, resolved_options)
        .method("formatToParts", 1, |ctx, this, args| {
            let format = receiver::<NumberFormat>(ctx, this, "formatToParts")?;
            let value = to_decimal(ctx, args.arg(0))?;
            if matches!(args.arg(0), Value::BigInt(_)) {
                check_size(ctx, &format.kind, &value)?;
            }
            parts(ctx, format.kind.format_to_parts(&value), false)
        })
        .getter("format", |ctx, this, _| {
            let (object, data) = unwrap_legacy::<NumberFormat>(ctx, this, "get format")?;
            Ok(bound(ctx, &object, &data.bound, 1, |ctx, object, _, args| {
                let format = receiver::<NumberFormat>(ctx, &Value::Object(object.clone()), "format")?;
                let value = to_decimal(ctx, args.arg(0))?;
                Ok(Value::from(format.kind.format(&value)))
            }))
        })
        .method("formatRange", 2, |ctx, this, args| {
            let format = receiver::<NumberFormat>(ctx, this, "formatRange")?;
            let (start, end) = ends(ctx, args)?;
            check(ctx, format.kind.format_range(&start, &end)).map(Value::from)
        })
        .method("formatRangeToParts", 2, |ctx, this, args| {
            let format = receiver::<NumberFormat>(ctx, this, "formatRangeToParts")?;
            let (start, end) = ends(ctx, args)?;
            check_size(ctx, &format.kind, &start)?;
            check_size(ctx, &format.kind, &end)?;
            let pieces = check(ctx, format.kind.format_range_to_parts(&start, &end))?;
            parts(ctx, pieces, true)
        })
        .tag("Intl.NumberFormat");
}

/// Comprueba que quepan los trozos de un número: de un `bigint` de millones de cifras saldría uno por cada tres, y cada uno es un objeto.
fn check_size(ctx: &mut Context, format: &NumberFormat, value: &Decimal) -> JsResult<()> {
    /// Lo que ocupan un trozo de tres cifras y el de su separador, repartido entre los cuatro octetos de los dos.
    const BYTES: usize = 128;
    let length = format.format(value).len();
    // Lo reservado se suelta enseguida: basta con saber que cabe.
    if length > 4096 && ctx.reserve_memory(length * BYTES).is_none() {
        return Err(ctx.string_too_long());
    }
    Ok(())
}

/// Los extremos de un intervalo.
fn ends(ctx: &mut Context, args: &[Value]) -> JsResult<(Decimal, Decimal)> {
    let given = [("start", args.arg(0)), ("end", args.arg(1))];
    if let Some((name, _)) = given.iter().find(|(_, value)| value.is_undefined()) {
        return Err(ctx.type_error(format!("Invalid {name} : undefined")));
    }
    let numbers = (to_decimal(ctx, given[0].1)?, to_decimal(ctx, given[1].1)?);
    for ((name, value), number) in given.into_iter().zip([&numbers.0, &numbers.1]) {
        if number.is_nan() {
            let what = ctx.describe(value);
            return Err(ctx.range_error(format!("Invalid {name} : {what}")));
        }
    }
    Ok(numbers)
}

/// Las opciones de cifras que salen antes que las demás en `resolvedOptions`.
pub(super) fn put_digits(ctx: &Context, object: &Object, digits: &ResolvedDigits) {
    put(ctx, object, "minimumIntegerDigits", Value::from(digits.minimum_integer));
    if let Some((min, max)) = digits.fraction {
        put(ctx, object, "minimumFractionDigits", Value::from(min));
        put(ctx, object, "maximumFractionDigits", Value::from(max));
    }
    if let Some((min, max)) = digits.significant {
        put(ctx, object, "minimumSignificantDigits", Value::from(min));
        put(ctx, object, "maximumSignificantDigits", Value::from(max));
    }
}

/// Y las que salen al final.
pub(super) fn put_rounding(ctx: &Context, object: &Object, digits: &ResolvedDigits) {
    put(ctx, object, "roundingIncrement", Value::from(digits.increment));
    put(ctx, object, "roundingMode", Value::from(digits.mode.as_str()));
    put(ctx, object, "roundingPriority", Value::from(digits.priority.as_str()));
    put(ctx, object, "trailingZeroDisplay", Value::from(digits.trailing_zeros.as_str()));
}

fn resolved_options(ctx: &mut Context, this: &Value, _: &[Value]) -> JsResult {
    let (_, format) = unwrap_legacy::<NumberFormat>(ctx, this, "resolvedOptions")?;
    let options = format.kind.resolved();
    let object = ctx.new_object();
    let is_currency = options.style == NumberStyle::Currency;
    let is_unit = options.style == NumberStyle::Unit;
    let is_compact = options.notation == Notation::Compact;
    let only_if = |applies: bool, text: &str| optional(applies.then_some(text));
    let before = [
        ("locale", Value::from(options.locale.as_str())),
        ("numberingSystem", Value::from(options.numbering_system)),
        ("style", Value::from(options.style.as_str())),
        ("currency", optional(options.currency.as_deref())),
        ("currencyDisplay", only_if(is_currency, options.currency_display.as_str())),
        ("currencySign", only_if(is_currency, options.currency_sign.as_str())),
        ("unit", optional(options.unit.as_deref())),
        ("unitDisplay", only_if(is_unit, options.unit_display.as_str())),
    ];
    before.into_iter().for_each(|(name, value)| put(ctx, &object, name, value));
    put_digits(ctx, &object, &options.digits);
    let after = [
        (
            "useGrouping",
            match options.use_grouping {
                UseGrouping::Never => Value::Bool(false),
                grouping => Value::from(grouping.as_str()),
            },
        ),
        ("notation", Value::from(options.notation.as_str())),
        ("compactDisplay", only_if(is_compact, options.compact_display.as_str())),
        ("signDisplay", Value::from(options.sign_display.as_str())),
    ];
    after.into_iter().for_each(|(name, value)| put(ctx, &object, name, value));
    put_rounding(ctx, &object, &options.digits);
    Ok(Value::Object(object))
}
