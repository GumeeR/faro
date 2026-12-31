//! `Date`.
//!
//! El calendario, las zonas horarias y la lectura de textos son de `faro-intl`. Aquí está lo que pone JavaScript: el objeto, que solo guarda
//! los milisegundos desde 1970, y en qué orden se convierten los argumentos. El reloj y la zona los da el anfitrión ([`Host`]).
//!
//! [`Host`]: crate::Host

use std::cell::Cell;
use std::ops::Range;
use std::sync::Arc;

use faro_intl::{
    DateFields, DateText, DefaultFields, MS_PER_DAY, MS_PER_MINUTE, TimeZone, make_date, make_day, make_time,
    parse_date, time_clip, to_iso_string, to_utc_string,
};

use super::locale;
use crate::convert::ordinary_to_primitive;
use crate::object::{NativeData, Object};
use crate::shape::Attrs;
use crate::{Args, Context, Hint, JsResult, Preview, Trace, Tracer, Value};

const INVALID: &str = "Invalid Date";

/// Lo que guarda una fecha: milisegundos desde 1970 en UTC, o `NaN` si no es válida.
struct DateData {
    time: Cell<f64>,
}

impl Trace for DateData {
    fn trace(&self, _: &mut Tracer<'_>) {}
}

impl NativeData for DateData {
    fn class_name(&self) -> &'static str {
        "Date"
    }

    fn preview(&self, _: &mut Context, _: &Object) -> Option<Preview> {
        Some(Preview::Text(to_iso_string(self.time.get()).unwrap_or_else(|| INVALID.to_owned())))
    }
}

pub(super) fn install(ctx: &mut Context) {
    let realm = ctx.realm();
    let intrinsics = realm.intrinsics();
    let (constructor, prototype) = (&intrinsics.date, &intrinsics.date_prototype);
    ctx.install_constructor(constructor, prototype, "Date", 7, construct);
    ctx.define(constructor)
        .method("now", 0, |ctx, _, _| Ok(Value::number(now(ctx))))
        .method("parse", 1, |ctx, _, args| {
            let text = args.arg(0).to_js_string(ctx)?;
            Ok(Value::number(parse_date(&text.to_std_string(), &ctx.host().time_zone())))
        })
        .method("UTC", 7, |ctx, _, args| {
            let parts = parts_from(ctx, args)?;
            Ok(Value::number(time_clip(join(&parts))))
        });
    install_text(ctx, prototype);
    install_local(ctx, prototype);
    install_utc(ctx, prototype);
    let to_primitive = ctx.names().symbol_to_primitive.clone();
    ctx.define(prototype)
        .method("valueOf", 0, |ctx, this, _| this_time(ctx, this).map(Value::number))
        .method("getYear", 0, |ctx, this, _| {
            let data = ctx.this_data::<DateData>(this, "Date.prototype.getYear")?;
            let time = data.time.get();
            Ok(Value::number(if time.is_nan() { time } else { local_fields(ctx, time).year as f64 - 1900.0 }))
        })
        .method("setYear", 1, set_year)
        .method("toJSON", 1, to_json)
        .method("toLocaleString", 0, |ctx, this, args| {
            to_locale(ctx, this, args, "Date.prototype.toLocaleString", DefaultFields::DateAndTime)
        })
        .method("toLocaleDateString", 0, |ctx, this, args| {
            to_locale(ctx, this, args, "Date.prototype.toLocaleDateString", DefaultFields::Date)
        })
        .method("toLocaleTimeString", 0, |ctx, this, args| {
            to_locale(ctx, this, args, "Date.prototype.toLocaleTimeString", DefaultFields::Time)
        })
        .attrs(Attrs::CONFIGURABLE)
        .method(&to_primitive, 1, to_primitive_method);
}

// ---------------------------------------------------------------------- crear

fn now(ctx: &Context) -> f64 {
    time_clip(ctx.host().now().floor())
}

