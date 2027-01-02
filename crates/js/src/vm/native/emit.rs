//! El generador de código.
//!
//! Traduce a partir de una instrucción y con lo que se sabe de los registros en ese momento ([`State`]), hasta que hace falta algo que aún no se puede saber. Ahí deja
//! una *salida*: la primera vez que se pasa por ella se vuelve a Rust, se mira qué valores hay de verdad y se sigue traduciendo con eso. Después la salida se
//! convierte en un salto. Así cada bucle acaba traducido para las clases de valores con las que trabaja, sin tener que adivinarlas.
//!
//! Registros del procesador: `x19` lleva a los de JavaScript, `x20` al [`Bridge`], `x21` al ámbito y `x22` a la cuenta de saltos. De `x23` a `x28` y de `d8` a `d15`
//! guardan valores; los demás son de usar y tirar, y se pierden en cada llamada a Rust.

mod blocks;
mod calls;
mod memory;
mod numbers;
mod places;

use std::mem::offset_of;
use std::rc::{Rc, Weak};

use faro_native::{Assembler, Cond, D, Label, X, XZR};

use super::facts::Facts;
use super::layout::{BOOL_AT, CLOSURE, DENSE, INT_AT, LEXICAL_SIZE, Layout, TYPED, WIDE_AT, address, tag};
use super::registers::{targets, writes};
use super::runtime::{
    Bridge, Exits, access, apply, call, checkpoint, decide, finish, invoke, keep_arguments, perform, release,
    release_arguments, remainder, strict_equals,
};
use super::state::{FLOATS, INTS, Place, State, Ty, Var};
use super::{Callee, NativeCall, Reach, SENTINEL, Version, native_call, reach};
use crate::binary::ElementType;
use crate::code::{CacheKind, Code, Op, PropCache, Reg, Template};
use crate::context::MAX_FRAMES;
use crate::function::{Forward, NativeCode, NativeFunction};
use crate::object::{Flags, Kind, Object, Slot, WeakObject};
use crate::shape::Attrs;
use crate::vm::Frame;
use crate::vm::create::forwards_as;
use crate::vm::property::is_current;
use crate::{Context, Value};

const REGS: X = X(19);
const BRIDGE: X = X(20);
const ENV: X = X(21);
const FUEL: X = X(22);

/// Versiones que puede tener el código que empieza en una instrucción, antes de conformarse con una que valga para todo.
const MAX_VERSIONS: usize = 6;
/// Veces que se prueba con otra clase de valores en una misma instrucción, antes de tratarlos a todos igual.
const MAX_GUESSES: u8 = 3;
/// Veces que se vuelve a traducir una instrucción porque ha cambiado un prototipo, antes de dejársela a Rust.
pub(super) const MAX_RENEWALS: u8 = 8;
/// Octetos a partir de los cuales se sigue en otra parte.
const PART: u32 = 2000;
/// Lo que está más lejos no se lee directamente.
const FAR: usize = 4000;

/// Por qué se sale.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Why {
    /// Se llega a un sitio que aún no está traducido.
    Enter,
    /// Hay que seguir en la misma instrucción, ahora que se sabe qué valores hay.
    Look,
    /// Los valores no eran de la clase que se esperaba. Va por el intento que se dice.
    Guess(u8),
    /// Los valores eran los esperados, pero ha cambiado un prototipo desde que se tradujo. Lleva el intento por el que va y las veces que le ha pasado.
    Stale(u8, u8),
    /// El resultado no cabía en un entero.
    Wide,
    /// Es algo que solo sabe hacer el intérprete.
    Interpret,
    /// Esta vez lo hace el intérprete, y la próxima se volverá a mirar.
    Later,
}

/// Una salida que aún no lleva a ningún sitio.
pub(super) struct Stub {
    pub why: Why,
    pub pc: usize,
    pub state: State,
    pub label: Label,
    /// La instrucción que se convertirá en un salto, si no es la primera de la salida.
    pub site: Option<Label>,
}

