//! El bucle que ejecuta instrucciones.
//!
//! Cada instrucción resuelve aquí mismo sus casos corrientes (números, propiedades que están en la caché, elementos de un
//! array) y deja el resto a una función aparte. Las que no saltan, ni llaman, ni cambian de ámbito están casi todas en
//! [`rare`]. Es lo que más se nota en el rendimiento: el bucle tiene que caber en la cabeza del procesador.

use std::cmp::Ordering;

use super::arith::{self, Arith, divide, multiply};
use super::call::{
    call_accessor, enter_accessor, enter_call, enter_construct, forward_call, leave, place_accessor, start_generator,
    store_result, suspend_generator,
};
use super::property::Held;
use super::registers::{clear, copy, is_true, set, set_int, set_number, store, take_registers};
use super::{constant_text, coroutine, create, for_in, iterate, native, property, rare, scope};
use crate::binary::Element;
use crate::builtins::promise;
use crate::code::Op;
use crate::env::Env;
use crate::function::new_closure;
use crate::number::to_int32;
use crate::{Context, JsResult, Value};

/// Ejecuta el marco de encima y los que se apilen sobre él. Vuelve cuando termina o se detiene uno al que se entró desde
/// Rust, o cuando algo falla; en ese caso, el marco que ha fallado queda encima.
pub(super) fn execute(ctx: &mut Context, stack: &mut Vec<Value>) -> JsResult {
    // La próxima instrucción no está traducida: hay que hacerla aquí.
    let mut must_interpret = false;
    'frame: loop {
        let top = ctx.frames.len() - 1;
        let frame = &mut ctx.frames[top];
        let code = frame.code.clone().expect("solo se ejecutan marcos con código");
        frame.resume = 0;
        if !std::mem::take(&mut must_interpret) && code.native.is_warm() {
            match native::enter(ctx, stack)? {
                native::Exit::Done(value) => return Ok(value),
                native::Exit::Frame => {}
                native::Exit::Interpret => must_interpret = true,
            }
            continue 'frame;
        }
        let frame = &mut ctx.frames[top];
        let mut env = frame.env.take();
        let mut pc = frame.pc as usize;
        let base = frame.base as usize;
        let argc = frame.argc as usize;
        let ops = &*code.ops;
        let end = base + usize::from(code.registers);
        if stack.len() < end {
            stack.resize(end, Value::Undefined);
        }
        let mut regs = &mut stack[base..end];
        if pc == 0 && argc < usize::from(code.params) {
            regs[argc + 1..=usize::from(code.params)].fill(Value::Undefined);
            // Una sola vez: si la función empieza por un bucle, se puede volver a pasar por aquí con `pc` a cero.
            ctx.frames[top].argc = u32::from(code.params);
        }

        macro_rules! reg {
            ($r:expr) => {
                regs[usize::from($r)]
            };
        }
        // Escribe en un registro. Con la clase del valor por delante, si se sabe.
        macro_rules! put {
            ($dst:expr, int $value:expr) => {
                set_int(&mut regs[usize::from($dst)], $value)
            };
            ($dst:expr, number $value:expr) => {
                set_number(&mut regs[usize::from($dst)], $value)
            };
            ($dst:expr, bool $value:expr) => {{
                let value = $value;
                store(&mut regs[usize::from($dst)], Value::Bool(value))
            }};
            ($dst:expr, $value:expr) => {{
                let value = $value;
                set(&mut regs[usize::from($dst)], value)
            }};
        }
        // Lleva a un registro un valor que está guardado en un objeto o en un ámbito, si `$found` lo encuentra. Va por partes para
        // que un número pase de la memoria al procesador y de ahí a su destino, sin montar un `Value` por el camino.
        macro_rules! load {
            ($dst:expr, $found:expr, else $missing:block) => {{
                let (mut int, mut number, mut other) = (None, None, None);
                if let Some(found) = $found {
                    match *found {
                        Value::Int(n) => int = Some(n),
                        Value::Number(n) => number = Some(n),
                        ref value => other = Some(value.clone()),
                    }
                }
                if let Some(n) = int {
                    put!($dst, int n);
                } else if let Some(n) = number {
                    put!($dst, number n);
                } else if let Some(value) = other {
                    put!($dst, value);
                } else $missing
            }};
        }
        // Deja constancia de por dónde va el marco. Hace falta antes de todo lo que pueda fallar o mirar la pila.
        macro_rules! save {
            () => {
                ctx.frames[top].pc = pc as u32
            };
        }
        macro_rules! fail {
            ($error:expr) => {{
                let error = $error;
                ctx.frames[top].env = env;
                return Err(error);
            }};
        }
        macro_rules! attempt {
            ($result:expr) => {
                match $result {
                    Ok(value) => value,
                    Err(error) => fail!(error),
                }
            };
        }
        // Los bucles pasan por aquí en cada vuelta.
        macro_rules! tick {
            () => {
                if ctx.meter.burn() {
                    save!();
                    attempt!(ctx.checkpoint());
                }
                // Un bucle que da muchas vueltas compensa traducirlo, y se puede seguir por donde va.
                if code.native.is_warm() {
                    save!();
                    ctx.frames[top].env = env;
                    continue 'frame;
                }
            };
        }
        macro_rules! jump {
            ($to:expr) => {{
                let to = $to as usize;
                let is_back = to < pc;
                pc = to;
                if is_back {
                    tick!();
                }
            }};
        }
        macro_rules! jump_near {
            ($to:expr) => {{
                let distance = $to.get();
                pc = pc.wrapping_add_signed(distance as isize);
                if distance < 0 {
                    tick!();
                }
            }};
        }
        // Operador aritmético: enteros, números y, si no, la función lenta. `$int` dice el resultado si es otro entero.
        macro_rules! arithmetic {
            ($dst:expr, $a:expr, $b:expr, $int:expr, $float:tt, $slow:expr) => {
                match (&reg!($a), &reg!($b)) {
                    (&Value::Int(a), &Value::Int(b)) => match $int(a, b) {
                        Some(n) => put!($dst, int n),
                        None => put!($dst, Value::number(f64::from(a) $float f64::from(b))),
                    },
                    (&Value::Number(a), &Value::Number(b)) => put!($dst, number a $float b),
                    (&Value::Int(a), &Value::Number(b)) => put!($dst, number f64::from(a) $float b),
                    (&Value::Number(a), &Value::Int(b)) => put!($dst, number a $float f64::from(b)),
                    _ => {
                        save!();
                        let result = attempt!($slow(ctx, &reg!($a), &reg!($b)));
                        put!($dst, result);
                    }
                }
            };
        }
        // Igual, con el segundo operando en la propia instrucción.
        macro_rules! arithmetic_int {
            ($dst:expr, $a:expr, $value:expr, $int:expr, $float:tt, $slow:expr) => {
                match &reg!($a) {
                    &Value::Int(a) => match $int(a, i32::from($value)) {
                        Some(n) => put!($dst, int n),
                        None => put!($dst, number f64::from(a) $float f64::from($value)),
                    },
                    &Value::Number(a) => put!($dst, number a $float f64::from($value)),
                    other => {
                        save!();
                        let result = attempt!($slow(ctx, other, &Value::Int(i32::from($value))));
                        put!($dst, result);
                    }
                }
            };
        }
        macro_rules! bitwise {
            ($dst:expr, $a:expr, $b:expr, $int:expr, $slow:expr) => {
                match (&reg!($a), &reg!($b)) {
                    (&Value::Int(a), &Value::Int(b)) => put!($dst, int $int(a, b)),
                    (&Value::Number(a), &Value::Number(b)) => put!($dst, int $int(to_int32(a), to_int32(b))),
                    (&Value::Int(a), &Value::Number(b)) => put!($dst, int $int(a, to_int32(b))),
                    (&Value::Number(a), &Value::Int(b)) => put!($dst, int $int(to_int32(a), b)),
                    _ => {
                        save!();
                        let result = attempt!(arith::arith(ctx, $slow, &reg!($a), &reg!($b)));
                        put!($dst, result);
                    }
                }
            };
        }
        macro_rules! bitwise_int {
            ($dst:expr, $a:expr, $value:expr, $int:expr, $slow:expr) => {
                match &reg!($a) {
                    &Value::Int(a) => put!($dst, int $int(a, i32::from($value))),
                    &Value::Number(a) => put!($dst, int $int(to_int32(a), i32::from($value))),
                    other => {
                        save!();
                        let result = attempt!(arith::arith(ctx, $slow, other, &Value::Int(i32::from($value))));
                        put!($dst, result);
                    }
                }
            };
        }
        macro_rules! compare {
            ($a:expr, $b:expr, $op:tt, $slow:pat) => {
                match (&reg!($a), &reg!($b)) {
                    (Value::Int(a), Value::Int(b)) => a $op b,
                    (Value::Number(a), Value::Number(b)) => a $op b,
                    (&Value::Int(a), &Value::Number(b)) => f64::from(a) $op b,
                    (&Value::Number(a), &Value::Int(b)) => a $op f64::from(b),
                    (a, b) => {
                        save!();
                        matches!(attempt!(arith::compare(ctx, a, b)), $slow)
                    }
                }
            };
        }
        macro_rules! compare_int {
            ($a:expr, $value:expr, $op:tt, $slow:pat) => {
                match &reg!($a) {
                    Value::Int(a) => *a $op i32::from($value),
                    Value::Number(a) => *a $op f64::from($value),
                    other => {
                        save!();
                        matches!(attempt!(arith::compare(ctx, other, &Value::Int(i32::from($value)))), $slow)
                    }
                }
            };
        }
        macro_rules! loosely_equal {
            ($a:expr, $b:expr) => {
                match (&reg!($a), &reg!($b)) {
                    (Value::Int(a), Value::Int(b)) => a == b,
                    (a, b) if a.is_nullish() => b.equals_nullish(),
                    (a, b) if b.is_nullish() => a.equals_nullish(),
                    (a, b) => {
                        save!();
                        attempt!(arith::loose_equals(ctx, a, b))
                    }
                }
            };
        }
        // El resultado de `enter_call` y compañía.
        macro_rules! entered {
            ($dst:expr, $result:expr) => {
                match attempt!($result) {
                    None => {
                        ctx.frames[top].env = env;
                        continue 'frame;
                    }
                    Some(value) => put!($dst, value),
                }
            };
        }
        // Pasa a una función de acceso escrita en JavaScript.
        macro_rules! access {
            ($function:expr, $this:expr, $value:expr, $dst:expr) => {{
                let (this, value) = ($this, $value);
                attempt!(place_accessor(ctx, stack, end, this, value));
                attempt!(enter_accessor(ctx, stack, &$function, end, $dst));
                ctx.frames[top].env = env;
                continue 'frame;
            }};
        }
        // Lleva a un registro lo que hay en una propiedad. Si lo da una función, la llama con el objeto.
        macro_rules! held {
            ($dst:expr, $object:expr, $found:expr) => {
                match $found {
                    Held::Value(value) => put!($dst, value),
                    Held::Getter(None) => put!($dst, Value::Undefined),
                    Held::Getter(Some(getter)) => match attempt!(call_accessor(ctx, &getter, &reg!($object), None)) {
                        Some(value) => put!($dst, value),
                        None => access!(getter, reg!($object).clone(), None, Some($dst)),
                    },
                }
            };
        }
        // Una llamada escrita tal cual. La que solo llama a otra puede necesitar más pila.
        macro_rules! called {
            ($dst:expr, $func:expr, $argc:expr) => {{
                let (func, argc) = (usize::from($func), usize::from($argc));
                match attempt!(enter_call(ctx, regs, base, func, argc, $dst)) {
                    None => {
                        ctx.frames[top].env = env;
                        continue 'frame;
                    }
                    Some(Value::Empty) => {
                        let Some(value) = attempt!(forward_call(ctx, stack, base, func, argc, $dst)) else {
                            ctx.frames[top].env = env;
                            continue 'frame;
                        };
                        regs = &mut stack[base..end];
                        put!($dst, value);
                    }
                    Some(value) => put!($dst, value),
                }
            }};
        }
        // Coloca en la pila unos argumentos que estaban en una lista y ejecuta la llamada.
        macro_rules! with_spread {
            ($dst:expr, $func:expr, $args:expr, |$regs:ident, $func_at:ident, $argc:ident| $enter:expr) => {{
                let args: Vec<Value> = $args;
                let ($func_at, $argc) = (usize::from($func), args.len());
                let first = base + $func_at + 2;
                if first + $argc > stack.len() {
                    attempt!(ctx.check_registers(first + $argc));
                    stack.resize(first + $argc, Value::Undefined);
                }
                for (slot, value) in stack[first..].iter_mut().zip(args) {
                    *slot = value;
                }
                let $regs = &mut stack[base..];
                match $enter {
                    Ok(None) => {
                        ctx.frames[top].env = env;
                        continue 'frame;
                    }
                    Ok(Some(Value::Empty)) => {
                        if let Some(value) = attempt!(forward_call(ctx, stack, base, $func_at, $argc, $dst)) {
                            set(&mut stack[base + usize::from($dst)], value);
                        }
                        ctx.frames[top].env = env;
                        continue 'frame;
                    }
                    Ok(Some(value)) => {
                        clear(&mut stack[first..first + $argc]);
                        set(&mut stack[base + usize::from($dst)], value);
                        ctx.frames[top].env = env;
                        continue 'frame;
                    }
                    Err(error) => fail!(error),
                }
            }};
        }
        // Termina la función actual con un resultado.
        macro_rules! leave {
            ($value:expr) => {{
                let value = $value;
                clear(regs);
                let (is_entry, dst) = (ctx.frames[top].is_entry, ctx.frames[top].dst);
                let value = leave(ctx, top, value);
                if is_entry {
                    return Ok(value);
                }
                store_result(ctx, stack, dst, value);
                continue 'frame;
            }};
        }

        loop {
            let op = ops[pc];
            pc += 1;
            match op {
                Op::Move { dst, src } => copy(regs, dst, src),
                Op::LoadInt { dst, value } => put!(dst, int value),
                Op::LoadConst { dst, index } => match &code.constants[index as usize] {
                    &Value::Number(n) => put!(dst, number n),
                    other => put!(dst, other.clone()),
                },
                Op::LoadUndefined { dst } => put!(dst, Value::Undefined),
                Op::LoadNull { dst } => put!(dst, Value::Null),
                Op::LoadBool { dst, value } => put!(dst, bool value),
                Op::LoadEmpty { dst } => put!(dst, Value::Empty),
                Op::Clear { first, count } => {
                    regs[usize::from(first)..usize::from(first) + usize::from(count)].fill(Value::Undefined);
                }
                Op::LoadCallee { dst } => put!(dst, Value::from(ctx.frames[top].function.as_ref())),
                Op::LoadNewTarget { dst } => put!(dst, Value::from(ctx.frames[top].new_target.as_ref())),
                Op::LoadGlobalThis { dst } => put!(dst, Value::Object(ctx.current_realm().global_this())),
                Op::CoerceThis => match &regs[0] {
                    Value::Object(_) => {}
                    Value::Undefined | Value::Null => regs[0] = Value::Object(ctx.current_realm().global_this()),
                    other => {
                        let object = attempt!(other.to_object(ctx));
                        regs[0] = Value::Object(object);
                    }
                },

                // -------------------------------------------------------------- variables
                Op::CheckInit { src, name } => {
                    if reg!(src).is_empty_marker() {
                        save!();
                        let name = constant_text(&code, name).to_std_string();
                        fail!(scope::uninitialized(ctx, &name));
                    }
                }
                Op::CheckThis { src } => {
                    if reg!(src).is_empty_marker() {
                        save!();
                        fail!(scope::uninitialized_this(ctx));
                    }
                }
                Op::PushEnv { scope } => {
                    env = Some(scope::push_env(ctx, &code.scopes[scope as usize], env.take()));
                }
                Op::PushWith { src, scope } => {
                    save!();
                    let scope = &code.scopes[scope as usize];
                    env = Some(attempt!(scope::push_with(ctx, scope, env.clone(), &reg!(src))));
                }
                Op::PopEnv { depth } => {
                    while let Some(inner) = env.take_if(|env| env.scope().depth > depth) {
                        env = inner.parent().cloned();
                    }
                }
                Op::CopyEnv => env = env.map(|env| env.duplicate()),
                Op::GetEnv { dst, depth, slot } => {
                    let env_at = current(&env).up(depth);
                    load!(dst, env_at.initialized(usize::from(slot)), else {
                        save!();
                        let error = scope::uninitialized_slot(ctx, env_at, usize::from(slot));
                        fail!(error);
                    });
                }
                Op::SetEnv { src, depth, slot } => {
                    let env_at = current(&env).up(depth);
                    if !env_at.replace(usize::from(slot), &reg!(src)) {
                        save!();
                        let error = scope::uninitialized_slot(ctx, env_at, usize::from(slot));
                        fail!(error);
                    }
                }
                Op::InitEnv { src, depth, slot } => {
                    current(&env).up(depth).set(usize::from(slot), reg!(src).clone());
                }
                Op::GetImport { dst, depth, index } => {
                    save!();
                    let value = scope::get_import(ctx, current(&env).up(depth), usize::from(index));
                    put!(dst, attempt!(value));
                }
                Op::GetGlobal { dst, cache } => {
                    let cache = &code.caches[cache as usize];
                    load!(dst, scope::cached_global(ctx, cache), else {
                        save!();
                        match attempt!(scope::get_global(ctx, cache)) {
                            Some(value) => put!(dst, value),
                            None => fail!(scope::not_defined(ctx, &cache.key)),
                        }
                    });
                }
                Op::SetGlobal { src, cache } => {
                    save!();
                    let value = reg!(src).clone();
                    attempt!(scope::set_global(ctx, &code.caches[cache as usize], value, code.is_strict_at(pc)));
                }

                // -------------------------------------------------------------- operadores
                Op::Add { dst, a, b } => arithmetic!(dst, a, b, i32::checked_add, +, arith::add),
                Op::Sub { dst, a, b } => {
                    arithmetic!(dst, a, b, i32::checked_sub, -, |ctx, a, b| arith::arith(ctx, Arith::Sub, a, b));
                }
                Op::Mul { dst, a, b } => {
                    arithmetic!(dst, a, b, multiply, *, |ctx, a, b| arith::arith(ctx, Arith::Mul, a, b));
                }
                Op::Div { dst, a, b } => {
                    arithmetic!(dst, a, b, divide, /, |ctx, a, b| arith::arith(ctx, Arith::Div, a, b));
                }
                Op::Rem { dst, a, b } => match (&reg!(a), &reg!(b)) {
                    // El resto de un número negativo puede ser `-0`.
                    (&Value::Int(a), &Value::Int(b)) if a >= 0 && b > 0 => put!(dst, int a % b),
                    (&Value::Number(a), &Value::Number(b)) => put!(dst, Value::number(a % b)),
                    (a, b) => {
                        save!();
                        let result = attempt!(arith::arith(ctx, Arith::Rem, a, b));
                        put!(dst, result);
                    }
                },
                Op::BitAnd { dst, a, b } => bitwise!(dst, a, b, |a: i32, b: i32| a & b, Arith::BitAnd),
                Op::BitOr { dst, a, b } => bitwise!(dst, a, b, |a: i32, b: i32| a | b, Arith::BitOr),
                Op::BitXor { dst, a, b } => bitwise!(dst, a, b, |a: i32, b: i32| a ^ b, Arith::BitXor),
                Op::Shl { dst, a, b } => {
                    bitwise!(dst, a, b, |a: i32, b: i32| a.wrapping_shl(b as u32), Arith::Shl);
                }
                Op::Shr { dst, a, b } => {
                    bitwise!(dst, a, b, |a: i32, b: i32| a.wrapping_shr(b as u32), Arith::Shr);
                }
                Op::UShr { dst, a, b } => match (&reg!(a), &reg!(b)) {
                    (&Value::Int(a), &Value::Int(b)) => put!(dst, Value::from((a as u32).wrapping_shr(b as u32))),
                    (a, b) => {
                        save!();
                        let result = attempt!(arith::arith(ctx, Arith::UShr, a, b));
                        put!(dst, result);
                    }
                },
                Op::AddInt { dst, a, value } => arithmetic_int!(dst, a, value, i32::checked_add, +, arith::add),
                Op::SubInt { dst, a, value } => {
                    let slow = |ctx: &mut Context, a: &Value, b: &Value| arith::arith(ctx, Arith::Sub, a, b);
                    arithmetic_int!(dst, a, value, i32::checked_sub, -, slow);
                }
                Op::BitAndInt { dst, a, value } => {
                    bitwise_int!(dst, a, value, |a: i32, b: i32| a & b, Arith::BitAnd);
                }
                Op::BitOrInt { dst, a, value } => bitwise_int!(dst, a, value, |a: i32, b: i32| a | b, Arith::BitOr),
                Op::ShlInt { dst, a, value } => {
                    bitwise_int!(dst, a, value, |a: i32, b: i32| a.wrapping_shl(b as u32), Arith::Shl);
                }
                Op::ShrInt { dst, a, value } => {
                    bitwise_int!(dst, a, value, |a: i32, b: i32| a.wrapping_shr(b as u32), Arith::Shr);
                }
                Op::UShrInt { dst, a, value } => match &reg!(a) {
                    &Value::Int(a) => put!(dst, Value::from((a as u32).wrapping_shr(value as u32))),
                    other => {
                        save!();
                        let result = attempt!(arith::arith(ctx, Arith::UShr, other, &Value::Int(i32::from(value))));
                        put!(dst, result);
                    }
                },
                Op::Inc { dst, src } => match &reg!(src) {
                    &Value::Int(n) if n < i32::MAX => put!(dst, int n + 1),
                    other => {
                        save!();
                        let result = attempt!(arith::step(ctx, other, 1));
                        put!(dst, result);
                    }
                },
                Op::Dec { dst, src } => match &reg!(src) {
                    &Value::Int(n) if n > i32::MIN => put!(dst, int n - 1),
                    other => {
                        save!();
                        let result = attempt!(arith::step(ctx, other, -1));
                        put!(dst, result);
                    }
                },
                Op::Bump { reg, by } => match &mut reg!(reg) {
                    Value::Int(n) if n.checked_add(i32::from(by)).is_some() => {
                        *n += i32::from(by);
                        // Detrás suele ir la comparación que cierra el bucle. Hacerla aquí ahorra una instrucción por vuelta; si no toca
                        // repetir, la suya no hace nada más que llegar a la misma conclusión.
                        let n = *n;
                        if let Op::JumpLt { a, b, to } = ops[pc]
                            && a == reg
                            && let Value::Int(end) = reg!(b)
                            && n < end
                        {
                            pc += 1;
                            jump_near!(to);
                        }
                    }
                    other => {
                        save!();
                        let result = attempt!(arith::step(ctx, other, i32::from(by)));
                        put!(reg, result);
                    }
                },
                Op::ToNumeric { dst, src } => match &reg!(src) {
                    &Value::Int(n) => put!(dst, int n),
                    &Value::Number(n) => put!(dst, number n),
                    other => {
                        save!();
                        let result = attempt!(other.to_numeric(ctx));
                        put!(dst, result);
                    }
                },
                Op::ToNumber { dst, src } => match &reg!(src) {
                    &Value::Int(n) => put!(dst, int n),
                    &Value::Number(n) => put!(dst, number n),
                    other => {
                        save!();
                        let result = Value::number(attempt!(other.to_number(ctx)));
                        put!(dst, result);
                    }
                },
                Op::Neg { dst, src } => match &reg!(src) {
                    &Value::Int(n) if n != 0 && n != i32::MIN => put!(dst, int - n),
                    &Value::Number(n) => put!(dst, number - n),
                    other => {
                        save!();
                        let result = attempt!(arith::negate(ctx, other));
                        put!(dst, result);
                    }
                },
                Op::BitNot { dst, src } => match &reg!(src) {
                    &Value::Int(n) => put!(dst, int !n),
                    other => {
                        save!();
                        let result = attempt!(arith::bit_not(ctx, other));
                        put!(dst, result);
                    }
                },
                Op::Not { dst, src } => put!(dst, bool !is_true(&reg!(src))),
                Op::Typeof { dst, src } => put!(dst, ctx.type_name(&reg!(src))),
                Op::Eq { dst, a, b } => put!(dst, bool loosely_equal!(a, b)),
                Op::Ne { dst, a, b } => put!(dst, bool !loosely_equal!(a, b)),
                Op::StrictEq { dst, a, b } => put!(dst, bool reg!(a).strict_equals(&reg!(b))),
                Op::StrictNe { dst, a, b } => put!(dst, bool !reg!(a).strict_equals(&reg!(b))),
                Op::Lt { dst, a, b } => put!(dst, bool compare!(a, b, <, Some(Ordering::Less))),
                Op::Le { dst, a, b } => {
                    put!(dst, bool compare!(a, b, <=, Some(Ordering::Less | Ordering::Equal)));
                }
                Op::Gt { dst, a, b } => put!(dst, bool compare!(a, b, >, Some(Ordering::Greater))),
                Op::Ge { dst, a, b } => {
                    put!(dst, bool compare!(a, b, >=, Some(Ordering::Greater | Ordering::Equal)));
                }

                // -------------------------------------------------------------- saltos
                Op::Jump { to } => jump!(to),
                Op::JumpIf { src, to } => {
                    if is_true(&reg!(src)) {
                        jump!(to);
                    }
                }
                Op::JumpIfNot { src, to } => {
                    if !is_true(&reg!(src)) {
                        jump!(to);
                    }
                }
                Op::JumpNullish { src, to } => {
                    if reg!(src).is_nullish() {
                        jump!(to);
                    }
                }
                Op::JumpNotNullish { src, to } => {
                    if !reg!(src).is_nullish() {
                        jump!(to);
                    }
                }
                Op::JumpUndefined { src, to } => {
                    if reg!(src).is_undefined() {
                        jump!(to);
                    }
                }
                Op::JumpNotUndefined { src, to } => {
                    if !reg!(src).is_undefined() {
                        jump!(to);
                    }
                }
                Op::JumpLt { a, b, to } => {
                    if compare!(a, b, <, Some(Ordering::Less)) {
                        jump_near!(to);
                    }
                }
                Op::JumpLe { a, b, to } => {
                    if compare!(a, b, <=, Some(Ordering::Less | Ordering::Equal)) {
                        jump_near!(to);
                    }
                }
                Op::JumpGt { a, b, to } => {
                    if compare!(a, b, >, Some(Ordering::Greater)) {
                        jump_near!(to);
                    }
                }
                Op::JumpGe { a, b, to } => {
                    if compare!(a, b, >=, Some(Ordering::Greater | Ordering::Equal)) {
                        jump_near!(to);
                    }
                }
                Op::JumpEq { a, b, to } => {
                    if loosely_equal!(a, b) {
                        jump_near!(to);
                    }
                }
                Op::JumpStrictEq { a, b, to } => {
                    if reg!(a).strict_equals(&reg!(b)) {
                        jump_near!(to);
                    }
                }
                Op::JumpNotLt { a, b, to } => {
                    if !compare!(a, b, <, Some(Ordering::Less)) {
                        jump_near!(to);
                    }
                }
                Op::JumpNotLe { a, b, to } => {
                    if !compare!(a, b, <=, Some(Ordering::Less | Ordering::Equal)) {
                        jump_near!(to);
                    }
                }
                Op::JumpNotGt { a, b, to } => {
                    if !compare!(a, b, >, Some(Ordering::Greater)) {
                        jump_near!(to);
                    }
                }
                Op::JumpNotGe { a, b, to } => {
                    if !compare!(a, b, >=, Some(Ordering::Greater | Ordering::Equal)) {
                        jump_near!(to);
                    }
                }
                Op::JumpNotEq { a, b, to } => {
                    if !loosely_equal!(a, b) {
                        jump_near!(to);
                    }
                }
                Op::JumpNotStrictEq { a, b, to } => {
                    if !reg!(a).strict_equals(&reg!(b)) {
                        jump_near!(to);
                    }
                }
                Op::JumpLtInt { a, value, to } => {
                    if compare_int!(a, value, <, Some(Ordering::Less)) {
                        jump_near!(to);
                    }
                }
                Op::JumpNotLtInt { a, value, to } => {
                    if !compare_int!(a, value, <, Some(Ordering::Less)) {
                        jump_near!(to);
                    }
                }
                Op::JumpGtInt { a, value, to } => {
                    if compare_int!(a, value, >, Some(Ordering::Greater)) {
                        jump_near!(to);
                    }
                }
                Op::JumpNotGtInt { a, value, to } => {
                    if !compare_int!(a, value, >, Some(Ordering::Greater)) {
                        jump_near!(to);
                    }
                }
                Op::JumpStrictEqInt { a, value, to } => {
                    if reg!(a).is_int(value) {
                        jump_near!(to);
                    }
                }
                Op::JumpNotStrictEqInt { a, value, to } => {
                    if !reg!(a).is_int(value) {
                        jump_near!(to);
                    }
                }

                // -------------------------------------------------------------- propiedades
                Op::GetProp { dst, object, cache } => {
                    let cache = &code.caches[usize::from(cache)];
                    load!(dst, property::cached_own(&reg!(object), cache), else {
                        save!();
                        held!(dst, object, attempt!(property::find(ctx, &reg!(object), cache)));
                    });
                }
                Op::GetLength { dst, object, cache } => match &reg!(object) {
                    Value::Object(object) if object.is_array() => put!(dst, Value::from(object.array_length())),
                    Value::String(text) => put!(dst, Value::from(text.len())),
                    other => {
                        let cache = &code.caches[usize::from(cache)];
                        if let Some(length) = property::typed_length(ctx, other, cache) {
                            put!(dst, Value::from(length));
                        } else {
                            save!();
                            held!(dst, object, attempt!(property::find(ctx, other, cache)));
                        }
                    }
                },
                Op::SetProp { object, src, cache } => {
                    let cache = &code.caches[usize::from(cache)];
                    let value = reg!(src).clone();
                    let pending = match &reg!(object) {
                        Value::Object(object) => property::cached_set(ctx, object, cache, value),
                        _ => Err(value),
                    };
                    if let Err(value) = pending {
                        save!();
                        let setter = property::set(ctx, &reg!(object), cache, value, code.is_strict_at(pc));
                        if let Some(setter) = attempt!(setter)
                            && attempt!(call_accessor(ctx, &setter, &reg!(object), Some(&reg!(src)))).is_none()
                        {
                            access!(setter, reg!(object).clone(), Some(reg!(src).clone()), None);
                        }
                    }
                }
                Op::GetElem { dst, object, key } => {
                    load!(dst, property::dense_element(&reg!(object), &reg!(key)), else {
                        match property::typed_element(&reg!(object), &reg!(key)) {
                            Some(Element::Int(n)) => put!(dst, int n),
                            Some(Element::Number(n)) => put!(dst, number n),
                            Some(element) => put!(dst, Value::from(element)),
                            None => {
                                save!();
                                let value = attempt!(property::get_element(ctx, &reg!(object), &reg!(key)));
                                put!(dst, value);
                            }
                        }
                    });
                }
                Op::SetElem { object, key, src } => {
                    let value = reg!(src).clone();
                    if let Err(value) = property::fast_set_element(&reg!(object), &reg!(key), value)
                        && !property::set_typed_element(&reg!(object), &reg!(key), &value)
                    {
                        save!();
                        attempt!(property::set_element(ctx, &reg!(object), &reg!(key), value, code.is_strict_at(pc)));
                    }
                }
                Op::ToPropertyKey { dst, src } => match &reg!(src) {
                    &Value::Int(index) if index >= 0 => put!(dst, int index),
                    other => {
                        save!();
                        let key = attempt!(create::to_property_key(ctx, other));
                        put!(dst, key);
                    }
                },
                Op::CheckObject { src, key } => {
                    if reg!(src).is_nullish() {
                        save!();
                        fail!(ctx.unreadable(&reg!(src), &reg!(key)));
                    }
                }
                Op::GetPrivate { dst, object, name } => {
                    save!();
                    let value = attempt!(property::get_private(ctx, &reg!(object), &reg!(name)));
                    put!(dst, value);
                }
                Op::SetPrivate { object, name, src } => {
                    save!();
                    let value = reg!(src).clone();
                    attempt!(property::set_private(ctx, &reg!(object), &reg!(name), value));
                }

                // -------------------------------------------------------------- literales
                Op::NewObject { dst } => put!(dst, Value::Object(ctx.new_object())),
                Op::NewLiteral { dst, first, literal } => {
                    let literal = &code.literals[usize::from(literal)];
                    let first = usize::from(first);
                    let object = create::new_literal(ctx, literal, &mut regs[first..first + literal.keys.len()]);
                    put!(dst, Value::Object(object));
                }
                Op::InitProp { object, src, cache } => {
                    let cache = &code.caches[usize::from(cache)];
                    let value = reg!(src).clone();
                    let pending = match &reg!(object) {
                        Value::Object(object) => property::cached_set(ctx, object, cache, value),
                        _ => Err(value),
                    };
                    if let Err(value) = pending {
                        save!();
                        attempt!(property::init(ctx, &reg!(object), cache, value));
                    }
                }
                Op::NewArray { dst, first, count } => {
                    let first = usize::from(first);
                    let items = regs[first..first + usize::from(count)].iter_mut().map(std::mem::take).collect();
                    put!(dst, Value::Object(ctx.new_array(items)));
                }

                // -------------------------------------------------------------- llamadas
                Op::MakeFunction { dst, index } => {
                    put!(dst, Value::Object(new_closure(ctx, &code.functions[index as usize], env.clone())));
                }
                Op::Call { dst, func, argc } => {
                    save!();
                    called!(dst, func, argc);
                }
                Op::CallPlain { dst, func, argc } => {
                    save!();
                    put!(func + 1, Value::Undefined);
                    called!(dst, func, argc);
                }
                Op::CallArray { dst, func } => {
                    save!();
                    with_spread!(dst, func, create::spread_arguments(&mut reg!(func + 2)), |regs, func, argc| {
                        enter_call(ctx, regs, base, func, argc, dst)
                    });
                }
                Op::CallSpread { dst, func, argc } => {
                    save!();
                    let (func, args) = attempt!(create::spread_call(ctx, &code, regs, func, argc));
                    with_spread!(dst, func, args, |regs, func, argc| enter_call(ctx, regs, base, func, argc, dst));
                }
                Op::CallForward { dst, func, list } => {
                    save!();
                    if let Some(args) = create::forwarded_arguments(ctx, &code, regs, env.as_ref(), func, list) {
                        with_spread!(dst, func + 1, args, |regs, func, argc| {
                            enter_call(ctx, regs, base, func, argc, dst)
                        });
                    }
                    called!(dst, func, 2_u16);
                }
                Op::New { dst, func, argc } => {
                    save!();
                    entered!(dst, enter_construct(ctx, regs, base, usize::from(func), usize::from(argc), dst, None));
                }
                Op::NewArrayArgs { dst, func } => {
                    save!();
                    with_spread!(dst, func, create::spread_arguments(&mut reg!(func + 2)), |regs, func, argc| {
                        enter_construct(ctx, regs, base, func, argc, dst, None)
                    });
                }
                Op::SuperCall { dst, func, argc } => {
                    save!();
                    attempt!(create::check_super(ctx, &reg!(func)));
                    let new_target = reg!(func + 1).as_object().cloned();
                    entered!(
                        dst,
                        enter_construct(ctx, regs, base, usize::from(func), usize::from(argc), dst, new_target)
                    );
                }
                Op::SuperCallArray { dst, func } => {
                    save!();
                    attempt!(create::check_super(ctx, &reg!(func)));
                    let new_target = reg!(func + 1).as_object().cloned();
                    with_spread!(dst, func, create::spread_arguments(&mut reg!(func + 2)), |regs, func, argc| {
                        enter_construct(ctx, regs, base, func, argc, dst, new_target)
                    });
                }
                Op::SuperCallForward { dst, func } => {
                    save!();
                    attempt!(create::check_super(ctx, &reg!(func)));
                    let new_target = ctx.frames[top].new_target.clone();
                    let args = ctx.frames[top].args.take().map_or(Vec::new(), Vec::from);
                    with_spread!(dst, func, args, |regs, func, argc| {
                        enter_construct(ctx, regs, base, func, argc, dst, new_target)
                    });
                }
                Op::CheckReturn { src, to } => match &reg!(src) {
                    Value::Object(_) => jump_near!(to),
                    Value::Undefined => {}
                    _ => {
                        save!();
                        fail!(ctx.type_error("Derived constructors may only return object or undefined"));
                    }
                },
                Op::CallEval { dst, func, argc } => {
                    save!();
                    if ctx.is_eval(&reg!(func)) {
                        let source = if argc == 0 { Value::Undefined } else { reg!(func + 2).clone() };
                        put!(dst, attempt!(ctx.direct_eval(&source, env.as_ref(), code.is_strict_at(pc))));
                    } else {
                        called!(dst, func, argc);
                    }
                }
                Op::CallEvalArray { dst, func } => {
                    save!();
                    let args = create::spread_arguments(&mut reg!(func + 2));
                    if ctx.is_eval(&reg!(func)) {
                        let source = args.into_iter().next().unwrap_or_default();
                        put!(dst, attempt!(ctx.direct_eval(&source, env.as_ref(), code.is_strict_at(pc))));
                    } else {
                        with_spread!(dst, func, args, |regs, func, argc| {
                            enter_call(ctx, regs, base, func, argc, dst)
                        });
                    }
                }
                Op::Return { src } => leave!(std::mem::take(&mut reg!(src))),
                Op::ReturnUndefined => leave!(Value::Undefined),
                Op::CheckDestructure { src, name } => {
                    if reg!(src).is_nullish() {
                        save!();
                        fail!(ctx.not_destructurable(&reg!(src), constant_text(&code, name)));
                    }
                }

                // -------------------------------------------------------------- iteración
                Op::IterNext { dst, iter, to } => {
                    save!();
                    match attempt!(iterate::next(ctx, regs, usize::from(iter), ops[pc])) {
                        iterate::Step::Value(value) => {
                            put!(dst, value);
                            // La llamada a `next` y su resultado ya no hacen falta.
                            pc += 2;
                        }
                        iterate::Step::Done => jump_near!(to),
                        iterate::Step::Call => {}
                    }
                }
                Op::IterResult { dst, result, to } => {
                    save!();
                    match attempt!(iterate::iter_result(ctx, &reg!(result))) {
                        Some(value) => put!(dst, value),
                        None => jump_near!(to),
                    }
                }
                Op::IterSkip { result, to } => {
                    save!();
                    if attempt!(iterate::is_done(ctx, &reg!(result))) {
                        jump_near!(to);
                    }
                }
                Op::UnpackArray { first, count, to } => {
                    let first = usize::from(first);
                    if iterate::unpack(ctx, &code, &mut regs[first..first + usize::from(count)]) {
                        jump_near!(to);
                    }
                }
                Op::ForInNext { dst, iter, to } => {
                    save!();
                    match attempt!(for_in::next(ctx, &reg!(iter))) {
                        Some(key) => put!(dst, key),
                        None => jump_near!(to),
                    }
                }

                // -------------------------------------------------------------- funciones que se detienen
                Op::StartGenerator => {
                    save!();
                    let proto = attempt!(coroutine::generator_prototype(ctx, top));
                    let mut frame = ctx.frames.pop().expect("es el marco actual");
                    frame.env = env;
                    let (is_entry, dst) = (frame.is_entry, frame.dst);
                    ctx.restore_realm(frame.caller_realm.take());
                    let registers = regs.iter_mut().map(std::mem::take).collect();
                    let generator = Value::Object(start_generator(ctx, frame, registers, &proto));
                    if is_entry {
                        return Ok(generator);
                    }
                    store_result(ctx, stack, dst, generator);
                    continue 'frame;
                }
                Op::Yield { dst, live, .. } => {
                    save!();
                    let value = reg!(dst).clone();
                    if let Some(suspended) = attempt!(suspend_generator(ctx, stack, live, &mut env, value, false)) {
                        return Ok(suspended);
                    }
                    regs = &mut stack[base..end];
                    pc = ctx.frames[top].pc as usize;
                }
                Op::DelegateYield { base: first } => {
                    save!();
                    let value = reg!(first + 4).clone();
                    let value = if code.is_async { attempt!(iterate::value_of(ctx, &value)) } else { value };
                    if let Some(suspended) = attempt!(suspend_generator(ctx, stack, first + 5, &mut env, value, true)) {
                        return Ok(suspended);
                    }
                    regs = &mut stack[base..end];
                }
                Op::Delegate { base, to } => {
                    save!();
                    let base = usize::from(base);
                    if !attempt!(iterate::delegate(ctx, &mut regs[base..base + 5], code.is_async)) {
                        jump_near!(to);
                    }
                }
                Op::DelegateDone { base, to } => {
                    save!();
                    let base = usize::from(base);
                    if attempt!(iterate::delegate_done(ctx, &mut regs[base..base + 5])) {
                        jump_near!(to);
                    }
                }
                Op::Await { src, live, .. } => {
                    save!();
                    let promise = attempt!(promise::from_value(ctx, &reg!(src)));
                    let mut frame = ctx.frames.pop().expect("es el marco actual");
                    frame.env = env;
                    let (is_entry, dst, is_detached) = (frame.is_entry, frame.dst, frame.is_detached);
                    ctx.restore_realm(frame.caller_realm.take());
                    let registers = take_registers(stack, &frame, live);
                    let result = coroutine::suspend_await(ctx, frame, registers, &promise, is_detached);
                    if is_entry {
                        return Ok(result);
                    }
                    store_result(ctx, stack, dst, result);
                    continue 'frame;
                }

                // -------------------------------------------------------------- lo demás
                // Están todas nombradas, en vez de decir «cualquier otra», para que el salto a cada instrucción no tenga que
                // comprobar antes si es una de las conocidas.
                Op::LoadHome { .. }
                | Op::TypeofGlobal { .. }
                | Op::InitGlobal { .. }
                | Op::Declare { .. }
                | Op::GetName { .. }
                | Op::TypeofName { .. }
                | Op::GetNameThis { .. }
                | Op::ResolveName { .. }
                | Op::LoadName { .. }
                | Op::SetName { .. }
                | Op::DeleteName { .. }
                | Op::SetVar { .. }
                | Op::Exp { .. }
                | Op::In { .. }
                | Op::InstanceOf { .. }
                | Op::DeleteElem { .. }
                | Op::GetSuper { .. }
                | Op::SetSuper { .. }
                | Op::NewPrivateName { .. }
                | Op::HasPrivate { .. }
                | Op::AddPrivate { .. }
                | Op::AddPrivateMethod { .. }
                | Op::InitElem { .. }
                | Op::InitMethod { .. }
                | Op::SetProto { .. }
                | Op::CopyProps { .. }
                | Op::RestProps { .. }
                | Op::Append { .. }
                | Op::AppendHole { .. }
                | Op::AppendSpread { .. }
                | Op::Concat { .. }
                | Op::ToText { .. }
                | Op::TemplateObject { .. }
                | Op::Regex { .. }
                | Op::SetHome { .. }
                | Op::SetFunctionName { .. }
                | Op::NewClass { .. }
                | Op::SetFields { .. }
                | Op::GetFields { .. }
                | Op::GetSuperConstructor { .. }
                | Op::BindThis { .. }
                | Op::MakeArguments { .. }
                | Op::MakeRest { .. }
                | Op::SpreadLast { .. }
                | Op::Throw { .. }
                | Op::ThrowError { .. }
                | Op::GetIterator { .. }
                | Op::GetAsyncIterator { .. }
                | Op::IterClose { .. }
                | Op::IterCloseSilent { .. }
                | Op::IterReturn { .. }
                | Op::CheckIterResult { .. }
                | Op::ForIn { .. }
                | Op::ImportMeta { .. }
                | Op::ImportCall { .. } => {
                    save!();
                    attempt!(rare::execute(ctx, &code, regs, env.as_ref(), op));
                }
            }
        }
    }
}

#[inline(always)]
fn current(env: &Option<Env>) -> &Env {
    env.as_ref().expect("el compilador solo pide variables de ámbitos que existen")
}
