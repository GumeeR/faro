//! Operadores: la parte lenta de cada uno. Los casos corrientes entre enteros los resuelve el bucle principal.

use std::cmp::Ordering;

use crate::bigint::{BigInt, BigIntError};
use crate::function::NativeCode;
use crate::number::{self, string_to_number, to_int32};
use crate::object::{Kind, Object};
use crate::{Context, Hint, JsResult, JsString, Value};

/// Producto de dos enteros, si es entero. No lo es si se sale de rango o si es `-0`.
#[inline(always)]
pub(super) fn multiply(a: i32, b: i32) -> Option<i32> {
    a.checked_mul(b).filter(|&product| product != 0 || (a >= 0 && b >= 0))
}

/// Cociente de dos enteros, si es entero.
#[inline(always)]
pub(super) fn divide(a: i32, b: i32) -> Option<i32> {
    if a > 0 && b > 0 && a % b == 0 { Some(a / b) } else { None }
}

/// Operadores que solo trabajan con números.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Arith {
    Sub,
    Mul,
    Div,
    Rem,
    Exp,
    BitAnd,
    BitOr,
    BitXor,
    Shl,
    Shr,
    UShr,
}

/// `a + b`
#[inline(never)]
pub(crate) fn add(ctx: &mut Context, a: &Value, b: &Value) -> JsResult {
    if let (Some(a), Some(b)) = (a.as_number(), b.as_number()) {
        return Ok(Value::Number(a + b));
    }
    // Lo corriente con textos: juntar dos, o uno con un número entero.
    match (a, b) {
        (Value::String(a), Value::String(b)) => return concat(ctx, a, b),
        (Value::String(a), Value::Int(n)) => {
            let text = a.concat_latin1(number::write_int(*n, &mut Default::default()));
            return text.map(Value::String).ok_or_else(|| ctx.string_too_long());
        }
        _ => {}
    }
    let a = a.to_primitive(ctx, Hint::Default)?;
    let b = b.to_primitive(ctx, Hint::Default)?;
    if matches!(a, Value::String(_)) || matches!(b, Value::String(_)) {
        let a = a.to_js_string(ctx)?;
        let b = b.to_js_string(ctx)?;
        return concat(ctx, &a, &b);
    }
    match (a.to_numeric(ctx)?, b.to_numeric(ctx)?) {
        (Value::BigInt(a), Value::BigInt(b)) => bigint_result(ctx, a.add(&b)),
        (Value::BigInt(_), _) | (_, Value::BigInt(_)) => Err(mixed_types(ctx)),
        (a, b) => Ok(Value::number(a.to_number(ctx)? + b.to_number(ctx)?)),
    }
}

/// Une dos textos.
pub(crate) fn concat(ctx: &mut Context, a: &JsString, b: &JsString) -> JsResult {
    a.concat(b).map(Value::String).ok_or_else(|| ctx.string_too_long())
}

/// Los demás operadores aritméticos.
#[inline(never)]
pub(crate) fn arith(ctx: &mut Context, op: Arith, a: &Value, b: &Value) -> JsResult {
    let a = a.to_numeric(ctx)?;
    let b = b.to_numeric(ctx)?;
    match (&a, &b) {
        (Value::BigInt(a), Value::BigInt(b)) => bigint_arith(ctx, op, a, b),
        (Value::BigInt(_), _) | (_, Value::BigInt(_)) => Err(mixed_types(ctx)),
        _ => {
            let (a, b) = (a.to_number(ctx)?, b.to_number(ctx)?);
            Ok(number_arith(op, a, b))
        }
    }
}

fn number_arith(op: Arith, a: f64, b: f64) -> Value {
    match op {
        Arith::Sub => Value::Number(a - b),
        Arith::Mul => Value::Number(a * b),
        Arith::Div => Value::number(a / b),
        Arith::Rem => Value::number(remainder(a, b)),
        Arith::Exp => Value::number(power(a, b)),
        Arith::BitAnd => Value::Int(to_int32(a) & to_int32(b)),
        Arith::BitOr => Value::Int(to_int32(a) | to_int32(b)),
        Arith::BitXor => Value::Int(to_int32(a) ^ to_int32(b)),
        Arith::Shl => Value::Int(to_int32(a).wrapping_shl(to_int32(b) as u32)),
        Arith::Shr => Value::Int(to_int32(a).wrapping_shr(to_int32(b) as u32)),
        Arith::UShr => Value::from((to_int32(a) as u32).wrapping_shr(to_int32(b) as u32)),
    }
}

