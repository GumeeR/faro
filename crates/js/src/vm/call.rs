//! Llamadas: cómo se entra en una función y cómo se vuelve de ella.

use std::rc::Rc;

use super::coroutine::{self, Coroutine};
use super::registers::{clear, set, store, take_registers};
use super::{Frame, native, run};
use crate::code::{Code, Reg, Source, Template, Tree};
use crate::compiler::{self, CompileError};
use crate::env::Env;
use crate::function::{Bound, Closure, Forward, NativeCode, call_rust, class_without_new};
use crate::object::{Flags, Kind, Object, Slot};
use crate::{Context, JsResult, Value};

/// El código de una función, que se compila la primera vez que se llama.
#[inline(always)]
fn code_of(ctx: &mut Context, template: &Rc<Template>) -> JsResult<Rc<Code>> {
    match template.code.get() {
        Some(code) => Ok(code.clone()),
        None => compile(ctx, template),
    }
}

#[cold]
fn compile(ctx: &mut Context, template: &Rc<Template>) -> JsResult<Rc<Code>> {
    if matches!(&*template.tree.borrow(), Some(Tree::Released { .. })) {
        ctx.check_parser_stack((template.span.end - template.span.start) as usize)?;
    }
    let env = compiler::Env { heap: &ctx.heap().clone(), stack_limit: ctx.stack_limit() };
    compiler::compile_function(&env, template).map_err(|error| ctx.compile_error(&template.source, &error))
}

impl Context {
    /// El error de JavaScript que corresponde a un programa que no se puede compilar.
    #[cold]
    pub(crate) fn compile_error(&mut self, source: &Rc<Source>, error: &CompileError) -> Value {
        match error {
            CompileError::TooDeep => self.stack_overflow(),
            CompileError::TooLarge => self.range_error("Function is too large to compile"),
            CompileError::BadRegex(message, at) => {
                let value = self.syntax_error(message);
                self.set_error_location(&value, source.clone(), *at);
                value
            }
        }
    }
}

/// Dónde se coloca una llamada: el puesto que tendrá `this` en la pila, y el registro de quien llama en el que irá el resultado.
#[derive(Clone, Copy)]
struct Placement {
    base: usize,
    dst: Reg,
    is_setter: bool,
}

/// Apila el marco de una llamada a un cierre. `this` y los argumentos ya están en su sitio de la pila; `new_target` está si es
/// un `new`.
///
/// El marco se escribe directamente donde va a quedarse, con todo calculado de antemano. Es lo que más pesa en un programa que
/// llama mucho a funciones pequeñas.
#[inline(always)]
fn push_closure(
    ctx: &mut Context,
    code: Rc<Code>,
    function: &Object,
    closure: &Closure,
    args: &mut [Value],
    at: Placement,
    this: Value,
    new_target: Option<Object>,
) -> JsResult<()> {
    // Un programa puede no acabar nunca sin tener ni un bucle.
    ctx.tick()?;
    if !ctx.has_room_for_frame() {
        return Err(ctx.stack_overflow());
    }
    ctx.check_registers(at.base + usize::from(code.registers))?;
    let argc = args.len();
    let kept = if code.needs_arguments { Some(args.to_vec().into_boxed_slice()) } else { None };
    // Los argumentos de más caen en registros que la función usará para otra cosa.
    if argc > usize::from(code.params) {
        clear(&mut args[usize::from(code.params)..]);
    }
    // Si es una función asíncrona, crea antes la promesa que verá quien llama.
    let owner = if code.is_async && !code.is_generator { Some(coroutine::new_async_function(ctx)) } else { None };
    let is_foreign = !closure.realm.ptr_eq(ctx.current_realm());
    let caller_realm = if is_foreign { ctx.switch_realm(closure.realm.clone()) } else { None };
    ctx.frames.push(Frame {
        code: Some(code),
        pc: 0,
        base: at.base as u32,
        argc: argc as u32,
        dst: at.dst,
        is_entry: false,
        is_construct: new_target.is_some(),
        is_setter: at.is_setter,
        is_detached: false,
        env: closure.env.clone(),
        function: Some(function.clone()),
        this,
        new_target,
        owner,
        args: kept,
        caller_realm,
        resume: 0,
    });
    Ok(())
}

