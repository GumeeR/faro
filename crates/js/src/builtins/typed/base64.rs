//! `Uint8Array` en base 64 y en hexadecimal.

use crate::binary::{ElementType, View};
use crate::{Args, Context, JsResult, JsString, Object, Value};

pub(super) fn install(ctx: &mut Context) {
    let realm = ctx.realm();
    let i = realm.intrinsics();
    ctx.define(&i.uint8_array)
        .method("fromBase64", 1, |ctx, _, args| {
            let text = text(ctx, args.arg(0))?;
            let options = Decoding::read(ctx, args.arg(1))?;
            let decoded = decode_base64(&units(&text), options, usize::MAX);
            finish(ctx, decoded)
        })
        .method("fromHex", 1, |ctx, _, args| {
            let text = text(ctx, args.arg(0))?;
            let decoded = decode_hex(&units(&text), usize::MAX);
            finish(ctx, decoded)
        });
    ctx.define(&i.uint8_array_prototype)
        .method("toBase64", 0, to_base64)
        .method("setFromBase64", 1, |ctx, this, args| {
            let view = receiver(ctx, this, "setFromBase64")?;
            let text = text(ctx, args.arg(0))?;
            let options = Decoding::read(ctx, args.arg(1))?;
            let length = length(ctx, &view, "setFromBase64")?;
            write(ctx, &view, decode_base64(&units(&text), options, length))
        })
        .method("toHex", 0, |ctx, this, _| {
            const DIGITS: &[u8; 16] = b"0123456789abcdef";
            let view = receiver(ctx, this, "toHex")?;
            let length = length(ctx, &view, "toHex")?;
            check_text_length(ctx, length * 2)?;
            let digits = |byte: &u8| [DIGITS[usize::from(byte >> 4)], DIGITS[usize::from(byte & 15)]];
            let text: Vec<u8> = view.part(0, length).iter().flat_map(digits).collect();
            Ok(Value::from(JsString::from_latin1(&text)))
        })
        .method("setFromHex", 1, |ctx, this, args| {
            let view = receiver(ctx, this, "setFromHex")?;
            let text = text(ctx, args.arg(0))?;
            let length = length(ctx, &view, "setFromHex")?;
            write(ctx, &view, decode_hex(&units(&text), length))
        });
}

/// `this`, que tiene que ser un `Uint8Array`.
fn receiver(ctx: &mut Context, this: &Value, method: &str) -> JsResult<View> {
    let view = this.as_object().and_then(Object::owned_view);
    match view.filter(|view| view.element() == ElementType::Uint8) {
        Some(view) => Ok(view),
        None => {
            let what = ctx.describe(this);
            Err(ctx.type_error(format!("Method Uint8Array.prototype.{method} called on incompatible receiver {what}")))
        }
    }
}

fn length(ctx: &mut Context, view: &View, method: &str) -> JsResult<usize> {
    view.len().ok_or_else(|| {
        let message =
            format!("Cannot perform Uint8Array.prototype.{method} on a detached or out-of-bounds ArrayBuffer");
        ctx.type_error(message)
    })
}

fn text(ctx: &mut Context, value: &Value) -> JsResult<JsString> {
    match value {
        Value::String(text) => Ok(text.clone()),
        _ => Err(ctx.type_error("input argument must be a string")),
    }
}

fn check_text_length(ctx: &mut Context, length: usize) -> JsResult<()> {
    if length > JsString::MAX_LENGTH { Err(ctx.string_too_long()) } else { Ok(()) }
}

/// Un texto en octetos. Lo que no cabe en uno no vale en ninguno de los dos formatos, así que da igual cuál sea.
fn units(text: &JsString) -> Vec<u8> {
    text.view().units().map(|unit| u8::try_from(unit).unwrap_or(0)).collect()
}

/// Lo que se ha podido leer de un texto, y el error si se ha parado por uno.
struct Decoded {
    /// Unidades del texto que se han usado.
    read: usize,
    bytes: Vec<u8>,
    error: Option<&'static str>,
}

fn finish(ctx: &mut Context, decoded: Decoded) -> JsResult {
    match decoded.error {
        Some(error) => Err(ctx.syntax_error(error)),
        None => Ok(Value::Object(ctx.new_uint8_array(decoded.bytes))),
    }
}