fn construct(ctx: &mut Context, _: &Value, args: &[Value]) -> JsResult {
    if ctx.new_target().is_none() {
        // Como función no hace caso de lo que se le dé.
        let now = now(ctx);
        return Ok(Value::from(with_zone_name(ctx, |text| text.date_and_time(now))));
    }
    let time = match args {
        [] => now(ctx),
        [value] => time_from(ctx, value)?,
        _ => {
            let parts = parts_from(ctx, args)?;
            local_to_utc(ctx, join(&parts))
        }
    };
    ctx.construct_with(|i| &i.date_prototype, DateData { time: Cell::new(time) }).map(Value::Object)
}

/// El instante que dice el único argumento del constructor: otra fecha, un texto o un número.
fn time_from(ctx: &mut Context, value: &Value) -> JsResult<f64> {
    if let Some(data) = value.as_object().and_then(Object::data::<DateData>) {
        return Ok(data.time.get());
    }
    match value.to_primitive(ctx, Hint::Default)? {
        Value::String(text) => Ok(parse_date(&text.to_std_string(), &ctx.host().time_zone())),
        other => Ok(time_clip(other.to_number(ctx)?)),
    }
}

/// Año, mes, día, hora, minuto, segundo y milisegundo.
type Parts = [f64; 7];
const YEAR: usize = 0;
const MONTH: usize = 1;
const DAY: usize = 2;
const HOUR: usize = 3;
const MINUTE: usize = 4;
const SECOND: usize = 5;
const MILLISECOND: usize = 6;

/// Las partes que se dan al constructor y a `Date.UTC`. Solo es obligatorio el año, y uno de dos cifras es del siglo XX.
fn parts_from(ctx: &mut Context, args: &[Value]) -> JsResult<Parts> {
    let mut parts = [f64::NAN, 0.0, 1.0, 0.0, 0.0, 0.0, 0.0];
    for (part, arg) in parts.iter_mut().zip(args) {
        *part = arg.to_number(ctx)?;
    }
    parts[YEAR] = full_year(parts[YEAR]);
    Ok(parts)
}

/// `MakeFullYear`
fn full_year(year: f64) -> f64 {
    let whole = year.trunc();
    if (0.0..=99.0).contains(&whole) { 1900.0 + whole } else { year }
}

fn join(&[year, month, day, hour, minute, second, ms]: &Parts) -> f64 {
    make_date(make_day(year, month, day), make_time(hour, minute, second, ms))
}

fn split(time: f64) -> Parts {
    let f = DateFields::from_time(time);
    [
        f.year as f64,
        f64::from(f.month),
        f64::from(f.day),
        f64::from(f.hour),
        f64::from(f.minute),
        f64::from(f.second),
        f64::from(f.millisecond),
    ]
}

/// El instante de una hora local, o `NaN` si no cabe en una fecha.
fn local_to_utc(ctx: &Context, local: f64) -> f64 {
    // Más allá no hay zona que la traiga de vuelta, y buscar sus cambios de hora sería contar con números sin sentido.
    if local.abs() <= 8.64e15 + 2.0 * MS_PER_DAY { time_clip(ctx.host().time_zone().to_utc(local)) } else { f64::NAN }
}

// ---------------------------------------------------------------------- leer

/// El instante de `this`, para los métodos que en V8 no dicen su nombre al quejarse.
fn this_time(ctx: &mut Context, this: &Value) -> JsResult<f64> {
    match this.as_object().and_then(Object::data::<DateData>) {
        Some(data) => Ok(data.time.get()),
        None => Err(ctx.type_error("this is not a Date object.")),
    }
}

fn local_fields(ctx: &Context, time: f64) -> DateFields {
    DateFields::from_time(ctx.host().time_zone().to_local(time))
}

