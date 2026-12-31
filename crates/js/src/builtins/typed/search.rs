//! Los métodos que solo miran.

use super::receiver;
use crate::binary::View;
use crate::builtins::relative_index;
use crate::string::StringBuilder;
use crate::{Args, Context, JsResult, JsString, Value};

pub(super) fn at(ctx: &mut Context, this: &Value, args: &[Value]) -> JsResult {
    let (_, view, length) = receiver(ctx, this, "at")?;
    let index = args.arg(0).to_integer(ctx)?;
    let index = if index < 0.0 { length as f64 + index } else { index };
    Ok(if index < 0.0 || index >= length as f64 { Value::Undefined } else { view.get(index as usize) })
}

/// El primer elemento entre dos que es exactamente `wanted`, contando desde un lado o desde el otro.
fn find(view: &View, start: usize, end: usize, wanted: &Value, from_end: bool) -> Option<usize> {
    let element = view.element();
    let bits = element.encode_plain(wanted)?;
    // Al guardarlo se ha podido redondear o recortar, y entonces no puede haber ninguno igual.
    if !element.decode(bits).strict_equals(wanted) {
        return None;
    }
    let bytes = view.part(start, end);
    let is_zero = wanted.as_number() == Some(0.0);
    let is_equal = |item: &[u8]| {
        element.load_bits(item, 0) == Some(bits)
            // Hay dos ceros, y son iguales.
            || (is_zero && element.is_float() && element.load(item, 0).map(Value::from).is_some_and(|n| !n.to_boolean() && n.strict_equals(wanted)))
    };
    let mut items = bytes.chunks_exact(element.size());
    let found = if from_end { items.rposition(is_equal) } else { items.position(is_equal) };
    found.map(|index| start + index)
}

pub(super) fn index_of(ctx: &mut Context, this: &Value, args: &[Value]) -> JsResult {
    let (_, view, length) = receiver(ctx, this, "indexOf")?;
    if length == 0 {
        return Ok(Value::Int(-1));
    }
    let start = relative_index(ctx, args.arg(1), length as u64, 0)?;
    Ok(find(&view, start as usize, length, args.arg(0), false).map_or(Value::Int(-1), Value::from))
}

pub(super) fn last_index_of(ctx: &mut Context, this: &Value, args: &[Value]) -> JsResult {
    let (_, view, length) = receiver(ctx, this, "lastIndexOf")?;
    if length == 0 {
        return Ok(Value::Int(-1));
    }
    // Aquí un `undefined` explícito es un 0, no «desde el final».
    let end = match args.get(1) {
        None => length,
        Some(from) => match from.to_integer(ctx)? {
            from if from < 0.0 => (length as f64 + from + 1.0).max(0.0) as usize,
            from => (from + 1.0).min(length as f64) as usize,
        },
    };
    Ok(find(&view, 0, end, args.arg(0), true).map_or(Value::Int(-1), Value::from))
}

pub(super) fn includes(ctx: &mut Context, this: &Value, args: &[Value]) -> JsResult {
    let (_, view, length) = receiver(ctx, this, "includes")?;
    if length == 0 {
        return Ok(Value::Bool(false));
    }
    let (wanted, start) = (args.arg(0), relative_index(ctx, args.arg(1), length as u64, 0)? as usize);
    let left = view.len().unwrap_or(0);
    Ok(Value::Bool(match wanted {
        // Los elementos que han desaparecido mientras tanto se leen como `undefined`.
        Value::Undefined => start < length && left < length,
        Value::Number(n) if n.is_nan() => {
            let element = view.element();
            let bytes = view.part(start, length);
            let is_nan = |item: &[u8]| {
                element.load(item, 0).map(Value::from).and_then(|n| n.as_number()).is_some_and(f64::is_nan)
            };
            element.is_float() && bytes.chunks_exact(element.size()).any(is_nan)
        }
        _ => find(&view, start, length, wanted, false).is_some(),
    }))
}

pub(super) fn join(ctx: &mut Context, this: &Value, args: &[Value]) -> JsResult {
    let (_, view, length) = receiver(ctx, this, "join")?;
    let separator = match args.arg(0) {
        Value::Undefined => JsString::from_latin1(b","),
        other => other.to_js_string(ctx)?,
    };
    join_items(ctx, length, &separator, |_, index| Ok(view.get(index)))
}

pub(super) fn to_locale_string(ctx: &mut Context, this: &Value, args: &[Value]) -> JsResult {
    let (_, view, length) = receiver(ctx, this, "toLocaleString")?;
    let key = ctx.heap().key_from_str("toLocaleString");
    let localized = [args.arg(0).clone(), args.arg(1).clone()];
    join_items(ctx, length, &JsString::from_latin1(b","), |ctx, index| {
        let item = view.get(index);
        if item.is_undefined() {
            return Ok(item);
        }
        let method = ctx.get_value(&item, &key)?;
        ctx.callable(&method)?.call(ctx, &item, &localized)
    })
}

/// Une los textos de lo que dé `read` para cada índice. `undefined` no aporta nada.
fn join_items(
    ctx: &mut Context,
    length: usize,
    separator: &JsString,
    mut read: impl FnMut(&mut Context, usize) -> JsResult,
) -> JsResult {
    // Si solo con los separadores ya no cabe, no hace falta mirar los elementos.
    if length.saturating_sub(1).saturating_mul(separator.len()) > JsString::MAX_LENGTH {
        return Err(ctx.string_too_long());
    }
    let mut out = StringBuilder::new();
    for index in 0..length {
        if index > 0 {
            out.push_js(separator);
        }
        if out.is_full() {
            break;
        }
        ctx.tick()?;
        match read(ctx, index)? {
            Value::Undefined => {}
            item => out.push_js(&item.to_js_string(ctx)?),
        }
    }
    ctx.finish_string(out).map(Value::String)
}
