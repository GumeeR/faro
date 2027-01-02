//! El traductor a código máquina.
//!
//! El intérprete ([`execute`](mod@super::execute)) sabe hacerlo todo y es quien manda. Cuando una función se usa mucho, se empieza a traducir por donde vaya: [`emit`]
//! genera instrucciones de ARM64 para las clases de valores que hay en ese momento, y lo que no compensa traducir se lo pide a [`runtime`]. Un valor de una clase
//! que no se esperaba no es un error: se traduce también para él, y si aparecen demasiadas, se usa una versión que vale para todas.
//!
//! Los valores siguen en los mismos registros y los marcos en la misma pila, así que se puede volver al intérprete en cualquier instrucción. Una llamada de una
//! función traducida a otra no gasta pila del procesador: se apila un marco, como hace el intérprete, y se salta.
//!
//! Esto es lo único del motor que usa `unsafe`. Lo que lo hace correcto:
//!
//! - Las distancias de [`layout`] se comprueban con objetos de verdad antes de generar nada.
//! - El código máquina solo se ejecuta dentro de [`enter`], que tiene prestados el contexto y la pila enteros y no los toca mientras tanto.
//! - Un valor que tenga dueños está siempre en la memoria y contado, nunca solo en el procesador: el recolector no nota la diferencia.
//! - Una dirección fija dentro del código es de algo que no puede morir mientras se llegue a usarla: lo del mundo de la función, y los prototipos de objetos que ya se
//!   ha comprobado que los tienen, con la época en la que cambiaron.

#![allow(unsafe_code)]

mod emit;
mod facts;
mod layout;
mod registers;
mod runtime;
mod state;

use std::cell::{Cell, OnceCell, RefCell};
use std::mem::offset_of;
use std::rc::{Rc, Weak};

use emit::{Emitter, Input, Part, Stub, Why, load_places};
use facts::Facts;
use faro_native::{Assembler, D, SP, Space, X};
use layout::Layout;
pub(crate) use registers::{reads, writes};
use runtime::{Bridge, Exits};
pub(crate) use runtime::{pop_native_frame, push_native_frame};
use state::{Packed, State};

use crate::code::{Code, Template};
use crate::function::{Closure, NativeCode};
use crate::object::{Flags, Kind, WeakObject};
use crate::vm::registers::store;
use crate::{Context, JsResult, Object, Value};

/// Un número que no es ningún registro ni ninguna respuesta.
const SENTINEL: u64 = u32::MAX as u64;
/// Las funciones con más registros se quedan en el intérprete.
const MAX_REGISTERS: usize = 250;
/// Vueltas y llamadas que hacen que compense traducir. Con menos, en una página se traducen miles de funciones que ya no se vuelven a usar: medido con cuatro webs,
/// gastaba más memoria sin ganar nada.
const WARM: u32 = 4000;
/// Partes a partir de las cuales ya no se traduce otra vez lo que ha dejado de valer porque ha cambiado un prototipo.
const MANY_PARTS: usize = MAX_PARTS / 2;
/// Partes que puede tener una función. Una que pase de aquí es que no se deja.
const MAX_PARTS: usize = 1500;

thread_local! {
    static THRESHOLD: Cell<u32> = Cell::new(std::env::var("FARO_NATIVE").ok().and_then(|n| n.parse().ok()).unwrap_or(WARM));
    static GATE: OnceCell<Option<Gate>> = const { OnceCell::new() };
}

/// Cuántas vueltas o llamadas tiene que dar una función en este hilo para que se traduzca a código máquina. Con 0 se traduce siempre; con `u32::MAX`, nunca. Solo
/// afecta a lo que se compile después. También se puede decir en la variable de entorno `FARO_NATIVE`. Es para las pruebas: el resultado de un programa no depende de ello.
pub fn set_native_threshold(uses: u32) {
    THRESHOLD.set(uses);
}

/// La entrada y las salidas, que comparten todas las funciones de un hilo.
struct Gate {
    _space: Space,
    enter: usize,
    stub: usize,
    exits: Exits,
}

/// Lo que se devuelve al salir, en los 32 bits altos. Cero es que se ha llegado a una salida, y los bajos dicen a cuál.
const FRAME: u64 = 1;
const DONE: u64 = 2;
const ERROR: u64 = 3;

