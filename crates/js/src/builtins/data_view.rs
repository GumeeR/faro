//! `DataView`: leer y escribir números de cualquier tipo en cualquier octeto, con el orden que se pida.

use crate::binary::{BufferData, DataViewData, ElementType, View};
use crate::{Args, Context, JsResult, NativeFn, Value};

pub(super) fn install(ctx: &mut Context) {
    let realm = ctx.realm();
    let i = realm.intrinsics();
    ctx.install_constructor(&i.data_view, &i.data_view_prototype, "DataView", 1, construct);
    ctx.define(&i.data_view_prototype)
        .getter("buffer", |ctx, this, _| {
            let data = ctx.this_data::<DataViewData>(this, "get DataView.prototype.buffer")?;
            Ok(Value::from(data.0.buffer()))
        })
        .getter("byteLength", |ctx, this, _| Ok(Value::from(bounds(ctx, this, "get DataView.prototype.byteLength")?.1)))
        .getter("byteOffset", |ctx, this, _| {
            Ok(Value::from(bounds(ctx, this, "get DataView.prototype.byteOffset")?.0))
        });
    // El número es el puesto del tipo en `ElementType::ALL`.
    let accessors: [(NativeFn, NativeFn, usize); 11] = [
        (get::<1>, set::<1>, 1),
        (get::<0>, set::<0>, 0),
        (get::<3>, set::<3>, 3),
        (get::<2>, set::<2>, 2),
        (get::<5>, set::<5>, 5),
        (get::<4>, set::<4>, 4),
        (get::<11>, set::<11>, 11),
        (get::<9>, set::<9>, 9),
        (get::<10>, set::<10>, 10),
        (get::<7>, set::<7>, 7),
        (get::<6>, set::<6>, 6),
    ];
    for (get, set, element) in accessors {
        let name = ElementType::ALL[element].name();
        ctx.define(&i.data_view_prototype).method(format!("get{name}").as_str(), 1, get).method(
            format!("set{name}").as_str(),
            2,
            set,
        );
    }
    ctx.define(&i.data_view_prototype).tag("DataView");
}

fn construct(ctx: &mut Context, _: &Value, args: &[Value]) -> JsResult {
    ctx.require_new("DataView")?;
    let buffer = args.arg(0).as_object();
    let Some((buffer, data)) = buffer.and_then(|buffer| Some((buffer, buffer.data::<BufferData>()?))) else {
        return Err(ctx.type_error("First argument to DataView constructor must be an ArrayBuffer"));
    };
    let outside = |ctx: &mut Context, offset: &Value| {
        let offset = ctx.describe(offset);
        Err(ctx.range_error(format!("Start offset {offset} is outside the bounds of the buffer")))
    };
    let too_long = |ctx: &mut Context, length: &Value| {
        let length = ctx.describe(length);
        Err(ctx.range_error(format!("Invalid DataView length {length}")))
    };
    let offset = args.arg(1);
    let index = Value::number(offset.to_integer(ctx)?);
    let Ok(start) = index.to_index(ctx, "offset") else { return outside(ctx, offset) };
    let check = |ctx: &mut Context| match data.is_detached() {
        true => Err(ctx.type_error("Cannot perform DataView constructor on a detached ArrayBuffer")),
        false => Ok(data.len() as u64),
    };
    let total = check(ctx)?;
    if start > total {
        return outside(ctx, &index);
    }
    let length = match args.arg(2) {
        Value::Undefined if data.max_length().is_some() => None,
        Value::Undefined => Some(total - start),
        given => {
            let length = Value::number(given.to_integer(ctx)?);
            match length.to_index(ctx, "length") {
                Ok(length) if start.saturating_add(length) <= total => Some(length),
                _ => return too_long(ctx, given),
            }
        }
    };
    let proto = ctx.prototype_of_new(|i| &i.data_view_prototype)?;
    // Al leer el prototipo se ha podido ejecutar cualquier cosa.
    let total = check(ctx)?;
    if start > total {
        return outside(ctx, &index);
    }
    if let Some(length) = length
        && start + length > total
    {
        // V8 ya no se acuerda de cuál era.
        return too_long(ctx, &Value::Undefined);
    }
    let length = length.map(|length| length as usize);
    let view = View::new(buffer, ElementType::Uint8, start as usize, length).expect("ya se ha visto que es un búfer");
    Ok(Value::Object(ctx.new_object_with(&proto, DataViewData(view))))
}

