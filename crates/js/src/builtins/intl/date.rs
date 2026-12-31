//! `Intl.DateTimeFormat`.

use faro_intl::{DateTimeFormat, DefaultFields};

use super::{
    bound, create, finish_legacy, install_service, optional, parts, prototype_of, receiver, record, unwrap_legacy,
};
use crate::builtins::locale::{check, date_format};
use crate::object::Object;
use crate::{Args, Context, JsResult, Value};

pub(super) fn install(ctx: &mut Context, intl: &Object) {
    install_service::<DateTimeFormat>(ctx, intl, 0, |ctx, this, args| {
        let prototype = prototype_of::<DateTimeFormat>(ctx)?;
        let format = date_format(ctx, args.arg(0), args.arg(1), "Intl.DateTimeFormat", DefaultFields::Format)?;
        let object = create(ctx, &prototype, format);
        finish_legacy::<DateTimeFormat>(ctx, this, object)
    });
    let realm = ctx.realm();
    ctx.define(&realm.intrinsics().intl_date_time_format_prototype)
        .method("resolvedOptions", 0, resolved_options)
        .method("formatToParts", 1, |ctx, this, args| {
            let format = receiver::<DateTimeFormat>(ctx, this, "formatToParts")?;
            let time = time_or_now(ctx, args.arg(0))?;
            let pieces = check(ctx, format.kind.format_to_parts(time))?;
            parts(ctx, pieces, false)
        })
        .getter("format", |ctx, this, _| {
            let (object, data) = unwrap_legacy::<DateTimeFormat>(ctx, this, "get format")?;
            Ok(bound(ctx, &object, &data.bound, 1, |ctx, object, _, args| {
                let format = receiver::<DateTimeFormat>(ctx, &Value::Object(object.clone()), "format")?;
                let time = time_or_now(ctx, args.arg(0))?;
                check(ctx, format.kind.format(time)).map(Value::from)
            }))
        })
        .method("formatRange", 2, |ctx, this, args| {
            let format = receiver::<DateTimeFormat>(ctx, this, "formatRange")?;
            let (start, end) = ends(ctx, args)?;
            check(ctx, format.kind.format_range(start, end)).map(Value::from)
        })
        .method("formatRangeToParts", 2, |ctx, this, args| {
            let format = receiver::<DateTimeFormat>(ctx, this, "formatRangeToParts")?;
            let (start, end) = ends(ctx, args)?;
            let pieces = check(ctx, format.kind.format_range_to_parts(start, end))?;
            parts(ctx, pieces, true)
        })
        .tag("Intl.DateTimeFormat");
}

/// El instante que se da, o el de ahora.
fn time_or_now(ctx: &mut Context, value: &Value) -> JsResult<f64> {
    if value.is_undefined() { Ok(ctx.host().now().floor()) } else { value.to_number(ctx) }
}

fn ends(ctx: &mut Context, args: &[Value]) -> JsResult<(f64, f64)> {
    if args.arg(0).is_undefined() || args.arg(1).is_undefined() {
        return Err(ctx.type_error("Invalid time value"));
    }
    Ok((args.arg(0).to_number(ctx)?, args.arg(1).to_number(ctx)?))
}

fn resolved_options(ctx: &mut Context, this: &Value, _: &[Value]) -> JsResult {
    let (_, format) = unwrap_legacy::<DateTimeFormat>(ctx, this, "resolvedOptions")?;
    let options = format.kind.resolved();
    Ok(record(
        ctx,
        [
            ("locale", Value::from(options.locale.as_str())),
            ("calendar", Value::from(options.calendar)),
            ("numberingSystem", Value::from(options.numbering_system)),
            ("timeZone", Value::from(options.time_zone.as_str())),
            ("hourCycle", optional(options.hour_cycle.map(|cycle| cycle.as_str()))),
            ("hour12", options.hour_cycle.map_or(Value::Undefined, |cycle| Value::Bool(cycle.is_12_hour()))),
            ("weekday", optional(options.weekday.map(|width| width.as_str()))),
            ("era", optional(options.era.map(|width| width.as_str()))),
            ("year", optional(options.year.map(|width| width.as_str()))),
            ("month", optional(options.month.map(|width| width.as_str()))),
            ("day", optional(options.day.map(|width| width.as_str()))),
            ("dayPeriod", optional(options.day_period.map(|width| width.as_str()))),
            ("hour", optional(options.hour.map(|width| width.as_str()))),
            ("minute", optional(options.minute.map(|width| width.as_str()))),
            ("second", optional(options.second.map(|width| width.as_str()))),
            (
                "fractionalSecondDigits",
                options.fractional_second_digits.map_or(Value::Undefined, |n| Value::from(u32::from(n))),
            ),
            ("timeZoneName", optional(options.time_zone_name.map(|style| style.as_str()))),
            ("dateStyle", optional(options.date_style.map(|style| style.as_str()))),
            ("timeStyle", optional(options.time_style.map(|style| style.as_str()))),
        ],
    ))
}
