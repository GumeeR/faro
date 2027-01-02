//! Emisión de instrucciones: registros, saltos, constantes y tablas auxiliares.

use std::cell::RefCell;
use std::ops::Range;
use std::rc::Rc;

use faro_base::hash::HashMap;
use faro_js_syntax::ast::{Expr, ExprKind, Name, Span};

use super::blame::{Blame, Culprit, next_token, quoted, statement_point};
use super::control::Control;
use super::names::Frame;
use super::position::Positions;
use super::resolve::{Analysis, NodeKey};
use super::scope::Scope;
use super::{CompileError, Env, Result};
use crate::builtins::regexp::RegexLiteral;
use crate::code::*;
use crate::key::PropertyKey;
use crate::memory::Reservation;
use crate::{JsString, Value};

/// Registros que puede usar una función. Las variables que no quepan pasan a vivir en un ámbito, como si estuvieran
/// capturadas; que no quepan los temporales exigiría una expresión con decenas de miles de operandos pendientes.
pub(super) const MAX_REGISTERS: Reg = 60_000;
/// Registros a partir de los cuales las variables ya no se guardan en ellos.
pub(super) const MAX_LOCALS: Reg = 30_000;

/// Destino de un salto, quizá aún sin situar.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) struct Label(usize);

/// Compilador de una función o de un programa.
pub(super) struct Compiler<'a> {
    pub(super) env: &'a Env<'a>,
    pub(super) source: Rc<Source>,
    pub(super) analysis: Rc<Analysis>,
    /// Ámbito en ejecución en el punto que se está compilando.
    pub(super) scope: Option<Rc<Scope>>,
    /// Ámbitos abiertos por esta función, del exterior al interior.
    pub(super) frames: Vec<Frame>,
    /// Bucles, bloques vigilados y demás cosas que un salto tiene que saber atravesar.
    pub(super) control: Vec<Control>,
    pub(super) strict: bool,
    pub(super) is_async: bool,
    pub(super) is_generator: bool,
    pub(super) is_derived: bool,
    pub(super) needs_arguments: bool,
    /// Las variables de `arguments` y de `...resto` que tienen un registro suyo.
    pub(super) argument_lists: [Reg; 2],
    /// Punto del fuente que se señala cuando no hay otro mejor.
    pub(super) start: u32,
    /// Verdadero dentro de lo que los mensajes de error no citan.
    pub(super) hides_expressions: bool,
    /// Una expresión cuyo resultado se va a recorrer y lo que se cita si es una llamada que falla.
    iterated: Option<(Span, Span)>,
    /// Hueco de cada parámetro, si `arguments` está enlazado con ellos.
    pub(super) mapped_params: Option<Box<[Option<u16>]>>,
    /// Funciones declaradas en bloques que no crean una variable porque ya hay otra cosa con ese nombre alrededor de un
    /// `eval`.
    pub(super) unhoisted: Vec<Name>,
    /// Adónde salta cada cadena opcional abierta cuando un eslabón es `null` o `undefined`.
    pub(super) chains: Vec<Label>,
    /// Registro con el valor del programa, si a alguien le interesa: el de un `eval` o un guion.
    pub(super) completion: Option<Reg>,
    /// Constantes de las condiciones de los bucles abiertos, que se cargan una vez antes de entrar en ellos.
    pub(super) loop_limits: Vec<(Span, Reg)>,

    ops: Vec<Op>,
    pub(super) positions: Positions,
    constants: Vec<Value>,
    constant_index: HashMap<ConstantKey, u32>,
    caches: Vec<PropCache>,
    global_caches: HashMap<PropertyKey, u32>,
    pub(super) functions: Vec<Rc<Template>>,
    scopes: Vec<Rc<Scope>>,
    pub(super) literals: Vec<Literal>,
    pub(super) templates: Vec<Rc<TaggedTemplate>>,
    pub(super) regexes: Vec<RegexLiteral>,
    pub(super) declarations: Vec<Declarations>,
    errors: Vec<(ErrorKind, String)>,
    handlers: Vec<Handler>,
    /// Lo que es estricto aunque la función no lo sea: véase [`Code::strict_parts`].
    strict_parts: Vec<Range<u32>>,
    /// Posición de cada etiqueta, cuando ya se sabe.
    labels: Vec<Option<u32>>,
    /// Instrucciones cuyo destino es una etiqueta.
    patches: Vec<(usize, Label)>,
    next_register: Reg,
    max_register: Reg,
}

