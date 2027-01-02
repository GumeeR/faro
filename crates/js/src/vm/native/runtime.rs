//! Las funciones de Rust a las que llama el código máquina: las llamadas, los casos que no son corrientes y todo lo que no compensa traducir.

use std::cell::Cell;
use std::cmp::Ordering;
use std::rc::Rc;

use super::layout::{env_address, from_words};
use super::{Code, SENTINEL};
use crate::binary::Element;
use crate::code::{Op, Reg};
use crate::env::Env;
use crate::function::{Closure, Forward, NativeFn, call_here, call_rust, new_closure};
use crate::object::{Flags, Kind, Object};
use crate::vm::arith::{self, Arith};
use crate::vm::call::{
    Reached, call_accessor, enter_accessor, enter_call, enter_construct, leave, place_accessor, reach_through,
    store_result,
};
use crate::vm::property::Held;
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
    let mut op = code.ops[pc];
    if let Op::CallForward { dst, func, list } = op {
        let env = ctx.frames[top].env.clone();
        match create::forwarded_arguments(ctx, code, regs, env.as_ref(), func, list) {
            Some(args) => {
                let base = ctx.frames[top].base as usize;
                let list = ListCall { dst, func: func + 1, is_new: false, new_target: None, args };
                // SAFETY: igual, y no se vuelve a usar ninguna de las referencias de arriba.
                return unsafe { call_with_list(bridge, Ok(list), base, resume) };
            }
            None => op = Op::Call { dst, func, argc: 2 },
        }
    }
    if let Op::Call { dst, func, argc } | Op::CallPlain { dst, func, argc } = op {
        let first = usize::from(func);
        if matches!(op, Op::CallPlain { .. }) {
            store(&mut regs[first + 1], Value::Undefined);
        }
        if let Value::Object(function) = &regs[first]
            && let Kind::Native(native) = &*function.kind()
        {
            if native.code.is_forward() {
                let base = ctx.frames[top].base as usize;
                // SAFETY: igual que abajo.
                return unsafe { forward(bridge, base, (first, usize::from(argc)), dst, resume) };
            }
            let result =
                call_rust(ctx, function, native, &regs[first + 1], &regs[first + 2..first + 2 + usize::from(argc)]);
            // SAFETY: lo promete quien llama, y no se vuelve a usar ninguna de las referencias de arriba.
            return unsafe { done(bridge, dst, result) };
        }
    }
    ctx.frames[top].resume = resume;
    let base = ctx.frames[top].base as usize;
    if let Op::Call { dst, func, argc } | Op::CallPlain { dst, func, argc } = op {
        let at = base + usize::from(func);
        // SAFETY: igual; después no se vuelve a usar ninguna de las referencias de arriba.
        let start = unsafe { hop(bridge, Target::At(at), at + 1, usize::from(argc), dst, false) };
        if start != 0 {
            return start;
        }
    }
    // SAFETY: igual que arriba.
    if let Some(list) = list_call(unsafe { scene(bridge, pc as u64) }) {
        // SAFETY: igual, y tampoco se vuelven a usar.
        return unsafe { call_with_list(bridge, list, base, resume) };
    }
    // SAFETY: igual que arriba.
    let Scene { ctx, regs, .. } = unsafe { scene(bridge, pc as u64) };
    let (dst, entered) = match op {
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

/// Lee o escribe una propiedad con nombre de la que el código máquina no sabe bastante. Si lo que hay es una función, la llama. Devuelve lo mismo que [`call`].
pub(super) unsafe extern "C" fn access(bridge: *mut Bridge, pc: u64, resume: usize) -> usize {
    // SAFETY: lo promete quien llama.
    let mut scene = unsafe { scene(bridge, pc) };
    let Accessor { function, this, value, dst } = match scene.access() {
        Ok(None) => return 0,
        Ok(Some(accessor)) => accessor,
        // SAFETY: igual.
        Err(error) => unsafe {
            (*bridge).error = error;
            return (*bridge).exits.error;
        },
    };
    let Scene { ctx, code, top, .. } = scene;
    ctx.frames[top].resume = resume;
    let at = ctx.frames[top].base as usize + usize::from(code.registers);
    // SAFETY: igual. De lo de arriba solo se sigue usando el contexto, que no es la pila.
    let stack = unsafe { &mut *(*bridge).stack };
    let argc = usize::from(value.is_some());
    let enter = || -> JsResult<usize> {
        place_accessor(ctx, stack, at, this, value)?;
        // SAFETY: igual, y si no es 0 no se vuelve a usar ninguna de las dos.
        match unsafe { hop(bridge, Target::Known(&function), at, argc, dst.unwrap_or(code.registers), dst.is_none()) } {
            0 => enter_accessor(ctx, stack, &function, at, dst).map(|()| 0),
            start => Ok(start),
        }
    };
    match enter() {
        // SAFETY: igual; ya no se usa nada de lo de arriba.
        Ok(0) => unsafe { follow(bridge) },
        Ok(start) => start,
        // SAFETY: igual.
        Err(error) => unsafe {
            (*bridge).error = error;
            (*bridge).exits.error
        },
    }
}

/// Una función de acceso escrita en JavaScript a la que hay que llamar.
struct Accessor {
    function: Object,
    this: Value,
    /// Lo que se asigna, si es para escribir.
    value: Option<Value>,
    /// Dónde va lo que se lee.
    dst: Option<Reg>,
}

/// Llama a una función de Rust que el código máquina ya ha reconocido: es del mundo actual y `code` es lo que ejecuta. `this` está en la memoria, con los
/// argumentos detrás, y `packed` lleva cuántos son, el registro del resultado y la instrucción. Si es del anfitrión (`HOST`), hay que mirar de qué mundo es su
/// receptor. Devuelve 0, o [`SENTINEL`] si hay que lanzar un error.
///
/// # Safety
///
/// Como [`scene`]. `function` tiene que ser la dirección de un objeto vivo, y `code`, una [`NativeFn`], o 0 si es una función con datos.
pub(super) unsafe extern "C" fn invoke<const HOST: bool>(
    bridge: *mut Bridge,
    function: usize,
    this: *const Value,
    packed: u64,
    code: usize,
) -> u64 {
    let (argc, dst, pc) = (packed as u16, (packed >> 16) as u16, (packed >> 32) as u32);
    // SAFETY: lo promete quien llama. Los argumentos están en la pila de registros, que nadie mueve mientras tanto.
    let (ctx, function, this, args, code) = unsafe {
        (
            &mut *(*bridge).ctx,
            std::mem::transmute::<&usize, &Object>(&function),
            &*this,
            std::slice::from_raw_parts(this.add(1), usize::from(argc)),
            std::mem::transmute::<usize, Option<NativeFn>>(code),
        )
    };
    if let Some(frame) = ctx.frames.last_mut() {
        frame.pc = pc + 1;
    }
    let is_here = !HOST || this.as_object().is_none_or(|receiver| ctx.home_of(receiver).is_none());
    let result = match code {
        Some(code) if is_here => call_here(ctx, function, this, |ctx| code(ctx, this, args)),
        // Si es la que da una propiedad, mientras se ejecuta la pueden quitar de ella. Arriba la mantiene viva su marco.
        _ => function.clone().call(ctx, this, args),
    };
    // SAFETY: igual; no se vuelve a usar ninguna de las referencias de arriba.
    unsafe {
        match result {
            Ok(value) => {
                set(&mut *(*bridge).regs.add(usize::from(dst)), value);
                0
            }
            Err(error) => {
                (*bridge).error = error;
                SENTINEL
            }
        }
    }
}

/// Registros que se dejan detrás de los de una función para lo que llame.
const ROOM: usize = 256;

/// Llama a lo que hay detrás de `regs[func]`, que es `call`, `apply` o una función atada. Devuelve lo mismo que [`call`].
///
/// # Safety
///
/// Como [`scene`].
unsafe fn forward(bridge: *mut Bridge, base: usize, (func, argc): (usize, usize), dst: Reg, resume: usize) -> usize {
    // SAFETY: lo promete quien llama.
    let (ctx, stack, registers) =
        unsafe { (&mut *(*bridge).ctx, &mut *(*bridge).stack, usize::from((*(*bridge).code).registers)) };
    // El código máquina coloca lo que llama detrás de sus registros: si no hay sitio, vendría siempre por aquí.
    if stack.len() < base + registers + ROOM && ctx.check_registers(base + registers + ROOM).is_ok() {
        stack.resize(base + registers + ROOM, Value::Undefined);
    }
    let result = match reach_through(ctx, stack, base + func, argc) {
        Ok(Reached::Value(value)) => {
            set(&mut stack[base + usize::from(dst)], value);
            // SAFETY: igual, y no se vuelve a usar ninguna de las dos.
            return unsafe {
                // Si la pila ha cambiado de sitio, hay que seguir por donde se recuperan los registros.
                let has_moved = !std::ptr::eq(stack[base..].as_ptr(), (*bridge).regs);
                (*bridge).focus();
                if has_moved { resume } else { 0 }
            };
        }
        Ok(Reached::Callee(argc)) => {
            if let Some(frame) = ctx.frames.last_mut() {
                frame.resume = resume;
            }
            let at = base + func + 1;
            // SAFETY: igual; si no es 0, tampoco se vuelven a usar.
            let start = unsafe { hop(bridge, Target::At(at), at + 1, argc, dst, false) };
            if start != 0 {
                return start;
            }
            enter_call(ctx, &mut stack[base..], base, func + 1, argc, dst)
        }
        Err(error) => Err(error),
    };
    // SAFETY: igual; a partir de aquí no se usa ninguna.
    unsafe {
        match result {
            Ok(_) => follow(bridge),
            Err(error) => {
                (*bridge).error = error;
                (*bridge).exits.error
            }
        }
    }
}

/// Una función de Rust ha terminado: deja su resultado en `regs[dst]` y dice por dónde se sigue, como [`call`].
///
/// # Safety
///
/// Como [`scene`].
#[inline(always)]
unsafe fn done(bridge: *mut Bridge, dst: u16, result: JsResult) -> usize {
    // SAFETY: lo promete quien llama.
    unsafe {
        match result {
            Ok(value) => {
                set(&mut *(*bridge).regs.add(usize::from(dst)), value);
                0
            }
            Err(error) => {
                (*bridge).error = error;
                (*bridge).exits.error
            }
        }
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

/// Como [`call`], cuando parece que es `f.apply(x, list)`. Si lo es, y la lista es un array corriente o los argumentos de esta función, los copia en la pila y
/// pasa directamente a `f`.
pub(super) unsafe extern "C" fn apply(bridge: *mut Bridge, pc: u64, resume: usize) -> usize {
    // SAFETY: lo promete quien llama.
    let start = unsafe { hand_over(bridge, pc as usize, resume) };
    // SAFETY: igual. Si es 0, no se ha hecho nada.
    if start == 0 { unsafe { call(bridge, pc, resume) } } else { start }
}

/// Lo que hace [`apply`] cuando puede. Devuelve lo mismo que [`hop`].
///
/// # Safety
///
/// Como [`scene`].
#[inline(always)]
unsafe fn hand_over(bridge: *mut Bridge, pc: usize, resume: usize) -> usize {
    // SAFETY: lo promete quien llama.
    let (ctx, stack, code) = unsafe { (&mut *(*bridge).ctx, &mut *(*bridge).stack, &*(*bridge).code) };
    let Some(frame) = ctx.frames.last_mut() else { return 0 };
    frame.pc = pc as u32 + 1;
    let base = frame.base as usize;
    let (dst, func, forwarded) = match code.ops[pc] {
        Op::CallForward { dst, func, list } => (dst, base + usize::from(func), Some(list)),
        Op::Call { dst, func, .. } => (dst, base + usize::from(func), None),
        _ => return 0,
    };
    if !create::forwards_as(ctx, &stack[func], Forward::Apply) {
        return 0;
    }
    let first = func + 3;
    let mut kept = None;
    let argc = match forwarded {
        Some(list) => {
            let args = create::loose_arguments(ctx, code, list == code.rest);
            if !stack[base + usize::from(list)].is_empty_marker() || stack.len() < first + args.len() {
                return 0;
            }
            stack[first..].iter_mut().zip(args).for_each(|(slot, value)| set(slot, value.clone()));
            args.len()
        }
        None => {
            let Value::Object(list) = &stack[first] else { return 0 };
            let Some(argc) = list.packed_length().filter(|argc| first + argc <= stack.len()) else { return 0 };
            // Está justo donde va a ir el primero.
            let list = list.clone();
            list.copy_packed(&mut stack[first..]);
            if argc == 0 {
                stack[first] = Value::Undefined;
            }
            kept = Some(list);
            argc
        }
    };
    if let Some(frame) = ctx.frames.last_mut() {
        frame.resume = resume;
    }
    // SAFETY: igual; si no es 0 no se vuelve a usar ninguna de las dos.
    let start = unsafe { hop(bridge, Target::At(func + 1), func + 2, argc, dst, false) };
    if start == 0 {
        // Lo hará quien sigue. Aquí no puede quedar nada que nadie vaya a soltar.
        clear(&mut stack[first..first + argc]);
        if let Some(list) = kept {
            stack[first] = Value::Object(list);
        }
        if let Some(frame) = ctx.frames.last_mut() {
            frame.resume = 0;
        }
    }
    start
}

/// Guarda los argumentos en el marco que se acaba de apilar. Están en la pila, detrás de `this`, y los que sobran hay que soltarlos: caen en registros que la
/// función usará para otra cosa.
///
/// # Safety
///
/// Como [`scene`], con `regs` y el marco ya puestos para la función a la que se llama.
pub(super) unsafe extern "C" fn keep_arguments(bridge: *mut Bridge, argc: u64, params: u64) {
    let (argc, params) = (argc as usize, params as usize);
    // SAFETY: lo promete quien llama. Estaban en registros de quien llama, que son de la pila.
    let (ctx, args) = unsafe { (&mut *(*bridge).ctx, std::slice::from_raw_parts_mut((*bridge).regs.add(1), argc)) };
    let kept = Some(Box::from(&*args));
    if let Some(frame) = ctx.frames.last_mut() {
        // SAFETY: no tenía ninguno.
        unsafe { (&raw mut frame.args).write(kept) };
    }
    if argc > params {
        clear(&mut args[params..]);
    }
}

/// Una llamada con los argumentos en una lista, como `f(...lista)`.
struct ListCall {
    dst: Reg,
    func: Reg,
    is_new: bool,
    new_target: Option<Object>,
    args: Vec<Value>,
}

/// La que hace una instrucción, si es de esas.
#[inline]
fn list_call(scene: Scene<'_>) -> Option<JsResult<ListCall>> {
    let Scene { ctx, code, regs, pc, top } = scene;
    let (dst, func) = match code.ops[pc] {
        Op::CallSpread { dst, func, argc } => {
            let call = create::spread_call(ctx, code, regs, func, argc);
            return Some(call.map(|(func, args)| ListCall { dst, func, is_new: false, new_target: None, args }));
        }
        Op::CallArray { dst, func } => {
            let args = create::spread_arguments(&mut regs[usize::from(func) + 2]);
            return Some(Ok(ListCall { dst, func, is_new: false, new_target: None, args }));
        }
        Op::NewArrayArgs { dst, func } => {
            let args = create::spread_arguments(&mut regs[usize::from(func) + 2]);
            return Some(Ok(ListCall { dst, func, is_new: true, new_target: None, args }));
        }
        Op::SuperCallArray { dst, func } | Op::SuperCallForward { dst, func } => (dst, func),
        _ => return None,
    };
    let mut args = Vec::new();
    if matches!(code.ops[pc], Op::SuperCallArray { .. }) {
        args = create::spread_arguments(&mut regs[usize::from(func) + 2]);
    }
    if let Err(error) = create::check_super(ctx, &regs[usize::from(func)]) {
        return Some(Err(error));
    }
    let new_target = if let Op::SuperCallForward { .. } = code.ops[pc] {
        let frame = &mut ctx.frames[top];
        args = frame.args.take().map_or(args, Vec::from);
        frame.new_target.clone()
    } else {
        regs[usize::from(func) + 1].as_object().cloned()
    };
    Some(Ok(ListCall { dst, func, is_new: true, new_target, args }))
}

/// Coloca en la pila, que puede tener que crecer, los argumentos de una lista, y hace la llamada. Devuelve lo mismo que [`call`].
///
/// # Safety
///
/// Como [`scene`].
unsafe fn call_with_list(bridge: *mut Bridge, list: JsResult<ListCall>, base: usize, resume: usize) -> usize {
    let run = || -> JsResult<Ran> {
        let ListCall { dst, func, is_new, new_target, args } = list?;
        // SAFETY: lo promete quien llama.
        let (ctx, stack) = unsafe { (&mut *(*bridge).ctx, &mut *(*bridge).stack) };
        let (func, argc) = (usize::from(func), args.len());
        let first = base + func + 2;
        if first + argc > stack.len() {
            ctx.check_registers(first + argc)?;
            stack.resize(first + argc, Value::Undefined);
        }
        stack[first..].iter_mut().zip(args).for_each(|(slot, value)| store(slot, value));
        if let Some(frame) = ctx.frames.last_mut() {
            frame.resume = resume;
        }
        // SAFETY: igual; si no es 0 no se vuelve a usar ninguna de las dos.
        let start = if is_new { 0 } else { unsafe { hop(bridge, Target::At(first - 2), first - 1, argc, dst, false) } };
        if start != 0 {
            return Ok(Ran::At(start));
        }
        let regs = &mut stack[base..];
        let entered = if is_new {
            enter_construct(ctx, regs, base, func, argc, dst, new_target)?
        } else {
            enter_call(ctx, regs, base, func, argc, dst)?
        };
        Ok(match entered {
            None => Ran::Entered,
            Some(Value::Empty) => Ran::Forward((func, argc), dst),
            Some(value) => {
                clear(&mut stack[first..first + argc]);
                set(&mut stack[base + usize::from(dst)], value);
                Ran::Done
            }
        })
    };
    match run() {
        Ok(Ran::At(start)) => start,
        // SAFETY: lo promete quien llama; ya no queda ninguna de las referencias de arriba.
        Ok(Ran::Entered) => unsafe { follow(bridge) },
        // SAFETY: igual.
        Ok(Ran::Forward(site, dst)) => unsafe { forward(bridge, base, site, dst, resume) },
        // SAFETY: igual. La pila puede haber cambiado de sitio: se sigue por donde se recuperan los registros.
        Ok(Ran::Done) => unsafe {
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

/// Cómo ha quedado una llamada con una lista.
enum Ran {
    /// Se ha apilado el marco de una función de JavaScript.
    Entered,
    /// Igual, y ya se sabe dónde empieza.
    At(usize),
    Done,
    /// Es de las que solo llaman a otra. Lleva dónde está y cuántos argumentos tiene, y el registro del resultado.
    Forward((usize, usize), Reg),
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
    (is_entry, is_setter): (bool, bool),
) {
    let (code, env, function) = (Some(code.clone()), closure.env.clone(), Some(function.clone()));
    push_in_place(frames, || Frame {
        code,
        env,
        function,
        new_target: None,
        owner: None,
        caller_realm: None,
        args: None,
        resume: 0,
        this,
        pc: 0,
        base,
        argc,
        dst,
        is_entry,
        is_construct: false,
        is_setter,
        is_detached: false,
    });
}

/// Lo mismo para una función de Rust.
#[inline(always)]
pub(crate) fn push_native_frame(frames: &mut Vec<Frame>, function: &Object, this: &Value, is_construct: bool) {
    let (function, this) = (Some(function.clone()), this.clone());
    push_in_place(frames, || Frame {
        code: None,
        env: None,
        function,
        new_target: None,
        owner: None,
        caller_realm: None,
        args: None,
        resume: 0,
        this,
        pc: 0,
        base: 0,
        argc: 0,
        dst: 0,
        is_entry: false,
        is_construct,
        is_setter: false,
        is_detached: false,
    });
}

/// Quita el marco de una función de Rust. De todo lo que cabe en uno, este solo tiene dos cosas que soltar.
#[inline(always)]
pub(crate) fn pop_native_frame(frames: &mut Vec<Frame>) {
    let Some(top) = frames.len().checked_sub(1) else { return };
    debug_assert!({
        let frame = &frames[top];
        frame.code.is_none()
            && frame.env.is_none()
            && frame.new_target.is_none()
            && frame.owner.is_none()
            && frame.caller_realm.is_none()
            && frame.args.is_none()
    });
    // SAFETY: el marco deja de contar antes de que nadie más pueda verlo, y lo que tenía dueño se lee una sola vez.
    let kept = unsafe {
        frames.set_len(top);
        let frame = frames.as_ptr().add(top);
        ((&raw const (*frame).function).read(), (&raw const (*frame).this).read())
    };
    let (function, this) = kept;
    drop(function);
    if this.is_heap() {
        drop(this);
    } else {
        std::mem::forget(this);
    }
}

/// Escribe un marco directamente donde va a quedarse: montarlo antes y copiarlo cuesta más que todo lo demás. Por lo mismo, quien llama da todos sus campos en
/// vez de partir de uno vacío.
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

/// A qué se llama.
enum Target<'a> {
    /// A lo que hay en este puesto de la pila.
    At(usize),
    Known(&'a Object),
}

/// El camino corto de una llamada: de una función traducida a otra corriente, también traducida y del mismo mundo. Devuelve dónde empieza, o 0 si no es el caso y
/// entonces no ha hecho nada. `this` y los argumentos están en la pila desde `new_base`.
///
/// # Safety
///
/// Como [`scene`].
#[inline(always)]
unsafe fn hop(
    bridge: *mut Bridge,
    target: Target<'_>,
    new_base: usize,
    argc: usize,
    dst: Reg,
    is_setter: bool,
) -> usize {
    // SAFETY: lo promete quien llama.
    let (ctx, stack) = unsafe { (&mut *(*bridge).ctx, &mut *(*bridge).stack) };
    let function = match target {
        Target::Known(function) => function,
        Target::At(at) => match stack.get(at) {
            Some(Value::Object(function)) => function,
            _ => return 0,
        },
    };
    if function.has_flag(Flags::CLASS) {
        return 0;
    }
    let kind = function.kind();
    let Kind::Closure(closure) = &*kind else { return 0 };
    let Some(code) = closure.template.code.get() else { return 0 };
    let start = code.native.start(ctx);
    let is_plain = !(code.is_async || code.is_generator);
    let (params, registers) = (usize::from(code.params), usize::from(code.registers));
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
    push_frame(&mut ctx.frames, code, closure, function, this, (new_base as u32, given, dst), (false, is_setter));
    if code.needs_arguments
        && let Some(frame) = ctx.frames.last_mut()
    {
        frame.args = Some(stack[new_base + 1..=new_base + argc].into());
    }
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
        let value = if frame.is_setter { Value::Undefined } else { value };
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

/// Suelta los argumentos que guardaba el marco de una función que ha terminado.
///
/// # Safety
///
/// `args` tiene que ser la dirección de los de un marco que se acaba de quitar y que aún no ha pisado otro.
pub(super) unsafe extern "C" fn release_arguments(args: *mut Option<Box<[Value]>>) {
    // SAFETY: lo promete quien llama.
    drop(unsafe { args.read() });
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

    /// Lo que hace [`access`] hasta que toca cambiar de función.
    fn access(&mut self) -> JsResult<Option<Accessor>> {
        macro_rules! reg {
            ($r:expr) => {
                self.regs[usize::from($r)]
            };
        }
        let (dst, object, found) = match self.code.ops[self.pc] {
            Op::GetProp { dst, object, cache } => {
                let cache = &self.code.caches[usize::from(cache)];
                let own = property::cached_own(&reg!(object), cache).map(|value| value.clone());
                let found = match own {
                    Some(value) => Held::Value(value),
                    None => property::find(self.ctx, &reg!(object), cache)?,
                };
                (dst, object, found)
            }
            Op::GetLength { dst, object, cache } => {
                let found = match &reg!(object) {
                    Value::Object(object) if object.is_array() => Held::Value(Value::from(object.array_length())),
                    Value::String(text) => Held::Value(Value::from(text.len())),
                    other => {
                        let cache = &self.code.caches[usize::from(cache)];
                        match property::typed_length(self.ctx, other, cache) {
                            Some(length) => Held::Value(Value::from(length)),
                            None => property::find(self.ctx, other, cache)?,
                        }
                    }
                };
                (dst, object, found)
            }
            Op::SetProp { object, src, cache } => {
                let cache = &self.code.caches[usize::from(cache)];
                let value = reg!(src).clone();
                let pending = match &reg!(object) {
                    Value::Object(object) => property::cached_set(self.ctx, object, cache, value),
                    _ => Err(value),
                };
                let Err(value) = pending else { return Ok(None) };
                let strict = self.code.is_strict_at(self.pc + 1);
                let Some(function) = property::set(self.ctx, &reg!(object), cache, value, strict)? else {
                    return Ok(None);
                };
                if call_accessor(self.ctx, &function, &reg!(object), Some(&reg!(src)))?.is_some() {
                    return Ok(None);
                }
                let (this, value) = (reg!(object).clone(), Some(reg!(src).clone()));
                return Ok(Some(Accessor { function, this, value, dst: None }));
            }
            op => unreachable!("{op:?} no es una propiedad con nombre"),
        };
        let value = match found {
            Held::Value(value) => value,
            Held::Getter(None) => Value::Undefined,
            Held::Getter(Some(function)) => match call_accessor(self.ctx, &function, &reg!(object), None)? {
                Some(value) => value,
                None => {
                    let this = reg!(object).clone();
                    return Ok(Some(Accessor { function, this, value: None, dst: Some(dst) }));
                }
            },
        };
        self.put(dst, value);
        Ok(None)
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
            Op::InitProp { object, src, cache } => {
                let cache = &self.code.caches[usize::from(cache)];
                let value = reg!(src).clone();
                let pending = match &reg!(object) {
                    Value::Object(object) => property::cached_set(self.ctx, object, cache, value),
                    _ => Err(value),
                };
                if let Err(value) = pending {
                    property::init(self.ctx, &reg!(object), cache, value)?;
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
                iterate::unpack(self.ctx, self.code, &mut self.regs[first..first + usize::from(count)])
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
