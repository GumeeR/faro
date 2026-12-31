//! El objeto global: `globalThis`, `parseInt`, `encodeURIComponent`, `queueMicrotask`…

use crate::jobs::Job;
use crate::number;
use crate::object::Property;
use crate::shape::Attrs;
use crate::string::{StrView, StringBuilder};
use crate::{Args, Context, JsResult, JsString, Value};

/// Caracteres que `encodeURIComponent` deja como están, además de letras y cifras.
const UNRESERVED: &str = "-_.!~*'()";
/// Los que además deja `encodeURI`: los que separan las partes de una URL.
const RESERVED: &str = ";/?:@&=+$,#";

pub(super) fn install(ctx: &mut Context) {
    let realm = ctx.realm();
    let intrinsics = realm.intrinsics();
    let global = realm.global().clone();
    ctx.publish("globalThis", realm.global_this());
    for (name, value) in
        [("Infinity", Value::Number(f64::INFINITY)), ("NaN", Value::Number(f64::NAN)), ("undefined", Value::Undefined)]
    {
        global.put_own(&ctx.heap().key_from_str(name), Property::data(value, Attrs::NONE));
    }
    ctx.define(&global)
        .intrinsic("eval", &intrinsics.eval, 1, |ctx, _, args| ctx.indirect_eval(args.arg(0)))
        .method("isFinite", 1, |ctx, _, args| Ok(Value::Bool(args.arg(0).to_number(ctx)?.is_finite())))
        .method("isNaN", 1, |ctx, _, args| Ok(Value::Bool(args.arg(0).to_number(ctx)?.is_nan())))
        .method("parseFloat", 1, |ctx, _, args| {
            let text = args.arg(0).to_js_string(ctx)?;
            Ok(Value::number(number::parse_float(text.view())))
        })
        .method("parseInt", 2, |ctx, _, args| {
            // `parseInt` de un entero es lo corriente, y no hace falta escribirlo para volver a leerlo.
            if let (Value::Int(n), None) = (args.arg(0), args.get(1)) {
                return Ok(Value::Int(*n));
            }
            let text = args.arg(0).to_js_string(ctx)?;
            let radix = args.arg(1).to_int32(ctx)?;
            Ok(Value::number(number::parse_int(text.view(), radix)))
        })
        .method("decodeURI", 1, |ctx, _, args| decode(ctx, args.arg(0), RESERVED))
        .method("decodeURIComponent", 1, |ctx, _, args| decode(ctx, args.arg(0), ""))
        .method("encodeURI", 1, |ctx, _, args| encode(ctx, args.arg(0), RESERVED))
        .method("encodeURIComponent", 1, |ctx, _, args| encode(ctx, args.arg(0), ""))
        .method("escape", 1, escape)
        .method("unescape", 1, unescape)
        // Esta es de la web, no del lenguaje: de ahí los atributos y los mensajes.
        .attrs(Attrs::ALL)
        .method("queueMicrotask", 1, |ctx, _, args| {
            let Some(callback) = args.arg(0).as_callable().cloned() else {
                let problem = match args {
                    [] => "1 argument required, but only 0 present.",
                    _ => "parameter 1 is not of type 'Function'.",
                };
                return Err(ctx.type_error(format!("Failed to execute 'queueMicrotask' on 'Window': {problem}")));
            };
            let realm = ctx.realm();
            ctx.jobs.push(Job::Callback(callback), realm);
            Ok(Value::Undefined)
        });
    // `Number.parseFloat` y las globales son la misma función.
    for name in ["parseFloat", "parseInt"] {
        if let Some(property) = global.own(&ctx.heap().key_from_str(name)) {
            ctx.define(&intrinsics.number).property(name, property);
        }
    }
}