/// Apila el marco de una llamada corriente a una función de JavaScript.
#[inline(always)]
fn enter_closure(
    ctx: &mut Context,
    function: &Object,
    closure: &Closure,
    this: &Value,
    args: &mut [Value],
    at: Placement,
) -> JsResult<()> {
    if function.has_flag(Flags::CLASS) {
        return Err(class_without_new(ctx, &closure.template.name));
    }
    let code = code_of(ctx, &closure.template)?;
    push_closure(ctx, code, function, closure, args, at, this.clone(), None)
}

/// Llama a lo que hay en `regs[func]`, con `this` y los argumentos detrás. Si es una función de JavaScript, apila su marco y
/// devuelve `None`; si es de Rust, la ejecuta y devuelve su resultado. Si es de las que solo llaman a otra, como `call` y `apply`, no hace nada y devuelve
/// [`Value::Empty`].
#[inline(never)]
pub(super) fn enter_call(
    ctx: &mut Context,
    regs: &mut [Value],
    base: usize,
    func: usize,
    argc: usize,
    dst: Reg,
) -> JsResult<Option<Value>> {
    let (head, args) = regs[func..func + 2 + argc].split_at_mut(2);
    let (Value::Object(function), this) = (&head[0], &head[1]) else { return Err(ctx.not_callable(&head[0])) };
    let kind = function.kind();
    match &*kind {
        Kind::Closure(closure) => {
            enter_closure(
                ctx,
                function,
                closure,
                this,
                args,
                Placement { base: base + func + 1, dst, is_setter: false },
            )?;
            Ok(None)
        }
        // Ninguna función devuelve esto: que se busque a quién hay que llamar, que es cosa de `reach_through`.
        Kind::Native(native) if native.code.is_forward() => Ok(Some(Value::Empty)),
        Kind::Native(native) => call_rust(ctx, function, native, this, args).map(Some),
        _ => {
            drop(kind);
            if !function.is_callable() {
                return Err(ctx.not_callable(&head[0]));
            }
            (function.methods().call)(ctx, function, this, args).map(Some)
        }
    }
}

/// Lo que había detrás de una función que solo llama a otra.
pub(super) enum Reached {
    /// Una función de JavaScript. Ya está colocada en el puesto siguiente al de la primera, con `this` y estos argumentos detrás: falta apilar su marco.
    Callee(usize),
    /// Cualquier otra cosa, que ya se ha ejecutado.
    Value(Value),
}

/// Busca a quién llama de verdad lo que hay en `stack[func]`, que es `call`, `apply`, `Reflect.apply` o una función atada, o varias encadenadas. Así la llamada
/// es la misma que si se hubiera escrito directamente: no anida otro intérprete ni gasta pila de Rust.
#[inline(never)]
pub(super) fn reach_through(ctx: &mut Context, stack: &mut Vec<Value>, func: usize, argc: usize) -> JsResult<Reached> {
    let mut end = func + 2 + argc;
    let reached = find_callee(ctx, stack, func, argc, &mut end);
    if !matches!(reached, Ok(Reached::Callee(_))) {
        // Pueden haber quedado más allá de los registros de quien llama, donde nadie los iba a soltar.
        let end = end.min(stack.len());
        clear(&mut stack[func + 1..end]);
    }
    reached
}

/// Lo que es una función que no se ha escrito en JavaScript.
enum Found {
    Forward(Forward),
    Bound(Rc<Bound>),
    /// Hace algo ella misma.
    Other,
}

/// Llama a lo que hay en `stack[at]` sin buscar nada detrás.
fn call_itself(ctx: &mut Context, stack: &[Value], at: usize, argc: usize) -> JsResult<Reached> {
    let Value::Object(function) = &stack[at] else { unreachable!("se acaba de mirar") };
    function.call(ctx, &stack[at + 1], &stack[at + 2..at + 2 + argc]).map(Reached::Value)
}