impl Gate {
    fn new() -> Option<Gate> {
        /// Lo que hay que conservar: `x19` a `x30` y `d8` a `d15`.
        const SIZE: u32 = 160;
        let mut space = Space::new()?;
        let mut asm = Assembler::new();
        asm.sub_imm_x(SP, SP, SIZE);
        for at in 0..6 {
            asm.stp_x(X(19 + at * 2), X(20 + at * 2), SP, i32::from(at) * 16);
        }
        for at in 0..4 {
            asm.stp_d(D(8 + at * 2), D(9 + at * 2), SP, 96 + i32::from(at) * 16);
        }
        asm.mov_x(X(20), X(0));
        asm.ldr_x(X(19), X(20), offset_of!(Bridge, regs) as u32);
        asm.ldr_x(X(21), X(20), offset_of!(Bridge, env) as u32);
        asm.ldr_x(X(22), X(20), offset_of!(Bridge, fuel) as u32);
        asm.br(X(1));
        let enter = space.add(&asm.finish(0))?;
        let mut leave = |answer: Option<u64>| {
            let mut asm = Assembler::new();
            if let Some(answer) = answer {
                asm.mov_imm(X(0), answer << 32);
            }
            for at in 0..6 {
                asm.ldp_x(X(19 + at * 2), X(20 + at * 2), SP, i32::from(at) * 16);
            }
            for at in 0..4 {
                asm.ldp_d(D(8 + at * 2), D(9 + at * 2), SP, 96 + i32::from(at) * 16);
            }
            asm.add_imm_x(SP, SP, SIZE);
            asm.ret();
            space.add(&asm.finish(0))
        };
        let stub = leave(None)?;
        let exits = Exits { frame: leave(Some(FRAME))?, done: leave(Some(DONE))?, error: leave(Some(ERROR))? };
        Some(Gate { _space: space, enter, stub, exits })
    }

    /// Las direcciones de la de este hilo.
    fn current() -> Option<(usize, usize, Exits)> {
        GATE.with(|gate| gate.get_or_init(Gate::new).as_ref().map(|gate| (gate.enter, gate.stub, gate.exits)))
    }
}

/// Lo que ya está traducido a partir de una instrucción, para cuando se sabe esto de los registros.
struct Version {
    pc: usize,
    state: State,
    at: usize,
}

/// Una salida que aún no lleva a ningún sitio.
struct Way {
    /// La instrucción que se convertirá en un salto.
    site: usize,
    pc: u32,
    why: Why,
    known: Packed,
}

/// La traducción de una función.
struct Native {
    space: Space,
    facts: Facts,
    versions: Vec<Version>,
    ways: Vec<Option<Way>>,
    /// Instrucciones cuyo resultado no ha cabido alguna vez en un entero.
    wide: Vec<u32>,
    /// Las funciones a las que llama directamente. No las mantiene vivas, pero impide que otra cosa ocupe su sitio en la memoria: el código las reconoce por su
    /// dirección.
    callees: Vec<Weak<Template>>,
    /// Lo mismo, de las funciones de Rust.
    natives: Vec<WeakObject>,
    parts: usize,
}

/// Lo que cada función compilada guarda sobre su traducción.
pub(crate) struct NativeSlot {
    /// Usos que faltan para traducirla.
    left: Cell<u32>,
    /// Dónde empieza, o 0 si aún no se ha traducido el principio.
    start: Cell<usize>,
    /// El [mundo](realm_number) para el que está traducida, o 0. El código lleva dentro direcciones de sus cosas.
    realm: Cell<usize>,
    native: RefCell<Option<Box<Native>>>,
}

impl Default for NativeSlot {
    fn default() -> NativeSlot {
        NativeSlot {
            left: Cell::new(THRESHOLD.get()),
            start: Cell::new(0),
            realm: Cell::new(0),
            native: RefCell::default(),
        }
    }
}

/// Adónde salta una llamada a una función que ya se conoce.
#[derive(Clone, Copy)]
struct Callee {
    /// El puntero que hay en su `Rc<Template>`, que es lo que se comprueba.
    template: usize,
    /// El contenido de su `Rc<Code>`.
    code: usize,
    params: u16,
    registers: u16,
    /// Su marco tiene que guardar los argumentos tal como llegan.
    keeps_arguments: bool,
    start: usize,
}

/// Lo que se ha podido hacer para llamar directamente a una función.
enum Reach {
    /// Se puede.
    Direct(Callee),
    /// Todavía no, pero quizá la próxima vez.
    NotYet,
    /// Tiene algo especial: que lo haga Rust.
    Never,
}