/// Escribe al principio de un array, también lo que se ha leído antes de un error.
fn write(ctx: &mut Context, view: &View, decoded: Decoded) -> JsResult {
    let written = decoded.bytes.len();
    view.part_mut(0, written).copy_from_slice(&decoded.bytes);
    if let Some(error) = decoded.error {
        return Err(ctx.syntax_error(error));
    }
    let result = ctx.new_object();
    result.set(ctx, "read", Value::from(decoded.read))?;
    result.set(ctx, "written", Value::from(written))?;
    Ok(Value::Object(result))
}

fn decode_hex(text: &[u8], max: usize) -> Decoded {
    const ERROR: Option<&str> = Some("Input string must contain hex characters in even length");
    let mut bytes = Vec::with_capacity((text.len() / 2).min(max));
    if !text.len().is_multiple_of(2) {
        return Decoded { read: 0, bytes, error: ERROR };
    }
    let digit = |unit: u8| char::from(unit).to_digit(16);
    for &[high, low] in text.as_chunks().0.iter().take(max) {
        let (Some(high), Some(low)) = (digit(high), digit(low)) else {
            return Decoded { read: bytes.len() * 2, bytes, error: ERROR };
        };
        bytes.push((high << 4 | low) as u8);
    }
    Decoded { read: bytes.len() * 2, bytes, error: None }
}

/// Qué se hace con un último grupo de menos de cuatro letras.
#[derive(Clone, Copy, PartialEq, Eq)]
enum LastChunk {
    Loose,
    Strict,
    StopBeforePartial,
}

#[derive(Clone, Copy)]
struct Decoding {
    is_url: bool,
    last_chunk: LastChunk,
}

impl Decoding {
    fn read(ctx: &mut Context, options: &Value) -> JsResult<Decoding> {
        let mut decoding = Decoding { is_url: false, last_chunk: LastChunk::Loose };
        let Some(options) = options_object(ctx, options)? else { return Ok(decoding) };
        decoding.is_url = is_url(ctx, &options)?;
        decoding.last_chunk = match option(ctx, &options, "lastChunkHandling")?.as_deref() {
            None | Some("loose") => LastChunk::Loose,
            Some("strict") => LastChunk::Strict,
            Some("stop-before-partial") => LastChunk::StopBeforePartial,
            Some(other) => return Err(ctx.type_error(format!("invalid option {other}"))),
        };
        Ok(decoding)
    }
}

fn options_object(ctx: &mut Context, value: &Value) -> JsResult<Option<Object>> {
    match value {
        Value::Undefined => Ok(None),
        Value::Object(options) => Ok(Some(options.clone())),
        _ => Err(ctx.type_error("invalid_argument")),
    }
}

/// Una opción, que si está tiene que ser un texto: no se convierte.
fn option(ctx: &mut Context, options: &Object, name: &str) -> JsResult<Option<String>> {
    match options.get(ctx, name)? {
        Value::Undefined => Ok(None),
        Value::String(text) => Ok(Some(text.to_std_string())),
        other => {
            let what = ctx.describe(&other);
            Err(ctx.type_error(format!("invalid option {what}")))
        }
    }
}

fn is_url(ctx: &mut Context, options: &Object) -> JsResult<bool> {
    match option(ctx, options, "alphabet")?.as_deref() {
        None | Some("base64") => Ok(false),
        Some("base64url") => Ok(true),
        Some(other) => Err(ctx.type_error(format!("invalid option {other}"))),
    }
}