fn find_callee(
    ctx: &mut Context,
    stack: &mut Vec<Value>,
    func: usize,
    mut argc: usize,
    end: &mut usize,
) -> JsResult<Reached> {
    let mut at = func;
    loop {
        let Value::Object(function) = &stack[at] else { unreachable!("se acaba de mirar") };
        let (args, old_end) = (at + 2, at + 2 + argc);
        let found = match &*function.kind() {
            Kind::Closure(_) => break,
            Kind::Native(native) if native.realm.ptr_eq(ctx.current_realm()) => match &native.code {
                NativeCode::Forward { how, .. } => Found::Forward(*how),
                NativeCode::Bound(bound) => Found::Bound(bound.clone()),
                _ => Found::Other,
            },
            _ => Found::Other,
        };
        let mut is_reflect = false;
        // Dónde está la función a la que se llama, y dónde la lista con los argumentos, si van en una.
        let (next, list) = match found {
            Found::Forward(Forward::Call) => (at + 1, None),
            Found::Forward(Forward::Apply) => (at + 1, Some(at + 3)),
            Found::Forward(Forward::Reflect) if argc > 2 => {
                is_reflect = true;
                (at + 2, Some(at + 4))
            }
            Found::Bound(bound) => {
                // La función atada se queda en su registro, y todo lo demás, detrás.
                let extra = 1 + bound.args.len();
                make_room(ctx, stack, old_end + extra, end)?;
                (args..old_end).rev().for_each(|from| stack.swap(from, from + extra));
                set(&mut stack[at + 1], Value::Object(bound.target.clone()));
                set(&mut stack[args], bound.this.clone());
                for (slot, value) in stack[args + 1..].iter_mut().zip(bound.args.iter()) {
                    set(slot, value.clone());
                }
                (at, argc) = (at + 1, argc + extra - 1);
                continue;
            }
            _ => return call_itself(ctx, stack, at, argc),
        };
        if !stack[next].as_object().is_some_and(Object::is_callable) {
            // El error lo da ella misma.
            return call_itself(ctx, stack, at, argc);
        }
        at = next;
        if at + 2 > old_end {
            make_room(ctx, stack, at + 2, end)?;
            set(&mut stack[at + 1], Value::Undefined);
        }
        argc = old_end.saturating_sub(at + 2);
        let Some(list) = list.filter(|list| *list < old_end) else { continue };
        // Una lista que se contiene a sí misma puede llevar de `apply` en `apply` para siempre.
        ctx.tick()?;
        let list = std::mem::take(&mut stack[list]);
        // Los argumentos que sobran caerían en registros de la función.
        clear(&mut stack[at + 2..old_end]);
        argc = 0;
        if list.is_nullish() && !is_reflect {
            continue;
        }
        // Lo que ya es el final y está escrito en Rust.
        let is_native = stack[at].as_object().is_some_and(|function| match &*function.kind() {
            Kind::Native(native) => !native.code.is_forward(),
            _ => false,
        });
        if let Value::Object(array) = &list
            && !is_native
            && let Some(count) = array.packed_length()
        {
            make_room(ctx, stack, at + 2 + count, end)?;
            array.copy_packed(&mut stack[at + 2..]);
            argc = count;
            continue;
        }
        let items = ctx.list_from_array_like(&list)?;
        if is_native && let Value::Object(function) = &stack[at] {
            // No hace falta que pasen por la pila, y pueden ser muchísimos.
            return function.call(ctx, &stack[at + 1], &items).map(Reached::Value);
        }
        argc = items.len();
        make_room(ctx, stack, at + 2 + argc, end)?;
        for (slot, value) in stack[at + 2..].iter_mut().zip(items) {
            store(slot, value);
        }
    }
    let shift = at - (func + 1);
    if shift > 0 {
        stack[func + 1..at + 2 + argc].rotate_left(shift);
        clear(&mut stack[func + 3 + argc..at + 2 + argc]);
    }
    Ok(Reached::Callee(argc))
}