/// Lo que puede hacer el código máquina para llamar a `function`. Si aún no está traducida, le deja preparada la entrada.
fn reach(ctx: &Context, function: &Object) -> Reach {
    let kind = function.kind();
    let Kind::Closure(closure) = &*kind else { return Reach::Never };
    if function.has_flag(Flags::CLASS) || closure.realm.address() != ctx.current_realm().address() {
        return Reach::Never;
    }
    let Some(code) = closure.template.code.get() else { return Reach::NotYet };
    if code.is_async || code.is_generator {
        return Reach::Never;
    }
    let start = match code.native.start(ctx) {
        0 => code.native.prepare(ctx, code),
        start => start,
    };
    if start == 0 {
        return if code.native.left.get() == u32::MAX { Reach::Never } else { Reach::NotYet };
    }
    Reach::Direct(Callee {
        template: Rc::as_ptr(&closure.template).addr() - 16,
        code: Rc::as_ptr(code).addr(),
        params: code.params,
        registers: code.registers,
        keeps_arguments: code.needs_arguments,
        start,
    })
}

/// Una función de Rust a la que se puede llamar sin averiguar cada vez qué es.
#[derive(Clone, Copy)]
struct NativeCall {
    /// La [`NativeFn`], o 0 si tiene datos.
    code: usize,
    /// Es del anfitrión: se atiende donde diga su receptor.
    is_host: bool,
}

/// Lo que hace falta para llamar así a `function`, si es de las que se dejan.
fn native_call(ctx: &Context, function: &Object) -> Option<NativeCall> {
    let kind = function.kind();
    let Kind::Native(native) = &*kind else { return None };
    let code = match &native.code {
        NativeCode::Plain { call, .. } => *call as usize,
        NativeCode::Stateful(_) => 0,
        _ => return None,
    };
    native.realm.ptr_eq(ctx.current_realm()).then(|| NativeCall { code, is_host: function.has_flag(Flags::UNTRACED) })
}

/// Por dónde se sigue después de una salida.
enum Next {
    At(usize),
    Interpret(usize),
}

impl NativeSlot {
    /// Cuenta un uso. Verdadero si ya compensa tenerla traducida.
    #[inline(always)]
    pub(super) fn is_warm(&self) -> bool {
        let left = self.left.get();
        if left == 0 {
            return true;
        }
        if left != u32::MAX {
            self.left.set(left - 1);
        }
        false
    }

    /// No se puede traducir: que no se vuelva a intentar.
    fn give_up(&self) {
        self.left.set(u32::MAX);
        self.start.set(0);
    }

    /// Dónde empieza la función, si está traducida y para este mundo.
    fn start(&self, ctx: &Context) -> usize {
        if self.realm.get() == realm_number(ctx) { self.start.get() } else { 0 }
    }

    /// Prepara una entrada sin traducir nada todavía: hasta que no se llame no se sabe con qué valores. Da 0 si no se puede ahora.
    fn prepare(&self, ctx: &Context, code: &Code) -> usize {
        let Ok(mut slot) = self.native.try_borrow_mut() else { return 0 };
        if slot.is_none() && self.left.get() != u32::MAX {
            let Some(native) = Native::new(code) else {
                self.give_up();
                return 0;
            };
            self.realm.set(realm_number(ctx));
            *slot = Some(native);
        }
        let Some(native) = slot.as_mut().filter(|_| self.realm.get() == realm_number(ctx)) else { return 0 };
        let start = native.entrance(usize::from(code.registers)).unwrap_or(0);
        self.start.set(start);
        start
    }

    /// Dónde seguir desde una instrucción cuando todo está en la memoria.
    fn arrive(&self, ctx: &Context, code: &Code, layout: &'static Layout, regs: &[Value], pc: usize) -> Next {
        // Lo corriente: una función que Rust llama muchas veces, como la que recibe `map`.
        let start = self.start(ctx);
        if pc == 0 && start != 0 {
            return Next::At(start);
        }
        let mut slot = self.native.borrow_mut();
        if slot.is_none() {
            let Some(native) = Native::new(code) else {
                self.give_up();
                return Next::Interpret(pc);
            };
            self.realm.set(realm_number(ctx));
            *slot = Some(native);
        }
        let Some(native) = slot.as_mut().filter(|_| self.realm.get() == realm_number(ctx)) else {
            return Next::Interpret(pc);
        };
        let unknown = State::unknown(usize::from(code.registers));
        let found = native.versions.iter().find(|version| version.pc == pc && version.state == unknown).map(|v| v.at);
        let at = found.or_else(|| {
            let start = native.translate(ctx, code, layout, regs, pc, unknown.clone(), Why::Look)?;
            native.versions.push(Version { pc, state: unknown, at: start });
            Some(start)
        });
        let Some(at) = at else {
            self.give_up();
            return Next::Interpret(pc);
        };
        if pc == 0 {
            self.start.set(at);
        }
        Next::At(at)
    }

