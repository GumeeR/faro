//! `Intl.Locale`: una etiqueta de idioma por partes, y lo que se sabe de su país.

use faro_intl::{CaseFirst, HourCycle, LanguageTag};

use super::{Service, array, create, install_class, optional, prototype_of, receiver, record, service};
use crate::builtins::locale::check;
use crate::builtins::locale::options::Options;
use crate::object::Object;
use crate::{Args, Context, JsResult, Value};

const NAME: &str = "Intl.Locale";
const WRONG: &str = "Incorrect locale information provided";
const MISSING: &str = "First argument to Intl.Locale constructor can't be empty or missing";

/// Lo que lleva dentro un `Intl.Locale`.
pub(in crate::builtins) struct LocaleObject(LanguageTag);

impl LocaleObject {
    /// La etiqueta de un valor, si es uno de estos objetos. Vale tal cual, aunque el programa haya cambiado su `toString`.
    pub(in crate::builtins) fn tag_of(value: &Value) -> Option<LanguageTag> {
        service::<LocaleObject>(value).map(|data| data.kind.0.clone())
    }
}

pub(super) fn install(ctx: &mut Context, intl: &Object) {
    install_class::<LocaleObject>(ctx, intl, 1, construct);
    let realm = ctx.realm();
    ctx.define(&realm.intrinsics().intl_locale_prototype)
        .method("toString", 0, |ctx, this, _| read(ctx, this, "toString", |_, tag| Value::from(tag.to_string())))
        .method("maximize", 0, |ctx, this, _| {
            let tag = receiver::<LocaleObject>(ctx, this, "maximize")?.kind.0.maximize();
            Ok(new_locale(ctx, tag))
        })
        .method("minimize", 0, |ctx, this, _| {
            let tag = receiver::<LocaleObject>(ctx, this, "minimize")?.kind.0.minimize();
            Ok(new_locale(ctx, tag))
        })
        .getter("language", |ctx, this, _| read(ctx, this, "language", |_, tag| Value::from(tag.language())))
        .getter("script", |ctx, this, _| read(ctx, this, "script", |_, tag| optional(tag.script())))
        .getter("region", |ctx, this, _| read(ctx, this, "region", |_, tag| optional(tag.region())))
        .getter("baseName", |ctx, this, _| read(ctx, this, "baseName", |_, tag| Value::from(tag.base_name())))
        .getter("calendar", |ctx, this, _| keyword(ctx, this, "calendar", "ca"))
        .getter("caseFirst", |ctx, this, _| read(ctx, this, "caseFirst", |_, tag| optional(tag.keyword("kf"))))
        .getter("collation", |ctx, this, _| keyword(ctx, this, "collation", "co"))
        .getter("firstDayOfWeek", |ctx, this, _| keyword(ctx, this, "firstDayOfWeek", "fw"))
        .getter("hourCycle", |ctx, this, _| keyword(ctx, this, "hourCycle", "hc"))
        .getter("numeric", |ctx, this, _| {
            read(ctx, this, "numeric", |_, tag| Value::Bool(tag.keyword("kn") == Some("")))
        })
        .getter("numberingSystem", |ctx, this, _| keyword(ctx, this, "numberingSystem", "nu"))
        .method("getCalendars", 0, |ctx, this, _| list(ctx, this, "getCalendars", LanguageTag::calendars))
        .method("getCollations", 0, |ctx, this, _| list(ctx, this, "getCollations", LanguageTag::collations))
        .method("getHourCycles", 0, |ctx, this, _| list(ctx, this, "getHourCycles", LanguageTag::hour_cycles))
        .method("getNumberingSystems", 0, |ctx, this, _| {
            list(ctx, this, "getNumberingSystems", LanguageTag::numbering_systems)
        })
        .method("getTimeZones", 0, |ctx, this, _| {
            read(ctx, this, "getTimeZones", |ctx, tag| match tag.time_zones() {
                Some(zones) => array(ctx, zones.into_iter().map(Value::from)),
                None => Value::Undefined,
            })
        })
        .method("getTextInfo", 0, |ctx, this, _| {
            read(ctx, this, "getTextInfo", |ctx, tag| {
                let direction = if tag.is_right_to_left() { "rtl" } else { "ltr" };
                record(ctx, [("direction", Value::from(direction))])
            })
        })
        .method("getWeekInfo", 0, |ctx, this, _| {
            read(ctx, this, "getWeekInfo", |ctx, tag| {
                let info = tag.week_info();
                let weekend = array(ctx, info.weekend.into_iter().map(|day| Value::from(u32::from(day))));
                record(ctx, [("firstDay", Value::from(u32::from(info.first_day))), ("weekend", weekend)])
            })
        })
        .tag(NAME);
}

