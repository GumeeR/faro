//! `Math`.

use std::cell::Cell;
use std::time::{SystemTime, UNIX_EPOCH};

use crate::object::Property;
use crate::shape::Attrs;
use crate::vm::arith::power;
use crate::{Args, Context, JsResult, Value};

/// Estado del generador de `Math.random`: xorshift128+, como V8.
struct Random(Cell<(u64, u64)>);

impl Random {
    fn new() -> Random {
        // No hace falta que sea impredecible, solo que no se repita de una ejecución a otra.
        let now = SystemTime::now().duration_since(UNIX_EPOCH).map_or(0, |elapsed| elapsed.as_nanos() as u64);
        let address = std::ptr::from_ref(&now) as u64;
        let mix = |mut x: u64| {
            x = (x ^ (x >> 30)).wrapping_mul(0xbf58_476d_1ce4_e5b9);
            x = (x ^ (x >> 27)).wrapping_mul(0x94d0_49bb_1331_11eb);
            x ^ (x >> 31)
        };
        Random(Cell::new((mix(now) | 1, mix(now ^ address.rotate_left(32)))))
    }

    fn next(&self) -> f64 {
        let (mut a, b) = self.0.get();
        a ^= a << 23;
        a ^= a >> 17;
        a ^= b;
        a ^= b >> 26;
        self.0.set((b, a));
        // 53 bits al azar, entre 0 y 1 sin incluirlo.
        (a.wrapping_add(b) >> 11) as f64 / (1_u64 << 53) as f64
    }
}

macro_rules! unary {
    ($($name:literal => $function:expr;)+) => {
        [$(($name, |ctx: &mut Context, _: &Value, args: &[Value]| -> JsResult {
            let x = args.arg(0).to_number(ctx)?;
            let function: fn(f64) -> f64 = $function;
            Ok(Value::number(function(x)))
        } as crate::NativeFn)),+]
    };
}

pub(super) fn install(ctx: &mut Context) {
    let math = ctx.new_object();
    let functions = unary! {
        "abs" => f64::abs;
        "acos" => f64::acos;
        "acosh" => f64::acosh;
        "asin" => f64::asin;
        "asinh" => |x| if x == 0.0 { x } else { x.asinh() };
        "atan" => f64::atan;
        "atanh" => f64::atanh;
        "ceil" => f64::ceil;
        "cbrt" => f64::cbrt;
        "expm1" => f64::exp_m1;
        "cos" => f64::cos;
        "cosh" => f64::cosh;
        "exp" => f64::exp;
        "floor" => f64::floor;
        "f16round" => |x| f64::from(to_half(x));
        "fround" => |x| f64::from(x as f32);
        "log" => f64::ln;
        "log1p" => f64::ln_1p;
        "log2" => f64::log2;
        "log10" => f64::log10;
        "round" => round;
        "sign" => |x| if x == 0.0 || x.is_nan() { x } else { x.signum() };
        "sin" => f64::sin;
        "sinh" => f64::sinh;
        "sqrt" => f64::sqrt;
        "tan" => f64::tan;
        "tanh" => f64::tanh;
        "trunc" => f64::trunc;
    };
    if ctx.state::<Random>().is_none() {
        ctx.set_state(Random::new());
    }
    for (name, function) in functions {
        ctx.define(&math).method(name, 1, function);
    }
    ctx.define(&math)
        .method("atan2", 2, |ctx, _, args| {
            let (y, x) = (args.arg(0).to_number(ctx)?, args.arg(1).to_number(ctx)?);
            Ok(Value::number(y.atan2(x)))
        })
        .method("clz32", 1, |ctx, _, args| Ok(Value::Int(args.arg(0).to_uint32(ctx)?.leading_zeros() as i32)))
        .method("hypot", 2, hypot)
        .method("imul", 2, |ctx, _, args| {
            let (a, b) = (args.arg(0).to_int32(ctx)?, args.arg(1).to_int32(ctx)?);
            Ok(Value::Int(a.wrapping_mul(b)))
        })
        .method("max", 2, |ctx, _, args| {
            extreme(ctx, args, f64::NEG_INFINITY, |a, b| b > a || (b == a && a.is_sign_negative()))
        })
        .method("min", 2, |ctx, _, args| {
            extreme(ctx, args, f64::INFINITY, |a, b| b < a || (b == a && b.is_sign_negative()))
        })
        .method("pow", 2, |ctx, _, args| {
            let (base, exponent) = (args.arg(0).to_number(ctx)?, args.arg(1).to_number(ctx)?);
            Ok(Value::number(power(base, exponent)))
        })
        .method("random", 0, |ctx, _, _| Ok(Value::Number(ctx.state::<Random>().map_or(0.5, |random| random.next()))))
        .tag("Math");
    use std::f64::consts;
    let constants = [
        ("E", consts::E),
        ("LN10", consts::LN_10),
        ("LN2", consts::LN_2),
        ("LOG10E", consts::LOG10_E),
        ("LOG2E", consts::LOG2_E),
        ("PI", consts::PI),
        ("SQRT1_2", consts::FRAC_1_SQRT_2),
        ("SQRT2", consts::SQRT_2),
    ];
    for (name, value) in constants {
        ctx.define(&math).property(name, Property::data(value, Attrs::NONE));
    }
    ctx.publish("Math", math);
}

