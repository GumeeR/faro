//! `Intl.RelativeTimeFormat`.

use faro_intl::{PartKind, RelativeNumeric, RelativeTimeFormat, RelativeTimeFormatOptions, RelativeUnit, Width};

use super::{create, install_service, part, prototype_of, receiver, record};
use crate::builtins::locale::options::Options;
use crate::builtins::locale::{check, locales_from, throw_as};
use crate::object::Object;
use crate::{Args, Context, JsResult, Value};

const NAME: &str = "Intl.RelativeTimeFormat";

pub(super) fn install(ctx: &mut Context, intl: &Object) {
    install_service::<RelativeTimeFormat>(ctx, intl, 0, construct);
    let realm = ctx.realm();
    ctx.define(&realm.intrinsics().intl_relative_time_format_prototype)
        .method("resolvedOptions", 0, |ctx, this, _| {
            let format = &receiver::<RelativeTimeFormat>(ctx, this, "resolvedOptions")?.kind;
            Ok(record(
                ctx,
                [
                    ("locale", Value::from(format.locale())),
                    ("style", Value::from(format.style().as_str())),
                    ("numeric", Value::from(format.numeric().as_str())),
                    ("numberingSystem", Value::from(format.numbering_system())),
                ],
            ))
        })
        .method("format", 2, |ctx, this, args| {
            let format = receiver::<RelativeTimeFormat>(ctx, this, "format")?;
            let (value, unit) = arguments(ctx, args, "format()")?;
            check(ctx, format.kind.format(value, unit)).map(Value::from)
        })
        .method("formatToParts", 2, |ctx, this, args| {
            let format = receiver::<RelativeTimeFormat>(ctx, this, "formatToParts")?;
            let (value, unit) = arguments(ctx, args, "formatToParts()")?;
            let pieces = check(ctx, format.kind.format_to_parts(value, unit))?;
            let mut items = Vec::with_capacity(pieces.len());
            for piece in pieces {
                // Lo que es del número dice además de qué unidad.
                let is_number = piece.kind != PartKind::Literal;
                let unit = if is_number { Value::from(unit.as_str()) } else { Value::Undefined };
                items.push(part(ctx, piece.kind, piece.value, ("unit", unit)));
            }
            Ok(Value::Object(ctx.new_array(items)))
        })
        .tag(NAME);
}

fn construct(ctx: &mut Context, _: &Value, args: &[Value]) -> JsResult {
    ctx.require_new(NAME)?;
    let prototype = prototype_of::<RelativeTimeFormat>(ctx)?;
    let locales = locales_from(ctx, args.arg(0))?;
    let options = Options::new(ctx, args.arg(1), NAME)?;
    options.check_locale_matcher(ctx)?;
    let chosen = RelativeTimeFormatOptions {
        numbering_system: options.keyword(ctx, "numberingSystem")?,
        style: options.choice(ctx, "style", Width::parse)?,
        numeric: options.choice(ctx, "numeric", RelativeNumeric::parse)?,
    };
    let format = check(ctx, RelativeTimeFormat::new(&locales, chosen))?;
    Ok(Value::Object(create(ctx, &prototype, format)))
}

/// Los argumentos de `format` y de `formatToParts`. `method` es quien los pide, que se nombra en los errores.
fn arguments(ctx: &mut Context, args: &[Value], method: &str) -> JsResult<(f64, RelativeUnit)> {
    let value = args.arg(0).to_number(ctx)?;
    let unit = args.arg(1).to_std_string(ctx)?;
    if !value.is_finite() {
        let message = format!("Value need to be finite number for {NAME}.prototype.{method}");
        return Err(ctx.range_error(message));
    }
    let unit = RelativeUnit::from_argument(&unit).map_err(|error| throw_as(ctx, &error, "format()", method))?;
    Ok((value, unit))
}
