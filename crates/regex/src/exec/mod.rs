//! La máquina que ejecuta un [`Program`] sobre un texto, probando caminos y volviendo atrás cuando uno falla.
//!
//! No usa recursión: las alternativas por probar y los registros por deshacer van a una pila propia, en el montón y con tope. Así un texto
//! de varios megas no puede agotar la pila del programa.

mod items;
mod search;

use crate::error::MatchError;
use crate::input::Text;
use crate::program::{First, Loop, Op, Pc, Program};

/// Registro sin valor: un grupo que no ha participado.
pub(crate) const UNSET: u32 = u32::MAX;

/// Máximo de cosas pendientes en la pila: unos 80 MB. V8 se planta en 64.
const MAX_PENDING: usize = 1 << 22;

/// Capacidad que se conserva entre búsquedas.
const KEPT_CAPACITY: usize = 1 << 12;

/// Lo que hay que hacer al volver atrás.
#[derive(Clone, Copy, Debug)]
pub(crate) enum Pending {
    /// Probar por aquí.
    Resume { pc: Pc, at: u32 },
    /// Devolver un registro a su valor de antes, y seguir volviendo.
    Restore { register: u32, value: u32 },
    /// Un bucle simple codicioso que ha llegado hasta `at` y puede retroceder hasta `low`.
    Greedy { pc: Pc, low: u32, at: u32 },
    /// Uno perezoso que está en `at` y puede dar `left` vueltas más.
    Lazy { pc: Pc, at: u32, left: u32 },
}

/// Memoria de trabajo, que se puede aprovechar de una búsqueda a otra.
#[derive(Clone, Debug, Default)]
pub(crate) struct Scratch {
    pub registers: Vec<u32>,
    pending: Vec<Pending>,
}

/// Busca la primera coincidencia a partir de `from`, que deja en los registros. Con `sticky`, solo vale si empieza justo ahí.
pub(crate) fn find<T: Text>(
    program: &Program,
    text: T,
    from: usize,
    sticky: bool,
    step_limit: u64,
    scratch: &mut Scratch,
) -> Result<bool, MatchError> {
    // Se deja sitio para que ninguna posición se confunda con `UNSET`.
    if text.len() >= UNSET as usize {
        return Err(MatchError::TextTooLong);
    }
    scratch.registers.clear();
    scratch.registers.resize(program.registers as usize, UNSET);
    let mut machine = Machine {
        program,
        text,
        registers: &mut scratch.registers,
        pending: &mut scratch.pending,
        steps_left: step_limit,
    };
    let found = machine.search(from, sticky);
    scratch.pending.clear();
    scratch.pending.shrink_to(KEPT_CAPACITY);
    found
}

struct Machine<'a, T> {
    program: &'a Program,
    text: T,
    registers: &'a mut [u32],
    pending: &'a mut Vec<Pending>,
    steps_left: u64,
}

