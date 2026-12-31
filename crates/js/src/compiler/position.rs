//! Qué punto del programa señala cada instrucción cuando falla.
//!
//! Una traza dice línea y columna, y conviene que sean las que diría V8: es lo que la gente está acostumbrada a leer, y lo que esperan los
//! programas que la analizan. V8 no apunta la posición de todas las instrucciones, sino solo la de algunas; las demás señalan a donde
//! señalaba la anterior. De ahí salen dos reglas:
//!
//! - Lo primero que hace una sentencia señala a su comienzo, aunque sea leer una variable: en `return x + 1`, si `x` no existe, al `return`.
//! - En `f(1, g())`, si `g` no existe se señala a `f`, porque la lectura de lo que se va a llamar no tiene posición propia. Tampoco la tienen
//!   las de `x += 1` y `o.x++`, ni la conversión a texto de `` `${x}` ``.
//!
//! Leer una variable que está en un registro no emite ninguna instrucción, así que su posición queda pendiente para la siguiente.

use super::blame::Blame;
use crate::code::Position;

/// Posición que tomará la próxima instrucción.
#[derive(Clone, Copy)]
enum Pending {
    /// La del comienzo de una sentencia: la toma también una lectura con posición propia.
    Statement(u32),
    /// La de una expresión: solo la toman las que no tienen.
    Expression(u32),
}

/// Las posiciones de una función a medio compilar.
#[derive(Default)]
pub(super) struct Positions {
    list: Vec<Position>,
    pending: Option<Pending>,
}

impl Positions {
    /// Empieza una sentencia, o algo que en V8 cuenta como tal.
    pub(super) fn begin(&mut self, at: u32) {
        self.pending = Some(Pending::Statement(at));
    }

    /// Se va a evaluar algo que está en `at`.
    pub(super) fn approach(&mut self, at: u32) {
        if self.statement().is_none() {
            self.pending = Some(Pending::Expression(at));
        }
    }

    /// Se ha leído algo que está en `at` y no ha hecho falta ninguna instrucción.
    pub(super) fn pass(&mut self, at: u32) {
        self.pending = Some(Pending::Expression(self.statement().unwrap_or(at)));
    }

    /// Lo mismo, si es algo que V8 lee sin apuntar dónde está.
    pub(super) fn pass_unmarked(&mut self) {
        self.pending = self.statement().map(Pending::Expression).or(self.pending);
    }

    /// El comienzo de la sentencia, si aún no se ha hecho nada de ella.
    pub(super) fn statement(&self) -> Option<u32> {
        match self.pending {
            Some(Pending::Statement(at)) => Some(at),
            _ => None,
        }
    }

    /// A dónde señalaría una instrucción que no tuviera posición propia.
    pub(super) fn current(&self) -> u32 {
        match self.pending {
            Some(Pending::Statement(at) | Pending::Expression(at)) => at,
            None => self.list.last().map_or(0, |last| last.at),
        }
    }

    /// Se va a emitir en `pc` una instrucción que no falla.
    pub(super) fn settle(&mut self, pc: u32) {
        if let Some(at) = self.statement() {
            self.mark(pc, Blame::at(at));
        }
    }

    /// Lo que falle a partir de `pc` es culpa de este trozo del programa.
    pub(super) fn mark(&mut self, pc: u32, Blame { at, span }: Blame) {
        self.pending = None;
        let position = Position { pc, at, span };
        match self.list.last_mut() {
            Some(last) if last.pc == pc => *last = position,
            Some(last) if last.at == at && last.span == span => {}
            _ => self.list.push(position),
        }
    }

    pub(super) fn finish(self) -> Box<[Position]> {
        self.list.into()
    }
}
