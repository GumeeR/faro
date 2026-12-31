//! Las funciones de Rust a las que llama el código máquina: las llamadas, los casos que no son corrientes y todo lo que no compensa traducir.

use std::cell::Cell;
use std::cmp::Ordering;
use std::rc::Rc;

use super::layout::{env_address, from_words};
use super::{Code, SENTINEL};
use crate::binary::Element;
use crate::code::Op;
use crate::env::Env;
use crate::function::Closure;
use crate::function::new_closure;
use crate::object::{Flags, Kind, Object};
use crate::vm::arith::{self, Arith};
use crate::vm::call::{enter_call, enter_construct, leave, store_result};
use crate::vm::registers::{clear, is_true, set, store};
use crate::vm::{Frame, MAX_REGISTERS, constant_text, create, for_in, iterate, property, rare, scope};
use crate::{Context, JsResult, Value};

/// Lo que comparten Rust y el código máquina mientras este se ejecuta. Los registros `x19` a `x22` guardan copias de lo que hay aquí.
#[repr(C)]
pub(super) struct Bridge {
    /// Registro 0 de la función en marcha.
    pub regs: *mut Value,
    /// Su ámbito, como el puntero que hay en un [`Env`].
    pub env: usize,
    /// Los saltos que faltan para el próximo control.
    pub fuel: *const Cell<u32>,
    /// Cuántas veces ha cambiado la estructura de algún prototipo.
    pub epoch: *const Cell<u32>,
    /// La pila de marcos.
    pub frames: *mut Vec<Frame>,
    /// Dónde acaba la pila de registros.
    pub limit: usize,
    pub ctx: *mut Context,
    pub stack: *mut Vec<Value>,
    pub code: *const Code,
    /// Lo que ha devuelto la función por la que se entró.
    pub result: Value,
    pub error: Value,
    /// Por dónde se sale, según el motivo.
    pub exits: Exits,
}

/// Direcciones por las que el código máquina vuelve a Rust.
#[derive(Clone, Copy, Default)]
#[repr(C)]
pub(super) struct Exits {
    /// La función de encima es otra, y no se sabe seguir en ella.
    pub frame: usize,
    /// Ha terminado la función por la que se entró.
    pub done: usize,
    pub error: usize,
}

impl Bridge {
    /// Prepara la función de encima para que empiece o siga: sus registros, su ámbito y su código.
    pub fn focus(&mut self) {
        // SAFETY: los dos punteros son de quien ha entrado en el código máquina, que espera a que termine.
        let (ctx, stack) = unsafe { (&mut *self.ctx, &mut *self.stack) };
        let Some(frame) = ctx.frames.last_mut() else { return };
        let Some(code) = &frame.code else { return };
        let base = frame.base as usize;
        let end = base + usize::from(code.registers);
        if stack.len() < end {
            stack.resize(end, Value::Undefined);
        }
        let argc = frame.argc as usize;
        if frame.pc == 0 && argc < usize::from(code.params) {
            stack[base + argc + 1..=base + usize::from(code.params)].fill(Value::Undefined);
            // Una sola vez: un bucle que empieza en la primera instrucción vuelve a llegar aquí con `pc` a cero.
            frame.argc = u32::from(code.params);
        }
        self.code = Rc::as_ptr(code);
        self.env = env_address(frame.env.as_ref());
        self.regs = stack[base..end].as_mut_ptr();
        self.limit = stack.as_ptr_range().end.addr();
    }
}

/// Lo que necesita casi todo: el contexto, los registros y la instrucción.
struct Scene<'a> {
    ctx: &'a mut Context,
    code: &'a Code,
    regs: &'a mut [Value],
    pc: usize,
    top: usize,
}

/// # Safety
///
/// `bridge` tiene que ser el puente con el que se ha entrado en el código máquina, y no puede haber otra referencia a lo que lleva.
unsafe fn scene<'a>(bridge: *mut Bridge, pc: u64) -> Scene<'a> {
    // SAFETY: lo promete quien llama. El código sigue vivo porque lo tiene el marco de encima.
    let (ctx, code, regs) = unsafe {
        let code = &*(*bridge).code;
        (&mut *(*bridge).ctx, code, std::slice::from_raw_parts_mut((*bridge).regs, usize::from(code.registers)))
    };
    let top = ctx.frames.len() - 1;
    // El intérprete también deja apuntada la siguiente.
    ctx.frames[top].pc = pc as u32 + 1;
    Scene { ctx, code, regs, pc: pc as usize, top }
}

/// Convierte el resultado en lo que espera el código máquina: 0, o [`SENTINEL`] si hay que lanzar un error.
///
/// # Safety
///
/// Como [`scene`].
unsafe fn settle(bridge: *mut Bridge, result: JsResult<u64>) -> u64 {
    match result {
        Ok(answer) => answer,
        Err(error) => {
            // SAFETY: lo promete quien llama.
            unsafe { (*bridge).error = error };
            SENTINEL
        }
    }
}

