//! Saltos que salen de una construcción: `break`, `continue` y `return`.
//!
//! Por el camino puede haber iteradores que cerrar y bloques `finally` que ejecutar. Lo primero se resuelve repitiendo el
//! cierre en cada salida. Un `finally`, en cambio, se compila una sola vez: quien entra en él deja en un registro un número
//! que dice cómo seguir después, y a su final hay una comparación por cada salida que lo atraviesa.
//!
//! El código que se emite en una salida ya está fuera de los bloques que atraviesa: si falla al cerrar un iterador, el
//! `catch` del que se acaba de salir no debe enterarse. Por eso cada tramo vigilado se interrumpe mientras dura.

use faro_js_syntax::ast::Name;

use super::Result;
use super::emit::{Compiler, Label};
use crate::code::{Near, Op, Reg};

/// Forma de llegar a un `finally`: el número que se guarda en su registro.
const NORMAL: i32 = 0;
const THROW: i32 = 1;
const FIRST_EXIT: i32 = 2;

/// Construcción abierta que un salto tiene que conocer para salir de ella.
pub(super) enum Control {
    /// Lo que se puede abandonar con `break`: un bucle, un `switch` o, si lleva etiqueta, cualquier sentencia.
    Break { labels: Vec<Name>, to: Destination, needs_label: bool },
    /// El cuerpo de un bucle, que se puede abandonar con `continue`. Va aparte porque entre los dos puede haber un iterador:
    /// `break` lo cierra y `continue` no.
    Continue { labels: Vec<Name>, to: Destination },
    /// Bloque de un `try` con `catch`.
    Guarded(Guard),
    /// Bloque de un `try` con `finally`, y también su `catch`.
    Finally { guard: Guard, how: Reg, value: Reg, entry: Destination, exits: Vec<Exit> },
    /// Código que recorre un iterador, que hay que cerrar si se sale antes de tiempo. Si hay `done`, es un registro que dice
    /// si ya ha terminado.
    Iterating { guard: Guard, iter: Reg, is_async: bool, done: Option<Reg> },
}

/// Sitio al que se puede saltar.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) struct Destination {
    label: Label,
    /// Profundidad del ámbito en ese punto.
    env_depth: u32,
}

/// Salida pendiente.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Exit {
    /// A un destino que está en `control[level]`.
    Jump {
        to: Destination,
        level: usize,
    },
    Return,
}

/// Tramos de instrucciones vigilados.
pub(super) struct Guard {
    ranges: Vec<(u32, u32)>,
    start: Option<u32>,
}

impl Guard {
    fn suspend(&mut self, here: u32) {
        if let Some(start) = self.start.take() {
            self.ranges.push((start, here));
        }
    }

    fn resume(&mut self, here: u32) {
        self.start = Some(here);
    }
}

impl Control {
    fn guard(&mut self) -> Option<&mut Guard> {
        match self {
            Control::Break { .. } | Control::Continue { .. } => None,
            Control::Guarded(guard) | Control::Finally { guard, .. } | Control::Iterating { guard, .. } => Some(guard),
        }
    }
}

/// Registros de un `finally`, mientras se compila lo que vigila.
pub(super) struct FinallyRegisters {
    how: Reg,
    value: Reg,
}

