//! Lo que comparten los métodos `toLocale…`: leer los idiomas y las opciones que da el programa, y escribir con `faro-intl`.
//!
//! Es la parte de ECMA-402 que está en objetos de ECMA-262. Las opciones se leen una vez cada una y en el orden de V8, que se nota si son
//! accesores.

pub(super) mod options;

use faro_base::hash::HashSet;
use std::cell::RefCell;
use std::rc::Rc;

use faro_intl::{
    CaseFirst, Collation, DateTimeFormat, Decimal, DefaultFields, ErrorKind, LanguageTag, Locales, NumberFormat,
    TimeZone,
};
use faro_unicode::{Collator, Sensitivity};

use self::options::Options;
use super::intl::LocaleObject;
use crate::memory::List;
use crate::string::StrView;
use crate::{Context, JsResult, JsString, Value};

/// El idioma del anfitrión, ya leído, y los últimos formatos usados sin opciones: prepararlos cuesta mucho más que escribir con ellos, y lo
/// normal es llamar a `toLocaleString()` en un bucle.
#[derive(Default)]
struct Cache {
    default: Option<(String, Locales)>,
    /// Por lo que escriben si nadie pide nada, con el idioma pedido y la zona.
    dates: [Option<(CacheKey, Rc<DateTimeFormat>)>; 3],
    numbers: Option<(CacheKey, Rc<NumberFormat>)>,
}

/// Idioma del anfitrión, idioma pedido y zona.
#[derive(PartialEq, Clone)]
struct CacheKey {
    host: String,
    requested: Option<String>,
    zone: String,
}

impl CacheKey {
    /// `None` si el resultado depende de algo más que de textos.
    fn new(ctx: &Context, locales: &Value, options: &Value, zone: &str) -> Option<CacheKey> {
        let requested = match locales {
            Value::Undefined => None,
            Value::String(tag) => Some(tag.to_std_string()),
            _ => return None,
        };
        let host = ctx.host().locale().to_owned();
        options.is_undefined().then(|| CacheKey { host, requested, zone: zone.to_owned() })
    }
}

fn cache(ctx: &mut Context) -> Rc<RefCell<Cache>> {
    if let Some(cache) = ctx.state::<RefCell<Cache>>() {
        return cache;
    }
    ctx.set_state(RefCell::new(Cache::default()));
    ctx.state().unwrap_or_default()
}

// ---------------------------------------------------------------------- idiomas

/// Los del anfitrión, para lo que no deja elegir idioma.
pub(super) fn default_locales(ctx: &mut Context) -> Locales {
    let host = ctx.host();
    let cache = cache(ctx);
    let mut cache = cache.borrow_mut();
    if let Some((tag, locales)) = &cache.default
        && tag == host.locale()
    {
        return locales.clone();
    }
    // Uno que no sea una etiqueta correcta es como no decir ninguno.
    let locales = match LanguageTag::parse(host.locale()) {
        Ok(tag) => Locales::default().with_default(tag),
        Err(_) => Locales::default(),
    };
    cache.default = Some((host.locale().to_owned(), locales.clone()));
    locales
}

/// `CanonicalizeLocaleList`: las etiquetas de un argumento `locales`, que puede ser una sola o una lista, sin repetir. No mira más allá de
/// `limit`.
///
/// # Errors
///
/// Un `RangeError` si alguna no es correcta, y un `TypeError` si no es un texto ni un objeto.
pub(super) fn requested_tags(ctx: &mut Context, value: &Value, limit: usize) -> JsResult<Vec<LanguageTag>> {
    if value.is_undefined() {
        return Ok(Vec::new());
    }
    if let Some(tag) = LocaleObject::tag_of(value) {
        return Ok(vec![tag]);
    }
    if let Value::String(text) = value {
        return check(ctx, LanguageTag::parse(&text.to_std_string())).map(|tag| vec![tag]);
    }
    let list = value.to_object(ctx)?;
    let length = ctx.length_of(&list)?;
    // La lista puede ser un objeto que dé etiquetas nuevas sin fin, así que lo que ocupan se cuenta.
    let (mut tags, mut seen) = (List::default(), HashSet::default());
    for index in 0..length {
        ctx.tick()?;
        let key = ctx.heap().index_key(index);
        if !list.has_property(ctx, &key)? {
            continue;
        }
        let item = list.get(ctx, &key)?;
        let tag = match (LocaleObject::tag_of(&item), &item) {
            (Some(tag), _) => tag,
            (None, Value::String(_) | Value::Object(_)) => {
                let text = item.to_std_string(ctx)?;
                check(ctx, LanguageTag::parse(&text))?
            }
            _ => return Err(ctx.type_error("Language ID should be string or object.")),
        };
        if seen.insert(tag.to_string()) {
            tags.push(tag);
        }
        if tags.len() == limit {
            break;
        }
    }
    Ok(tags.take())
}