/// Un campo de la hora local.
fn local(ctx: &mut Context, this: &Value, read: fn(&DateFields) -> i64) -> JsResult {
    let time = this_time(ctx, this)?;
    Ok(Value::number(if time.is_nan() { time } else { read(&local_fields(ctx, time)) as f64 }))
}

/// Un campo de la hora universal.
fn utc(ctx: &mut Context, this: &Value, read: fn(&DateFields) -> i64) -> JsResult {
    let time = this_time(ctx, this)?;
    Ok(Value::number(if time.is_nan() { time } else { read(&DateFields::from_time(time)) as f64 }))
}

// ---------------------------------------------------------------------- cambiar

/// En qué hora se cuentan los campos que cambia un método.
#[derive(Clone, Copy, PartialEq)]
enum Clock {
    Local,
    Utc,
}

/// Cambia los campos `fields`, o los primeros de ellos si se dan menos argumentos.
///
/// La fecha se lee antes de convertir los argumentos, que pueden cambiarla, y se convierten todos aunque no sea válida. V8 se aparta de la
/// norma en los que empiezan por el año, y las páginas se prueban con él: la leen después de convertir el año.
fn set(ctx: &mut Context, this: &Value, args: &[Value], method: &str, clock: Clock, fields: Range<usize>) -> JsResult {
    let data = ctx.this_data::<DateData>(this, &format!("Date.prototype.{method}"))?;
    let mut old = data.time.get();
    let mut given = [f64::NAN; 4];
    let count = args.len().clamp(1, fields.len());
    for (i, value) in given.iter_mut().enumerate().take(count) {
        *value = args.arg(i).to_number(ctx)?;
        if i == 0 && fields.start == YEAR {
            old = data.time.get();
        }
    }
    let mut parts = match clock {
        // Poner el año a una fecha que no es válida la arregla. Cambiarle otra cosa no.
        _ if old.is_nan() && fields.start != YEAR => return Ok(Value::number(f64::NAN)),
        _ if old.is_nan() => split(0.0),
        Clock::Local => split(ctx.host().time_zone().to_local(old)),
        Clock::Utc => split(old),
    };
    parts[fields.start..fields.start + count].copy_from_slice(&given[..count]);
    let time = match clock {
        Clock::Local => local_to_utc(ctx, join(&parts)),
        Clock::Utc => time_clip(join(&parts)),
    };
    data.time.set(time);
    Ok(Value::number(time))
}

/// `setYear`, del anexo B: el único que entiende los años de dos cifras.
fn set_year(ctx: &mut Context, this: &Value, args: &[Value]) -> JsResult {
    let data = ctx.this_data::<DateData>(this, "Date.prototype.setYear")?;
    let year = full_year(args.arg(0).to_number(ctx)?);
    let old = data.time.get();
    let mut parts = split(if old.is_nan() { 0.0 } else { ctx.host().time_zone().to_local(old) });
    parts[YEAR] = year;
    data.time.set(local_to_utc(ctx, join(&parts)));
    Ok(Value::number(data.time.get()))
}

// ---------------------------------------------------------------------- los métodos de cada campo