/// Ejecuta una instrucción que no salta ni llama.
///
/// # Safety
///
/// Como [`scene`], y lo mismo todas las que siguen.
pub(super) unsafe extern "C" fn perform(bridge: *mut Bridge, pc: u64) -> u64 {
    // SAFETY: lo promete quien llama.
    let mut scene = unsafe { scene(bridge, pc) };
    let result = scene.perform();
    // SAFETY: igual.
    unsafe {
        (*bridge).env = env_address((&(*(*bridge).ctx).frames)[scene.top].env.as_ref());
        settle(bridge, result.map(|()| 0))
    }
}

/// Decide si una instrucción salta: 1 si lo hace y 0 si no. Con `IterNext`, 2 si hay que saltarse las dos siguientes.
pub(super) unsafe extern "C" fn decide(bridge: *mut Bridge, pc: u64) -> u64 {
    // SAFETY: lo promete quien llama.
    let mut scene = unsafe { scene(bridge, pc) };
    let result = scene.decide();
    // SAFETY: igual.
    unsafe { settle(bridge, result) }
}

/// Hace una llamada. Devuelve dónde se sigue, o 0 si era una función de Rust y ya está hecha.
pub(super) unsafe extern "C" fn call(bridge: *mut Bridge, pc: u64, resume: usize) -> usize {
    // SAFETY: lo promete quien llama.
    let Scene { ctx, code, regs, pc, top } = unsafe { scene(bridge, pc) };
    ctx.frames[top].resume = resume;
    let base = ctx.frames[top].base as usize;
    if let Op::Call { dst, func, argc } | Op::CallPlain { dst, func, argc } = code.ops[pc] {
        if matches!(code.ops[pc], Op::CallPlain { .. }) {
            store(&mut regs[usize::from(func) + 1], Value::Undefined);
        }
        // SAFETY: igual; después no se vuelve a usar ninguna de las referencias de arriba.
        let start = unsafe { hop(bridge, base, usize::from(func), usize::from(argc), dst) };
        if start != 0 {
            return start;
        }
    }
    if matches!(
        code.ops[pc],
        Op::CallArray { .. } | Op::NewArrayArgs { .. } | Op::SuperCallArray { .. } | Op::SuperCallForward { .. }
    ) {
        // SAFETY: igual, y tampoco se vuelven a usar.
        return unsafe { call_with_list(bridge, pc as u64, base, resume) };
    }
    // SAFETY: igual que arriba.
    let Scene { ctx, code, regs, pc, .. } = unsafe { scene(bridge, pc as u64) };
    let (dst, entered) = match code.ops[pc] {
        Op::Call { dst, func, argc } => (dst, enter_call(ctx, regs, base, usize::from(func), usize::from(argc), dst)),
        Op::CallPlain { dst, func, argc } => {
            set(&mut regs[usize::from(func) + 1], Value::Undefined);
            (dst, enter_call(ctx, regs, base, usize::from(func), usize::from(argc), dst))
        }
        Op::New { dst, func, argc } => {
            (dst, enter_construct(ctx, regs, base, usize::from(func), usize::from(argc), dst, None))
        }
        Op::SuperCall { dst, func, argc } => {
            let entered = create::check_super(ctx, &regs[usize::from(func)]).and_then(|()| {
                let new_target = regs[usize::from(func) + 1].as_object().cloned();
                enter_construct(ctx, regs, base, usize::from(func), usize::from(argc), dst, new_target)
            });
            (dst, entered)
        }
        op => unreachable!("{op:?} no es una llamada"),
    };
    match entered {
        Ok(Some(value)) => {
            set(&mut regs[usize::from(dst)], value);
            0
        }
        // SAFETY: igual que arriba; las referencias de antes ya no se usan.
        Ok(None) => unsafe { follow(bridge) },
        // SAFETY: igual.
        Err(error) => unsafe {
            (*bridge).error = error;
            (*bridge).exits.error
        },
    }
}

/// Dónde empieza la función cuyo marco se acaba de apilar.
///
/// # Safety
///
/// Como [`scene`].
unsafe fn follow(bridge: *mut Bridge) -> usize {
    // SAFETY: lo promete quien llama.
    unsafe {
        (*bridge).focus();
        let start = (*(*bridge).code).native.start(&*(*bridge).ctx);
        if start == 0 { (*bridge).exits.frame } else { start }
    }
}