/// Llama a lo que hay detrás de `stack[base + func]`, que solo llama a otra. Da lo mismo que [`enter_call`].
pub(super) fn forward_call(
    ctx: &mut Context,
    stack: &mut Vec<Value>,
    base: usize,
    func: usize,
    argc: usize,
    dst: Reg,
) -> JsResult<Option<Value>> {
    match reach_through(ctx, stack, base + func, argc)? {
        Reached::Callee(argc) => enter_call(ctx, &mut stack[base..], base, func + 1, argc, dst),
        Reached::Value(value) => Ok(Some(value)),
    }
}

/// Hace que la pila llegue hasta `size`, y apunta en `end` hasta dónde se ha usado.
fn make_room(ctx: &mut Context, stack: &mut Vec<Value>, size: usize, end: &mut usize) -> JsResult<()> {
    *end = size.max(*end);
    if stack.len() < size {
        ctx.check_registers(size)?;
        stack.resize(size, Value::Undefined);
    }
    Ok(())
}

/// Llama a la función de acceso de una propiedad, con `value` si es para escribirla. Si es de JavaScript no hace nada y devuelve `None`: hay que
/// [colocarla](place_accessor) y [apilar su marco](enter_accessor).
#[inline]
pub(super) fn call_accessor(
    ctx: &mut Context,
    function: &Object,
    this: &Value,
    value: Option<&Value>,
) -> JsResult<Option<Value>> {
    let args = value.map_or(&[][..], std::slice::from_ref);
    match &*function.kind() {
        // Una que se puede detener deja su promesa a quien la llama, y una asignación no tiene dónde ponerla.
        Kind::Closure(closure) if value.is_some() && (closure.template.is_async || closure.template.is_generator) => {}
        Kind::Closure(_) => return Ok(None),
        Kind::Native(native) => return call_rust(ctx, function, native, this, args).map(Some),
        _ => {}
    }
    function.call(ctx, this, args).map(Some)
}

/// Deja en la pila, a partir de `at`, lo que recibe una función de acceso. Va detrás de los registros de quien la llama, que no aparta ninguno para esto.
#[inline]
pub(super) fn place_accessor(
    ctx: &mut Context,
    stack: &mut Vec<Value>,
    at: usize,
    this: Value,
    value: Option<Value>,
) -> JsResult<()> {
    if stack.len() < at + 2 {
        ctx.check_registers(at + 2)?;
        stack.resize(at + 2, Value::Undefined);
    }
    set(&mut stack[at], this);
    if let Some(value) = value {
        set(&mut stack[at + 1], value);
    }
    Ok(())
}

/// Apila el marco de una función de acceso que ya está [colocada](place_accessor). El resultado irá al registro `dst` de quien llama; si es para escribir,
/// a ninguno.
pub(super) fn enter_accessor(
    ctx: &mut Context,
    stack: &mut [Value],
    function: &Object,
    at: usize,
    dst: Option<Reg>,
) -> JsResult<()> {
    let registers = &mut stack[at..at + 1 + usize::from(dst.is_none())];
    let (this, args) = registers.split_at_mut(1);
    let base = ctx.frames.last().map_or(0, |frame| frame.base as usize);
    // Lo de una asignación se escribe igual, pero vacío y en el puesto que era de su `this`.
    let at = Placement { base: at, dst: dst.unwrap_or((at - base) as Reg), is_setter: dst.is_none() };
    let entered = match &*function.kind() {
        Kind::Closure(closure) => enter_closure(ctx, function, closure, &this[0], args, at),
        _ => unreachable!("se acaba de mirar"),
    };
    if entered.is_err() {
        clear(registers);
    }
    entered
}

