//! La máquina virtual.
//!
//! Una llamada de JavaScript a JavaScript no gasta pila de Rust: se apila un [`Frame`] y el mismo bucle ([`execute`](mod@execute)) sigue
//! con el código de la función llamada. Solo se anida cuando hay una función de Rust por medio, como el comparador que
//! recibe `sort`.
//!
//! Cada ejecución del bucle tiene su propia pila de registros, un `Vec<Value>`. Los marcos se solapan en ella: los
//! registros de los argumentos de quien llama son los primeros de la función llamada.

pub(crate) mod arith;
mod call;
mod callers;
pub(crate) mod coroutine;
mod create;
mod execute;
mod for_in;
mod iterate;
pub(crate) mod native;
mod property;
mod rare;
mod registers;
mod scope;

pub(crate) use property::Lookups;
use std::rc::Rc;

pub(crate) use call::{call_closure, construct_closure, prototype_for};
pub(crate) use callers::is_transparent;
use execute::execute;
pub(crate) use scope::new_slots;

use crate::code::{Code, Reg};
use crate::env::Env;
use crate::object::{Kind, Object};
use crate::realm::Realm;
use crate::{Context, JsResult, JsString, Trace, Tracer, Value};

/// Registros que pueden ocupar entre todas las pilas en uso: 64 MB. Una función puede tener decenas de miles, así que contar llamadas
/// no basta.
const MAX_REGISTERS: usize = 1 << 22;

/// Una llamada en curso.
///
/// El orden de los campos está fijado porque el código máquina también apila y quita marcos.
#[repr(C)]
pub(crate) struct Frame {
    /// `None` en las funciones de Rust: su marco solo sirve para la traza de la pila.
    pub(crate) code: Option<Rc<Code>>,
    /// Ámbito actual, mientras se ejecuta otra función. El de la función en marcha lo tiene el bucle.
    env: Option<Env>,
    /// La función, o `None` si es un guion.
    pub(crate) function: Option<Object>,
    new_target: Option<Object>,
    /// Generador o función asíncrona a la que pertenece.
    owner: Option<Object>,
    /// Mundo de quien llama, si es otro.
    caller_realm: Option<Realm>,
    /// Todos los argumentos, si la función los va a necesitar juntos.
    args: Option<Box<[Value]>>,
    /// Dirección del código máquina por la que sigue cuando vuelva la función que ha llamado, o 0 si sigue en el intérprete.
    resume: usize,
    pub(crate) this: Value,
    /// Instrucción que sigue a la que se está ejecutando. Solo está al día cuando algo puede mirarla: antes de lo que pueda
    /// fallar o llamar a otra función.
    pub(crate) pc: u32,
    /// Puesto de su registro 0 en la pila de registros.
    base: u32,
    /// Argumentos que ha recibido.
    argc: u32,
    // Las cuatro marcas van seguidas: el código máquina las mira y las escribe de una vez.
    /// Al terminar se vuelve a Rust, no a otra función de JavaScript.
    is_entry: bool,
    pub(crate) is_construct: bool,
    /// La ha llamado una asignación, que no quiere su resultado.
    is_setter: bool,
    /// La función asíncrona ya se ha detenido alguna vez: quien la llamó ya tiene su promesa.
    is_detached: bool,
    /// Registro de quien llama en el que hay que dejar el resultado.
    dst: Reg,
}

impl Frame {
    /// Marco de un programa: un guion, un módulo o un `eval`.
    pub(crate) fn program(code: Rc<Code>, env: Option<Env>) -> Frame {
        Frame { code: Some(code), env, is_entry: true, ..Frame::empty() }
    }

    /// Marco de un módulo. Si tiene `await` se ejecuta como una función asíncrona, y lo que devuelve es su promesa.
    pub(crate) fn module(ctx: &mut Context, code: Rc<Code>, env: Env) -> Frame {
        let owner = if code.is_async { Some(coroutine::new_async_function(ctx)) } else { None };
        Frame { owner, ..Frame::program(code, Some(env)) }
    }