#[derive(PartialEq, Eq, Hash)]
enum ConstantKey {
    Number(u64),
    String(JsString),
}

impl<'a> Compiler<'a> {
    pub(super) fn new(
        env: &'a Env<'a>,
        source: Rc<Source>,
        analysis: Rc<Analysis>,
        scope: Option<Rc<Scope>>,
    ) -> Compiler<'a> {
        Compiler {
            env,
            source,
            analysis,
            scope,
            frames: Vec::new(),
            control: Vec::new(),
            chains: Vec::new(),
            strict: false,
            is_async: false,
            is_generator: false,
            is_derived: false,
            needs_arguments: false,
            argument_lists: [NO_REG; 2],
            start: 0,
            hides_expressions: false,
            iterated: None,
            mapped_params: None,
            unhoisted: Vec::new(),
            completion: None,
            loop_limits: Vec::new(),
            ops: Vec::new(),
            positions: Positions::default(),
            constants: Vec::new(),
            constant_index: HashMap::default(),
            caches: Vec::new(),
            global_caches: HashMap::default(),
            functions: Vec::new(),
            scopes: Vec::new(),
            literals: Vec::new(),
            templates: Vec::new(),
            regexes: Vec::new(),
            declarations: Vec::new(),
            errors: Vec::new(),
            handlers: Vec::new(),
            strict_parts: Vec::new(),
            labels: Vec::new(),
            patches: Vec::new(),
            next_register: 1,
            max_register: 1,
        }
    }

    /// Falla si la pila de Rust está a punto de acabarse: el árbol puede anidar más de lo que cabe en ella.
    pub(super) fn check_depth(&self) -> Result {
        if crate::context::stack_pointer() < self.env.stack_limit { Err(CompileError::TooDeep) } else { Ok(()) }
    }

    // ------------------------------------------------------------------ registros

    /// Reserva `count` registros seguidos y devuelve el primero.
    pub(super) fn alloc_many(&mut self, count: usize) -> Result<Reg> {
        let first = self.next_register;
        let next = usize::from(first) + count;
        if next > usize::from(MAX_REGISTERS) {
            return Err(CompileError::TooLarge);
        }
        self.next_register = next as Reg;
        self.max_register = self.max_register.max(self.next_register);
        Ok(first)
    }

    /// Reserva un registro.
    pub(super) fn alloc(&mut self) -> Result<Reg> {
        self.alloc_many(1)
    }

    /// Los registros reservados a partir de aquí se devuelven con [`release`](Compiler::release).
    pub(super) fn mark(&self) -> Reg {
        self.next_register
    }

    pub(super) fn release(&mut self, mark: Reg) {
        self.next_register = mark;
    }

    // ------------------------------------------------------------------ instrucciones

    pub(super) fn emit(&mut self, op: Op) -> usize {
        self.positions.settle(self.here());
        self.ops.push(op);
        self.ops.len() - 1
    }

    /// Emite una instrucción que puede fallar, con el trozo del fuente al que culpar.
    pub(super) fn emit_for(&mut self, op: Op, blame: impl Culprit) -> usize {
        let blame = match self.blame(blame) {
            blame if self.hides_expressions && blame.span != PATTERN_PART => Blame::at(blame.at),
            blame => blame,
        };
        self.positions.mark(self.here(), blame);
        self.emit(op)
    }

    /// Emite una instrucción que puede fallar y que en V8 no tiene posición propia: véase [`position`](super::position). El mensaje habla
    /// de `span`.
    pub(super) fn emit_unplaced(&mut self, op: Op, span: Span) -> usize {
        self.emit_for(op, Blame { at: self.positions.current(), span })
    }

    /// Emite la lectura de una variable que está en `at`, o que no tiene posición propia.
    pub(super) fn emit_load(&mut self, op: Op, at: Option<u32>) {
        let at = self.positions.statement().or(at).unwrap_or(self.positions.current());
        self.emit_for(op, Blame::at(at));
    }

    /// Empieza una expresión que V8 trata como una sentencia.
    pub(super) fn begin_with(&mut self, e: &Expr) {
        self.positions.begin(statement_point(e, &self.source.text));
    }

    /// Da la sentencia por empezada: V8 ya habría emitido algo, aunque aquí no haga falta.
    pub(super) fn skip_start(&mut self) {
        self.positions.settle(self.here());
    }

    /// La instrucción de un `await`. Lleva apuntado dónde acaban los registros en uso: los demás tienen restos de expresiones ya
    /// calculadas, y guardarlos mantendría vivos objetos que el programa ya no puede alcanzar.
    pub(super) fn await_op(&self, dst: Reg, src: Reg) -> Op {
        Op::Await { dst, src, live: self.mark() }
    }

    /// Avisa de que se va a recorrer el resultado de `e`. Si es una llamada y no se puede hacer, V8 no distingue si lo que está
    /// mal es la función o lo que devuelve: las dos cosas las señala en el mismo sitio.
    pub(super) fn will_iterate(&mut self, e: &Expr, cited: Span) {
        let is_call = match e.kind {
            ExprKind::Call(..) | ExprKind::TaggedTemplate(..) => true,
            ExprKind::New(..) => cited != e.span,
            _ => false,
        };
        self.iterated = is_call.then_some((e.span, cited));
    }

    /// Lo que se cita si la llamada `e` no se puede hacer.
    pub(super) fn cited_callee(&self, callee: &Expr, e: &Expr) -> Span {
        match self.iterated {
            Some((call, cited)) if call == e.span => cited,
            _ => quoted(callee),
        }
    }

    pub(super) fn blame(&self, culprit: impl Culprit) -> Blame {
        culprit.blame(&self.source.text)
    }

    /// A quién culpar si no se puede asignar a `target`: se señala el `=`.
    pub(super) fn blame_assignment(&self, target: Span) -> Blame {
        Blame { at: next_token(&self.source.text, target.end), span: target }
    }

    /// Lo que se ha emitido desde `start` es código estricto, aunque el resto de la función no lo sea.
    pub(super) fn mark_strict(&mut self, start: u32) {
        self.strict_parts.push(start..self.here());
    }

    pub(super) fn here(&self) -> u32 {
        self.ops.len() as u32
    }

    pub(super) fn label(&mut self) -> Label {
        self.labels.push(None);
        Label(self.labels.len() - 1)
    }

    /// Sitúa una etiqueta en la próxima instrucción.
    pub(super) fn place(&mut self, label: Label) {
        debug_assert!(self.labels[label.0].is_none(), "etiqueta situada dos veces");
        self.labels[label.0] = Some(self.here());
    }

    /// Etiqueta ya situada en la próxima instrucción.
    pub(super) fn label_here(&mut self) -> Label {
        let label = self.label();
        self.place(label);
        label
    }

    /// Emite un salto. El destino que lleve `op` se rellena al terminar.
    pub(super) fn jump(&mut self, op: Op, to: Label) {
        let at = self.emit(op);
        self.patch(at, to);
    }

    pub(super) fn jump_for(&mut self, op: Op, to: Label, blame: impl Culprit) {
        let at = self.emit_for(op, blame);
        self.patch(at, to);
    }

    /// Anota que el destino de una instrucción ya emitida es esa etiqueta.
    pub(super) fn patch(&mut self, at: usize, to: Label) {
        self.patches.push((at, to));
    }

    pub(super) fn go(&mut self, to: Label) {
        self.jump(Op::Jump { to: 0 }, to);
    }

    pub(super) fn copy(&mut self, dst: Reg, src: Reg) {
        if dst != src {
            self.emit(Op::Move { dst, src });
        }
    }

    pub(super) fn add_handler(&mut self, start: u32, end: u32, target: Label, dst: Reg) {
        if start == end {
            return;
        }
        let env_depth = self.scope.as_ref().map_or(0, |s| s.depth);
        let target = target.0 as u32;
        self.handlers.push(Handler { start, end, target, dst, env_depth });
    }

    // ------------------------------------------------------------------ tablas

    pub(super) fn string_constant(&mut self, text: JsString) -> u32 {
        // Interna los textos: así comparar uno con una clave es comparar punteros.
        let text = match self.env.heap.key(&text) {
            PropertyKey::String(atom) if text.len() < 64 => atom.as_string().clone(),
            _ => text,
        };
        let constants = &mut self.constants;
        *self.constant_index.entry(ConstantKey::String(text.clone())).or_insert_with(|| {
            constants.push(Value::String(text));
            constants.len() as u32 - 1
        })
    }

    pub(super) fn name_constant(&mut self, name: &str) -> u32 {
        self.string_constant(JsString::new(name))
    }

    pub(super) fn constant(&mut self, value: Value) -> u32 {
        self.constants.push(value);
        self.constants.len() as u32 - 1
    }

    pub(super) fn load_number(&mut self, dst: Reg, n: f64) {
        if let Value::Int(value) = Value::number(n) {
            self.emit(Op::LoadInt { dst, value });
            return;
        }
        let constants = &mut self.constants;
        let index = *self.constant_index.entry(ConstantKey::Number(n.to_bits())).or_insert_with(|| {
            constants.push(Value::Number(n));
            constants.len() as u32 - 1
        });
        self.emit(Op::LoadConst { dst, index });
    }

    pub(super) fn load_string(&mut self, dst: Reg, text: JsString) {
        let index = self.string_constant(text);
        self.emit(Op::LoadConst { dst, index });
    }

    /// Caché nueva para una clave. Cada acceso tiene la suya: en sitios distintos suele haber objetos distintos.
    pub(super) fn cache(&mut self, key: PropertyKey) -> u32 {
        self.caches.push(PropCache::new(key));
        self.caches.len() as u32 - 1
    }

    /// Caché para una variable global. Todas las menciones de la misma comparten una.
    pub(super) fn global_cache(&mut self, name: &str) -> u32 {
        let key = self.env.heap.key_from_str(name);
        if let Some(&index) = self.global_caches.get(&key) {
            return index;
        }
        let index = self.cache(key.clone());
        self.global_caches.insert(key, index);
        index
    }

    /// Caché para una propiedad con nombre. `None` si la clave es un índice o si ya hay demasiadas: entonces hay que usar
    /// las instrucciones que reciben la clave en un registro.
    pub(super) fn prop_cache(&mut self, name: &JsString) -> Option<u16> {
        let key = self.env.heap.key(name);
        if self.caches.len() >= usize::from(u16::MAX) || matches!(key, PropertyKey::Index(_)) {
            return None;
        }
        Some(self.cache(key) as u16)
    }

    pub(super) fn add_function(&mut self, template: Template) -> u32 {
        self.functions.push(Rc::new(template));
        self.functions.len() as u32 - 1
    }

    pub(super) fn add_scope(&mut self, scope: Rc<Scope>) -> u32 {
        self.scopes.push(scope);
        self.scopes.len() as u32 - 1
    }

    pub(super) fn throw_error(&mut self, kind: ErrorKind, message: String, blame: impl Culprit) {
        self.errors.push((kind, message));
        let index = self.errors.len() as u32 - 1;
        self.emit_for(Op::ThrowError { index }, blame);
    }

    pub(super) fn key(&self, name: &Name) -> PropertyKey {
        self.env.heap.key_from_str(name)
    }

    pub(super) fn bindings(&self, key: NodeKey) -> Vec<super::resolve::Binding> {
        self.analysis.bindings(key).to_vec()
    }

    // ------------------------------------------------------------------ final

    /// Resuelve los saltos y junta todas las piezas.
    pub(super) fn finish(mut self, params: Reg) -> Result<Rc<Code>> {
        // Una etiqueta puede haber quedado justo detrás de la última instrucción.
        self.emit(Op::ReturnUndefined);
        let place = |labels: &[Option<u32>], label: usize| labels[label].ok_or(CompileError::TooLarge);
        for (at, label) in std::mem::take(&mut self.patches) {
            let target = place(&self.labels, label.0)?;
            let distance = i64::from(target) - (at as i64 + 1);
            if distance.unsigned_abs() >= Near::LIMIT as u64 {
                return Err(CompileError::TooLarge);
            }
            set_target(&mut self.ops[at], target, Near::new(distance as i32));
        }
        for handler in &mut self.handlers {
            handler.target = place(&self.labels, handler.target as usize)?;
        }
        if self.functions.len() > u32::MAX as usize {
            return Err(CompileError::TooLarge);
        }
        let positions = self.positions.finish();
        self.functions.iter().for_each(|template| self.env.heap.watch_tree(template));
        let bytes = size_of::<Code>()
            + self.ops.len() * size_of::<Op>()
            + self.constants.len() * size_of::<Value>()
            + self.caches.len() * size_of::<PropCache>()
            + self.functions.len() * size_of::<Template>()
            + positions.len() * size_of::<Position>();
        let mut code = Code {
            _memory: Reservation::new(bytes),
            native: Default::default(),
            ops: self.ops.into(),
            constants: self.constants.into(),
            caches: self.caches.into(),
            functions: self.functions.into(),
            scopes: self.scopes.into(),
            literals: self.literals.into(),
            templates: self.templates.into(),
            regexes: self.regexes.into(),
            declarations: self.declarations.into(),
            errors: self.errors.into(),
            handlers: self.handlers.into(),
            positions,
            registers: self.max_register.max(params + 1),
            params,
            mapped_params: self.mapped_params,
            strict: self.strict,
            strict_parts: self.strict_parts.into(),
            is_async: self.is_async,
            is_generator: self.is_generator,
            needs_arguments: self.needs_arguments,
            rest: self.argument_lists[1],
            is_derived: self.is_derived,
            source: self.source,
        };
        if self.needs_arguments {
            code.skip_unread_arguments();
        }
        Ok(Rc::new(code))
    }
}