    /// Se ha llegado a una salida: traduce lo que hay detrás, si hace falta, y la convierte en un salto.
    fn resolve(&self, ctx: &Context, code: &Code, layout: &'static Layout, regs: &[Value], id: usize) -> Next {
        let mut slot = self.native.borrow_mut();
        let native = slot.as_mut().expect("se está ejecutando");
        let Some(way) = native.ways[id].take() else { unreachable!("la salida ya era un salto") };
        let pc = way.pc as usize;
        if matches!(way.why, Why::Interpret | Why::Later) {
            let why = if way.why == Why::Later { Why::Look } else { way.why };
            native.ways[id] = Some(Way { why, ..way });
            return Next::Interpret(pc);
        }
        if way.why == Why::Wide && !native.wide.contains(&way.pc) {
            native.wide.push(way.pc);
        }
        let state = way.known.unpack(usize::from(code.registers));
        let entry = native
            .translate(ctx, code, layout, regs, pc, state.clone(), way.why)
            // Los registros del procesador se han perdido al salir: esta vez hay que volver a leerlos.
            .and_then(|start| Some((start, native.loader(&state, start)?)));
        match entry {
            Some((start, loader)) => {
                native.space.redirect(way.site, start);
                Next::At(loader)
            }
            None => {
                native.ways[id] = Some(way);
                self.give_up();
                Next::Interpret(pc)
            }
        }
    }
}

impl Native {
    /// Una traducción vacía. `None` si la función es demasiado grande o no se puede ejecutar código.
    fn new(code: &Code) -> Option<Box<Native>> {
        Some(Box::new(Native {
            space: Space::new()?,
            facts: Facts::new(code)?,
            versions: Vec::new(),
            ways: Vec::new(),
            wide: Vec::new(),
            callees: Vec::new(),
            natives: Vec::new(),
            parts: 0,
        }))
    }

    /// Una salida al principio de la función.
    fn entrance(&mut self, registers: usize) -> Option<usize> {
        let (_, stub_exit, _) = Gate::current()?;
        let mut asm = Assembler::new();
        asm.mov_imm_w(X(0), self.ways.len() as i32);
        asm.b_to(stub_exit);
        let base = self.space.reserve(asm.offset() as usize)?;
        let at = self.space.add(&asm.finish(base))?;
        self.ways.push(Some(Way { site: at, pc: 0, why: Why::Look, known: State::unknown(registers).pack() }));
        Some(at)
    }

    /// Traduce desde una instrucción. `None` si no cabe.
    fn translate(
        &mut self,
        ctx: &Context,
        code: &Code,
        layout: &'static Layout,
        regs: &[Value],
        pc: usize,
        state: State,
        why: Why,
    ) -> Option<usize> {
        let (_, stub_exit, exits) = Gate::current()?;
        self.parts += 1;
        if self.parts > MAX_PARTS {
            return None;
        }
        let input = Input {
            code,
            facts: &self.facts,
            layout,
            versions: &self.versions,
            wide: &self.wide,
            exits,
            stub_exit,
            first_stub: self.ways.len(),
            can_renew: self.parts < MANY_PARTS,
            regs,
            ctx,
        };
        let Part { asm, versions, stubs, callees, natives } = Emitter::run(input, pc, state, why);
        self.callees.extend(callees);
        self.natives.extend(natives);
        let base = self.space.reserve(asm.offset() as usize)?;
        let place = |label| base + asm.offset_of(label).expect("está puesta") as usize;
        self.versions.extend(versions.into_iter().map(|(pc, state, label)| Version { pc, state, at: place(label) }));
        let ways = stubs.into_iter().map(|Stub { why, pc, state, label, site }| {
            Some(Way { site: place(site.unwrap_or(label)), pc: pc as u32, why, known: state.pack() })
        });
        self.ways.extend(ways);
        self.space.add(&asm.finish(base))
    }