/// Un salto pendiente de escribir: desde qué etiqueta, a qué instrucción y con qué valores.
struct Edge {
    label: Label,
    to: usize,
    is_back: bool,
    state: State,
}

/// Lo que se hace poco, y por eso va aparte del camino corriente.
enum Slow {
    /// Soltar el valor de `x11` y `x12`, y volver.
    Release { from: Label, back: Label },
    /// Hacer el control que toca cada cierto número de vueltas.
    Checkpoint { from: Label, back: Label, pc: usize },
    /// Pasar a la función que se ha llamado. A la vuelta hay que recuperar lo que había en los registros del procesador.
    Hop { from: Label, resume: Label, back: Label, state: State },
    /// Dejar que la llamada la haga Rust.
    Call { from: Label, resume: Label, back: Label, pc: usize, in_rust: usize },
    /// Dejar que Rust termine la función con lo que hay en un registro.
    Finish { from: Label, src: Option<(Reg, Var)> },
}

/// Lo que se sabe para generar una parte.
pub(super) struct Input<'a> {
    pub code: &'a Code,
    pub facts: &'a Facts,
    pub layout: &'static Layout,
    pub versions: &'a [Version],
    pub wide: &'a [u32],
    pub exits: Exits,
    pub stub_exit: usize,
    pub first_stub: usize,
    /// Aún compensa repetir lo que ha dejado de valer.
    pub can_renew: bool,
    /// Los valores que hay ahora mismo.
    pub regs: &'a [Value],
    pub ctx: &'a Context,
}

/// Una parte ya generada.
pub(super) struct Part {
    pub asm: Assembler,
    pub versions: Vec<(usize, State, Label)>,
    pub stubs: Vec<Stub>,
    /// Las funciones a las que llama directamente.
    pub callees: Vec<Weak<Template>>,
    pub natives: Vec<WeakObject>,
}

pub(super) struct Emitter<'a> {
    input: Input<'a>,
    asm: Assembler,
    state: State,
    /// De qué registro del principio es el valor que tiene ahora cada uno, si es de alguno.
    seen: Vec<Option<Reg>>,
    env_seen: bool,
    pc: usize,
    guesses: u8,
    renewals: u8,
    pins: Vec<Reg>,
    versions: Vec<(usize, State, Label)>,
    stubs: Vec<Stub>,
    edges: Vec<Edge>,
    slow: Vec<Slow>,
    callees: Vec<Weak<Template>>,
    natives: Vec<WeakObject>,
    error: Option<Label>,
    /// La comparación en marcha la ha hecho Rust, que da directamente si hay que saltar.
    has_decided: bool,
}

/// Por dónde se sigue traduciendo.
enum Flow {
    Next(usize),
    End,
}

/// No se puede seguir sin ver los valores.
struct Look;

type Step<T = Flow> = Result<T, Look>;

/// El resultado de una comparación.
#[derive(Clone, Copy)]
enum Test {
    When(Cond),
    Always,
    Never,
}

impl Test {
    fn not(self) -> Test {
        match self {
            Test::When(cond) => Test::When(cond.opposite()),
            Test::Always => Test::Never,
            Test::Never => Test::Always,
        }
    }