/// Pone el destino en una instrucción de salto.
fn set_target(op: &mut Op, target: u32, distance: Near) {
    match op {
        Op::Jump { to }
        | Op::JumpIf { to, .. }
        | Op::JumpIfNot { to, .. }
        | Op::JumpNullish { to, .. }
        | Op::JumpNotNullish { to, .. }
        | Op::JumpUndefined { to, .. }
        | Op::JumpNotUndefined { to, .. } => *to = target,
        Op::JumpLt { to, .. }
        | Op::JumpLe { to, .. }
        | Op::JumpGt { to, .. }
        | Op::JumpGe { to, .. }
        | Op::JumpEq { to, .. }
        | Op::JumpStrictEq { to, .. }
        | Op::JumpNotLt { to, .. }
        | Op::JumpNotLe { to, .. }
        | Op::JumpNotGt { to, .. }
        | Op::JumpNotGe { to, .. }
        | Op::JumpNotEq { to, .. }
        | Op::JumpNotStrictEq { to, .. }
        | Op::JumpLtInt { to, .. }
        | Op::JumpNotLtInt { to, .. }
        | Op::JumpGtInt { to, .. }
        | Op::JumpNotGtInt { to, .. }
        | Op::JumpStrictEqInt { to, .. }
        | Op::JumpNotStrictEqInt { to, .. }
        | Op::CheckReturn { to, .. }
        | Op::IterNext { to, .. }
        | Op::IterResult { to, .. }
        | Op::IterSkip { to, .. }
        | Op::UnpackArray { to, .. }
        | Op::ForInNext { to, .. }
        | Op::Yield { to, .. }
        | Op::Delegate { to, .. }
        | Op::DelegateDone { to, .. } => *to = distance,
        _ => debug_assert!(false, "no es un salto: {op:?}"),
    }
}

impl Literal {
    pub(super) fn new(keys: Vec<PropertyKey>) -> Literal {
        Literal { keys: keys.into(), shape: RefCell::default() }
    }
}