    /// Un trozo que lee de la memoria lo que `state` dice que está en el procesador y salta a `to`.
    fn loader(&mut self, state: &State, to: usize) -> Option<usize> {
        let mut asm = Assembler::new();
        load_places(&mut asm, state);
        if asm.offset() == 0 {
            return Some(to);
        }
        asm.b_to(to);
        let base = self.space.reserve(asm.offset() as usize)?;
        self.space.add(&asm.finish(base))
    }
}

/// El número del mundo actual, más uno: el 0 es ninguno. No vale su dirección, porque cuando un mundo muere otro puede ocupar su sitio, y el código lleva dentro
/// la dirección del objeto global del primero.
fn realm_number(ctx: &Context) -> usize {
    ctx.current_realm().id() as usize + 1
}

/// Cómo se ha salido del código máquina.
pub(super) enum Exit {
    /// Ha terminado la función por la que se entró, con este resultado.
    Done(Value),
    /// Hay que seguir con el marco que está encima.
    Frame,
    /// Igual, y la próxima instrucción la tiene que hacer el intérprete.
    Interpret,
}

/// Sigue la función de encima en código máquina, traduciéndola si hace falta.
pub(super) fn enter(ctx: &mut Context, stack: &mut Vec<Value>) -> JsResult<Exit> {
    drive(ctx, stack, None)
}

/// El camino corto de una llamada de Rust, como las que hacen `map` y `sort`, a una función corriente, ya traducida y del mismo mundo. `None` si no es el caso, y
/// entonces no ha hecho nada.
pub(super) fn visit(
    ctx: &mut Context,
    function: &Object,
    closure: &Closure,
    this: &Value,
    args: &[Value],
) -> Option<JsResult> {
    /// Registros con los que empieza una pila: sitio para que la función llame a otras.
    const ROOM: usize = 256;
    /// Pilas que se guardan, y registros a partir de los cuales no compensa.
    const MAX_KEPT: (usize, usize) = (16, 1 << 14);
    let code = closure.template.code.get()?;
    let start = code.native.start(ctx);
    let (params, registers) = (usize::from(code.params), usize::from(code.registers));
    let below = ctx.registers_so_far();
    if start == 0
        || ctx.frames.is_empty()
        || function.has_flag(Flags::CLASS)
        || code.needs_arguments
        || code.is_async
        || code.is_generator
        || closure.realm.address() != ctx.current_realm().address()
        || !ctx.has_room_for_frame()
        || below + registers > super::MAX_REGISTERS
        || ctx.meter.fuel.get() < 2
        || ctx.check_native_stack().is_err()
    {
        return None;
    }
    ctx.meter.fuel.set(ctx.meter.fuel.get() - 1);
    let argc = args.len() as u32;
    runtime::push_frame(&mut ctx.frames, code, closure, function, this.clone(), (0, argc, 0), (true, false));
    let mut stack = ctx.ready_stacks.pop().unwrap_or_default();
    if stack.len() < registers.max(ROOM) {
        stack.resize(registers.max(ROOM), Value::Undefined);
    }
    // Los argumentos que faltan los pone el puente, y los que sobran no los lee nadie.
    store(&mut stack[0], this.clone());
    for (register, value) in stack[1..].iter_mut().zip(&args[..args.len().min(params)]) {
        store(register, value.clone());
    }
    let old = std::mem::replace(&mut ctx.registers_below, below);
    let result = match drive(ctx, &mut stack, Some(start)) {
        Ok(Exit::Done(value)) if !ctx.meter.is_broken() => Ok(value),
        Ok(Exit::Done(value)) => ctx.checkpoint().map(|()| value),
        Ok(Exit::Frame | Exit::Interpret) => super::run(ctx, &mut stack, None),
        Err(error) => super::run(ctx, &mut stack, Some(error)),
    };
    ctx.registers_below = old;
    debug_assert!(stack.iter().all(|value| !value.is_heap()), "al terminar no queda nada en los registros");
    if ctx.ready_stacks.len() < MAX_KEPT.0 && stack.capacity() <= MAX_KEPT.1 {
        ctx.ready_stacks.push(stack);
    }
    Some(result)
}

