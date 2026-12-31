//! `JSON`.

mod parse;
mod stringify;

pub(crate) use parse::parse;
pub(crate) use stringify::stringify;

use crate::object::{NativeData, Object, Property};
use crate::shape::{Attrs, Integrity};
use crate::string::{StrView, StringBuilder};
use crate::{Args, Context, JsResult, JsString, Value};

/// Lo que da `JSON.rawJSON`: un texto que `stringify` copia tal cual.
pub(crate) struct RawJson(JsString);

crate::no_trace!(RawJson);

impl NativeData for RawJson {
    fn class_name(&self) -> &'static str {
        "RawJSON"
    }
}

pub(super) fn install(ctx: &mut Context) {
    let json = ctx.new_object();
    ctx.define(&json)
        .method("parse", 2, |ctx, _, args| {
            let text = args.arg(0).to_js_string(ctx)?;
            match args.arg(1) {
                Value::Object(reviver) if reviver.is_callable() => parse::revive(ctx, &text, reviver),
                _ => parse(ctx, &text),
            }
        })
        .method("stringify", 3, |ctx, _, args| {
            let text = stringify(ctx, args.arg(0), args.arg(1), args.arg(2))?;
            Ok(Value::from(text))
        })
        .method("rawJSON", 1, raw_json)
        .method("isRawJSON", 1, |_, _, args| {
            Ok(Value::Bool(args.arg(0).as_object().is_some_and(Object::is::<RawJson>)))
        })
        .tag("JSON");
    ctx.publish("JSON", json);
}

fn raw_json(ctx: &mut Context, _: &Value, args: &[Value]) -> JsResult {
    let text = args.arg(0).to_js_string(ctx)?;
    // Tiene que ser el texto de un primitivo, sin blancos alrededor.
    let is_blank = |unit: Option<u16>| matches!(unit, None | Some(0x09 | 0x0a | 0x0d | 0x20));
    if text.unit(0).is_some_and(|first| is_blank(Some(first)) || matches!(first, 0x5b | 0x7b)) {
        return Err(parse::unexpected_start(ctx, &text));
    }
    if is_blank(text.unit(text.len().wrapping_sub(1))) {
        return Err(ctx.syntax_error("Invalid value for JSON.rawJSON"));
    }
    parse(ctx, &text)?;
    let object = ctx.new_object_with_proto(None);
    object.set_data(RawJson(text.clone()));
    let key = ctx.heap().key_from_str("rawJSON");
    object.put_own(&key, Property::data(text, Attrs::ALL));
    object.close(Integrity::Frozen);
    Ok(Value::Object(object))
}

/// `QuoteJSONString`
fn quote(out: &mut StringBuilder, text: &JsString) {
    let view = text.view();
    out.push_byte(b'"');
    let mut copied = 0;
    // Casi ningún texto tiene nada que escapar.
    let mut at = match view {
        StrView::Latin1(bytes) => bytes.iter().position(|&byte| is_special(byte)).unwrap_or(bytes.len()),
        StrView::Utf16(_) => 0,
    };
    while let Some(unit) = view.get(at) {
        let escaped = match unit {
            0x20 | 0x21 | 0x23..=0x5b | 0x5d..=0xd7ff | 0xe000.. => {
                at += 1;
                continue;
            }
            0x22 => "\\\"".to_owned(),
            0x5c => "\\\\".to_owned(),
            0x08 => "\\b".to_owned(),
            0x09 => "\\t".to_owned(),
            0x0a => "\\n".to_owned(),
            0x0c => "\\f".to_owned(),
            0x0d => "\\r".to_owned(),
            // Una pareja de sustitutos bien formada se copia. Uno suelto no se podría guardar en UTF-8.
            0xd800..=0xdbff if matches!(view.get(at + 1), Some(0xdc00..=0xdfff)) => {
                at += 2;
                continue;
            }
            _ => format!("\\u{unit:04x}"),
        };
        out.push_view(view.slice(copied, at));
        out.push_str(&escaped);
        at += 1;
        copied = at;
    }
    out.push_view(view.slice(copied, view.len()));
    out.push_byte(b'"');
}

/// Verdadero si es un carácter que no puede ir tal cual entre comillas.
#[inline]
fn is_special(byte: u8) -> bool {
    byte < 0x20 || byte == b'"' || byte == b'\\'
}
