//! `Intl`: escribir números, fechas, listas y nombres como se hace en cada idioma, y comparar y partir textos.
//!
//! Aquí solo están los objetos. Quien sabe de idiomas es `faro-intl`, y de textos, `faro-unicode`; las opciones las lee `builtins/locale`,
//! que también las necesita para `toLocaleString`. Cada servicio es un archivo, y todos son un [`Service`] con lo suyo dentro.

mod collator;
mod date;
mod duration;
mod list;
mod locale;
mod names;
mod number;
mod plural;
mod relative;
mod segmenter;
mod sentence;

use std::cell::OnceCell;
use std::rc::Rc;

use faro_intl::Decimal;

pub(super) use self::locale::LocaleObject;
use super::locale::options::Options;
use super::locale::{check, requested_tags};
use crate::function::NativeCode;
use crate::memory::Reservation;
use crate::object::{NativeData, Object, Property};
use crate::realm::Intrinsics;
use crate::shape::Attrs;
use crate::{Args, Context, Hint, JsResult, JsString, NativeFn, Trace, Tracer, Value};

pub(super) fn install(ctx: &mut Context) {
    let intl = ctx.new_object();
    ctx.define(&intl)
        .method("getCanonicalLocales", 1, |ctx, _, args| {
            let tags = requested_tags(ctx, args.arg(0), usize::MAX)?;
            Ok(array(ctx, tags.iter().map(|tag| Value::from(tag.to_string()))))
        })
        .method("supportedValuesOf", 1, |ctx, _, args| {
            let key = args.arg(0).to_std_string(ctx)?;
            let values = check(ctx, faro_intl::supported_values_of(&key))?;
            Ok(array(ctx, values.into_iter().map(Value::from)))
        });
    let install: [fn(&mut Context, &Object); 10] = [
        date::install,
        number::install,
        collator::install,
        plural::install,
        relative::install,
        list::install,
        locale::install,
        names::install,
        segmenter::install,
        duration::install,
    ];
    install.into_iter().for_each(|install| install(ctx, &intl));
    ctx.define(&intl).tag("Intl");
    ctx.publish("Intl", intl);
}

// ---------------------------------------------------------------------- servicios

/// Un servicio de `Intl`: cómo se llama y dónde está su prototipo.
trait Kind: 'static {
    /// `Intl.NumberFormat`
    const NAME: &'static str;
    /// `Intl.NumberFormat.supportedLocalesOf`, que se nombra en los errores.
    const SUPPORTED: &'static str;
    /// Lo que ocupa cada uno, más o menos, además de su objeto: el motor no puede saberlo.
    const WEIGHT: usize;

    fn prototype(intrinsics: &Intrinsics) -> &Object;
}

macro_rules! kinds {
    ($($type:ty: $name:literal, $prototype:ident, $weight:literal;)+) => {
        $(impl Kind for $type {
            const NAME: &'static str = concat!("Intl.", $name);
            const SUPPORTED: &'static str = concat!("Intl.", $name, ".supportedLocalesOf");
            const WEIGHT: usize = $weight;

            fn prototype(intrinsics: &Intrinsics) -> &Object {
                &intrinsics.$prototype
            }
        })+
    };
}

kinds! {
    faro_intl::NumberFormat: "NumberFormat", intl_number_format_prototype, 2048;
    faro_intl::DateTimeFormat: "DateTimeFormat", intl_date_time_format_prototype, 4096;
    faro_intl::PluralRules: "PluralRules", intl_plural_rules_prototype, 2048;
    faro_intl::RelativeTimeFormat: "RelativeTimeFormat", intl_relative_time_format_prototype, 2048;
    faro_intl::ListFormat: "ListFormat", intl_list_format_prototype, 256;
    faro_intl::DurationFormat: "DurationFormat", intl_duration_format_prototype, 512;
    names::Names: "DisplayNames", intl_display_names_prototype, 256;
    super::locale::ChosenCollator: "Collator", intl_collator_prototype, 256;
    segmenter::Segmenter: "Segmenter", intl_segmenter_prototype, 256;
    locale::LocaleObject: "Locale", intl_locale_prototype, 512;
}

/// Lo que lleva dentro cada objeto de `Intl`.
struct Service<T> {
    kind: T,
    /// La función que da `format` o `compare`: siempre la misma, y ya atada a su objeto.
    bound: OnceCell<Object>,
    _memory: Reservation,
}