/// Como [`enter_call`], para `new`: `new_target` es la propia función salvo en `super()` y en `Reflect.construct`.
#[inline(never)]
pub(super) fn enter_construct(
    ctx: &mut Context,
    regs: &mut [Value],
    base: usize,
    func: usize,
    argc: usize,
    dst: Reg,
    new_target: Option<Object>,
) -> JsResult<Option<Value>> {
    let (head, args) = regs[func..func + 2 + argc].split_at_mut(2);
    let (callee, this) = head.split_at_mut(1);
    let Value::Object(function) = &callee[0] else { return Err(ctx.not_a_constructor(&callee[0])) };
    if !function.is_constructor() {
        return Err(ctx.not_a_constructor(&callee[0]));
    }
    let new_target = new_target.unwrap_or_else(|| function.clone());
    let kind = function.kind();
    match &*kind {
        Kind::Closure(closure) => {
            let code = code_of(ctx, &closure.template)?;
            this[0] = if code.is_derived {
                // Lo creará `super()`.
                Value::Empty
            } else {
                let proto = prototype_for(ctx, &new_target, |intrinsics| &intrinsics.object_prototype)?;
                Value::Object(proto.new_child(ctx.heap()))
            };
            let at = Placement { base: base + func + 1, dst, is_setter: false };
            push_closure(ctx, code, function, closure, args, at, this[0].clone(), Some(new_target))?;
            Ok(None)
        }
        _ => {
            drop(kind);
            (function.methods().construct)(ctx, function, args, &new_target).map(|object| Some(Value::Object(object)))
        }
    }
}

/// `GetPrototypeFromConstructor`: el prototipo de lo que crea `new_target`. Si su `prototype` no es un objeto, el que tenga por
/// defecto en el mundo de `new_target`.
pub(crate) fn prototype_for(
    ctx: &mut Context,
    new_target: &Object,
    default: fn(&crate::realm::Intrinsics) -> &Object,
) -> JsResult<Object> {
    // Casi siempre es una propiedad corriente de la propia función.
    if !new_target.has_any_flag(Flags::UNCACHEABLE)
        && let Some((at, _)) = new_target.find_own(&ctx.names_ref().prototype)
        && let Some(Slot::Data(Value::Object(proto))) = new_target.props().borrow().slots.get(at)
    {
        return Ok(proto.clone());
    }
    let key = ctx.names_ref().prototype.clone();
    if let Value::Object(proto) = new_target.get(ctx, &key)? {
        return Ok(proto);
    }
    let realm = ctx.function_realm(new_target)?;
    Ok(default(realm.intrinsics()).clone())
}

/// Lo que se hace al terminar una función: quita su marco y dice qué recibe quien llamó.
#[inline(always)]
pub(super) fn leave(ctx: &mut Context, top: usize, value: Value) -> Value {
    let frame = &ctx.frames[top];
    let value = if frame.is_construct || frame.is_setter || frame.owner.is_some() || frame.caller_realm.is_some() {
        finish(ctx, top, value)
    } else {
        value
    };
    // Así se suelta donde está, sin sacarlo antes.
    ctx.frames.truncate(top);
    value
}

#[inline(never)]
fn finish(ctx: &mut Context, top: usize, value: Value) -> Value {
    let frame = &mut ctx.frames[top];
    let realm = frame.caller_realm.take();
    if frame.is_construct {
        // Un constructor que no devuelve un objeto devuelve `this`.
        let result = if value.is_object() { value } else { std::mem::take(&mut frame.this) };
        ctx.restore_realm(realm);
        if let Value::Object(object) = &result {
            object.note_final_size();
        }
        return result;
    }
    let (owner, is_detached) = (frame.owner.take(), frame.is_detached);
    let value = if frame.is_setter { Value::Undefined } else { value };
    ctx.restore_realm(realm);
    match owner {
        Some(owner) => coroutine::finish(ctx, &owner, value, is_detached),
        None => value,
    }
}

/// Deja el resultado de una llamada en el registro de quien la hizo, que es el marco de encima.
#[inline(always)]
pub(super) fn store_result(ctx: &Context, stack: &mut [Value], dst: Reg, value: Value) {
    let base = ctx.frames.last().map_or(0, |frame| frame.base as usize);
    let old = std::mem::replace(&mut stack[base + usize::from(dst)], value);
    drop(old);
}

/// `[[Call]]` de un cierre desde Rust: por aquí pasa cada llamada de `sort`, `map` o `forEach` a la función que reciben.
pub(crate) fn call_closure(
    ctx: &mut Context,
    function: &Object,
    closure: &Closure,
    this: &Value,
    args: &[Value],
) -> JsResult {
    if let Some(result) = native::visit(ctx, function, closure, this, args) {
        return result;
    }
    ctx.on_new_stack(2 + args.len(), false, |ctx, stack| {
        place(stack, function, this, args);
        let args = &mut stack[2..2 + args.len()];
        enter_closure(ctx, function, closure, this, args, Placement { base: 1, dst: 0, is_setter: false })?;
        run_entry(ctx, stack)
    })
}