/// Ejecuta el código máquina de la función de encima, desde `start` o desde la instrucción por la que vaya.
#[inline]
fn drive(ctx: &mut Context, stack: &mut Vec<Value>, start_at: Option<usize>) -> JsResult<Exit> {
    let Some(frame) = ctx.frames.last() else { return Ok(Exit::Interpret) };
    let Some(code) = frame.code.clone() else { return Ok(Exit::Interpret) };
    let pc = frame.pc as usize;
    let (Some(layout), Some((start, _, exits))) = (Layout::get(ctx), Gate::current()) else {
        code.native.give_up();
        return Ok(Exit::Interpret);
    };
    let mut bridge = Bridge {
        regs: std::ptr::null_mut(),
        env: 0,
        fuel: &raw const ctx.meter.fuel,
        frames: &raw mut ctx.frames,
        limit: 0,
        ctx: std::ptr::from_mut(ctx),
        stack: std::ptr::from_mut(stack),
        code: Rc::as_ptr(&code),
        result: Value::Undefined,
        error: Value::Undefined,
        exits,
    };
    let bridge = &raw mut bridge;
    // SAFETY: desde aquí hasta el final, al contexto y a la pila solo se llega a través del puente, y nunca por dos sitios a la vez: el código máquina espera a que
    // terminen las funciones de Rust a las que llama, y aquí se espera a que termine él. El código de la función de encima lo mantiene vivo su marco.
    unsafe {
        (*bridge).focus();
        let mut next = if let Some(at) = start_at {
            Next::At(at)
        } else {
            let regs = std::slice::from_raw_parts((*bridge).regs, usize::from(code.registers));
            code.native.arrive(&*(*bridge).ctx, &code, layout, regs, pc)
        };
        drop(code);
        loop {
            let at = match next {
                Next::At(at) => at,
                Next::Interpret(pc) => {
                    if let Some(frame) = (&mut *(*bridge).ctx).frames.last_mut() {
                        frame.pc = pc as u32;
                    }
                    return Ok(Exit::Interpret);
                }
            };
            let answer = Space::enter(start, bridge.expose_provenance(), at);
            match answer >> 32 {
                FRAME => return Ok(Exit::Frame),
                DONE => return Ok(Exit::Done(std::mem::take(&mut (*bridge).result))),
                ERROR => return Err(std::mem::take(&mut (*bridge).error)),
                _ => {
                    let code = &*(*bridge).code;
                    let regs = std::slice::from_raw_parts((*bridge).regs, usize::from(code.registers));
                    next = code.native.resolve(&*(*bridge).ctx, code, layout, regs, answer as usize);
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Partes que tiene traducidas una función global.
    fn parts(ctx: &mut Context, name: &str) -> usize {
        let value = ctx.global().get(ctx, name).unwrap();
        let object = value.as_object().unwrap();
        let kind = object.kind();
        let Kind::Closure(closure) = &*kind else { unreachable!("es una función") };
        let native = closure.template.code.get().unwrap().native.native.borrow();
        native.as_ref().map_or(0, |native| native.parts)
    }

    #[test]
    fn solo_se_traduce_otra_vez_lo_que_depende_de_lo_que_ha_cambiado() {
        set_native_threshold(0);
        let mut ctx = Context::new();
        ctx.eval(
            "class A { f() { return 1; } } class B extends A {}
             globalThis.B = B; globalThis.o = new B();
             globalThis.read = (o) => o.f; globalThis.lacks = (o) => o.nothing; globalThis.size = (a) => a.length;
             globalThis.use = () => { for (let i = 0; i < 50; i++) { read(o); lacks(o); size(new Uint8Array(3)); } };
             use()",
        )
        .unwrap();
        let names = ["read", "lacks", "size"];
        let before = names.map(|name| parts(&mut ctx, name));
        if before[0] == 0 {
            // Aquí no se puede ejecutar código recién escrito.
            return;
        }
        ctx.eval(
            "for (let i = 0; i < 100; i++) {
                 const C = class extends B { g() {} }; read(new C()); C.prototype['m' + i] = i; new C().g; use();
             }",
        )
        .unwrap();
        // Las cien clases han pasado por `read`, que se ha rendido; por los demás, no.
        let after = names.map(|name| parts(&mut ctx, name));
        assert_eq!(after[1..], before[1..]);
        // Lo suyo sí cuenta, y se acaba dejando.
        for turn in 0..100 {
            ctx.eval(&format!("B.prototype.x{turn} = 1; use()")).unwrap();
        }
        let last = names.map(|name| parts(&mut ctx, name));
        // La última vez se traduce dejándoselo a Rust.
        assert_eq!(last[1], after[1] + usize::from(emit::MAX_RENEWALS) + 1);
        assert_eq!(last[2], after[2]);
    }
}