impl<T: Kind> Trace for Service<T> {
    fn trace(&self, tracer: &mut Tracer<'_>) {
        if let Some(bound) = self.bound.get() {
            bound.trace(tracer);
        }
    }
}

impl<T: Kind> NativeData for Service<T> {
    fn class_name(&self) -> &'static str {
        T::NAME
    }
}

/// Crea el constructor de un servicio, lo pone en `Intl` y lo relaciona con su prototipo.
fn install_class<T: Kind>(ctx: &mut Context, intl: &Object, length: u32, construct: NativeFn) -> Object {
    let realm = ctx.realm();
    let prototype = T::prototype(realm.intrinsics());
    let name = T::NAME.trim_start_matches("Intl.");
    let constructor =
        ctx.native_function(NativeCode::Plain { call: construct, name: JsString::new(name), length }, true);
    let names = ctx.names();
    constructor.put_own(&names.prototype, Property::data(prototype, Attrs::NONE));
    prototype.set_raw_proto(Some(realm.intrinsics().object_prototype.clone()));
    prototype.put_own(&names.constructor, Property::data(&constructor, Attrs::HIDDEN));
    ctx.define(intl).value(name, &constructor);
    constructor
}

/// Lo que comparten todos menos `Locale`: `supportedLocalesOf`.
fn install_service<T: Kind>(ctx: &mut Context, intl: &Object, length: u32, construct: NativeFn) {
    let constructor = install_class::<T>(ctx, intl, length, construct);
    ctx.define(&constructor).method("supportedLocalesOf", 1, supported_locales_of::<T>);
}

fn supported_locales_of<T: Kind>(ctx: &mut Context, _: &Value, args: &[Value]) -> JsResult {
    let locales = faro_intl::Locales::from(requested_tags(ctx, args.arg(0), usize::MAX)?);
    Options::new(ctx, args.arg(1), T::SUPPORTED)?.check_locale_matcher(ctx)?;
    Ok(array(ctx, locales.supported().into_iter().map(Value::from)))
}

/// El prototipo de lo que se va a construir. La norma lo mira antes que los argumentos.
fn prototype_of<T: Kind>(ctx: &mut Context) -> JsResult<Object> {
    ctx.prototype_of_new(T::prototype)
}

/// El objeto de un servicio.
fn create<T: Kind>(ctx: &mut Context, prototype: &Object, kind: T) -> Object {
    let memory = Reservation::new(T::WEIGHT + size_of::<T>());
    ctx.new_object_with(prototype, Service { kind, bound: OnceCell::new(), _memory: memory })
}

fn service<T: Kind>(value: &Value) -> Option<Rc<Service<T>>> {
    value.as_object().and_then(Object::data::<Service<T>>)
}

fn wrong_receiver<T: Kind>(ctx: &mut Context, this: &Value, method: &str) -> Value {
    let what = ctx.describe(this);
    let (prefix, method) = method.split_once(' ').map_or(("", method), |(prefix, method)| (prefix, method));
    let space = if prefix.is_empty() { "" } else { " " };
    ctx.type_error(format!(
        "Method {prefix}{space}{}.prototype.{method} called on incompatible receiver {what}",
        T::NAME
    ))
}

/// Los datos de `this`. `method` es el nombre de quien los pide, con `get ` delante si es un accesor.
fn receiver<T: Kind>(ctx: &mut Context, this: &Value, method: &str) -> JsResult<Rc<Service<T>>> {
    service(this).ok_or_else(|| wrong_receiver::<T>(ctx, this, method))
}

/// La función que da un accesor como `format`, que lleva consigo su objeto: se puede pasar a `map` tal cual.
fn bound(
    ctx: &mut Context,
    owner: &Object,
    cell: &OnceCell<Object>,
    length: u32,
    call: fn(&mut Context, &Object, &Value, &[Value]) -> JsResult,
) -> Value {
    let function = cell.get_or_init(|| ctx.library_function("", length, owner.clone(), call));
    Value::Object(function.clone())
}

// ---------------------------------------------------------------------- constructores a la antigua

/// Si `this` hereda del prototipo de un servicio.
fn is_instance<T: Kind>(ctx: &mut Context, this: &Object) -> JsResult<bool> {
    let realm = ctx.realm();
    let prototype = T::prototype(realm.intrinsics());
    let mut current = this.prototype(ctx)?;
    while let Some(object) = current {
        ctx.tick()?;
        if object == *prototype {
            return Ok(true);
        }
        current = object.prototype(ctx)?;
    }
    Ok(false)
}

