//! `Intl.DurationFormat`.

use faro_intl::{Duration, DurationFormat, DurationFormatOptions, DurationStyle, DurationUnit};

use super::{create, install_service, part, prototype_of, put, receiver};
use crate::builtins::locale::options::Options;
use crate::builtins::locale::{check, locales_from};
use crate::object::Object;
use crate::{Args, Context, JsResult, Value};

const NAME: &str = "Intl.DurationFormat";

pub(super) fn install(ctx: &mut Context, intl: &Object) {
    install_service::<DurationFormat>(ctx, intl, 0, construct);
    let realm = ctx.realm();
    ctx.define(&realm.intrinsics().intl_duration_format_prototype)
        .method("resolvedOptions", 0, resolved_options)
        .method("format", 1, |ctx, this, args| {
            let format = receiver::<DurationFormat>(ctx, this, "format")?;
            let duration = to_duration(ctx, args.arg(0))?;
            Ok(Value::from(format.kind.format(&duration)))
        })
        .method("formatToParts", 1, |ctx, this, args| {
            let format = receiver::<DurationFormat>(ctx, this, "formatToParts")?;
            let duration = to_duration(ctx, args.arg(0))?;
            let mut items = Vec::new();
            for piece in format.kind.format_to_parts(&duration) {
                let unit = piece.unit.map_or(Value::Undefined, |unit| Value::from(unit.singular()));
                items.push(part(ctx, piece.kind, piece.value, ("unit", unit)));
            }
            Ok(Value::Object(ctx.new_array(items)))
        })
        .tag(NAME);
}

/// La opción que dice si una unidad se escribe aunque valga cero: `hoursDisplay`.
fn display_name(unit: DurationUnit) -> String {
    format!("{unit}Display")
}

fn construct(ctx: &mut Context, _: &Value, args: &[Value]) -> JsResult {
    ctx.require_new(NAME)?;
    let prototype = prototype_of::<DurationFormat>(ctx)?;
    let locales = locales_from(ctx, args.arg(0))?;
    let options = Options::strict(ctx, args.arg(1), NAME)?;
    options.check_locale_matcher(ctx)?;
    let numbering_system = options.keyword(ctx, "numberingSystem")?;
    let style = options.choice(ctx, "style", DurationStyle::parse)?.unwrap_or(DurationStyle::Short);
    let mut chosen = DurationFormatOptions::new(style);
    chosen.numbering_system = numbering_system;
    while let Some(unit) = chosen.next_unit() {
        let style = options.choice(ctx, unit.as_str(), |text| unit.parse_style(text))?;
        let is_always_shown = options.choice(ctx, &display_name(unit), |text| match text {
            "always" => Some(true),
            "auto" => Some(false),
            _ => None,
        })?;
        check(ctx, chosen.push_unit(style, is_always_shown))?;
    }
    chosen.fractional_digits = options.number(ctx, "fractionalDigits")?;
    let format = check(ctx, DurationFormat::new(&locales, chosen))?;
    Ok(Value::Object(create(ctx, &prototype, format)))
}

/// `ToTemporalDuration`: un texto de ISO 8601 o un objeto con alguna de las unidades.
fn to_duration(ctx: &mut Context, value: &Value) -> JsResult<Duration> {
    let object = match value {
        Value::Object(object) => object,
        Value::String(text) => return check(ctx, Duration::parse(&text.to_std_string())),
        _ => return Err(ctx.type_error("Temporal error: Duration argument must be Duration or string.")),
    };
    let mut values = [0.0; DurationUnit::ALL.len()];
    let mut is_empty = true;
    // La norma los lee por orden alfabético.
    let mut units: Vec<DurationUnit> = DurationUnit::ALL.to_vec();
    units.sort_unstable_by_key(|unit| unit.as_str());
    for unit in units {
        let field = object.get(ctx, ctx.heap().key_from_str(unit.as_str()))?;
        if field.is_undefined() {
            continue;
        }
        let number = field.to_number(ctx)?;
        check(ctx, Duration::check_field(unit, number))?;
        values[unit as usize] = number;
        is_empty = false;
    }
    if is_empty {
        return Err(ctx.type_error("Temporal error: Did not provide any valid Duration fields."));
    }
    check(ctx, Duration::new(values))
}

fn resolved_options(ctx: &mut Context, this: &Value, _: &[Value]) -> JsResult {
    let format = &receiver::<DurationFormat>(ctx, this, "resolvedOptions")?.kind;
    let object = ctx.new_object();
    put(ctx, &object, "locale", Value::from(format.locale()));
    put(ctx, &object, "numberingSystem", Value::from(format.numbering_system()));
    put(ctx, &object, "style", Value::from(format.style().as_str()));
    for (unit, options) in format.units() {
        put(ctx, &object, unit.as_str(), Value::from(options.style.as_str()));
        let display = if options.is_always_shown { "always" } else { "auto" };
        put(ctx, &object, &display_name(unit), Value::from(display));
    }
    if let Some(digits) = format.fractional_digits() {
        put(ctx, &object, "fractionalDigits", Value::from(u32::from(digits)));
    }
    Ok(Value::Object(object))
}