fn new_locale(ctx: &mut Context, tag: LanguageTag) -> Value {
    let prototype = ctx.realm().intrinsics().intl_locale_prototype.clone();
    Value::Object(create(ctx, &prototype, LocaleObject(tag)))
}

/// Algo de la etiqueta de `this`.
fn read(
    ctx: &mut Context,
    this: &Value,
    method: &str,
    get: impl FnOnce(&mut Context, &LanguageTag) -> Value,
) -> JsResult {
    let data: std::rc::Rc<Service<LocaleObject>> = receiver(ctx, this, method)?;
    Ok(get(ctx, &data.kind.0))
}

fn list(ctx: &mut Context, this: &Value, method: &str, get: fn(&LanguageTag) -> Vec<String>) -> JsResult {
    read(ctx, this, method, |ctx, tag| array(ctx, get(tag).into_iter().map(Value::from)))
}

/// Una clave de la extensión `-u-`. Que esté sin valor quiere decir que sí.
fn keyword(ctx: &mut Context, this: &Value, method: &str, key: &str) -> JsResult {
    read(ctx, this, method, |_, tag| {
        optional(tag.keyword(key).map(|value| if value.is_empty() { "true" } else { value }))
    })
}

fn construct(ctx: &mut Context, _: &Value, args: &[Value]) -> JsResult {
    ctx.require_new(NAME)?;
    let prototype = prototype_of::<LocaleObject>(ctx)?;
    let known = LocaleObject::tag_of(args.arg(0));
    let text = match args.arg(0) {
        _ if known.is_some() => String::new(),
        value @ (Value::String(_) | Value::Object(_)) => value.to_std_string(ctx)?,
        _ => return Err(ctx.type_error(MISSING)),
    };
    let options = Options::new(ctx, args.arg(1), NAME)?.read_by("locale");
    let tag = match known {
        Some(tag) => tag,
        None if text.is_empty() => return Err(ctx.range_error(MISSING)),
        None => LanguageTag::parse(&text).map_err(|_| ctx.range_error(WRONG))?,
    };
    let tag = with_options(ctx, tag, &options)?;
    Ok(Value::Object(create(ctx, &prototype, LocaleObject(tag))))
}

/// `UpdateLanguageId` y `MakeLocaleRecord`: las opciones mandan sobre la etiqueta.
fn with_options(ctx: &mut Context, mut tag: LanguageTag, options: &Options) -> JsResult<LanguageTag> {
    let language = options.text(ctx, "language")?;
    check(ctx, tag.with_subtags(language.as_deref(), None, None))?;
    let script = options.text(ctx, "script")?;
    check(ctx, tag.with_subtags(None, script.as_deref(), None))?;
    let region = options.text(ctx, "region")?;
    if language.is_some() || script.is_some() || region.is_some() {
        tag = check(ctx, tag.with_subtags(language.as_deref(), script.as_deref(), region.as_deref()))?;
    }
    let mut set = |ctx: &mut Context, key: &str, value: Option<String>| match value {
        Some(value) => check(ctx, tag.set_keyword(key, &value)),
        None => Ok(()),
    };
    let calendar = options.text(ctx, "calendar")?;
    set(ctx, "ca", calendar)?;
    let collation = options.text(ctx, "collation")?;
    set(ctx, "co", collation)?;
    let first_day = options.text(ctx, "firstDayOfWeek")?.map(day_name);
    set(ctx, "fw", first_day)?;
    let hour_cycle = options.choice(ctx, "hourCycle", HourCycle::parse)?;
    set(ctx, "hc", hour_cycle.map(|cycle| cycle.to_string()))?;
    let case_first = options.choice(ctx, "caseFirst", CaseFirst::parse)?;
    set(ctx, "kf", case_first.map(|first| first.to_string()))?;
    let numeric = options.boolean(ctx, "numeric")?;
    set(ctx, "kn", numeric.map(|on| on.to_string()))?;
    let numbering = options.text(ctx, "numberingSystem")?;
    set(ctx, "nu", numbering)?;
    Ok(tag)
}

/// El día de la semana también se puede dar por su número: el domingo es el 0 y el 7.
fn day_name(day: String) -> String {
    let number = ["0", "1", "2", "3", "4", "5", "6", "7"].iter().position(|number| *number == day);
    let names = ["sun", "mon", "tue", "wed", "thu", "fri", "sat", "sun"];
    number.map_or(day, |at| names[at].to_owned())
}