fn encode(ctx: &mut Context, value: &Value, also: &str) -> JsResult {
    let text = value.to_js_string(ctx)?;
    let mut out = StringBuilder::with_capacity(text.len());
    for point in text.view().code_points() {
        let Some(c) = char::from_u32(point) else { return Err(ctx.uri_error("URI malformed")) };
        if c.is_ascii_alphanumeric() || UNRESERVED.contains(c) || also.contains(c) {
            out.push_unit(point as u16);
            continue;
        }
        for byte in c.encode_utf8(&mut [0; 4]).bytes() {
            out.push_str(&format!("%{byte:02X}"));
        }
    }
    ctx.finish_string(out).map(Value::String)
}

/// El byte de `%XX` que empieza en `at`.
fn escaped_byte(text: StrView<'_>, at: usize) -> Option<u8> {
    let digit = |at| char::from_u32(u32::from(text.get(at)?))?.to_digit(16);
    if text.get(at)? != u16::from(b'%') {
        return None;
    }
    Some((digit(at + 1)? * 16 + digit(at + 2)?) as u8)
}

fn decode(ctx: &mut Context, value: &Value, keep: &str) -> JsResult {
    let text = value.to_js_string(ctx)?;
    let view = text.view();
    let mut out = StringBuilder::with_capacity(text.len());
    let mut at = 0;
    while let Some(unit) = view.get(at) {
        if unit != u16::from(b'%') {
            out.push_unit(unit);
            at += 1;
            continue;
        }
        let decoded = escaped_byte(view, at).and_then(|first| {
            let count = match first {
                0..0x80 => 1,
                0xc2..0xe0 => 2,
                0xe0..0xf0 => 3,
                0xf0..0xf5 => 4,
                _ => return None,
            };
            let mut bytes = [first, 0, 0, 0];
            for (i, byte) in bytes.iter_mut().enumerate().take(count).skip(1) {
                *byte = escaped_byte(view, at + 3 * i)?;
            }
            // `from_utf8` rechaza las formas demasiado largas y los sustitutos, como pide la norma.
            let c = std::str::from_utf8(&bytes[..count]).ok()?.chars().next()?;
            Some((c, 3 * count))
        });
        let Some((c, length)) = decoded else { return Err(ctx.uri_error("URI malformed")) };
        if keep.contains(c) {
            out.push_view(view.slice(at, at + length));
        } else {
            out.push_code_point(u32::from(c));
        }
        at += length;
    }
    ctx.finish_string(out).map(Value::String)
}

/// `escape`, del anexo B.
fn escape(ctx: &mut Context, _: &Value, args: &[Value]) -> JsResult {
    let text = args.arg(0).to_js_string(ctx)?;
    let mut out = StringBuilder::with_capacity(text.len());
    for unit in text.view().units() {
        let c = char::from_u32(u32::from(unit)).unwrap_or('\u{fffd}');
        if c.is_ascii_alphanumeric() || "@*_+-./".contains(c) {
            out.push_unit(unit);
        } else if unit < 256 {
            out.push_str(&format!("%{unit:02X}"));
        } else {
            out.push_str(&format!("%u{unit:04X}"));
        }
    }
    ctx.finish_string(out).map(Value::String)
}

/// `unescape`, del anexo B.
fn unescape(ctx: &mut Context, _: &Value, args: &[Value]) -> JsResult {
    let text: JsString = args.arg(0).to_js_string(ctx)?;
    let view = text.view();
    let hex = |from: usize, count: usize| {
        (from..from + count).try_fold(0, |total: u16, at| {
            let digit = char::from_u32(u32::from(view.get(at)?))?.to_digit(16)?;
            Some(total * 16 + digit as u16)
        })
    };
    let mut out = StringBuilder::with_capacity(text.len());
    let mut at = 0;
    while let Some(unit) = view.get(at) {
        let escaped = if unit != u16::from(b'%') {
            None
        } else if view.get(at + 1) == Some(u16::from(b'u')) {
            hex(at + 2, 4).map(|unit| (unit, 6))
        } else {
            hex(at + 1, 2).map(|unit| (unit, 3))
        };
        let (unit, length) = escaped.unwrap_or((unit, 1));
        out.push_unit(unit);
        at += length;
    }
    ctx.finish_string(out).map(Value::String)
}