/// Una llamada con los argumentos en una lista, como `f(...lista)`: los coloca en la pila, que puede tener que crecer.
///
/// # Safety
///
/// Como [`scene`].
unsafe fn call_with_list(bridge: *mut Bridge, pc: u64, base: usize, resume: usize) -> usize {
    // SAFETY: lo promete quien llama. La pila no se toca hasta que se deja de usar `regs`.
    let Scene { ctx, code, regs, pc, top } = unsafe { scene(bridge, pc) };
    let op = code.ops[pc];
    let mut prepare = || -> JsResult<(u16, u16, bool, Option<Object>, Vec<Value>)> {
        let mut spread = |func: u16| create::spread_arguments(&mut regs[usize::from(func) + 2]);
        Ok(match op {
            Op::CallArray { dst, func } => (dst, func, false, None, spread(func)),
            Op::NewArrayArgs { dst, func } => (dst, func, true, None, spread(func)),
            Op::SuperCallArray { dst, func } => {
                let args = spread(func);
                create::check_super(ctx, &regs[usize::from(func)])?;
                (dst, func, true, regs[usize::from(func) + 1].as_object().cloned(), args)
            }
            Op::SuperCallForward { dst, func } => {
                create::check_super(ctx, &regs[usize::from(func)])?;
                let frame = &mut ctx.frames[top];
                let args = frame.args.take().map_or(Vec::new(), Vec::from);
                (dst, func, true, frame.new_target.clone(), args)
            }
            op => unreachable!("{op:?} no lleva una lista"),
        })
    };
    let mut run = || -> JsResult<bool> {
        let (dst, func, is_new, new_target, args) = prepare()?;
        // SAFETY: lo promete quien llama, y `regs` ya no se usa.
        let (ctx, stack) = unsafe { (&mut *(*bridge).ctx, &mut *(*bridge).stack) };
        let (func, argc) = (usize::from(func), args.len());
        let first = base + func + 2;
        if first + argc > stack.len() {
            ctx.check_registers(first + argc)?;
            stack.resize(first + argc, Value::Undefined);
        }
        stack[first..].iter_mut().zip(args).for_each(|(slot, value)| store(slot, value));
        let regs = &mut stack[base..];
        let entered = if is_new {
            enter_construct(ctx, regs, base, func, argc, dst, new_target)?
        } else {
            enter_call(ctx, regs, base, func, argc, dst)?
        };
        let Some(value) = entered else { return Ok(true) };
        clear(&mut stack[first..first + argc]);
        set(&mut stack[base + usize::from(dst)], value);
        Ok(false)
    };
    match run() {
        // SAFETY: lo promete quien llama; ya no queda ninguna de las referencias de arriba.
        Ok(true) => unsafe { follow(bridge) },
        // SAFETY: igual. La pila puede haber cambiado de sitio: se sigue por donde se recuperan los registros.
        Ok(false) => unsafe {
            (*bridge).focus();
            resume
        },
        // SAFETY: igual.
        Err(error) => unsafe {
            (*bridge).error = error;
            (*bridge).exits.error
        },
    }
}

/// Apila el marco de una llamada a una función corriente del mismo mundo.
#[inline(always)]
pub(super) fn push_frame(
    frames: &mut Vec<Frame>,
    code: &Rc<Code>,
    closure: &Closure,
    function: &Object,
    this: Value,
    (base, argc, dst): (u32, u32, u16),
    is_entry: bool,
) {
    let (code, env, function) = (Some(code.clone()), closure.env.clone(), Some(function.clone()));
    push_in_place(frames, || Frame { code, env, function, this, base, argc, dst, is_entry, ..Frame::empty() });
}

/// Lo mismo para una función de Rust.
#[inline(always)]
pub(crate) fn push_native_frame(frames: &mut Vec<Frame>, function: &Object, this: &Value, is_construct: bool) {
    let (function, this) = (Some(function.clone()), this.clone());
    push_in_place(frames, || Frame { function, this, is_construct, ..Frame::empty() });
}

/// Escribe un marco directamente donde va a quedarse: montarlo antes y copiarlo cuesta más que todo lo demás.
#[inline(always)]
fn push_in_place(frames: &mut Vec<Frame>, frame: impl FnOnce() -> Frame) {
    let length = frames.len();
    if length == frames.capacity() {
        frames.reserve(1);
    }
    // SAFETY: hay sitio para uno más, y no se cuenta hasta que está escrito.
    unsafe {
        frames.as_mut_ptr().add(length).write(frame());
        frames.set_len(length + 1);
    }
}