/// Dónde empieza y cuántos octetos tiene.
fn bounds(ctx: &mut Context, this: &Value, method: &str) -> JsResult<(usize, usize)> {
    let data = ctx.this_data::<DataViewData>(this, method)?;
    match data.0.len() {
        Some(length) => Ok((data.0.offset(), length)),
        None => Err(ctx.type_error(format!("Cannot perform {method} on a detached or out-of-bounds ArrayBuffer"))),
    }
}

/// Lo que se da al revés de como se guarda: por defecto, el octeto más significativo va delante.
fn swap(element: ElementType, bits: u64, is_little: bool) -> u64 {
    if is_little { bits } else { bits.swap_bytes() >> (64 - 8 * element.size()) }
}

const OUTSIDE: &str = "Offset is outside the bounds of the DataView";

/// El octeto que se pide. Que quepa se mira después, porque convertir los demás argumentos puede cambiar el búfer.
fn index(ctx: &mut Context, value: &Value) -> JsResult<u64> {
    let index = Value::number(value.to_integer(ctx)?);
    index.to_index(ctx, "").map_err(|_| ctx.range_error(OUTSIDE))
}

/// Comprueba que hay sitio y dice en qué octeto de la vista empieza.
fn locate(ctx: &mut Context, this: &Value, method: &str, index: u64, size: usize) -> JsResult<usize> {
    let (_, length) = bounds(ctx, this, method)?;
    match index.checked_add(size as u64) {
        Some(end) if end <= length as u64 => Ok(index as usize),
        _ => Err(ctx.range_error(OUTSIDE)),
    }
}

fn get<const T: usize>(ctx: &mut Context, this: &Value, args: &[Value]) -> JsResult {
    let element = ElementType::ALL[T];
    if let Some(data) = this.as_object().and_then(crate::Object::data::<DataViewData>)
        && let Value::Int(at @ 0..) = args.arg(0)
        && let Some(bits) = element.load_bits(&data.0.part(0, usize::MAX), *at as usize)
    {
        return Ok(element.decode(swap(element, bits, args.arg(1).to_boolean())));
    }
    let method = format!("DataView.prototype.get{}", element.name());
    let data = ctx.this_data::<DataViewData>(this, &method)?;
    let index = index(ctx, args.arg(0))?;
    let at = locate(ctx, this, &method, index, element.size())?;
    let bits = element.load_bits(&data.0.part(0, usize::MAX), at).unwrap_or(0);
    Ok(element.decode(swap(element, bits, args.arg(1).to_boolean())))
}

fn set<const T: usize>(ctx: &mut Context, this: &Value, args: &[Value]) -> JsResult {
    let element = ElementType::ALL[T];
    let is_little = args.arg(2).to_boolean();
    if let Some(data) = this.as_object().and_then(crate::Object::data::<DataViewData>)
        && let Value::Int(at @ 0..) = args.arg(0)
        && let Some(bits) = element.encode_plain(args.arg(1))
        && element.store_bits(&mut data.0.part_mut(0, usize::MAX), *at as usize, swap(element, bits, is_little))
    {
        return Ok(Value::Undefined);
    }
    let method = format!("DataView.prototype.set{}", element.name());
    let data = ctx.this_data::<DataViewData>(this, &method)?;
    let index = index(ctx, args.arg(0))?;
    let bits = element.encode(ctx, args.arg(1))?;
    let at = locate(ctx, this, &method, index, element.size())?;
    element.store_bits(&mut data.0.part_mut(0, usize::MAX), at, swap(element, bits, is_little));
    Ok(Value::Undefined)
}