/// `FromBase64`
fn decode_base64(text: &[u8], options: Decoding, max: usize) -> Decoded {
    const BAD_CHARACTER: Option<&str> = Some("Found a character that cannot be part of a valid base64 string.");
    const INCOMPLETE: Option<&str> =
        Some("The base64 input terminates with a single character, excluding padding (=).");
    const EXTRA_BITS: Option<&str> = Some("The base64 input terminates with non-zero padding bits.");
    let is_space = |unit: u8| matches!(unit, b'\t' | b'\n' | 0x0c | b'\r' | b' ');
    let skip = |at: usize| text[at..].iter().position(|unit| !is_space(*unit)).map_or(text.len(), |n| at + n);
    let is_strict = options.last_chunk == LastChunk::Strict;

    let mut bytes = Vec::with_capacity((text.len() / 4 * 3 + 3).min(max));
    // Hasta dónde se ha usado, los bits del grupo a medias y cuántas letras lleva.
    let (mut read, mut chunk, mut letters) = (0, 0_u32, 0);
    let mut at = 0;
    // Los octetos completos que hay en un grupo de dos o tres letras. Verdadero si sobraban bits que no son cero.
    let finish_chunk = |bytes: &mut Vec<u8>, chunk: u32, letters: u32| {
        let aligned = chunk << (6 * (4 - letters));
        bytes.extend_from_slice(&aligned.to_be_bytes()[1..letters as usize]);
        aligned.to_be_bytes()[letters as usize] != 0
    };
    if max == 0 {
        return Decoded { read, bytes, error: None };
    }
    loop {
        at = skip(at);
        let Some(&unit) = text.get(at) else {
            let error = match options.last_chunk {
                _ if letters == 0 => None,
                LastChunk::StopBeforePartial => return Decoded { read, bytes, error: None },
                LastChunk::Loose if letters > 1 => {
                    finish_chunk(&mut bytes, chunk, letters);
                    None
                }
                _ => INCOMPLETE,
            };
            return Decoded { read: text.len(), bytes, error };
        };
        at += 1;
        if unit == b'=' {
            if letters < 2 {
                return Decoded { read, bytes, error: BAD_CHARACTER };
            }
            at = skip(at);
            if letters == 2 {
                match text.get(at) {
                    None if options.last_chunk == LastChunk::StopBeforePartial => {
                        return Decoded { read, bytes, error: None };
                    }
                    None => return Decoded { read, bytes, error: BAD_CHARACTER },
                    Some(b'=') => at = skip(at + 1),
                    Some(_) => {}
                }
            }
            if at < text.len() {
                return Decoded { read, bytes, error: BAD_CHARACTER };
            }
            let before = bytes.len();
            if finish_chunk(&mut bytes, chunk, letters) && is_strict {
                bytes.truncate(before);
                return Decoded { read, bytes, error: EXTRA_BITS };
            }
            return Decoded { read: text.len(), bytes, error: None };
        }
        let value = match unit {
            b'A'..=b'Z' => unit - b'A',
            b'a'..=b'z' => unit - b'a' + 26,
            b'0'..=b'9' => unit - b'0' + 52,
            b'+' if !options.is_url => 62,
            b'/' if !options.is_url => 63,
            b'-' if options.is_url => 62,
            b'_' if options.is_url => 63,
            _ => return Decoded { read, bytes, error: BAD_CHARACTER },
        };
        // Un grupo que no va a caber entero no se empieza a escribir.
        let left = max - bytes.len();
        if (left == 1 && letters == 2) || (left == 2 && letters == 3) {
            return Decoded { read, bytes, error: None };
        }
        chunk = chunk << 6 | u32::from(value);
        letters += 1;
        if letters == 4 {
            bytes.extend_from_slice(&chunk.to_be_bytes()[1..]);
            (chunk, letters, read) = (0, 0, at);
            if bytes.len() == max {
                return Decoded { read, bytes, error: None };
            }
        }
    }
}

fn to_base64(ctx: &mut Context, this: &Value, args: &[Value]) -> JsResult {
    let view = receiver(ctx, this, "toBase64")?;
    let (mut is_url_alphabet, mut omits_padding) = (false, false);
    if let Some(options) = options_object(ctx, args.arg(0))? {
        is_url_alphabet = is_url(ctx, &options)?;
        omits_padding = options.get(ctx, "omitPadding")?.to_boolean();
    }
    let length = length(ctx, &view, "toBase64")?;
    check_text_length(ctx, length.div_ceil(3) * 4)?;
    let mut alphabet = *b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    if is_url_alphabet {
        alphabet[62..].copy_from_slice(b"-_");
    }
    let mut text = Vec::with_capacity(length.div_ceil(3) * 4);
    for group in view.part(0, length).chunks(3) {
        let byte = |at: usize| u32::from(group.get(at).copied().unwrap_or(0));
        let bits = byte(0) << 16 | byte(1) << 8 | byte(2);
        let letters = [18, 12, 6, 0].map(|shift| alphabet[(bits >> shift & 63) as usize]);
        text.extend_from_slice(&letters[..=group.len()]);
        if !omits_padding {
            text.resize(text.len().next_multiple_of(4), b'=');
        }
    }
    Ok(Value::from(JsString::from_latin1(&text)))
}
