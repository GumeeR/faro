//! `String`.

mod case;
pub(super) mod pattern;

use super::regexp::{self, is_regexp};
use super::{Wrapper, iterator, relative_index, unwrap_primitive};
use crate::object::{Property, new_string_object};
use crate::shape::Attrs;
use crate::string::StringBuilder;
use crate::{Args, Context, JsResult, JsString, Value};

pub(super) fn install(ctx: &mut Context) {
    let realm = ctx.realm();
    let intrinsics = realm.intrinsics();
    // `String.prototype` es a su vez un objeto `String` vacío.
    intrinsics.string_prototype.set_data(Wrapper(Value::String(JsString::empty())));
    ctx.define(&intrinsics.string_prototype).property("length", Property::data(0, Attrs::NONE));
    ctx.install_constructor(&intrinsics.string, &intrinsics.string_prototype, "String", 1, construct);
    ctx.define(&intrinsics.string)
        .method("fromCharCode", 1, from_char_code)
        .method("fromCodePoint", 1, from_code_point)
        .method("raw", 1, raw);
    let names = ctx.names();
    ctx.define(&intrinsics.string_prototype)
        .method("anchor", 1, |ctx, this, args| html(ctx, this, "anchor", "a", Some(("name", args.arg(0)))))
        .method("at", 1, at)
        .method("big", 0, |ctx, this, _| html(ctx, this, "big", "big", None))
        .method("blink", 0, |ctx, this, _| html(ctx, this, "blink", "blink", None))
        .method("bold", 0, |ctx, this, _| html(ctx, this, "bold", "b", None))
        .method("charAt", 1, |ctx, this, args| {
            let unit = unit_at(ctx, this, args, "charAt")?;
            Ok(Value::String(unit.map_or_else(JsString::empty, JsString::from_unit)))
        })
        .method("charCodeAt", 1, |ctx, this, args| {
            let unit = unit_at(ctx, this, args, "charCodeAt")?;
            Ok(unit.map_or(Value::Number(f64::NAN), |unit| Value::Int(i32::from(unit))))
        })
        .method("codePointAt", 1, |ctx, this, args| {
            let text = receiver(ctx, this, "codePointAt")?;
            let at = position(ctx, args.arg(0))?;
            let point = at.and_then(|at| text.view().code_point_at(at));
            Ok(point.map_or(Value::Undefined, |(point, _)| Value::from(point)))
        })
        .method("concat", 1, |ctx, this, args| {
            let mut text = receiver(ctx, this, "concat")?;
            for arg in args {
                let next = arg.to_js_string(ctx)?;
                text = concat(ctx, &text, &next)?;
            }
            Ok(Value::String(text))
        })
        .method("endsWith", 1, |ctx, this, args| {
            let text = receiver(ctx, this, "endsWith")?;
            let wanted = plain_text(ctx, args.arg(0), "endsWith")?;
            let end = match args.arg(1) {
                Value::Undefined => text.len(),
                end => clamp(end.to_integer(ctx)?, text.len()),
            };
            let found = end.checked_sub(wanted.len()).is_some_and(|at| text.view().starts_with_at(wanted.view(), at));
            Ok(Value::Bool(found))
        })
        .method("fontcolor", 1, |ctx, this, args| html(ctx, this, "fontcolor", "font", Some(("color", args.arg(0)))))
        .method("fontsize", 1, |ctx, this, args| html(ctx, this, "fontsize", "font", Some(("size", args.arg(0)))))
        .method("fixed", 0, |ctx, this, _| html(ctx, this, "fixed", "tt", None))
        .method("includes", 1, |ctx, this, args| {
            let text = receiver(ctx, this, "includes")?;
            let wanted = plain_text(ctx, args.arg(0), "includes")?;
            let from = clamp(args.arg(1).to_integer(ctx)?, text.len());
            Ok(Value::Bool(text.index_of(&wanted, from).is_some()))
        })
        .method("indexOf", 1, |ctx, this, args| {
            let text = receiver(ctx, this, "indexOf")?;
            let wanted = args.arg(0).to_js_string(ctx)?;
            let from = clamp(args.arg(1).to_integer(ctx)?, text.len());
            Ok(text.index_of(&wanted, from).map_or(Value::Int(-1), Value::from))
        })
        .method("isWellFormed", 0, |ctx, this, _| {
            let text = receiver(ctx, this, "isWellFormed")?;
            Ok(Value::Bool(text.view().code_points().all(|point| !is_surrogate(point))))
        })
        .method("italics", 0, |ctx, this, _| html(ctx, this, "italics", "i", None))
        .method("lastIndexOf", 1, last_index_of)
        .method("link", 1, |ctx, this, args| html(ctx, this, "link", "a", Some(("href", args.arg(0)))))
        .method("localeCompare", 1, |ctx, this, args| {
            let text = receiver(ctx, this, "localeCompare")?;
            let other = args.arg(0).to_js_string(ctx)?;
            super::locale::compare(ctx, &text, &other, args.arg(1), args.arg(2))
        })
        .method("match", 1, |ctx, this, args| {
            if pattern::is_direct(ctx, this, args) {
                return regexp::match_(ctx, args.arg(0), std::slice::from_ref(this));
            }
            let key = ctx.names().symbol_match.clone();
            pattern::delegate(ctx, this, args, "match", &key, "")
        })
        .method("matchAll", 1, pattern::match_all)
        .method("normalize", 0, case::normalize)
        .method("padEnd", 1, |ctx, this, args| pad(ctx, this, args, "padEnd", false))
        .method("padStart", 1, |ctx, this, args| pad(ctx, this, args, "padStart", true))
        .method("repeat", 1, repeat)
        .method("replace", 2, pattern::replace)
        .method("replaceAll", 2, pattern::replace_all)
        .method("search", 1, |ctx, this, args| {
            if pattern::is_direct(ctx, this, args) {
                return regexp::search(ctx, args.arg(0), std::slice::from_ref(this));
            }
            let key = ctx.names().symbol_search.clone();
            pattern::delegate(ctx, this, args, "search", &key, "")
        })
        .method("slice", 2, |ctx, this, args| {
            let text = receiver(ctx, this, "slice")?;
            let length = text.len() as u64;
            let start = relative_index(ctx, args.arg(0), length, 0)?;
            let end = relative_index(ctx, args.arg(1), length, length)?;
            Ok(Value::String(text.substring(start as usize, end.max(start) as usize)))
        })
        .method("small", 0, |ctx, this, _| html(ctx, this, "small", "small", None))
        .method("split", 2, pattern::split)
        .method("strike", 0, |ctx, this, _| html(ctx, this, "strike", "strike", None))
        .method("sub", 0, |ctx, this, _| html(ctx, this, "sub", "sub", None))
        .method("substr", 2, |ctx, this, args| {
            let text = receiver(ctx, this, "substr")?;
            let start = relative_index(ctx, args.arg(0), text.len() as u64, 0)? as usize;
            let count = match args.arg(1) {
                Value::Undefined => text.len(),
                count => clamp(count.to_integer(ctx)?, text.len()),
            };
            Ok(Value::String(text.substring(start, (start + count).min(text.len()))))
        })
        .method("substring", 2, |ctx, this, args| {
            let text = receiver(ctx, this, "substring")?;
            let start = clamp(args.arg(0).to_integer(ctx)?, text.len());
            let end = match args.arg(1) {
                Value::Undefined => text.len(),
                end => clamp(end.to_integer(ctx)?, text.len()),
            };
            Ok(Value::String(text.substring(start.min(end), start.max(end))))
        })
        .method("sup", 0, |ctx, this, _| html(ctx, this, "sup", "sup", None))
        .method("startsWith", 1, |ctx, this, args| {
            let text = receiver(ctx, this, "startsWith")?;
            let wanted = plain_text(ctx, args.arg(0), "startsWith")?;
            let at = clamp(args.arg(1).to_integer(ctx)?, text.len());
            Ok(Value::Bool(text.view().starts_with_at(wanted.view(), at)))
        })
        .method("toString", 0, |ctx, this, _| this_string(ctx, this, "toString"))
        .method("toWellFormed", 0, |ctx, this, _| {
            let text = receiver(ctx, this, "toWellFormed")?;
            let mut out = StringBuilder::with_capacity(text.len());
            for point in text.view().code_points() {
                out.push_code_point(if is_surrogate(point) { 0xfffd } else { point });
            }
            ctx.finish_string(out).map(Value::String)
        })
        .method("trim", 0, |ctx, this, _| trim(ctx, this, "trim", true, true))
        .method("trimStart", 0, |ctx, this, _| trim(ctx, this, "trimLeft", true, false))
        .alias("trimLeft", "trimStart")
        .method("trimEnd", 0, |ctx, this, _| trim(ctx, this, "trimRight", false, true))
        .alias("trimRight", "trimEnd")
        .method("toLocaleLowerCase", 0, |ctx, this, args| case::convert_in_language(ctx, this, args, false))
        .method("toLocaleUpperCase", 0, |ctx, this, args| case::convert_in_language(ctx, this, args, true))
        .method("toLowerCase", 0, |ctx, this, _| case::convert(ctx, this, "toLowerCase", false))
        .method("toUpperCase", 0, |ctx, this, _| case::convert(ctx, this, "toUpperCase", true))
        .method("valueOf", 0, |ctx, this, _| this_string(ctx, this, "valueOf"))
        .method(&names.symbol_iterator, 0, |ctx, this, _| {
            if this.is_nullish() {
                return Err(ctx.type_error("String.prototype[Symbol.iterator] called on null or undefined"));
            }
            let text = this.to_js_string(ctx)?;
            Ok(iterator::iterate_string(ctx, text))
        });
}