/// El camino corto de una llamada: de una función traducida a otra corriente, también traducida y del mismo mundo. Devuelve dónde empieza, o 0 si no es el caso y
/// entonces no ha hecho nada.
///
/// # Safety
///
/// Como [`scene`].
#[inline(always)]
unsafe fn hop(bridge: *mut Bridge, base: usize, func: usize, argc: usize, dst: u16) -> usize {
    // SAFETY: lo promete quien llama.
    let (ctx, stack) = unsafe { (&mut *(*bridge).ctx, &mut *(*bridge).stack) };
    let Some(Value::Object(function)) = stack.get(base + func) else { return 0 };
    if function.has_flag(Flags::CLASS) {
        return 0;
    }
    let kind = function.kind();
    let Kind::Closure(closure) = &*kind else { return 0 };
    let Some(code) = closure.template.code.get() else { return 0 };
    let start = code.native.start(ctx);
    let is_plain = !(code.needs_arguments || code.is_async || code.is_generator);
    let (new_base, params, registers) = (base + func + 1, usize::from(code.params), usize::from(code.registers));
    let end = new_base + registers;
    if start == 0
        || !is_plain
        || !closure.realm.ptr_eq(ctx.current_realm())
        || !ctx.has_room_for_frame()
        || ctx.registers_below + end > MAX_REGISTERS
        || ctx.meter.fuel.get() < 2
    {
        return 0;
    }
    ctx.meter.fuel.set(ctx.meter.fuel.get() - 1);
    let this = stack[new_base].clone();
    // Con los que faltan, que se ponen aquí mismo: si la función empieza por un bucle, no hay que volver a borrarlos.
    let given = argc.max(params) as u32;
    push_frame(&mut ctx.frames, code, closure, function, this, (new_base as u32, given, dst), false);
    let env = env_address(closure.env.as_ref());
    let code = Rc::as_ptr(code);
    drop(kind);
    if stack.len() < end {
        // Con sitio de sobra, para que las siguientes no tengan que venir por aquí.
        let most = MAX_REGISTERS - ctx.registers_below;
        stack.resize((end * 2).clamp(end, most.max(end)), Value::Undefined);
    }
    let limit = stack.as_ptr_range().end.addr();
    let regs = &mut stack[new_base..end.max(new_base + 1 + argc)];
    if argc < params {
        // Lo que falta es `undefined`.
        regs[argc + 1..=params].iter_mut().for_each(|value| store(value, Value::Undefined));
    } else if argc > params {
        // Y lo que sobra cae en registros que la función usará para otra cosa.
        clear(&mut regs[params + 1..=argc]);
    }
    // SAFETY: igual.
    unsafe {
        (*bridge).code = code;
        (*bridge).env = env;
        (*bridge).regs = regs.as_mut_ptr();
        (*bridge).limit = limit;
    }
    start
}

/// Termina la función con lo que hay en `regs[src]`, o con `undefined` si `src` es [`SENTINEL`]. Devuelve dónde se sigue.
pub(super) unsafe extern "C" fn finish(bridge: *mut Bridge, src: u64) -> usize {
    // SAFETY: lo promete quien llama.
    let (ctx, stack, regs) = unsafe {
        let size = usize::from((*(*bridge).code).registers);
        (&mut *(*bridge).ctx, &mut *(*bridge).stack, std::slice::from_raw_parts_mut((*bridge).regs, size))
    };
    let value = if src == SENTINEL { Value::Undefined } else { std::mem::take(&mut regs[src as usize]) };
    clear(regs);
    let top = ctx.frames.len() - 1;
    let frame = &ctx.frames[top];
    // El camino corto: volver de una función corriente a otra traducida.
    if !(frame.is_entry || frame.is_construct)
        && frame.owner.is_none()
        && frame.caller_realm.is_none()
        && ctx.frames[top - 1].resume != 0
    {
        let dst = usize::from(frame.dst);
        ctx.frames.pop();
        let caller = &mut ctx.frames[top - 1];
        let resume = std::mem::take(&mut caller.resume);
        let base = caller.base as usize;
        store(&mut stack[base + dst], value);
        // SAFETY: igual. Los registros de quien llamó ya estaban en la pila.
        unsafe {
            (*bridge).code = caller.code.as_ref().map_or(std::ptr::null(), Rc::as_ptr);
            (*bridge).env = env_address(caller.env.as_ref());
            (*bridge).regs = stack[base..].as_mut_ptr();
        }
        return resume;
    }
    let (is_entry, dst) = (ctx.frames[top].is_entry, ctx.frames[top].dst);
    let value = leave(ctx, top, value);
    if is_entry {
        // SAFETY: igual.
        unsafe {
            (*bridge).result = value;
            return (*bridge).exits.done;
        }
    }
    store_result(ctx, stack, dst, value);
    let resume = ctx.frames.last_mut().map_or(0, |frame| std::mem::take(&mut frame.resume));
    // SAFETY: igual; las referencias de antes ya no se usan.
    unsafe {
        if resume == 0 {
            return (*bridge).exits.frame;
        }
        (*bridge).focus();
    }
    resume
}

/// El control que se hace cada cierto número de vueltas.
pub(super) unsafe extern "C" fn checkpoint(bridge: *mut Bridge, pc: u64) -> u64 {
    // SAFETY: lo promete quien llama.
    let result = unsafe { scene(bridge, pc) }.ctx.tick();
    // SAFETY: igual.
    unsafe { settle(bridge, result.map(|()| 0)) }
}