/// `a % b`: el signo es el de `a`, también cuando el resultado es cero.
pub(crate) fn remainder(a: f64, b: f64) -> f64 {
    a % b
}

/// `a ** b`. Se aparta de la potencia de IEEE 754 cuando la base es ±1 y el exponente infinito: JavaScript da `NaN`.
pub(crate) fn power(a: f64, b: f64) -> f64 {
    if b.is_nan() || (a.abs() == 1.0 && b.is_infinite()) {
        return f64::NAN;
    }
    // El cuadrado, que es lo más corriente, sale así redondeado como debe; `powf` puede fallar en la última cifra.
    if b == 2.0 { a * a } else { a.powf(b) }
}

fn bigint_arith(ctx: &mut Context, op: Arith, a: &BigInt, b: &BigInt) -> JsResult {
    let result = match op {
        Arith::Sub => a.sub(b),
        Arith::Mul => a.mul(b),
        Arith::Div => a.div_rem(b).map(|(quotient, _)| quotient),
        Arith::Rem => a.div_rem(b).map(|(_, remainder)| remainder),
        Arith::Exp => a.pow(b),
        Arith::BitAnd => a.and(b),
        Arith::BitOr => a.or(b),
        Arith::BitXor => a.xor(b),
        Arith::Shl => a.shl(b),
        Arith::Shr => a.shr(b),
        Arith::UShr => return Err(ctx.type_error("BigInts have no unsigned right shift, use >> instead")),
    };
    bigint_result(ctx, result)
}

pub(crate) fn bigint_result(ctx: &mut Context, result: Result<BigInt, BigIntError>) -> JsResult {
    result.map(Value::BigInt).map_err(|error| ctx.range_error(error.to_string()))
}

fn mixed_types(ctx: &mut Context) -> Value {
    ctx.type_error("Cannot mix BigInt and other types, use explicit conversions")
}

/// `++` y `--`: suma `delta` a un valor.
#[inline(never)]
pub(crate) fn step(ctx: &mut Context, value: &Value, delta: i32) -> JsResult {
    match value.to_numeric(ctx)? {
        Value::BigInt(n) => bigint_result(ctx, n.add(&BigInt::from(delta))),
        n => Ok(Value::number(n.to_number(ctx)? + f64::from(delta))),
    }
}

/// `-a`
#[inline(never)]
pub(crate) fn negate(ctx: &mut Context, value: &Value) -> JsResult {
    match value.to_numeric(ctx)? {
        Value::BigInt(n) => Ok(Value::BigInt(n.negate())),
        n => Ok(Value::number(-n.to_number(ctx)?)),
    }
}

/// `~a`
#[inline(never)]
pub(crate) fn bit_not(ctx: &mut Context, value: &Value) -> JsResult {
    match value.to_numeric(ctx)? {
        Value::BigInt(n) => bigint_result(ctx, n.not()),
        n => Ok(Value::Int(!n.to_int32(ctx)?)),
    }
}

/// Ordena dos valores para `<`, `<=`, `>` y `>=`. `None` si no se puede, como `NaN` con cualquier cosa.
///
/// La norma define `a > b` como `b < a`, pero sigue convirtiendo primero `a`: por eso todos pasan por aquí en su orden.
#[inline(never)]
pub(crate) fn compare(ctx: &mut Context, a: &Value, b: &Value) -> JsResult<Option<Ordering>> {
    if let (Some(a), Some(b)) = (a.as_number(), b.as_number()) {
        return Ok(a.partial_cmp(&b));
    }
    let a = a.to_primitive(ctx, Hint::Number)?;
    let b = b.to_primitive(ctx, Hint::Number)?;
    match (&a, &b) {
        (Value::String(a), Value::String(b)) => Ok(Some(a.cmp(b))),
        (Value::BigInt(a), Value::String(b)) => Ok(BigInt::from_js_string(b).map(|b| a.cmp(&b))),
        (Value::String(a), Value::BigInt(b)) => Ok(BigInt::from_js_string(a).map(|a| a.cmp(b))),
        _ => match (a.to_numeric(ctx)?, b.to_numeric(ctx)?) {
            (Value::BigInt(a), Value::BigInt(b)) => Ok(Some(a.cmp(&b))),
            (Value::BigInt(a), b) => Ok(a.partial_cmp_f64(b.to_number(ctx)?)),
            (a, Value::BigInt(b)) => Ok(b.partial_cmp_f64(a.to_number(ctx)?).map(Ordering::reverse)),
            (a, b) => Ok(a.to_number(ctx)?.partial_cmp(&b.to_number(ctx)?)),
        },
    }
}