fn construct(ctx: &mut Context, _: &Value, args: &[Value]) -> JsResult {
    let is_new = ctx.new_target().is_some();
    let text = match args.first() {
        None => JsString::empty(),
        // `String(símbolo)` es la única conversión de un símbolo que no falla.
        Some(Value::Symbol(symbol)) if !is_new => JsString::new(&symbol.to_string()),
        Some(value) => value.to_js_string(ctx)?,
    };
    if !is_new {
        return Ok(Value::String(text));
    }
    let proto = ctx.prototype_of_new(|i| &i.string_prototype)?;
    Ok(Value::Object(new_string_object(ctx, text, &proto)))
}

/// `this` como texto.
fn receiver(ctx: &mut Context, this: &Value, method: &str) -> JsResult<JsString> {
    match this {
        Value::String(text) => Ok(text.clone()),
        Value::Undefined | Value::Null => {
            Err(ctx.type_error(format!("String.prototype.{method} called on null or undefined")))
        }
        _ => this.to_js_string(ctx),
    }
}

/// `this`, si es una cadena o un objeto `String`.
fn this_string(ctx: &mut Context, this: &Value, method: &str) -> JsResult {
    match unwrap_primitive(this) {
        value @ Value::String(_) => Ok(value),
        _ => Err(ctx.type_error(format!("String.prototype.{method} requires that 'this' be a String"))),
    }
}