/// Pone al principio de la pila una función, su `this` y sus argumentos.
#[inline]
fn place(stack: &mut [Value], function: &Object, this: &Value, args: &[Value]) {
    set(&mut stack[0], Value::Object(function.clone()));
    set(&mut stack[1], this.clone());
    for (slot, value) in stack[2..].iter_mut().zip(args) {
        set(slot, value.clone());
    }
}

/// `[[Construct]]` de un cierre desde Rust.
pub(crate) fn construct_closure(
    ctx: &mut Context,
    function: &Object,
    args: &[Value],
    new_target: &Object,
) -> JsResult<Object> {
    let result = ctx.on_new_stack(2 + args.len(), false, |ctx, stack| {
        place(stack, function, &Value::Undefined, args);
        match enter_construct(ctx, stack, 0, 0, args.len(), 0, Some(new_target.clone()))? {
            Some(value) => Ok(value),
            None => run_entry(ctx, stack),
        }
    });
    match result? {
        Value::Object(object) => Ok(object),
        _ => Err(ctx.type_error("Derived constructors may only return object or undefined")),
    }
}

#[inline]
fn run_entry(ctx: &mut Context, stack: &mut Vec<Value>) -> JsResult {
    if let Some(frame) = ctx.frames.last_mut() {
        frame.is_entry = true;
    }
    run(ctx, stack, None)
}

impl Context {
    /// `GetFunctionRealm`: el mundo en el que se creó una función.
    pub(crate) fn function_realm(&mut self, function: &Object) -> JsResult<crate::Realm> {
        let mut function = function.clone();
        loop {
            let next = match &*function.kind() {
                Kind::Closure(closure) => return Ok(closure.realm.clone()),
                Kind::Native(native) => match &native.code {
                    NativeCode::Bound(bound) => bound.target.clone(),
                    _ => return Ok(native.realm.clone()),
                },
                _ => match function.data::<crate::object::ProxyData>() {
                    Some(proxy) => proxy.parts(self, "getFunctionRealm")?.0,
                    None => return Ok(self.realm()),
                },
            };
            function = next;
        }
    }
}

/// Crea el objeto generador y guarda en él el marco actual, que se queda antes de la primera sentencia de su cuerpo.
pub(super) fn start_generator(ctx: &mut Context, frame: Frame, registers: Vec<Value>, proto: &Object) -> Object {
    let is_async = frame.is_async();
    let data = Coroutine::generator(frame.function.clone(), is_async);
    data.save(frame, registers);
    ctx.new_object_with(proto, data)
}

/// Entrega un valor desde un generador. Devuelve lo que recibe quien lo pidió, o `None` si hay que seguir ejecutando porque un
/// generador asíncrono ya tenía otra petición esperando.
pub(super) fn suspend_generator(
    ctx: &mut Context,
    stack: &mut Vec<Value>,
    live: Reg,
    env: &mut Option<Env>,
    value: Value,
    is_raw: bool,
) -> JsResult<Option<Value>> {
    let frame = ctx.frames.last().expect("es el marco actual");
    let (is_async, base) = (frame.is_async(), frame.base as usize);
    let Some(owner) = frame.owner.clone() else { return Err(ctx.type_error("Generator is not running")) };
    if is_async && let Some(how) = coroutine::async_yield(ctx, &owner, value.clone()) {
        let frame = ctx.frames.last_mut().expect("es el marco actual");
        return match coroutine::deliver(frame, &mut stack[base..], how) {
            Some(error) => Err(error),
            None => Ok(None),
        };
    }
    let mut frame = ctx.frames.pop().expect("es el marco actual");
    frame.env = env.take();
    ctx.restore_realm(frame.caller_realm.take());
    let registers = take_registers(stack, &frame, live);
    coroutine::suspend_yield(&owner, frame, registers, is_raw);
    Ok(Some(if is_async { Value::Undefined } else { value }))
}