    #[inline(always)]
    fn empty() -> Frame {
        Frame {
            code: None,
            pc: 0,
            base: 0,
            argc: 0,
            dst: 0,
            is_entry: false,
            is_construct: false,
            is_setter: false,
            is_detached: false,
            env: None,
            function: None,
            this: Value::Undefined,
            new_target: None,
            owner: None,
            args: None,
            caller_realm: None,
            resume: 0,
        }
    }

    /// Mundo de la función.
    fn function_realm(&self) -> Option<Realm> {
        match &*self.function.as_ref()?.kind() {
            Kind::Closure(closure) => Some(closure.realm.clone()),
            _ => None,
        }
    }

    /// El generador o la función asíncrona a la que pertenece.
    pub(crate) fn owner(&self) -> Option<&Object> {
        self.owner.as_ref()
    }

    /// Verdadero si pertenece a una función generadora.
    pub(crate) fn is_generator(&self) -> bool {
        self.code.as_ref().is_some_and(|code| code.is_generator)
    }

    /// Verdadero si pertenece a una función asíncrona.
    pub(crate) fn is_async(&self) -> bool {
        self.code.as_ref().is_some_and(|code| code.is_async)
    }
}

impl Trace for Frame {
    fn trace(&self, tracer: &mut Tracer<'_>) {
        if let Some(env) = &self.env {
            tracer.env(env);
        }
        self.function.trace(tracer);
        self.this.trace(tracer);
        self.new_target.trace(tracer);
        self.owner.trace(tracer);
        if let Some(args) = &self.args {
            args.trace(tracer);
        }
        if let Some(realm) = &self.caller_realm {
            tracer.realm(realm);
        }
    }
}

/// Un nombre guardado entre las constantes.
#[inline(always)]
fn constant_text(code: &Code, index: u32) -> &JsString {
    match &code.constants[index as usize] {
        Value::String(text) => text,
        _ => unreachable!("los nombres se guardan como textos"),
    }
}

/// Cómo se sigue después de un error.
enum Unwound {
    /// Alguien lo ha capturado, o era de una función asíncrona y ha ido a su promesa.
    Resume,
    /// Lo mismo, pero no queda nada más que ejecutar: este es el resultado.
    Finished(Value),
}

/// Ejecuta el marco que está encima hasta que termina o se detiene. Si `error` tiene algo, lo primero es lanzarlo.
pub(crate) fn run(ctx: &mut Context, stack: &mut Vec<Value>, mut error: Option<Value>) -> JsResult {
    loop {
        if let Some(thrown) = error.take()
            && let Unwound::Finished(value) = unwind(ctx, stack, thrown)?
        {
            return Ok(value);
        }
        match execute(ctx, stack) {
            // Podría haber terminado sin pasar por ningún salto.
            Ok(_) if ctx.meter.is_broken() => ctx.checkpoint()?,
            Ok(value) => return Ok(value),
            Err(thrown) => error = Some(thrown),
        }
    }
}

/// Busca quién captura un error, quitando marcos por el camino. Si nadie lo hace, lo devuelve.
fn unwind(ctx: &mut Context, stack: &mut [Value], error: Value) -> JsResult<Unwound> {
    loop {
        let frame = ctx.frames.last_mut().expect("el marco que ha fallado sigue en la pila");
        let base = frame.base as usize;
        let code = frame.code.clone().expect("solo se ejecutan marcos con código");
        let at = frame.pc.saturating_sub(1);
        if !ctx.is_stopping
            && let Some(handler) = code.handlers.iter().find(|h| (h.start..h.end).contains(&at))
        {
            while let Some(env) = frame.env.take_if(|env| env.scope().depth > handler.env_depth) {
                frame.env = env.parent().cloned();
            }
            frame.pc = handler.target;
            let slot = &mut stack[base + usize::from(handler.dst)];
            let old = std::mem::replace(slot, error);
            drop(old);
            return Ok(Unwound::Resume);
        }
        let end = (base + usize::from(code.registers)).min(stack.len());
        registers::clear(&mut stack[base..end]);
        let mut frame = ctx.frames.pop().expect("se acaba de mirar");
        ctx.restore_realm(frame.caller_realm.take());
        let settled = match frame.owner.take() {
            Some(owner) if !ctx.is_stopping => coroutine::fail(ctx, &owner, &error, frame.is_detached),
            _ => None,
        };
        match settled {
            Some(value) if frame.is_entry => return Ok(Unwound::Finished(value)),
            Some(value) => {
                call::store_result(ctx, stack, frame.dst, value);
                return Ok(Unwound::Resume);
            }
            None if frame.is_entry => return Err(error),
            None => {}
        }
    }
}