fn clamp(n: f64, max: usize) -> usize {
    n.clamp(0.0, max as f64) as usize
}

fn is_surrogate(point: u32) -> bool {
    (0xd800..0xe000).contains(&point)
}

/// Un índice que puede estar fuera.
fn position(ctx: &mut Context, value: &Value) -> JsResult<Option<usize>> {
    let n = value.to_integer(ctx)?;
    Ok((0.0..JsString::MAX_LENGTH as f64).contains(&n).then_some(n as usize))
}

fn unit_at(ctx: &mut Context, this: &Value, args: &[Value], method: &str) -> JsResult<Option<u16>> {
    let text = receiver(ctx, this, method)?;
    let at = position(ctx, args.arg(0))?;
    Ok(at.and_then(|at| text.unit(at)))
}

fn concat(ctx: &mut Context, a: &JsString, b: &JsString) -> JsResult<JsString> {
    a.concat(b).ok_or_else(|| ctx.string_too_long())
}

/// El texto que se busca, que no puede ser una expresión regular: así se reservó para el futuro lo que significaría.
fn plain_text(ctx: &mut Context, value: &Value, method: &str) -> JsResult<JsString> {
    if is_regexp(ctx, value)? {
        let message = format!("First argument to String.prototype.{method} must not be a regular expression");
        return Err(ctx.type_error(message));
    }
    value.to_js_string(ctx)
}

fn from_char_code(ctx: &mut Context, _: &Value, args: &[Value]) -> JsResult {
    if let [only] = args {
        return Ok(Value::String(JsString::from_unit(only.to_uint32(ctx)? as u16)));
    }
    let mut out = StringBuilder::with_capacity(args.len());
    for arg in args {
        out.push_unit(arg.to_uint32(ctx)? as u16);
    }
    ctx.finish_string(out).map(Value::String)
}

fn from_code_point(ctx: &mut Context, _: &Value, args: &[Value]) -> JsResult {
    let mut out = StringBuilder::with_capacity(args.len());
    for arg in args {
        let n = arg.to_number(ctx)?;
        if n.trunc() != n || !(0.0..=1_114_111.0).contains(&n) {
            let n = Value::number(n).primitive_to_string();
            return Err(ctx.range_error(format!("Invalid code point {n}")));
        }
        out.push_code_point(n as u32);
    }
    ctx.finish_string(out).map(Value::String)
}

fn raw(ctx: &mut Context, _: &Value, args: &[Value]) -> JsResult {
    let template = args.arg(0).to_object(ctx)?;
    let key = ctx.names().raw.clone();
    let pieces = template.get(ctx, &key)?.to_object(ctx)?;
    let count = ctx.length_of(&pieces)?;
    let mut out = StringBuilder::new();
    for index in 0..count {
        ctx.tick()?;
        if out.is_full() {
            break;
        }
        if index > 0
            && let Some(value) = args.get(index as usize)
        {
            out.push_js(&value.to_js_string(ctx)?);
        }
        out.push_js(&pieces.get(ctx, index)?.to_js_string(ctx)?);
    }
    ctx.finish_string(out).map(Value::String)
}