impl<T: Text> Machine<'_, T> {
    /// Si hay coincidencia empezando justo en `start`. Si no la hay, los registros quedan como estaban.
    fn match_at(&mut self, start: usize) -> Result<bool, MatchError> {
        self.pending.clear();
        let program = self.program;
        let (mut pc, mut at) = (0, start);
        loop {
            self.spend(1)?;
            if self.pending.len() > MAX_PENDING {
                return Err(MatchError::TooManyAlternatives);
            }
            let next = match program.ops[pc as usize] {
                Op::Unit(unit) => (at < self.text.len() && self.text.unit(at) == unit).then(|| (pc + 1, at + 1)),
                Op::UnitBack(unit) => (at > 0 && self.text.unit(at - 1) == unit).then(|| (pc + 1, at - 1)),
                Op::Literal(first, length) => {
                    let literal = &program.literals[first as usize..(first + length) as usize];
                    self.text.has(literal, at).then(|| (pc + 1, at + literal.len()))
                }
                Op::CodePoint(c) => self.item(at).filter(|item| item.0 == c).map(|item| (pc + 1, item.1)),
                Op::CodePointBack(c) => self.item_before(at).filter(|item| item.0 == c).map(|item| (pc + 1, item.1)),
                Op::Class(class) => {
                    let class = &program.classes[class as usize];
                    self.item(at).filter(|item| class.contains(item.0)).map(|item| (pc + 1, item.1))
                }
                Op::ClassBack(class) => {
                    let class = &program.classes[class as usize];
                    self.item_before(at).filter(|item| class.contains(item.0)).map(|item| (pc + 1, item.1))
                }
                Op::Branch(id) => {
                    let branch = &program.branches[id as usize];
                    let next = self.can_follow(&branch.next_first, at).then_some(branch.next);
                    let other = self.can_follow(&branch.other_first, at).then_some(branch.other);
                    self.choose(next, other, at).map(|pc| (pc, at))
                }
                Op::Jump(to) => Some((to, at)),
                Op::Save(register) => {
                    self.set(register, at as u32);
                    Some((pc + 1, at))
                }
                Op::Simple(id) => self.simple_loop(pc, id, at)?,
                Op::LoopInit(id) => {
                    if let Some(counter) = program.loops[id as usize].counter {
                        self.set(counter, 0);
                    }
                    Some((pc + 1, at))
                }
                Op::LoopHead(id) => self.loop_head(&program.loops[id as usize], at).map(|pc| (pc, at)),
                Op::LoopBody(id) => {
                    self.loop_body(&program.loops[id as usize], at);
                    Some((pc + 1, at))
                }
                Op::LoopBack(id) => {
                    self.loop_back(&program.loops[id as usize], at).then(|| (program.loops[id as usize].head, at))
                }
                Op::LookEnter { register, .. } => {
                    self.enter_look(register, at);
                    Some((pc + 1, at))
                }
                Op::LookLeave(register) => Some((pc + 1, self.leave_look(register))),
                Op::NotLookEnter { register, after } => {
                    self.enter_look(register, at);
                    self.pending.push(Pending::Resume { pc: after, at: at as u32 });
                    Some((pc + 1, at))
                }
                Op::NotLookFail(register) => {
                    self.undo_until(self.registers[register as usize] as usize);
                    None
                }
                Op::Reference(id) => self.reference(&program.references[id as usize], at)?.map(|at| (pc + 1, at)),
                Op::Strings(id) => self.strings(&program.strings[id as usize], pc + 1, at).map(|at| (pc + 1, at)),
                Op::TextStart => (at == 0).then_some((pc + 1, at)),
                Op::TextEnd => (at == self.text.len()).then_some((pc + 1, at)),
                Op::LineStart => (at == 0 || is_line_terminator(self.text.unit(at - 1))).then_some((pc + 1, at)),
                Op::LineEnd => {
                    (at == self.text.len() || is_line_terminator(self.text.unit(at))).then_some((pc + 1, at))
                }
                Op::WordBoundary { negated, folds } => {
                    (self.is_word_boundary(at, folds) != negated).then_some((pc + 1, at))
                }
                Op::Match => {
                    (self.registers[0], self.registers[1]) = (start as u32, at as u32);
                    return Ok(true);
                }
            };
            let Some(next) = next.or_else(|| self.go_back()) else { return Ok(false) };
            (pc, at) = next;
        }
    }

    /// Descuenta pasos del máximo.
    #[inline]
    fn spend(&mut self, steps: u64) -> Result<(), MatchError> {
        self.steps_left = self.steps_left.checked_sub(steps).ok_or(MatchError::StepLimit)?;
        Ok(())
    }

    /// Cambia un registro de forma que se pueda deshacer.
    #[inline]
    fn set(&mut self, register: u32, value: u32) {
        let old = std::mem::replace(&mut self.registers[register as usize], value);
        self.pending.push(Pending::Restore { register, value: old });
    }

    /// El camino más reciente que quede por probar.
    fn go_back(&mut self) -> Option<(Pc, usize)> {
        loop {
            match self.pending.pop()? {
                Pending::Resume { pc, at } => return Some((pc, at as usize)),
                Pending::Restore { register, value } => self.registers[register as usize] = value,
                Pending::Greedy { pc, low, at } => {
                    if let Some(next) = self.shrink_greedy(pc, low as usize, at as usize) {
                        return Some(next);
                    }
                }
                Pending::Lazy { pc, at, left } => {
                    if let Some(next) = self.grow_lazy(pc, at as usize, left) {
                        return Some(next);
                    }
                }
            }
        }
    }

    /// Olvida los caminos apuntados desde que la pila tenía `depth` elementos, y deshace los registros.
    fn undo_until(&mut self, depth: usize) {
        while self.pending.len() > depth {
            if let Some(Pending::Restore { register, value }) = self.pending.pop() {
                self.registers[register as usize] = value;
            }
        }
    }

    /// Apunta por dónde iban la pila y el texto. No hace falta poder deshacerlo: de una mirada no se vuelve a entrar a la mitad.
    fn enter_look(&mut self, register: u32, at: usize) {
        self.registers[register as usize] = self.pending.len() as u32;
        self.registers[register as usize + 1] = at as u32;
    }

    /// Una mirada que se ha cumplido no prueba otros caminos. Los grupos que ha encontrado se quedan, así que hay que poder deshacerlos.
    fn leave_look(&mut self, register: u32) -> usize {
        let depth = self.registers[register as usize] as usize;
        let mut kept = depth;
        for i in depth..self.pending.len() {
            if matches!(self.pending[i], Pending::Restore { .. }) {
                self.pending[kept] = self.pending[i];
                kept += 1;
            }
        }
        self.pending.truncate(kept);
        self.registers[register as usize + 1] as usize
    }

    /// Decide si dar otra vuelta. Devuelve por dónde seguir.
    fn loop_head(&mut self, entry: &Loop, at: usize) -> Option<Pc> {
        let body = entry.head + 1;
        let count = entry.counter.map_or(0, |counter| self.registers[counter as usize]);
        if count < entry.min {
            return Some(body);
        }
        let is_full = entry.counter.is_some() && count >= entry.max;
        let body = (!is_full && self.can_follow(&entry.body_first, at)).then_some(body);
        let exit = self.can_follow(&entry.exit_first, at).then_some(entry.exit);
        if entry.greedy { self.choose(body, exit, at) } else { self.choose(exit, body, at) }
    }

    /// El primero de los caminos posibles. Si lo son los dos, apunta el segundo.
    #[inline]
    fn choose(&mut self, first: Option<Pc>, second: Option<Pc>, at: usize) -> Option<Pc> {
        if let (Some(_), Some(pc)) = (first, second) {
            self.pending.push(Pending::Resume { pc, at: at as u32 });
        }
        first.or(second)
    }

    /// Empieza una vuelta: la cuenta, y olvida lo que encontraron los grupos de dentro en la anterior.
    fn loop_body(&mut self, entry: &Loop, at: usize) {
        if let Some(counter) = entry.counter {
            self.set(counter, self.registers[counter as usize].saturating_add(1));
        }
        if let Some(start) = entry.start {
            self.set(start, at as u32);
        }
        for register in entry.captures.clone() {
            if self.registers[register as usize] != UNSET {
                self.set(register, UNSET);
            }
        }
    }

    /// Si la vuelta vale. Las que no son obligatorias tienen que haber avanzado: si no, el bucle no acabaría nunca.
    fn loop_back(&self, entry: &Loop, at: usize) -> bool {
        let is_stuck = entry.start.is_some_and(|start| self.registers[start as usize] == at as u32);
        let is_mandatory = entry.counter.is_some_and(|counter| self.registers[counter as usize] <= entry.min);
        !is_stuck || is_mandatory
    }

    /// Si lo que hay en `at` es de lo que admite un camino. Si no se sabe qué admite, hay que probar.
    #[inline]
    fn can_follow(&self, first: &Option<First>, at: usize) -> bool {
        first.as_ref().is_none_or(|first| at < self.text.len() && first.contains(self.text.unit(at)))
    }

    fn is_word_boundary(&self, at: usize, folds: bool) -> bool {
        let is_word = |unit: u16| {
            u8::try_from(unit).is_ok_and(|b| b.is_ascii_alphanumeric() || b == b'_')
                || folds && matches!(unit, 0x17f | 0x212a)
        };
        let before = at > 0 && is_word(self.text.unit(at - 1));
        let after = at < self.text.len() && is_word(self.text.unit(at));
        before != after
    }
}

pub(crate) fn is_line_terminator(unit: u16) -> bool {
    matches!(unit, 0xa | 0xd | 0x2028 | 0x2029)
}