impl Compiler<'_> {
    /// El punto que marca una etiqueta, con el ámbito que está abierto ahora.
    pub(super) fn destination(&self, label: Label) -> Destination {
        Destination { label, env_depth: self.env_depth() }
    }

    fn new_guard(&self) -> Guard {
        Guard { ranges: Vec::new(), start: Some(self.here()) }
    }

    /// Añade los tramos vigilados a la tabla de la función.
    fn close_guard(&mut self, mut guard: Guard, target: Label, dst: Reg) {
        guard.suspend(self.here());
        for (start, end) in guard.ranges {
            self.add_handler(start, end, target, dst);
        }
    }

    // ------------------------------------------------------------------ destinos

    /// Abre algo de lo que se sale con `break`. Con `needs_label`, solo si la lleva.
    pub(super) fn open_break(&mut self, labels: &[Name], to: Label, needs_label: bool) {
        let to = self.destination(to);
        self.control.push(Control::Break { labels: labels.to_vec(), to, needs_label });
    }

    /// Abre el cuerpo de un bucle.
    pub(super) fn open_continue(&mut self, labels: &[Name], to: Label) {
        let to = self.destination(to);
        self.control.push(Control::Continue { labels: labels.to_vec(), to });
    }

    pub(super) fn close_control(&mut self) {
        self.control.pop();
    }

    /// `break` o `continue`, según `is_break`. El analizador garantiza que hay adónde ir.
    pub(super) fn jump_out(&mut self, label: Option<&Name>, is_break: bool) -> Result {
        let found = self.control.iter().enumerate().rev().find_map(|(level, control)| {
            let (labels, to, needs_label) = match control {
                Control::Break { labels, to, needs_label } if is_break => (labels, to, *needs_label),
                Control::Continue { labels, to } if !is_break => (labels, to, false),
                _ => return None,
            };
            let matches = label.map_or(!needs_label, |name| labels.contains(name));
            matches.then_some(Exit::Jump { to: *to, level })
        });
        found.map_or(Ok(()), |exit| self.leave_through(exit, 0))
    }

    /// Devuelve el valor de `src`, después de cerrar y ejecutar lo que haga falta.
    pub(super) fn return_value(&mut self, src: Reg) -> Result {
        self.leave_through(Exit::Return, src)
    }

    fn leave_through(&mut self, exit: Exit, value: Reg) -> Result {
        let stop = match exit {
            Exit::Jump { level, .. } => level + 1,
            Exit::Return => 0,
        };
        let mut level = self.control.len();
        let mut is_pending = true;
        while level > stop && is_pending {
            level -= 1;
            let here = self.here();
            if let Some(guard) = self.control[level].guard() {
                guard.suspend(here);
            }
            match &mut self.control[level] {
                Control::Break { .. } | Control::Continue { .. } | Control::Guarded(_) => {}
                &mut Control::Iterating { iter, is_async, done, .. } => {
                    let end = self.label();
                    if let Some(src) = done {
                        self.jump(Op::JumpIf { src, to: 0 }, end);
                    }
                    self.close_iterator(iter, is_async)?;
                    self.place(end);
                }
                Control::Finally { how, value: slot, entry, exits, .. } => {
                    let (how, slot, entry) = (*how, *slot, *entry);
                    let at = exits.iter().position(|e| *e == exit).unwrap_or_else(|| {
                        exits.push(exit);
                        exits.len() - 1
                    });
                    if exit == Exit::Return {
                        self.copy(slot, value);
                    }
                    self.emit(Op::LoadInt { dst: how, value: FIRST_EXIT + at as i32 });
                    self.jump_to(entry);
                    is_pending = false;
                }
            }
        }
        if is_pending {
            match exit {
                Exit::Jump { to, .. } => self.jump_to(to),
                Exit::Return => self.emit_return(value)?,
            }
        }
        let here = self.here();
        for control in &mut self.control[level..] {
            if let Some(guard) = control.guard() {
                guard.resume(here);
            }
        }
        Ok(())
    }

    fn jump_to(&mut self, to: Destination) {
        if to.env_depth != self.env_depth() {
            self.emit(Op::PopEnv { depth: to.env_depth });
        }
        self.go(to.label);
    }

    // ------------------------------------------------------------------ iteradores

    /// Llama a `return` porque se deja de iterar antes de tiempo.
    pub(super) fn close_iterator(&mut self, iter: Reg, is_async: bool) -> Result {
        if !is_async {
            self.emit(Op::IterClose { iter });
            return Ok(());
        }
        let result = self.alloc()?;
        let end = self.label();
        self.emit(Op::IterReturn { dst: result, iter, silent: false });
        self.jump(Op::JumpUndefined { src: result, to: 0 }, end);
        self.emit(self.await_op(result, result));
        self.emit(Op::CheckIterResult { src: result });
        self.place(end);
        self.release(result);
        Ok(())
    }

    /// Empieza el código que recorre un iterador.
    pub(super) fn open_iteration(&mut self, iter: Reg, is_async: bool, done: Option<Reg>) {
        let guard = self.new_guard();
        self.control.push(Control::Iterating { guard, iter, is_async, done });
    }

    /// Termina ese código: si ha ido bien, se sigue en `next`. Detrás emite lo que cierra el iterador si falla.
    pub(super) fn close_iteration(&mut self, next: Label) -> Result {
        let Some(Control::Iterating { guard, iter, is_async, done }) = self.control.pop() else { return Ok(()) };
        let error = self.alloc()?;
        let (caught, rethrow) = (self.label(), self.label());
        self.close_guard(guard, caught, error);
        self.go(next);
        self.place(caught);
        if let Some(src) = done {
            self.jump(Op::JumpIf { src, to: 0 }, rethrow);
        }
        if is_async {
            // Se espera a que termine de cerrarse, pero lo que cuenta es el primer error.
            let result = self.alloc()?;
            let ignored = self.label();
            self.emit(Op::IterReturn { dst: result, iter, silent: true });
            self.jump(Op::JumpUndefined { src: result, to: 0 }, ignored);
            let from = self.here();
            self.emit(self.await_op(result, result));
            self.add_handler(from, self.here(), ignored, result);
            self.place(ignored);
        } else {
            self.emit(Op::IterCloseSilent { iter });
        }
        self.place(rethrow);
        self.emit(Op::Throw { src: error });
        self.release(error);
        Ok(())
    }

    // ------------------------------------------------------------------ try

    /// Compila `body` de forma que, si falla, se siga en `target` con el error en `dst`.
    pub(super) fn guarded(&mut self, target: Label, dst: Reg, body: impl FnOnce(&mut Self) -> Result) -> Result {
        let guard = self.new_guard();
        self.control.push(Control::Guarded(guard));
        body(self)?;
        if let Some(Control::Guarded(guard)) = self.control.pop() {
            self.close_guard(guard, target, dst);
        }
        Ok(())
    }

    /// Empieza lo que vigila un `finally`.
    pub(super) fn open_finally(&mut self) -> Result<FinallyRegisters> {
        let how = self.alloc_many(2)?;
        let registers = FinallyRegisters { how, value: how + 1 };
        let label = self.label();
        let entry = self.destination(label);
        let guard = self.new_guard();
        self.control.push(Control::Finally { guard, how, value: how + 1, entry, exits: Vec::new() });
        Ok(registers)
    }

    /// Termina lo vigilado, compila el `finally` y a continuación sigue por donde iba cada uno.
    pub(super) fn close_finally(
        &mut self,
        registers: &FinallyRegisters,
        finalizer: impl FnOnce(&mut Self) -> Result,
    ) -> Result {
        let &FinallyRegisters { how, value } = registers;
        let Some(Control::Finally { guard, entry, exits, .. }) = self.control.pop() else { return Ok(()) };
        let caught = self.label();
        self.close_guard(guard, caught, value);
        self.emit(Op::LoadInt { dst: how, value: NORMAL });
        self.go(entry.label);
        self.place(caught);
        self.emit(Op::LoadInt { dst: how, value: THROW });
        self.place(entry.label);
        finalizer(self)?;
        let rethrow = self.label();
        self.jump(Op::JumpStrictEqInt { a: how, value: THROW as i16, to: Near::ZERO }, rethrow);
        for (at, exit) in exits.into_iter().enumerate() {
            let skip = self.label();
            let this = self.alloc()?;
            self.emit(Op::LoadInt { dst: this, value: FIRST_EXIT + at as i32 });
            self.jump(Op::JumpNotStrictEq { a: how, b: this, to: Near::ZERO }, skip);
            self.release(this);
            self.leave_through(exit, value)?;
            self.place(skip);
        }
        let end = self.label();
        self.go(end);
        self.place(rethrow);
        self.emit(Op::Throw { src: value });
        self.place(end);
        Ok(())
    }
}