/// Lo que devuelven `Intl.NumberFormat` e `Intl.DateTimeFormat`. Se los puede llamar con `Intl.NumberFormat.call(this)` desde el
/// constructor de una clase que herede de ellos, y entonces el servicio se guarda en `this`.
fn finish_legacy<T: Kind>(ctx: &mut Context, this: &Value, created: Object) -> JsResult {
    if ctx.new_target().is_none()
        && let Value::Object(target) = this
        && is_instance::<T>(ctx, target)?
    {
        let key = ctx.names().intl_fallback.clone();
        target.define_property_or_throw(ctx, &key, Property::data(created, Attrs::NONE))?;
        return Ok(this.clone());
    }
    Ok(Value::Object(created))
}

/// Los datos de `this` o, si es uno de esos objetos, del servicio que guarda. Da también el objeto que los tiene.
fn unwrap_legacy<T: Kind>(ctx: &mut Context, this: &Value, method: &str) -> JsResult<(Object, Rc<Service<T>>)> {
    let Value::Object(object) = this else { return Err(wrong_receiver::<T>(ctx, this, method)) };
    if let Some(data) = service(this) {
        return Ok((object.clone(), data));
    }
    let mut found = Value::Undefined;
    if is_instance::<T>(ctx, object)? {
        let key = ctx.names().intl_fallback.clone();
        found = object.get(ctx, &key)?;
    }
    if let (Some(data), Value::Object(inner)) = (service(&found), &found) {
        return Ok((inner.clone(), data));
    }
    // V8 se confunde y con los números no dice qué ha recibido.
    let name = T::NAME.trim_start_matches("Intl.");
    let what = if name == "NumberFormat" { "undefined".to_owned() } else { ctx.describe(this) };
    Err(ctx.type_error(format!("Method Unwrap{name} called on incompatible receiver {what}")))
}

// ---------------------------------------------------------------------- resultados

fn array(ctx: &mut Context, items: impl Iterator<Item = Value>) -> Value {
    let items = items.collect();
    Value::Object(ctx.new_array(items))
}

/// Un objeto corriente con esos campos. Los que son `undefined` no se ponen.
fn record<const N: usize>(ctx: &mut Context, fields: [(&str, Value); N]) -> Value {
    let object = ctx.new_object();
    for (name, value) in fields {
        put(ctx, &object, name, value);
    }
    Value::Object(object)
}

fn put(ctx: &Context, object: &Object, name: &str, value: Value) {
    if !value.is_undefined() {
        object.put_own(&ctx.heap().key_from_str(name), Property::data(value, Attrs::ALL));
    }
}

/// Un texto que puede faltar.
fn optional(text: Option<&str>) -> Value {
    text.map_or(Value::Undefined, Value::from)
}

/// Un trozo de `formatToParts`: `{type, value}` y, según de qué sea, un campo más.
fn part(ctx: &mut Context, kind: faro_intl::PartKind, value: String, extra: (&str, Value)) -> Value {
    record(ctx, [("type", Value::from(kind.as_str())), ("value", Value::from(value)), extra])
}

/// `formatToParts` y `formatRangeToParts`. En los intervalos cada trozo dice de qué extremo es.
fn parts(ctx: &mut Context, parts: Vec<faro_intl::Part>, is_range: bool) -> JsResult {
    let mut items = Vec::with_capacity(parts.len());
    for piece in parts {
        ctx.tick()?;
        let source = if is_range { Value::from(piece.source.as_str()) } else { Value::Undefined };
        items.push(part(ctx, piece.kind, piece.value, ("source", source)));
    }
    Ok(Value::Object(ctx.new_array(items)))
}

/// `ToIntlMathematicalValue`: un número, sin perder las cifras de un `bigint` o de un texto.
fn to_decimal(ctx: &mut Context, value: &Value) -> JsResult<Decimal> {
    Ok(match value.to_primitive(ctx, Hint::Number)? {
        Value::String(text) => Decimal::parse(&text.to_std_string()),
        Value::BigInt(n) => Decimal::from_integer_text(&n.to_string_radix(10)),
        other => Decimal::from(other.to_number(ctx)?),
    })
}
