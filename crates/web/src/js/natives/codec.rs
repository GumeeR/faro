//! Comprimir y descomprimir para `CompressionStream` y `DecompressionStream`.

use std::cell::RefCell;

use faro_compress::deflate::Level;
use faro_compress::{Decoder, Encoder, Error, Format};
use faro_js::{NativeData, Reservation};

use super::*;

/// Lo que ocupa cada uno por dentro, para que cuente como memoria de la página: la ventana de DEFLATE y lo que aún no se ha comprimido.
const PACKER_MEMORY: usize = 256 << 10;
const UNPACKER_MEMORY: usize = 64 << 10;

struct Packer {
    encoder: RefCell<Option<Encoder>>,
    _hold: Reservation,
}
faro_js::no_trace!(Packer);
impl NativeData for Packer {
    fn class_name(&self) -> &'static str {
        "Object"
    }
}

struct Unpacker {
    decoder: RefCell<Decoder>,
    _hold: Reservation,
}
faro_js::no_trace!(Unpacker);
impl NativeData for Unpacker {
    fn class_name(&self) -> &'static str {
        "Object"
    }
}

fn format(ctx: &mut Context, args: &[Value]) -> JsResult<Format> {
    Ok(match text(ctx, args, 0)?.as_str() {
        "gzip" => Format::Gzip,
        "deflate" => Format::Zlib,
        _ => Format::Deflate,
    })
}

fn hold(ctx: &mut Context, bytes: usize) -> JsResult<Reservation> {
    match ctx.reserve_memory(bytes) {
        Some(hold) => Ok(hold),
        None => Err(ctx.range_error("Out of memory")),
    }
}

/// Lo que dice Chromium de unos datos que no se pueden descomprimir.
fn explain(error: Error) -> &'static str {
    match error {
        Error::Truncated => "Compressed input was truncated.",
        Error::Trailing => "Junk found after end of compressed data.",
        Error::Header(_) => "The compressed data was not valid: incorrect header check.",
        Error::Checksum { .. } => "The compressed data was not valid: incorrect data check.",
        Error::Data(_) | Error::TooLarge { .. } => "The compressed data was not valid.",
    }
}

pub(super) const CODEC: &[(&str, NativeFn)] = &[
    ("newPacker", |ctx, _, args| {
        let format = format(ctx, args)?;
        let packer =
            Packer { encoder: RefCell::new(Encoder::new(format, Level::Default)), _hold: hold(ctx, PACKER_MEMORY)? };
        let object = ctx.new_object();
        object.set_data(packer);
        Ok(object.into())
    }),
    ("deflate", |ctx, _, args| {
        // (compresor, octetos, o null si ya no hay más): lo que ya se puede mandar
        let input = if args.arg(1).is_nullish() { None } else { Some(bytes_arg(ctx, args, 1)?) };
        let Some(packer) = args.arg(0).as_object().and_then(faro_js::Object::data::<Packer>) else {
            return Ok(Value::Undefined);
        };
        let mut out = Vec::new();
        match input {
            Some(input) => {
                if let Some(encoder) = &mut *packer.encoder.borrow_mut() {
                    encoder.push(&input, &mut out);
                }
            }
            None => {
                if let Some(encoder) = packer.encoder.take() {
                    encoder.finish(&mut out);
                }
            }
        }
        Ok(JsString::from_latin1(&out).into())
    }),
    ("newUnpacker", |ctx, _, args| {
        let format = format(ctx, args)?;
        let unpacker =
            Unpacker { decoder: RefCell::new(Decoder::single(format, u64::MAX)), _hold: hold(ctx, UNPACKER_MEMORY)? };
        let object = ctx.new_object();
        object.set_data(unpacker);
        Ok(object.into())
    }),
    ("inflate", |ctx, _, args| {
        // (descompresor, octetos o null si ya no hay más, cuántos dar): [lo que sale, hay más, qué ha fallado]
        let input = if args.arg(1).is_nullish() { None } else { Some(bytes_arg(ctx, args, 1)?) };
        let most = args.arg(2).to_uint32(ctx)? as usize;
        let Some(unpacker) = args.arg(0).as_object().and_then(faro_js::Object::data::<Unpacker>) else {
            return Ok(Value::Undefined);
        };
        let mut out = Vec::new();
        let mut decoder = unpacker.decoder.borrow_mut();
        let result = match input {
            Some(input) => decoder.push_some(&input, &mut out, most),
            None => decoder.finish().map(|()| false),
        };
        drop(decoder);
        let (has_more, error) = match result {
            Ok(has_more) => (has_more, Value::Null),
            Err(error) => (false, explain(error).into()),
        };
        Ok(ctx.new_array(vec![JsString::from_latin1(&out).into(), has_more.into(), error]).into())
    }),
];