impl Context {
    /// Hace algo que va a ejecutar código en otra pila de registros.
    #[inline(always)]
    fn on_another_stack<T>(&mut self, body: impl FnOnce(&mut Context) -> T) -> T {
        let so_far = self.registers_so_far();
        let below = std::mem::replace(&mut self.registers_below, so_far);
        let result = body(self);
        self.registers_below = below;
        result
    }

    /// Registros que hay debajo de los de una pila nueva.
    #[inline]
    fn registers_so_far(&self) -> usize {
        let top = self.frames.iter().rev().find_map(|frame| Some((frame.base as usize, frame.code.as_ref()?)));
        self.registers_below + top.map_or(0, |(base, code)| base + usize::from(code.registers))
    }

    /// Lo mismo, en una pila que va a empezar con `needed` valores. Todos son `undefined` o números sueltos, que no significan nada: igual que los que se encuentra
    /// una función en los registros que ha usado otra antes. Si `is_blank`, está vacía del todo.
    #[inline]
    fn on_new_stack<T>(
        &mut self,
        needed: usize,
        is_blank: bool,
        body: impl FnOnce(&mut Context, &mut Vec<Value>) -> JsResult<T>,
    ) -> JsResult<T> {
        /// Registros a partir de los cuales no compensa conservar la memoria.
        const MAX_KEPT: usize = 1 << 14;
        /// Los que se dejan puestos, para no tener que volver a escribirlos en la próxima llamada. Son más que los de casi todas las funciones.
        const MAX_READY: usize = 32;
        self.enter_vm()?;
        self.on_another_stack(|ctx| {
            ctx.check_registers(needed)?;
            let mut stack = ctx.spare_stacks.pop().unwrap_or_default();
            if is_blank {
                stack.clear();
            } else if stack.len() < needed {
                stack.resize(needed, Value::Undefined);
            }
            let result = body(ctx, &mut stack);
            // Cada función limpia sus registros al terminar, también si falla. Quedan los que se pusieron delante.
            let used = if is_blank { stack.len() } else { needed.min(stack.len()) };
            registers::clear(&mut stack[..used]);
            debug_assert!(!stack.iter().any(Value::is_heap), "una función no ha limpiado sus registros");
            if stack.len() > MAX_READY {
                stack.truncate(MAX_READY);
            }
            if ctx.spare_stacks.len() < 16 && stack.capacity() <= MAX_KEPT {
                ctx.spare_stacks.push(stack);
            }
            result
        })
    }

    /// Falla si la pila de registros en marcha no puede llegar a tener `size`.
    #[inline]
    fn check_registers(&mut self, size: usize) -> JsResult<()> {
        if self.registers_below + size > MAX_REGISTERS { Err(self.stack_overflow()) } else { Ok(()) }
    }

    /// Ejecuta un guion, un módulo o el código de un `eval`.
    pub(crate) fn run_frame(&mut self, frame: Frame) -> JsResult {
        let size = frame.code.as_ref().map_or(0, |code| usize::from(code.registers));
        self.on_new_stack(size, true, |ctx, stack| {
            if !ctx.has_room_for_frame() {
                return Err(ctx.stack_overflow());
            }
            ctx.frames.push(frame);
            run(ctx, stack, None)
        })
    }

    /// Apila el marco de una función de Rust, para la traza de la pila.
    #[inline(always)]
    pub(crate) fn enter_native(&mut self, function: &Object, this: &Value, is_construct: bool) {
        native::push_native_frame(&mut self.frames, function, this, is_construct);
    }

    #[inline(always)]
    pub(crate) fn leave_frame(&mut self) {
        native::pop_native_frame(&mut self.frames);
    }
}