fn at(ctx: &mut Context, this: &Value, args: &[Value]) -> JsResult {
    let text = receiver(ctx, this, "at")?;
    let index = args.arg(0).to_integer(ctx)?;
    let index = if index < 0.0 { text.len() as f64 + index } else { index };
    let in_range = (0.0..text.len() as f64).contains(&index);
    let unit = if in_range { text.unit(index as usize) } else { None };
    Ok(unit.map_or(Value::Undefined, |unit| Value::String(JsString::from_unit(unit))))
}

fn last_index_of(ctx: &mut Context, this: &Value, args: &[Value]) -> JsResult {
    let text = receiver(ctx, this, "lastIndexOf")?;
    let wanted = args.arg(0).to_js_string(ctx)?;
    let from = args.arg(1).to_number(ctx)?;
    let from = if from.is_nan() { text.len() } else { clamp(from, text.len()) };
    Ok(text.view().rfind(wanted.view(), from).map_or(Value::Int(-1), Value::from))
}

/// `texto` repetido `count` veces. Se hace doblando con cuerdas, que no copian: repetir un texto muchas veces no pide la
/// memoria hasta que alguien lo lee.
fn repeated(ctx: &mut Context, text: &JsString, count: usize) -> JsResult<JsString> {
    if text.len().checked_mul(count).is_none_or(|length| length > JsString::MAX_LENGTH) {
        return Err(ctx.string_too_long());
    }
    let mut result = JsString::empty();
    let mut power = text.clone();
    let mut left = count;
    while left > 0 {
        if left & 1 == 1 {
            result = concat(ctx, &result, &power)?;
        }
        left >>= 1;
        if left > 0 {
            power = concat(ctx, &power, &power)?;
        }
    }
    Ok(result)
}

fn repeat(ctx: &mut Context, this: &Value, args: &[Value]) -> JsResult {
    let text = receiver(ctx, this, "repeat")?;
    let count = args.arg(0).to_integer(ctx)?;
    if !(0.0..f64::INFINITY).contains(&count) {
        let given = ctx.describe(args.arg(0));
        return Err(ctx.range_error(format!("Invalid count value: {given}")));
    }
    if text.is_empty() {
        return Ok(Value::String(text));
    }
    let count = count.min(JsString::MAX_LENGTH as f64 + 1.0) as usize;
    repeated(ctx, &text, count).map(Value::String)
}

fn pad(ctx: &mut Context, this: &Value, args: &[Value], method: &str, at_start: bool) -> JsResult {
    let text = receiver(ctx, this, method)?;
    let length = args.arg(0).to_length(ctx)?;
    if length <= text.len() as u64 {
        return Ok(Value::String(text));
    }
    let filler = match args.arg(1) {
        Value::Undefined => JsString::from_latin1(b" "),
        filler => filler.to_js_string(ctx)?,
    };
    if filler.is_empty() {
        return Ok(Value::String(text));
    }
    if length > JsString::MAX_LENGTH as u64 {
        return Err(ctx.string_too_long());
    }
    let missing = length as usize - text.len();
    let whole = repeated(ctx, &filler, missing / filler.len())?;
    let padding = concat(ctx, &whole, &filler.substring(0, missing % filler.len()))?;
    let result = if at_start { concat(ctx, &padding, &text) } else { concat(ctx, &text, &padding) };
    result.map(Value::String)
}

fn trim(ctx: &mut Context, this: &Value, method: &str, start: bool, end: bool) -> JsResult {
    let text = receiver(ctx, this, method)?;
    let trimmed = text.view().trim(start, end);
    if trimmed.len() == text.len() {
        return Ok(Value::String(text));
    }
    Ok(Value::String(JsString::from_view(trimmed)))
}

/// Los métodos del anexo B que envuelven el texto en una etiqueta.
fn html(ctx: &mut Context, this: &Value, method: &str, tag: &str, attribute: Option<(&str, &Value)>) -> JsResult {
    let text = receiver(ctx, this, method)?;
    let mut out = StringBuilder::with_capacity(text.len() + 16);
    out.push_str(&format!("<{tag}"));
    if let Some((name, value)) = attribute {
        let value = value.to_js_string(ctx)?;
        out.push_str(&format!(" {name}=\""));
        for unit in value.view().units() {
            if unit == u16::from(b'"') { out.push_str("&quot;") } else { out.push_unit(unit) }
        }
        out.push_str("\"");
    }
    out.push_str(">");
    out.push_js(&text);
    out.push_str(&format!("</{tag}>"));
    ctx.finish_string(out).map(Value::String)
}
