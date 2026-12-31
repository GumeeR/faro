//! Llamadas: cómo se entra en una función y cómo se vuelve de ella.

use std::rc::Rc;

use super::coroutine::{self, Coroutine};
use super::registers::{clear, set, take_registers};
use super::{Frame, native, run};
use crate::code::{Code, Reg, Source, Template, Tree};
use crate::compiler::{self, CompileError};
use crate::env::Env;
use crate::function::{Closure, NativeCode, call_native, call_own_native, class_without_new};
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
/// devuelve `None`; si es de Rust, la ejecuta y devuelve su resultado.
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
            enter_closure(ctx, function, closure, this, args, Placement { base: base + func + 1, dst })?;
            Ok(None)
        }
        Kind::Native(native) => {
            // Casi todas las del lenguaje.
            if let NativeCode::Plain(code) = native.code
                && !function.has_flag(Flags::UNTRACED)
                && native.realm.ptr_eq(ctx.current_realm())
            {
                drop(kind);
                return call_own_native(ctx, function, code, this, args).map(Some);
            }
            call_native(ctx, function, &native.code, &native.realm, this, args, None).map(Some)
        }
        Kind::Ordinary | Kind::Typed(_) | Kind::Data(_) => {
            drop(kind);
            if !function.is_callable() {
                return Err(ctx.not_callable(&head[0]));
            }
            (function.methods().call)(ctx, function, this, args).map(Some)
        }
    }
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
            let at = Placement { base: base + func + 1, dst };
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
    let value = if frame.is_construct || frame.owner.is_some() || frame.caller_realm.is_some() {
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
        enter_closure(ctx, function, closure, this, args, Placement { base: 1, dst: 0 })?;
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