/// Los que cuentan en la hora local, en el orden de V8.
fn install_local(ctx: &mut Context, prototype: &Object) {
    use Clock::Local;
    ctx.define(prototype)
        .method("getDate", 0, |ctx, this, _| local(ctx, this, |f| f.day.into()))
        .method("setDate", 1, |ctx, this, args| set(ctx, this, args, "setDate", Local, DAY..HOUR))
        .method("getDay", 0, |ctx, this, _| local(ctx, this, |f| f.weekday.into()))
        .method("getFullYear", 0, |ctx, this, _| local(ctx, this, |f| f.year))
        .method("setFullYear", 3, |ctx, this, args| set(ctx, this, args, "setFullYear", Local, YEAR..HOUR))
        .method("getHours", 0, |ctx, this, _| local(ctx, this, |f| f.hour.into()))
        .method("setHours", 4, |ctx, this, args| set(ctx, this, args, "setHours", Local, HOUR..7))
        .method("getMilliseconds", 0, |ctx, this, _| local(ctx, this, |f| f.millisecond.into()))
        .method("setMilliseconds", 1, |ctx, this, args| set(ctx, this, args, "setMilliseconds", Local, MILLISECOND..7))
        .method("getMinutes", 0, |ctx, this, _| local(ctx, this, |f| f.minute.into()))
        .method("setMinutes", 3, |ctx, this, args| set(ctx, this, args, "setMinutes", Local, MINUTE..7))
        .method("getMonth", 0, |ctx, this, _| local(ctx, this, |f| f.month.into()))
        .method("setMonth", 2, |ctx, this, args| set(ctx, this, args, "setMonth", Local, MONTH..HOUR))
        .method("getSeconds", 0, |ctx, this, _| local(ctx, this, |f| f.second.into()))
        .method("setSeconds", 2, |ctx, this, args| set(ctx, this, args, "setSeconds", Local, SECOND..7))
        .method("getTime", 0, |ctx, this, _| this_time(ctx, this).map(Value::number))
        .method("setTime", 1, |ctx, this, args| {
            let data = ctx.this_data::<DateData>(this, "Date.prototype.setTime")?;
            data.time.set(time_clip(args.arg(0).to_number(ctx)?));
            Ok(Value::number(data.time.get()))
        })
        .method("getTimezoneOffset", 0, |ctx, this, _| {
            let time = this_time(ctx, this)?;
            if time.is_nan() {
                return Ok(Value::number(time));
            }
            // En minutos enteros, aunque las horas solares del siglo XIX tuvieran segundos. Restando de cero no sale `-0`.
            let offset = f64::from(ctx.host().time_zone().offset_ms(time));
            Ok(Value::number(0.0 - (offset / MS_PER_MINUTE).trunc()))
        });
}

/// Los que cuentan en la hora universal.
fn install_utc(ctx: &mut Context, prototype: &Object) {
    use Clock::Utc;
    ctx.define(prototype)
        .method("getUTCDate", 0, |ctx, this, _| utc(ctx, this, |f| f.day.into()))
        .method("setUTCDate", 1, |ctx, this, args| set(ctx, this, args, "setUTCDate", Utc, DAY..HOUR))
        .method("getUTCDay", 0, |ctx, this, _| utc(ctx, this, |f| f.weekday.into()))
        .method("getUTCFullYear", 0, |ctx, this, _| utc(ctx, this, |f| f.year))
        .method("setUTCFullYear", 3, |ctx, this, args| set(ctx, this, args, "setUTCFullYear", Utc, YEAR..HOUR))
        .method("getUTCHours", 0, |ctx, this, _| utc(ctx, this, |f| f.hour.into()))
        .method("setUTCHours", 4, |ctx, this, args| set(ctx, this, args, "setUTCHours", Utc, HOUR..7))
        .method("getUTCMilliseconds", 0, |ctx, this, _| utc(ctx, this, |f| f.millisecond.into()))
        .method("setUTCMilliseconds", 1, |ctx, this, args| {
            set(ctx, this, args, "setUTCMilliseconds", Utc, MILLISECOND..7)
        })
        .method("getUTCMinutes", 0, |ctx, this, _| utc(ctx, this, |f| f.minute.into()))
        .method("setUTCMinutes", 3, |ctx, this, args| set(ctx, this, args, "setUTCMinutes", Utc, MINUTE..7))
        .method("getUTCMonth", 0, |ctx, this, _| utc(ctx, this, |f| f.month.into()))
        .method("setUTCMonth", 2, |ctx, this, args| set(ctx, this, args, "setUTCMonth", Utc, MONTH..HOUR))
        .method("getUTCSeconds", 0, |ctx, this, _| utc(ctx, this, |f| f.second.into()))
        .method("setUTCSeconds", 2, |ctx, this, args| set(ctx, this, args, "setUTCSeconds", Utc, SECOND..7));
}