/// Las etiquetas que se piden, con la del anfitrión para lo que no se tenga.
pub(super) fn locales_from(ctx: &mut Context, value: &Value) -> JsResult<Locales> {
    let tags = requested_tags(ctx, value, usize::MAX)?;
    if tags.is_empty() {
        return Ok(default_locales(ctx));
    }
    let locales = Locales::from(tags);
    Ok(match LanguageTag::parse(ctx.host().locale()) {
        Ok(tag) => locales.with_default(tag),
        Err(_) => locales,
    })
}

/// La excepción de JavaScript que corresponde a un error de `faro-intl`.
pub(super) fn throw(ctx: &mut Context, error: &faro_intl::Error) -> Value {
    throw_as(ctx, error, "", "")
}

/// Igual, cambiando en el mensaje un nombre por otro.
pub(super) fn throw_as(ctx: &mut Context, error: &faro_intl::Error, name: &str, other: &str) -> Value {
    let message = if name.is_empty() { error.message().to_owned() } else { error.message().replace(name, other) };
    match error.kind() {
        ErrorKind::Range => ctx.range_error(message),
        ErrorKind::Type => ctx.type_error(message),
    }
}

/// Lanza el error, si lo es.
pub(super) fn check<T>(ctx: &mut Context, result: Result<T, faro_intl::Error>) -> JsResult<T> {
    result.map_err(|error| throw(ctx, &error))
}

/// La primera etiqueta que se pide, en su forma canónica, o la del anfitrión.
pub(super) fn first_language(ctx: &mut Context, value: &Value) -> JsResult<String> {
    let tags = requested_tags(ctx, value, 1)?;
    Ok(tags.first().map_or_else(|| ctx.host().locale().to_owned(), ToString::to_string))
}

// ---------------------------------------------------------------------- escribir

/// Quien escribe fechas con unos argumentos `locales` y `options`.
pub(super) fn date_format(
    ctx: &mut Context,
    locales: &Value,
    options: &Value,
    reader: &'static str,
    fields: DefaultFields,
) -> JsResult<DateTimeFormat> {
    let locales = locales_from(ctx, locales)?;
    let mut options = Options::new(ctx, options, reader)?.dates(ctx)?;
    let zone = ctx.host().time_zone();
    // Si el sistema no dice cómo se llama su zona, no se puede pedir por su nombre, pero es la que se usa cuando no se pide ninguna.
    if options.time_zone.is_none() && TimeZone::get(zone.id()).is_some() {
        options.time_zone = Some(zone.id().to_owned());
    }
    check(ctx, DateTimeFormat::with_defaults(&locales, options, fields))
}

/// Quien escribe números.
pub(super) fn number_format(
    ctx: &mut Context,
    locales: &Value,
    options: &Value,
    reader: &'static str,
) -> JsResult<NumberFormat> {
    let locales = locales_from(ctx, locales)?;
    let options = Options::new(ctx, options, reader)?.numbers(ctx)?;
    check(ctx, NumberFormat::new(&locales, options))
}

/// Una fecha válida, con los argumentos de `toLocaleString` y los otros dos. `reader` es el nombre del método.
pub(super) fn format_date(
    ctx: &mut Context,
    time: f64,
    locales: &Value,
    options: &Value,
    reader: &'static str,
    fields: DefaultFields,
) -> JsResult {
    let zone = ctx.host().time_zone();
    let key = CacheKey::new(ctx, locales, options, zone.id());
    let slot = fields as usize % 3;
    if let Some(key) = &key
        && let Some((last, format)) = &cache(ctx).borrow().dates[slot]
        && last == key
    {
        return check(ctx, format.format(time)).map(Value::from);
    }
    let format = date_format(ctx, locales, options, reader, fields)?;
    let text = check(ctx, format.format(time))?;
    if let Some(key) = key {
        cache(ctx).borrow_mut().dates[slot] = Some((key, Rc::new(format)));
    }
    Ok(Value::from(text))
}