/// Suelta un valor que estaba en un registro o en un objeto y que ya no tiene más dueños.
///
/// # Safety
///
/// Las dos palabras tienen que ser las de un `Value` que nadie va a volver a usar.
pub(super) unsafe extern "C" fn release(tag: u64, payload: u64) {
    // SAFETY: lo promete quien llama.
    drop(unsafe { from_words(tag, payload) });
}

/// `a === b`, con los dos valores en la memoria.
///
/// # Safety
///
/// Las dos direcciones tienen que ser las de dos registros de la función que se está ejecutando.
pub(super) unsafe extern "C" fn strict_equals(a: *const Value, b: *const Value) -> u64 {
    // SAFETY: lo promete quien llama.
    u64::from(unsafe { (*a).strict_equals(&*b) })
}

/// `a % b`
pub(super) extern "C" fn remainder(a: f64, b: f64) -> f64 {
    arith::remainder(a, b)
}

impl Scene<'_> {
    fn env(&self) -> &Env {
        self.ctx.frames[self.top].env.as_ref().expect("el compilador solo pide variables de ámbitos que existen")
    }

    fn put(&mut self, dst: u16, value: Value) {
        set(&mut self.regs[usize::from(dst)], value);
    }

    fn perform(&mut self) -> JsResult<()> {
        let op = self.code.ops[self.pc];
        let is_strict = |scene: &Scene<'_>| scene.code.is_strict_at(scene.pc + 1);
        macro_rules! reg {
            ($r:expr) => {
                self.regs[usize::from($r)]
            };
        }
        macro_rules! arith {
            ($dst:expr, $a:expr, $b:expr, $op:ident) => {{
                let value = arith::arith(self.ctx, Arith::$op, &reg!($a), &reg!($b))?;
                self.put($dst, value);
            }};
        }
        macro_rules! arith_int {
            ($dst:expr, $a:expr, $value:expr, $op:ident) => {{
                let value = arith::arith(self.ctx, Arith::$op, &reg!($a), &Value::Int(i32::from($value)))?;
                self.put($dst, value);
            }};
        }
        match op {
            Op::Move { dst, src } => self.put(dst, reg!(src).clone()),
            Op::LoadConst { dst, index } => self.put(dst, self.code.constants[index as usize].clone()),
            Op::LoadEmpty { dst } => self.put(dst, Value::Empty),
            Op::LoadCallee { dst } => self.put(dst, Value::from(self.ctx.frames[self.top].function.as_ref())),
            Op::LoadNewTarget { dst } => self.put(dst, Value::from(self.ctx.frames[self.top].new_target.as_ref())),
            Op::LoadGlobalThis { dst } => self.put(dst, Value::Object(self.ctx.current_realm().global_this())),
            Op::CoerceThis => match &reg!(0u16) {
                Value::Object(_) => {}
                Value::Undefined | Value::Null => self.put(0, Value::Object(self.ctx.current_realm().global_this())),
                other => {
                    let object = other.to_object(self.ctx)?;
                    self.put(0, Value::Object(object));
                }
            },
            Op::Clear { first, count } => {
                self.regs[usize::from(first)..usize::from(first) + usize::from(count)].fill(Value::Undefined);
            }
            Op::CheckInit { src, name } => {
                if reg!(src).is_empty_marker() {
                    let name = constant_text(self.code, name).to_std_string();
                    return Err(scope::uninitialized(self.ctx, &name));
                }
            }
            Op::CheckThis { src } => {
                if reg!(src).is_empty_marker() {
                    return Err(scope::uninitialized_this(self.ctx));
                }
            }
            Op::PushEnv { scope } => {
                let parent = self.ctx.frames[self.top].env.take();
                let env = scope::push_env(self.ctx, &self.code.scopes[scope as usize], parent);
                self.ctx.frames[self.top].env = Some(env);
            }
            Op::PushWith { src, scope } => {
                let parent = self.ctx.frames[self.top].env.clone();
                let env = scope::push_with(self.ctx, &self.code.scopes[scope as usize], parent, &reg!(src))?;
                self.ctx.frames[self.top].env = Some(env);
            }
            Op::PopEnv { depth } => {
                let env = &mut self.ctx.frames[self.top].env;
                while let Some(inner) = env.take_if(|env| env.scope().depth > depth) {
                    *env = inner.parent().cloned();
                }
            }
            Op::CopyEnv => {
                let env = self.ctx.frames[self.top].env.take();
                self.ctx.frames[self.top].env = env.map(|env| env.duplicate());
            }
            Op::GetEnv { dst, depth, slot } => {
                let env = self.env().up(depth).clone();
                match env.initialized(usize::from(slot)).map(|value| value.clone()) {
                    Some(value) => self.put(dst, value),
                    None => return Err(scope::uninitialized_slot(self.ctx, &env, usize::from(slot))),
                }
            }
            Op::SetEnv { src, depth, slot } => {
                let env = self.env().up(depth).clone();
                if !env.replace(usize::from(slot), &reg!(src)) {
                    return Err(scope::uninitialized_slot(self.ctx, &env, usize::from(slot)));
                }
            }
            Op::InitEnv { src, depth, slot } => self.env().up(depth).set(usize::from(slot), reg!(src).clone()),
            Op::GetImport { dst, depth, index } => {
                let env = self.env().up(depth).clone();
                let value = scope::get_import(self.ctx, &env, usize::from(index))?;
                self.put(dst, value);
            }
            Op::GetGlobal { dst, cache } => {
                let cache = &self.code.caches[cache as usize];
                let found = scope::cached_global(self.ctx, cache).map(|value| value.clone());
                let value = match found {
                    Some(value) => Some(value),
                    None => scope::get_global(self.ctx, cache)?,
                };
                match value {
                    Some(value) => self.put(dst, value),
                    None => return Err(scope::not_defined(self.ctx, &cache.key)),
                }
            }
            Op::SetGlobal { src, cache } => {
                let (value, strict) = (reg!(src).clone(), is_strict(self));
                scope::set_global(self.ctx, &self.code.caches[cache as usize], value, strict)?;
            }
            Op::Add { dst, a, b } => {
                let value = arith::add(self.ctx, &reg!(a), &reg!(b))?;
                self.put(dst, value);
            }
            Op::AddInt { dst, a, value } => {
                let value = arith::add(self.ctx, &reg!(a), &Value::Int(i32::from(value)))?;
                self.put(dst, value);
            }
            Op::Sub { dst, a, b } => arith!(dst, a, b, Sub),
            Op::Mul { dst, a, b } => arith!(dst, a, b, Mul),
            Op::Div { dst, a, b } => arith!(dst, a, b, Div),
            Op::Rem { dst, a, b } => arith!(dst, a, b, Rem),
            Op::BitAnd { dst, a, b } => arith!(dst, a, b, BitAnd),
            Op::BitOr { dst, a, b } => arith!(dst, a, b, BitOr),
            Op::BitXor { dst, a, b } => arith!(dst, a, b, BitXor),
            Op::Shl { dst, a, b } => arith!(dst, a, b, Shl),
            Op::Shr { dst, a, b } => arith!(dst, a, b, Shr),
            Op::UShr { dst, a, b } => arith!(dst, a, b, UShr),
            Op::SubInt { dst, a, value } => arith_int!(dst, a, value, Sub),
            Op::BitAndInt { dst, a, value } => arith_int!(dst, a, value, BitAnd),
            Op::BitOrInt { dst, a, value } => arith_int!(dst, a, value, BitOr),
            Op::ShlInt { dst, a, value } => arith_int!(dst, a, value, Shl),
            Op::ShrInt { dst, a, value } => arith_int!(dst, a, value, Shr),
            Op::UShrInt { dst, a, value } => arith_int!(dst, a, value, UShr),
            Op::Inc { dst, src } => {
                let value = arith::step(self.ctx, &reg!(src), 1)?;
                self.put(dst, value);
            }
            Op::Dec { dst, src } => {
                let value = arith::step(self.ctx, &reg!(src), -1)?;
                self.put(dst, value);
            }
            Op::Bump { reg, by } => {
                let value = arith::step(self.ctx, &reg!(reg), i32::from(by))?;
                self.put(reg, value);
            }
            Op::ToNumeric { dst, src } => {
                let value = reg!(src).to_numeric(self.ctx)?;
                self.put(dst, value);
            }
            Op::ToNumber { dst, src } => {
                let value = Value::number(reg!(src).to_number(self.ctx)?);
                self.put(dst, value);
            }
            Op::Neg { dst, src } => {
                let value = arith::negate(self.ctx, &reg!(src))?;
                self.put(dst, value);
            }
            Op::BitNot { dst, src } => {
                let value = arith::bit_not(self.ctx, &reg!(src))?;
                self.put(dst, value);
            }
            Op::Not { dst, src } => self.put(dst, Value::Bool(!is_true(&reg!(src)))),
            Op::Typeof { dst, src } => {
                let name = self.ctx.type_name(&reg!(src));
                self.put(dst, name);
            }
            Op::Eq { dst, .. }
            | Op::Ne { dst, .. }
            | Op::StrictEq { dst, .. }
            | Op::StrictNe { dst, .. }
            | Op::Lt { dst, .. }
            | Op::Le { dst, .. }
            | Op::Gt { dst, .. }
            | Op::Ge { dst, .. } => {
                let answer = self.decide()? == 1;
                self.put(dst, Value::Bool(answer));
            }
            Op::GetProp { dst, object, cache } => {
                let cache = &self.code.caches[usize::from(cache)];
                let found = property::cached_own(&reg!(object), cache).map(|value| value.clone());
                let value = match found {
                    Some(value) => value,
                    None => property::get(self.ctx, &reg!(object), cache)?,
                };
                self.put(dst, value);
            }
            Op::GetLength { dst, object, cache } => {
                let value = match &reg!(object) {
                    Value::Object(object) if object.is_array() => Value::from(object.array_length()),
                    Value::String(text) => Value::from(text.len()),
                    other => {
                        let cache = &self.code.caches[usize::from(cache)];
                        match property::typed_length(self.ctx, other, cache) {
                            Some(length) => Value::from(length),
                            None => property::get(self.ctx, other, cache)?,
                        }
                    }
                };
                self.put(dst, value);
            }
            Op::SetProp { object, src, cache } | Op::InitProp { object, src, cache } => {
                let cache = &self.code.caches[usize::from(cache)];
                let value = reg!(src).clone();
                let pending = match &reg!(object) {
                    Value::Object(object) => property::cached_set(self.ctx, object, cache, value),
                    _ => Err(value),
                };
                if let Err(value) = pending {
                    if matches!(op, Op::InitProp { .. }) {
                        property::init(self.ctx, &reg!(object), cache, value)?;
                    } else {
                        let strict = is_strict(self);
                        property::set(self.ctx, &reg!(object), cache, value, strict)?;
                    }
                }
            }
            Op::GetElem { dst, object, key } => {
                let found = property::dense_element(&reg!(object), &reg!(key)).map(|value| value.clone());
                let value = match found {
                    Some(value) => value,
                    None => match property::typed_element(&reg!(object), &reg!(key)) {
                        Some(Element::Int(n)) => Value::Int(n),
                        Some(Element::Number(n)) => Value::Number(n),
                        Some(element) => Value::from(element),
                        None => property::get_element(self.ctx, &reg!(object), &reg!(key))?,
                    },
                };
                self.put(dst, value);
            }
            Op::SetElem { object, key, src } => {
                let value = reg!(src).clone();
                if let Err(value) = property::fast_set_element(&reg!(object), &reg!(key), value)
                    && !property::set_typed_element(&reg!(object), &reg!(key), &value)
                {
                    let strict = is_strict(self);
                    property::set_element(self.ctx, &reg!(object), &reg!(key), value, strict)?;
                }
            }
            Op::ToPropertyKey { dst, src } => {
                let key = match &reg!(src) {
                    &Value::Int(index) if index >= 0 => Value::Int(index),
                    other => create::to_property_key(self.ctx, other)?,
                };
                self.put(dst, key);
            }
            Op::CheckObject { src, key } => {
                if reg!(src).is_nullish() {
                    return Err(self.ctx.unreadable(&reg!(src), &reg!(key)));
                }
            }
            Op::CheckDestructure { src, name } => {
                if reg!(src).is_nullish() {
                    return Err(self.ctx.not_destructurable(&reg!(src), constant_text(self.code, name)));
                }
            }
            Op::GetPrivate { dst, object, name } => {
                let value = property::get_private(self.ctx, &reg!(object), &reg!(name))?;
                self.put(dst, value);
            }
            Op::SetPrivate { object, name, src } => {
                let value = reg!(src).clone();
                property::set_private(self.ctx, &reg!(object), &reg!(name), value)?;
            }
            Op::NewObject { dst } => {
                let object = self.ctx.new_object();
                self.put(dst, Value::Object(object));
            }
            Op::NewLiteral { dst, first, literal } => {
                let literal = &self.code.literals[usize::from(literal)];
                let first = usize::from(first);
                let object = create::new_literal(self.ctx, literal, &mut self.regs[first..first + literal.keys.len()]);
                self.put(dst, Value::Object(object));
            }
            Op::NewArray { dst, first, count } => {
                let first = usize::from(first);
                let array = create::new_array(self.ctx, &mut self.regs[first..first + usize::from(count)]);
                self.put(dst, Value::Object(array));
            }
            Op::MakeFunction { dst, index } => {
                let env = self.ctx.frames[self.top].env.clone();
                let function = new_closure(self.ctx, &self.code.functions[index as usize], env);
                self.put(dst, Value::Object(function));
            }
            op => {
                let frame = &self.ctx.frames[self.top];
                let code = frame.code.clone().expect("solo se ejecutan marcos con código");
                let env = frame.env.clone();
                rare::execute(self.ctx, &code, self.regs, env.as_ref(), op)?;
            }
        }
        Ok(())
    }

    fn decide(&mut self) -> JsResult<u64> {
        let op = self.code.ops[self.pc];
        macro_rules! reg {
            ($r:expr) => {
                self.regs[usize::from($r)]
            };
        }
        macro_rules! order {
            ($a:expr, $b:expr, $pattern:pat) => {
                matches!(arith::compare(self.ctx, &reg!($a), &reg!($b))?, $pattern)
            };
        }
        macro_rules! order_int {
            ($a:expr, $value:expr, $pattern:pat) => {
                matches!(arith::compare(self.ctx, &reg!($a), &Value::Int(i32::from($value)))?, $pattern)
            };
        }
        let answer = match op {
            Op::Eq { a, b, .. } | Op::JumpEq { a, b, .. } => arith::loose_equals(self.ctx, &reg!(a), &reg!(b))?,
            Op::Ne { a, b, .. } | Op::JumpNotEq { a, b, .. } => !arith::loose_equals(self.ctx, &reg!(a), &reg!(b))?,
            Op::StrictEq { a, b, .. } | Op::JumpStrictEq { a, b, .. } => reg!(a).strict_equals(&reg!(b)),
            Op::StrictNe { a, b, .. } | Op::JumpNotStrictEq { a, b, .. } => !reg!(a).strict_equals(&reg!(b)),
            Op::Lt { a, b, .. } | Op::JumpLt { a, b, .. } => order!(a, b, Some(Ordering::Less)),
            Op::JumpNotLt { a, b, .. } => !order!(a, b, Some(Ordering::Less)),
            Op::Le { a, b, .. } | Op::JumpLe { a, b, .. } => order!(a, b, Some(Ordering::Less | Ordering::Equal)),
            Op::JumpNotLe { a, b, .. } => !order!(a, b, Some(Ordering::Less | Ordering::Equal)),
            Op::Gt { a, b, .. } | Op::JumpGt { a, b, .. } => order!(a, b, Some(Ordering::Greater)),
            Op::JumpNotGt { a, b, .. } => !order!(a, b, Some(Ordering::Greater)),
            Op::Ge { a, b, .. } | Op::JumpGe { a, b, .. } => order!(a, b, Some(Ordering::Greater | Ordering::Equal)),
            Op::JumpNotGe { a, b, .. } => !order!(a, b, Some(Ordering::Greater | Ordering::Equal)),
            Op::JumpLtInt { a, value, .. } => order_int!(a, value, Some(Ordering::Less)),
            Op::JumpNotLtInt { a, value, .. } => !order_int!(a, value, Some(Ordering::Less)),
            Op::JumpGtInt { a, value, .. } => order_int!(a, value, Some(Ordering::Greater)),
            Op::JumpNotGtInt { a, value, .. } => !order_int!(a, value, Some(Ordering::Greater)),
            Op::JumpStrictEqInt { a, value, .. } => reg!(a).is_int(value),
            Op::JumpNotStrictEqInt { a, value, .. } => !reg!(a).is_int(value),
            Op::JumpIf { src, .. } => is_true(&reg!(src)),
            Op::JumpIfNot { src, .. } => !is_true(&reg!(src)),
            Op::JumpNullish { src, .. } => reg!(src).is_nullish(),
            Op::JumpNotNullish { src, .. } => !reg!(src).is_nullish(),
            Op::JumpUndefined { src, .. } => reg!(src).is_undefined(),
            Op::JumpNotUndefined { src, .. } => !reg!(src).is_undefined(),
            Op::CheckReturn { src, .. } => match &reg!(src) {
                Value::Object(_) => true,
                Value::Undefined => false,
                _ => return Err(self.ctx.type_error("Derived constructors may only return object or undefined")),
            },
            Op::IterNext { dst, iter, .. } => {
                let next = self.code.ops[self.pc + 1];
                match iterate::next(self.ctx, self.regs, usize::from(iter), next)? {
                    iterate::Step::Value(value) => {
                        self.put(dst, value);
                        return Ok(2);
                    }
                    iterate::Step::Done => true,
                    iterate::Step::Call => false,
                }
            }
            Op::IterResult { dst, result, .. } => match iterate::iter_result(self.ctx, &reg!(result))? {
                Some(value) => {
                    self.put(dst, value);
                    false
                }
                None => true,
            },
            Op::IterSkip { result, .. } => iterate::is_done(self.ctx, &reg!(result))?,
            Op::UnpackArray { first, count, .. } => {
                let first = usize::from(first);
                iterate::unpack(self.ctx, &mut self.regs[first..first + usize::from(count)])
            }
            Op::ForInNext { dst, iter, .. } => match for_in::next(self.ctx, &reg!(iter))? {
                Some(key) => {
                    self.put(dst, key);
                    false
                }
                None => true,
            },
            Op::Delegate { base, .. } => {
                let base = usize::from(base);
                !iterate::delegate(self.ctx, &mut self.regs[base..base + 5], self.code.is_async)?
            }
            Op::DelegateDone { base, .. } => {
                let base = usize::from(base);
                iterate::delegate_done(self.ctx, &mut self.regs[base..base + 5])?
            }
            op => unreachable!("{op:?} no decide nada"),
        };
        Ok(u64::from(answer))
    }
}