/// `a == b`
#[inline(never)]
pub(crate) fn loose_equals(ctx: &mut Context, a: &Value, b: &Value) -> JsResult<bool> {
    let mut a = a.clone();
    let mut b = b.clone();
    loop {
        match (&a, &b) {
            (Value::Undefined | Value::Null, other) | (other, Value::Undefined | Value::Null) => {
                return Ok(other.equals_nullish());
            }
            (Value::Object(_), Value::Object(_))
            | (Value::String(_), Value::String(_))
            | (Value::Bool(_), Value::Bool(_))
            | (Value::Symbol(_), Value::Symbol(_))
            | (Value::BigInt(_), Value::BigInt(_))
            | (Value::Int(_) | Value::Number(_), Value::Int(_) | Value::Number(_)) => return Ok(a.strict_equals(&b)),
            (Value::Object(_), _) => a = a.to_primitive(ctx, Hint::Default)?,
            (_, Value::Object(_)) => b = b.to_primitive(ctx, Hint::Default)?,
            (Value::Bool(value), _) => a = Value::Int(i32::from(*value)),
            (_, Value::Bool(value)) => b = Value::Int(i32::from(*value)),
            (Value::Symbol(_), _) | (_, Value::Symbol(_)) => return Ok(false),
            (Value::BigInt(big), Value::String(text)) | (Value::String(text), Value::BigInt(big)) => {
                return Ok(BigInt::from_js_string(text).is_some_and(|n| n == *big));
            }
            (Value::BigInt(big), other) | (other, Value::BigInt(big)) => {
                let n = other.to_number(ctx)?;
                return Ok(big.partial_cmp_f64(n) == Some(Ordering::Equal));
            }
            (Value::String(text), other) | (other, Value::String(text)) => {
                return Ok(other.as_number() == Some(string_to_number(text.view())));
            }
            _ => return Ok(false),
        }
    }
}

/// `value instanceof target`
#[inline(never)]
pub(crate) fn instance_of(ctx: &mut Context, value: &Value, target: &Value) -> JsResult<bool> {
    let Value::Object(object) = target else {
        return Err(ctx.type_error("Right-hand side of 'instanceof' is not an object"));
    };
    let names = ctx.names();
    let method = object.get(ctx, &names.symbol_has_instance)?;
    if !method.is_nullish() {
        let Some(method) = method.as_callable() else { return Err(ctx.not_a_function(&method)) };
        // Casi siempre es el de `Function.prototype`: se le ahorra el rodeo.
        if *method == ctx.current_realm().intrinsics().has_instance && object.is_callable() {
            return ordinary_has_instance(ctx, object, value);
        }
        return Ok(method.call(ctx, target, std::slice::from_ref(value))?.to_boolean());
    }
    if !object.is_callable() {
        return Err(ctx.type_error("Right-hand side of 'instanceof' is not callable"));
    }
    ordinary_has_instance(ctx, object, value)
}

/// `OrdinaryHasInstance`
pub(crate) fn ordinary_has_instance(ctx: &mut Context, constructor: &Object, value: &Value) -> JsResult<bool> {
    if !constructor.is_callable() {
        return Ok(false);
    }
    let bound = match &*constructor.kind() {
        Kind::Native(native) => match &native.code {
            NativeCode::Bound(bound) => Some(bound.target.clone()),
            _ => None,
        },
        _ => None,
    };
    if let Some(target) = bound {
        // Se puede atar lo que ya está atado un millón de veces.
        ctx.check_native_stack()?;
        return instance_of(ctx, value, &Value::Object(target));
    }
    let Value::Object(object) = value else { return Ok(false) };
    let key = ctx.names().prototype.clone();
    let prototype = match constructor.get(ctx, &key)? {
        Value::Object(prototype) => prototype,
        other => {
            let what = ctx.describe(&other);
            return Err(ctx.type_error(format!("Function has non-object prototype '{what}' in instanceof check")));
        }
    };
    let mut current = object.prototype(ctx)?;
    while let Some(object) = current {
        if object == prototype {
            return Ok(true);
        }
        ctx.tick()?;
        current = object.prototype(ctx)?;
    }
    Ok(false)
}

/// `key in object`
#[inline(never)]
pub(crate) fn has_property(ctx: &mut Context, key: &Value, object: &Value) -> JsResult<bool> {
    let Value::Object(object) = object else {
        let (key, what) = (ctx.describe(key), ctx.describe(object));
        return Err(ctx.type_error(format!("Cannot use 'in' operator to search for '{key}' in {what}")));
    };
    let key = key.to_property_key(ctx)?;
    super::property::has_keyed(ctx, object, &key)
}