// ---------------------------------------------------------------------- escribir

/// Da a `write` lo que hace falta para escribir la hora local con el nombre de la zona.
fn with_zone_name(ctx: &mut Context, write: impl FnOnce(&DateText<'_>) -> String) -> String {
    let locales = locale::default_locales(ctx);
    let zone: Arc<TimeZone> = ctx.host().time_zone();
    write(&DateText { zone: &zone, locales: &locales, now: now(ctx) })
}

fn install_text(ctx: &mut Context, prototype: &Object) {
    ctx.define(prototype)
        .method("toString", 0, |ctx, this, _| {
            let time = ctx.this_data::<DateData>(this, "Date.prototype.toString")?.time.get();
            Ok(Value::from(with_zone_name(ctx, |text| text.date_and_time(time))))
        })
        .method("toDateString", 0, |ctx, this, _| {
            let time = ctx.this_data::<DateData>(this, "Date.prototype.toDateString")?.time.get();
            Ok(Value::from(with_zone_name(ctx, |text| text.date(time))))
        })
        .method("toTimeString", 0, |ctx, this, _| {
            let time = ctx.this_data::<DateData>(this, "Date.prototype.toTimeString")?.time.get();
            Ok(Value::from(with_zone_name(ctx, |text| text.time(time))))
        })
        .method("toISOString", 0, |ctx, this, _| {
            let time = ctx.this_data::<DateData>(this, "Date.prototype.toISOString")?.time.get();
            to_iso_string(time).map(Value::from).ok_or_else(|| ctx.range_error("Invalid time value"))
        })
        .method("toUTCString", 0, |ctx, this, _| {
            let time = ctx.this_data::<DateData>(this, "Date.prototype.toUTCString")?.time.get();
            Ok(Value::from(to_utc_string(time)))
        })
        .alias("toGMTString", "toUTCString");
}

fn to_json(ctx: &mut Context, this: &Value, _: &[Value]) -> JsResult {
    let object = Value::Object(this.to_object(ctx)?);
    if object.to_primitive(ctx, Hint::Number)?.as_number().is_some_and(|n| !n.is_finite()) {
        return Ok(Value::Null);
    }
    let key = ctx.heap().key_from_str("toISOString");
    match ctx.get_value(&object, &key)? {
        Value::Object(method) if method.is_callable() => method.call(ctx, &object, &[]),
        _ => Err(ctx.type_error("toISOString is not a function")),
    }
}

/// `Date.prototype[Symbol.toPrimitive]`: es lo que hace que `fecha + 1` una textos y `fecha - 1` reste.
fn to_primitive_method(ctx: &mut Context, this: &Value, args: &[Value]) -> JsResult {
    let Value::Object(object) = this else {
        let what = ctx.describe(this);
        let message = format!("Method Date.prototype [ @@toPrimitive ] called on incompatible receiver {what}");
        return Err(ctx.type_error(message));
    };
    let hint = match args.arg(0) {
        Value::String(text) => match text.to_std_string().as_str() {
            "string" | "default" => Some(Hint::String),
            "number" => Some(Hint::Number),
            _ => None,
        },
        _ => None,
    };
    match hint {
        Some(hint) => ordinary_to_primitive(ctx, object, hint),
        None => {
            let what = ctx.describe(args.arg(0));
            Err(ctx.type_error(format!("Invalid hint: {what}")))
        }
    }
}

fn to_locale(ctx: &mut Context, this: &Value, args: &[Value], method: &'static str, fields: DefaultFields) -> JsResult {
    let time = ctx.this_data::<DateData>(this, method)?.time.get();
    if time.is_nan() {
        // Ni siquiera mira las opciones.
        return Ok(Value::from(INVALID));
    }
    locale::format_date(ctx, time, args.arg(0), args.arg(1), method, fields)
}