    fn known(value: bool) -> Test {
        if value { Test::Always } else { Test::Never }
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Relation {
    Lt,
    Le,
    Gt,
    Ge,
    Loose,
    Strict,
}

#[derive(Clone, Copy)]
enum Operand {
    Reg(Reg),
    Int(i32),
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Bits {
    And,
    Or,
    Xor,
    Shl,
    Shr,
    UShr,
}

/// Dónde se ha encontrado una propiedad.
enum Found {
    Own(usize),
    Inherited(usize, usize),
    /// La da una función. Está en este puesto de este objeto, que es el primero o uno de los que hereda.
    Accessor(usize),
    Absent,
}

/// Una propiedad que se lee o se escribe llamando a una función.
#[derive(Clone, Copy)]
struct Access {
    object: Reg,
    /// Lo que se asigna, si es para escribir.
    src: Option<Reg>,
    dst: Reg,
}

/// De dónde sale un valor que se le pasa a una función.
#[derive(Clone, Copy)]
enum Source<'a> {
    Register(Reg),
    /// Siempre es el mismo.
    Fixed(&'a Value),
}

/// Una llamada con todo ya en la memoria: `this` en el registro `first` y los argumentos detrás.
struct Site {
    first: Reg,
    argc: Reg,
    dst: Reg,
    /// La clase de `this`.
    this: Ty,
    /// La función de Rust que la hace cuando no se puede aquí.
    in_rust: usize,
    is_setter: bool,
}

fn slot(reg: Reg) -> u32 {
    u32::from(reg) * 16
}

impl<'a> Emitter<'a> {
    /// Genera el código que sigue desde `pc`.
    pub fn run(input: Input<'a>, pc: usize, state: State, why: Why) -> Part {
        let size = state.0.len();
        let (guesses, renewals) = match why {
            Why::Guess(n) => (n, 0),
            Why::Stale(n, renewals) => (n, renewals),
            _ => (0, 0),
        };
        let mut emitter = Emitter {
            input,
            asm: Assembler::new(),
            state,
            seen: (0..size as Reg).map(Some).collect(),
            env_seen: true,
            pc,
            guesses,
            renewals,
            pins: Vec::new(),
            versions: Vec::new(),
            stubs: Vec::new(),
            edges: Vec::new(),
            slow: Vec::new(),
            callees: Vec::new(),
            natives: Vec::new(),
            error: None,
            has_decided: false,
        };
        let mut is_start = why != Why::Enter;
        loop {
            if !is_start && emitter.input.facts.is_leader(emitter.pc) && emitter.enter_block() {
                break;
            }
            if emitter.is_long() {
                emitter.look();
                break;
            }
            emitter.forget_dead();
            emitter.pins.clear();
            let op = emitter.input.code.ops[emitter.pc];
            match emitter.op(op) {
                Ok(Flow::Next(pc)) => emitter.pc = pc,
                Ok(Flow::End) => break,
                Err(Look) => {
                    emitter.look();
                    break;
                }
            }
            is_start = false;
            (emitter.guesses, emitter.renewals) = (0, 0);
        }
        emitter.close();
        Part {
            asm: emitter.asm,
            versions: emitter.versions,
            stubs: emitter.stubs,
            callees: emitter.callees,
            natives: emitter.natives,
        }
    }

    fn is_long(&self) -> bool {
        let pending = self.stubs.len() * 60 + self.edges.len() * 110 + self.slow.len() * 60;
        self.asm.offset() + pending as u32 > PART
    }

    fn is_live(&self, reg: Reg) -> bool {
        self.input.facts.is_live(self.pc, reg)
    }

    fn var(&self, reg: Reg) -> Var {
        self.state.0[usize::from(reg)]
    }

    fn set_var(&mut self, reg: Reg, var: Var) {
        self.state.0[usize::from(reg)] = var;
        self.seen[usize::from(reg)] = None;
    }

    fn op(&mut self, op: Op) -> Step {
        use Operand::{Int, Reg as R};
        let next = Flow::Next(self.pc + 1);
        let code = self.input.code;
        Ok(match op {
            Op::Move { dst, src } => self.copy(dst, src),
            Op::LoadInt { dst, value } => {
                self.claim(dst, Ty::Int);
                self.set_var(dst, Var { ty: Ty::Int, place: Place::Const(value), dirty: true });
                next
            }
            Op::LoadConst { dst, index } => match &code.constants[index as usize] {
                Value::Number(n) => {
                    self.asm.mov_imm(X(14), n.to_bits());
                    self.asm.fmov_dx(D(2), X(14));
                    self.set_d(dst, D(2));
                    next
                }
                value => {
                    // Los valores fijos viven tanto como el código de la función, que tiene su marco.
                    self.asm.mov_imm(X(14), std::ptr::from_ref(value).addr() as u64);
                    self.load_pair(X(14), 0);
                    self.add_owner(!matches!(value, Value::String(_)));
                    self.set_words(dst, Ty::of(value));
                    next
                }
            },
            Op::LoadCallee { dst } if self.guesses == 0 => {
                let fail = self.fail();
                self.asm.ldr_x(X(14), BRIDGE, offset_of!(Bridge, frames) as u32);
                self.asm.ldr_x(X(12), X(14), self.input.layout.vec[1]);
                self.asm.ldr_x(X(14), X(14), self.input.layout.vec[0]);
                self.asm.sub_imm_x(X(12), X(12), 1);
                self.asm.mov_imm_w(X(11), size_of::<Frame>() as i32);
                self.asm.umaddl(X(14), X(12), X(11), X(14));
                self.asm.ldr_x(X(10), X(14), offset_of!(Frame, function) as u32);
                self.asm.cbz_x(X(10), fail);
                self.asm.mov_imm_w(X(9), tag::OBJECT as i32);
                self.add_owner(false);
                self.set_words(dst, Ty::Object);
                next
            }
            Op::LoadUndefined { dst } => {
                self.set_empty(dst, Ty::Undefined);
                next
            }
            Op::LoadNull { dst } => {
                self.set_empty(dst, Ty::Null);
                next
            }
            Op::LoadEmpty { dst } => {
                self.claim(dst, Ty::Undefined);
                self.asm.mov_imm_w(X(9), tag::EMPTY as i32);
                self.asm.str_b(X(9), REGS, slot(dst));
                self.set_var(dst, Var::UNKNOWN);
                next
            }
            Op::LoadBool { dst, value } => {
                self.asm.mov_imm_w(X(14), i32::from(value));
                self.set_x(dst, X(14), Ty::Bool);
                next
            }
            Op::Clear { first, count } => {
                (first..first + count).for_each(|reg| self.set_empty(reg, Ty::Undefined));
                next
            }
            Op::CoerceThis => {
                if self.kind(0)? == Ty::Object {
                    next
                } else {
                    self.perform(op)
                }
            }
            Op::CheckInit { src, .. } | Op::CheckThis { src } => self.check(op, src, tag::EMPTY),
            Op::CheckObject { src, .. } | Op::CheckDestructure { src, .. } => self.check(op, src, tag::NULL),
            Op::GetEnv { dst, depth, slot } => self.get_env(op, dst, depth, slot)?,
            Op::SetEnv { src, depth, slot } => self.set_env(op, src, depth, slot, false),
            Op::InitEnv { src, depth, slot } => self.set_env(op, src, depth, slot, true),
            Op::GetGlobal { dst, cache } => self.get_global(op, dst, &code.caches[cache as usize])?,

            Op::Add { dst, a, b } => self.add(op, dst, a, R(b), false)?,
            Op::Sub { dst, a, b } => self.add(op, dst, a, R(b), true)?,
            Op::AddInt { dst, a, value } => self.add(op, dst, a, Int(i32::from(value)), false)?,
            Op::SubInt { dst, a, value } => self.add(op, dst, a, Int(i32::from(value)), true)?,
            Op::Inc { dst, src } => self.add(op, dst, src, Int(1), false)?,
            Op::Dec { dst, src } => self.add(op, dst, src, Int(1), true)?,
            Op::Bump { reg, by } => self.add(op, reg, reg, Int(i32::from(by)), false)?,
            Op::Mul { dst, a, b } => self.multiply(op, dst, a, b)?,
            Op::Div { dst, a, b } => self.divide(op, dst, a, b)?,
            Op::Rem { dst, a, b } => self.remainder(op, dst, a, b)?,
            Op::BitAnd { dst, a, b } => self.bitwise(op, dst, a, R(b), Bits::And)?,
            Op::BitOr { dst, a, b } => self.bitwise(op, dst, a, R(b), Bits::Or)?,
            Op::BitXor { dst, a, b } => self.bitwise(op, dst, a, R(b), Bits::Xor)?,
            Op::Shl { dst, a, b } => self.bitwise(op, dst, a, R(b), Bits::Shl)?,
            Op::Shr { dst, a, b } => self.bitwise(op, dst, a, R(b), Bits::Shr)?,
            Op::UShr { dst, a, b } => self.bitwise(op, dst, a, R(b), Bits::UShr)?,
            Op::BitAndInt { dst, a, value } => self.bitwise(op, dst, a, Int(i32::from(value)), Bits::And)?,
            Op::BitOrInt { dst, a, value } => self.bitwise(op, dst, a, Int(i32::from(value)), Bits::Or)?,
            Op::ShlInt { dst, a, value } => self.bitwise(op, dst, a, Int(i32::from(value)), Bits::Shl)?,
            Op::ShrInt { dst, a, value } => self.bitwise(op, dst, a, Int(i32::from(value)), Bits::Shr)?,
            Op::UShrInt { dst, a, value } => self.bitwise(op, dst, a, Int(i32::from(value)), Bits::UShr)?,
            Op::BitNot { dst, src } => self.bitwise(op, dst, src, Int(-1), Bits::Xor)?,
            Op::Neg { dst, src } => self.negate(op, dst, src)?,
            Op::ToNumeric { dst, src } | Op::ToNumber { dst, src } => {
                if self.numbers(src, Int(0))?.is_some() {
                    self.copy(dst, src)
                } else {
                    self.perform(op)
                }
            }
            Op::ToPropertyKey { dst, src } => {
                if self.kind(src)? == Ty::Text {
                    self.copy(dst, src)
                } else {
                    self.perform(op)
                }
            }
            Op::Not { dst, src } => match self.truth(src)? {
                Some(test) => self.set_test(dst, test.not()),
                None => {
                    let flow = self.perform(op);
                    self.state.0[usize::from(dst)].ty = Ty::Bool;
                    flow
                }
            },
            Op::Eq { dst, a, b } => self.test(dst, a, b, Relation::Loose, false)?,
            Op::Ne { dst, a, b } => self.test(dst, a, b, Relation::Loose, true)?,
            Op::StrictEq { dst, a, b } => self.test(dst, a, b, Relation::Strict, false)?,
            Op::StrictNe { dst, a, b } => self.test(dst, a, b, Relation::Strict, true)?,
            Op::Lt { dst, a, b } => self.test(dst, a, b, Relation::Lt, false)?,
            Op::Le { dst, a, b } => self.test(dst, a, b, Relation::Le, false)?,
            Op::Gt { dst, a, b } => self.test(dst, a, b, Relation::Gt, false)?,
            Op::Ge { dst, a, b } => self.test(dst, a, b, Relation::Ge, false)?,

            Op::Jump { to } => self.jump(to as usize),
            Op::JumpIf { src, .. } | Op::JumpIfNot { src, .. } => {
                let is_not = matches!(op, Op::JumpIfNot { .. });
                let test = match self.truth(src)? {
                    Some(test) if is_not => test.not(),
                    Some(test) => test,
                    None => self.decide(),
                };
                self.jump_if(test)
            }
            Op::JumpNullish { src, .. } => {
                let test = self.is_missing(src, true);
                self.jump_if(test)
            }
            Op::JumpNotNullish { src, .. } => {
                let test = self.is_missing(src, true).not();
                self.jump_if(test)
            }
            Op::JumpUndefined { src, .. } => {
                let test = self.is_missing(src, false);
                self.jump_if(test)
            }
            Op::JumpNotUndefined { src, .. } => {
                let test = self.is_missing(src, false).not();
                self.jump_if(test)
            }
            Op::JumpLt { a, b, .. } => self.jump_on(a, R(b), Relation::Lt, false)?,
            Op::JumpLe { a, b, .. } => self.jump_on(a, R(b), Relation::Le, false)?,
            Op::JumpGt { a, b, .. } => self.jump_on(a, R(b), Relation::Gt, false)?,
            Op::JumpGe { a, b, .. } => self.jump_on(a, R(b), Relation::Ge, false)?,
            Op::JumpEq { a, b, .. } => self.jump_on(a, R(b), Relation::Loose, false)?,
            Op::JumpStrictEq { a, b, .. } => self.jump_on(a, R(b), Relation::Strict, false)?,
            Op::JumpNotLt { a, b, .. } => self.jump_on(a, R(b), Relation::Lt, true)?,
            Op::JumpNotLe { a, b, .. } => self.jump_on(a, R(b), Relation::Le, true)?,
            Op::JumpNotGt { a, b, .. } => self.jump_on(a, R(b), Relation::Gt, true)?,
            Op::JumpNotGe { a, b, .. } => self.jump_on(a, R(b), Relation::Ge, true)?,
            Op::JumpNotEq { a, b, .. } => self.jump_on(a, R(b), Relation::Loose, true)?,
            Op::JumpNotStrictEq { a, b, .. } => self.jump_on(a, R(b), Relation::Strict, true)?,
            Op::JumpLtInt { a, value, .. } => self.jump_on(a, Int(i32::from(value)), Relation::Lt, false)?,
            Op::JumpNotLtInt { a, value, .. } => self.jump_on(a, Int(i32::from(value)), Relation::Lt, true)?,
            Op::JumpGtInt { a, value, .. } => self.jump_on(a, Int(i32::from(value)), Relation::Gt, false)?,
            Op::JumpNotGtInt { a, value, .. } => self.jump_on(a, Int(i32::from(value)), Relation::Gt, true)?,
            Op::JumpStrictEqInt { a, value, .. } => self.jump_on(a, Int(i32::from(value)), Relation::Strict, false)?,
            Op::JumpNotStrictEqInt { a, value, .. } => {
                self.jump_on(a, Int(i32::from(value)), Relation::Strict, true)?
            }
            Op::CheckReturn { .. }
            | Op::IterResult { .. }
            | Op::IterSkip { .. }
            | Op::UnpackArray { .. }
            | Op::ForInNext { .. }
            | Op::Delegate { .. }
            | Op::DelegateDone { .. } => {
                let test = self.decide();
                self.jump_if(test)
            }
            Op::IterNext { .. } => {
                self.flush();
                self.call_with_pc(decide as *const () as usize, self.pc);
                self.forget_written();
                let to = targets(op, self.pc).0.expect("es un salto");
                self.asm.cmp_imm_w(X(0), 1);
                self.edge(Cond::Eq, to);
                self.edge(Cond::Lo, self.pc + 1);
                self.asm.cmp_imm_w(X(0), 2);
                let error = self.error();
                self.asm.b_if(Cond::Hi, error);
                Flow::Next(self.pc + 3)
            }

            Op::GetProp { dst, object, cache } => self.get_prop(dst, object, &code.caches[usize::from(cache)])?,
            Op::SetProp { object, src, cache } | Op::InitProp { object, src, cache } => {
                self.set_prop(op, object, src, &code.caches[usize::from(cache)])?
            }
            Op::GetLength { dst, object, cache } => self.get_length(dst, object, &code.caches[usize::from(cache)])?,
            Op::GetElem { dst, object, key } => self.get_elem(op, dst, object, key)?,
            Op::SetElem { object, key, src } => self.set_elem(op, object, key, src)?,

            Op::Call { .. }
            | Op::CallPlain { .. }
            | Op::CallArray { .. }
            | Op::CallSpread { .. }
            | Op::CallForward { .. }
            | Op::New { .. }
            | Op::NewArrayArgs { .. }
            | Op::SuperCall { .. }
            | Op::SuperCallArray { .. }
            | Op::SuperCallForward { .. } => self.call(op)?,
            Op::Return { src } => self.finish(Some(src)),
            Op::ReturnUndefined => self.finish(None),
            Op::Throw { .. } | Op::ThrowError { .. } => {
                let _ = self.perform(op);
                // No se llega: siempre falla.
                self.asm.brk(1);
                Flow::End
            }
            Op::CallEval { .. }
            | Op::CallEvalArray { .. }
            | Op::StartGenerator
            | Op::Yield { .. }
            | Op::DelegateYield { .. }
            | Op::Await { .. } => self.interpret(),
            op => self.perform(op),
        })
    }

    fn test(&mut self, dst: Reg, a: Reg, b: Reg, relation: Relation, is_not: bool) -> Step {
        let test = self.compare(a, Operand::Reg(b), relation, is_not)?;
        Ok(self.set_test(dst, test))
    }

    fn jump_on(&mut self, a: Reg, b: Operand, relation: Relation, is_not: bool) -> Step {
        let test = self.compare(a, b, relation, is_not)?;
        Ok(self.jump_if(test))
    }
}

/// Dónde está una versión.
#[derive(Clone, Copy)]
enum Target {
    Here(Label),
    Outside(usize),
}

/// Lee de la memoria lo que tiene que estar en un registro del procesador.
fn load_place(asm: &mut Assembler, reg: Reg, var: Var) {
    match (var.place, var.ty) {
        (Place::X(x), Ty::Bool) => asm.ldr_b(X(x), REGS, slot(reg) + BOOL_AT),
        (Place::X(x), _) => asm.ldr_w(X(x), REGS, slot(reg) + INT_AT),
        (Place::D(d), _) => asm.ldr_d(D(d), REGS, slot(reg) + WIDE_AT),
        _ => {}
    }
}

/// Lee todo lo que un estado dice que está en el procesador.
pub(super) fn load_places(asm: &mut Assembler, state: &State) {
    for (reg, var) in (0..).zip(&state.0) {
        load_place(asm, reg, *var);
    }
}

/// Hace varias copias entre registros como si fueran a la vez. `None` es un registro que no usa nadie.
fn shuffle(mut moves: Vec<(u8, u8)>, mut copy: impl FnMut(Option<u8>, Option<u8>)) {
    moves.retain(|(from, to)| from != to);
    while !moves.is_empty() {
        if let Some(at) = moves.iter().position(|(_, to)| !moves.iter().any(|(from, _)| from == to)) {
            let (from, to) = moves.swap_remove(at);
            copy(Some(to), Some(from));
            continue;
        }
        // Todos esperan a otro: se aparta uno para romper el círculo.
        let (first, _) = moves[0];
        copy(None, Some(first));
        // Todo menos él puede seguir; el apartado se copia al final.
        let (_, to) = moves.remove(0);
        let mut chain = std::mem::take(&mut moves);
        while let Some(at) = chain.iter().position(|(_, to)| !chain.iter().any(|(from, _)| from == to)) {
            let (from, to) = chain.swap_remove(at);
            copy(Some(to), Some(from));
        }
        copy(Some(to), None);
        moves = chain;
    }
}

#[cfg(test)]
mod tests {
    use super::shuffle;

    #[test]
    fn las_copias_son_como_a_la_vez() {
        // Todas las maneras de repartir cuatro registros entre cuatro, incluidas las que se cruzan.
        for code in 0..5_u32.pow(4) {
            let picks: Vec<u8> = (0..4).map(|i| (code / 5_u32.pow(i) % 5) as u8).collect();
            let moves: Vec<(u8, u8)> =
                (0..4_u8).filter(|to| picks[usize::from(*to)] < 4).map(|to| (picks[usize::from(to)], to)).collect();
            // Cada valor está en un solo sitio.
            if (0..4).any(|from| moves.iter().filter(|m| m.0 == from).count() > 1) {
                continue;
            }
            let mut regs = [10, 11, 12, 13, 99];
            shuffle(moves.clone(), |to, from| {
                regs[usize::from(to.unwrap_or(4))] = regs[usize::from(from.unwrap_or(4))];
            });
            for (from, to) in moves {
                assert_eq!(regs[usize::from(to)], 10 + i32::from(from), "{picks:?}");
            }
        }
    }
}