/// Redondea hacia arriba en los empates, también con los negativos: `Math.round(-0.5)` es `-0`.
fn round(x: f64) -> f64 {
    let floor = x.floor();
    let rounded = if x - floor >= 0.5 { x.ceil() } else { floor };
    if rounded == 0.0 { 0.0_f64.copysign(x) } else { rounded }
}

/// El número de media precisión más cercano, con los empates al par.
fn to_half(x: f64) -> f32 {
    if !x.is_finite() || x == 0.0 {
        return x as f32;
    }
    let magnitude = x.abs();
    // El mayor finito es 65504, y a partir de 65520 se redondea a infinito.
    if magnitude >= 65520.0 {
        return f32::INFINITY.copysign(x as f32);
    }
    // Por debajo de 2⁻¹⁴ ya no hay más precisión que la del menor paso, 2⁻²⁴.
    let exponent = (((magnitude.to_bits() >> 52) as i32) - 1023).max(-14);
    let step = 2.0_f64.powi(exponent - 10);
    ((magnitude / step).round_ties_even() * step).copysign(x) as f32
}

fn extreme(ctx: &mut Context, args: &[Value], start: f64, is_better: fn(f64, f64) -> bool) -> JsResult {
    let mut best = start;
    // Se convierten todos aunque ya se sepa que el resultado es `NaN`: `valueOf` puede tener efectos.
    for arg in args {
        let n = arg.to_number(ctx)?;
        if best.is_nan() || n.is_nan() {
            best = f64::NAN;
        } else if is_better(best, n) {
            best = n;
        }
    }
    Ok(Value::number(best))
}

fn hypot(ctx: &mut Context, _: &Value, args: &[Value]) -> JsResult {
    let mut values = Vec::with_capacity(args.len());
    for arg in args {
        values.push(arg.to_number(ctx)?.abs());
    }
    if values.contains(&f64::INFINITY) {
        return Ok(Value::Number(f64::INFINITY));
    }
    let max = values.iter().copied().fold(0.0, |a: f64, b| if b.is_nan() || b > a { b } else { a });
    if max == 0.0 || values.iter().any(|x| x.is_nan()) {
        return Ok(Value::number(if max == 0.0 { 0.0 } else { f64::NAN }));
    }
    // Suma de Kahan con los valores divididos entre el mayor: ni desborda ni pierde los pequeños.
    let (mut sum, mut lost) = (0.0, 0.0);
    for x in values {
        let n = x / max;
        let summand = n * n - lost;
        let partial = sum + summand;
        lost = (partial - sum) - summand;
        sum = partial;
    }
    Ok(Value::number(f64::sqrt(sum) * max))
}