/// Un número, con los argumentos de `toLocaleString`.
pub(super) fn format_number(
    ctx: &mut Context,
    value: &Decimal,
    locales: &Value,
    options: &Value,
    reader: &'static str,
) -> JsResult {
    let key = CacheKey::new(ctx, locales, options, "");
    if let Some(key) = &key
        && let Some((last, format)) = &cache(ctx).borrow().numbers
        && last == key
    {
        return Ok(Value::from(format.format(value)));
    }
    let format = number_format(ctx, locales, options, reader)?;
    let text = format.format(value);
    if let Some(key) = key {
        cache(ctx).borrow_mut().numbers = Some((key, Rc::new(format)));
    }
    Ok(Value::from(text))
}

// ---------------------------------------------------------------------- ordenar

/// `String.prototype.localeCompare`
pub(super) fn compare(ctx: &mut Context, a: &JsString, b: &JsString, locales: &Value, options: &Value) -> JsResult {
    // Lo normal, en un `sort`, es no pedir nada.
    let collator = if locales.is_undefined() && options.is_undefined() {
        Collator { is_spanish: is_spanish(ctx.host().locale()), ..Collator::default() }
    } else {
        collator(ctx, locales, options, "String.prototype.localeCompare")?.collator
    };
    Ok(compare_with(&collator, a, b))
}

/// El orden de dos textos: -1, 0 o 1.
pub(super) fn compare_with(collator: &Collator, a: &JsString, b: &JsString) -> Value {
    let order = match (a.view(), b.view()) {
        // En los textos que se ordenan, el principio suele ser el mismo. Ningún carácter de Latin-1 se junta con el siguiente, así que lo
        // común no decide nada, salvo que se cuenten números y se parta uno.
        (StrView::Latin1(a), StrView::Latin1(b)) if !collator.numeric => {
            let common = a.iter().zip(b).take_while(|(a, b)| a == b).count();
            let text = |bytes: &[u8]| -> String { bytes[common..].iter().copied().map(char::from).collect() };
            collator.compare(&text(a), &text(b))
        }
        _ => collator.compare(&a.to_std_string(), &b.to_std_string()),
    };
    Value::Int(order as i32)
}

fn is_spanish(tag: &str) -> bool {
    tag.split('-').next().is_some_and(|language| language.eq_ignore_ascii_case("es"))
}

/// Quien compara, y lo que hay que contar de él.
pub(super) struct ChosenCollator {
    pub(super) collator: Collator,
    pub(super) collation: Collation,
    /// `sort` o `search`. No cambia nada: con los idiomas que hay, se compara igual para ordenar que para buscar.
    pub(super) usage: &'static str,
}

/// Quien compara con unos argumentos `locales` y `options`.
pub(super) fn collator(
    ctx: &mut Context,
    locales: &Value,
    options: &Value,
    reader: &'static str,
) -> JsResult<ChosenCollator> {
    let locales = locales_from(ctx, locales)?;
    let options = Options::new(ctx, options, reader)?;
    let usage = options.choice(ctx, "usage", |text| ["sort", "search"].into_iter().find(|usage| *usage == text))?;
    options.check_locale_matcher(ctx)?;
    // Solo hay una ordenación por idioma, así que pedir otra es como pedir una que no se conoce.
    options.keyword(ctx, "collation")?;
    let numeric = options.boolean(ctx, "numeric")?;
    let case_first = options.choice(ctx, "caseFirst", CaseFirst::parse)?;
    let sensitivity = options.choice(ctx, "sensitivity", |text| match text {
        "base" => Some(Sensitivity::Base),
        "accent" => Some(Sensitivity::Accent),
        "case" => Some(Sensitivity::Case),
        "variant" => Some(Sensitivity::Variant),
        _ => None,
    })?;
    let ignore_punctuation = options.boolean(ctx, "ignorePunctuation")?.unwrap_or(false);
    let collation = locales.collation(numeric, case_first);
    let collator = Collator {
        is_spanish: collation.is_spanish,
        sensitivity: sensitivity.unwrap_or_default(),
        numeric: collation.numeric,
        ignore_punctuation,
        upper_first: collation.case_first == CaseFirst::Upper,
    };
    Ok(ChosenCollator { collator, collation, usage: usage.unwrap_or("sort") })
}
