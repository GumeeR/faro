//! Llamadas: `f(x)`, `a.b(x)`, `new C(x)`, `super(x)`, plantillas etiquetadas y `yield`.
//!
//! La función llamada usa como primeros registros los del `this` y los argumentos, y los que hay detrás como suyos. Por eso
//! los registros de una llamada se reservan justo antes de hacerla: por encima no puede quedar nada que haga falta después.

use std::rc::Rc;

use faro_js_syntax::ast::*;

use super::blame::{Blame, statement_point};
use super::declared::is_direct_eval;
use super::emit::Compiler;
use super::literal::spreads_early;
use super::names::Target;
use super::scope::hidden;
use super::{CompileError, Result};
use crate::JsString;
use crate::code::{DELEGATED_VALUE, NO_REG, Near, Op, Reg, SPREAD_CALL, TaggedTemplate};

/// Con qué `this` se llama.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Receiver {
    /// Con ninguno: lo pone la instrucción.
    None,
    /// Con el que se ha dejado en su registro.
    Set,
}

/// Dónde están los argumentos.
enum Args {
    /// En registros seguidos.
    Registers(u16),
    /// En un array, porque alguno era `...lista`.
    Array,
}

impl Compiler<'_> {
    pub(super) fn call(&mut self, callee: &Expr, args: &[Element], e: &Expr, dst: Reg) -> Result {
        let func = self.alloc_many(2)?;
        let receiver = self.callee(callee, func)?;
        let span = if spreads_early(args) { SPREAD_CALL } else { self.cited_callee(callee, e) };
        let blame = Blame { span, ..self.blame(e) };
        if !is_direct_eval(callee) {
            if let Some(list) = self.forwarded_list(callee, args) {
                let first = self.alloc_many(2)?;
                if let Element::Expr(this) = &args[0] {
                    self.expr(this, first)?;
                }
                self.emit_for(Op::CallForward { dst, func, list }, blame);
                return Ok(());
            }
            if let Some((Element::Spread(last), fixed)) = args.split_last()
                && fixed.iter().all(|arg| matches!(arg, Element::Expr(_)))
            {
                self.set_receiver(receiver, func);
                let op = self.spread_last(fixed, last, func, dst, blame.at)?;
                self.emit_for(op, blame);
                return Ok(());
            }
        }
        let count = self.args(args, func + 2, blame.at)?;
        let op = match count {
            Args::Registers(argc) if is_direct_eval(callee) => {
                self.set_receiver(receiver, func);
                Op::CallEval { dst, func, argc }
            }
            Args::Registers(argc) if receiver == Receiver::None => Op::CallPlain { dst, func, argc },
            Args::Registers(argc) => Op::Call { dst, func, argc },
            Args::Array => {
                self.set_receiver(receiver, func);
                if is_direct_eval(callee) { Op::CallEvalArray { dst, func } } else { Op::CallArray { dst, func } }
            }
        };
        self.emit_for(op, blame);
        Ok(())
    }

    /// La variable de `f.apply(x, arguments)` o `f.apply(x, resto)`, si es la de esta función y está en un registro.
    fn forwarded_list(&self, callee: &Expr, args: &[Element]) -> Option<Reg> {
        let ExprKind::Member(_, name) = &callee.kind else { return None };
        let [Element::Expr(_), Element::Expr(Expr { kind: ExprKind::Ident(list), .. })] = args else { return None };
        match self.lookup(list) {
            Target::Register { reg, check: false, .. } if self.argument_lists.contains(&reg) => {
                (**name == *"apply").then_some(reg)
            }
            _ => None,
        }
    }

    /// Prepara `f(a, b, ...last)`: los argumentos sueltos van en sus registros y la lista detrás, sin juntarlos antes en un array.
    fn spread_last(&mut self, fixed: &[Element], last: &Expr, func: Reg, dst: Reg, call: u32) -> Result<Op> {
        let argc = u16::try_from(fixed.len()).map_err(|_| CompileError::TooLarge)?;
        let list = self.alloc_many(fixed.len() + 1)? + argc;
        self.skip_start();
        for (dst, arg) in (func + 2..).zip(fixed) {
            if let Element::Expr(e) = arg {
                self.expr(e, dst)?;
            }
        }
        let src = self.operand(last)?;
        self.emit_for(Op::SpreadLast { dst: list, src }, Blame { at: call, span: last.span });
        Ok(Op::CallSpread { dst, func, argc })
    }

    fn set_receiver(&mut self, receiver: Receiver, func: Reg) {
        if receiver == Receiver::None {
            self.emit(Op::LoadUndefined { dst: func + 1 });
        }
    }

    /// Evalúa lo que se va a llamar en `func`, y el `this` que le corresponde en `func + 1`.
    fn callee(&mut self, callee: &Expr, func: Reg) -> Result<Receiver> {
        self.check_depth()?;
        let this = func + 1;
        match &callee.kind {
            ExprKind::Ident(name) if matches!(self.lookup(name), Target::Dynamic) => {
                let name = self.name_constant(name);
                self.emit_load(Op::GetNameThis { dst: func, name }, None);
                return Ok(Receiver::Set);
            }
            ExprKind::Ident(name) => {
                self.load_target(func, name);
                return Ok(Receiver::None);
            }
            ExprKind::Member(object, name) => {
                self.expr(object, this)?;
                self.get_member(func, this, &JsString::new(name), callee)?;
            }
            ExprKind::Index(object, key) => {
                self.expr(object, this)?;
                let mark = self.mark();
                let key = self.operand(key)?;
                self.emit_for(Op::GetElem { dst: func, object: this, key }, callee);
                self.release(mark);
            }
            ExprKind::PrivateMember(object, name) => {
                self.expr(object, this)?;
                let mark = self.mark();
                let name = self.private_operand(name, callee.span)?;
                self.emit_for(Op::GetPrivate { dst: func, object: this, name }, callee);
                self.release(mark);
            }
            ExprKind::SuperMember(_) | ExprKind::SuperIndex(_) => {
                let mark = self.mark();
                let base = self.super_reference(callee)?;
                self.emit_for(Op::GetSuper { dst: func, base }, callee);
                self.copy(this, base + 1);
                self.release(mark);
            }
            ExprKind::Optional(inner) => {
                let receiver = self.callee(inner, func)?;
                self.leave_chain(func);
                return Ok(receiver);
            }
            // `(a?.b)()`: los paréntesis cortan la cadena, pero `this` sigue siendo `a`.
            ExprKind::Chain(inner) => {
                let (nullish, end) = (self.label(), self.label());
                self.chains.push(nullish);
                let receiver = self.callee(inner, func)?;
                self.chains.pop();
                self.set_receiver(receiver, func);
                self.go(end);
                self.place(nullish);
                self.emit(Op::Clear { first: func, count: 2 });
                self.place(end);
            }
            _ => {
                self.expr(callee, func)?;
                return Ok(Receiver::None);
            }
        }
        Ok(Receiver::Set)
    }

    /// Evalúa los argumentos a partir del registro `first`, que tiene que ser el primero libre.
    fn args(&mut self, args: &[Element], first: Reg, call: u32) -> Result<Args> {
        debug_assert_eq!(self.mark(), first);
        if args.iter().any(|arg| matches!(arg, Element::Spread(_))) {
            let array = self.alloc()?;
            self.spread_args(args, array, call)?;
            return Ok(Args::Array);
        }
        let argc = u16::try_from(args.len()).map_err(|_| CompileError::TooLarge)?;
        self.alloc_many(args.len())?;
        for (dst, arg) in (first..).zip(args) {
            if let Element::Expr(e) = arg {
                self.expr(e, dst)?;
            }
        }
        Ok(Args::Registers(argc))
    }

    pub(super) fn new_object(&mut self, callee: &Expr, args: &[Element], e: &Expr, dst: Reg) -> Result {
        let func = self.alloc_many(2)?;
        self.expr(callee, func)?;
        let op = match self.args(args, func + 2, e.span.start)? {
            Args::Registers(argc) => Op::New { dst, func, argc },
            Args::Array => Op::NewArrayArgs { dst, func },
        };
        let span = if spreads_early(args) { SPREAD_CALL } else { self.cited_callee(callee, e) };
        self.emit_for(op, Blame { at: e.span.start, span });
        Ok(())
    }

    /// `super(…)`: crea el objeto con el constructor del que se hereda, se lo da a `this` e inicializa los campos.
    pub(super) fn super_call(&mut self, args: &[Element], e: &Expr, dst: Reg) -> Result {
        let result = self.alloc()?;
        let func = self.alloc_many(2)?;
        self.load_name(func, hidden::CALLEE, e.span);
        self.emit_for(Op::GetSuperConstructor { dst: func, class: func }, e);
        let args = self.args(args, func + 2, e.span.start)?;
        self.load_name(func + 1, hidden::NEW_TARGET, e.span);
        let op = match args {
            Args::Registers(argc) => Op::SuperCall { dst: result, func, argc },
            Args::Array => Op::SuperCallArray { dst: result, func },
        };
        self.emit_for(op, e);
        self.release(func);
        self.bind_this(result, e.span);
        let func = self.alloc_many(2)?;
        self.load_name(func, hidden::CALLEE, e.span);
        self.init_fields(func, result, e.span);
        self.copy(dst, result);
        Ok(())
    }

    /// Da valor al `this` de un constructor derivado.
    pub(super) fn bind_this(&mut self, src: Reg, span: Span) {
        let op = match self.lookup(hidden::THIS) {
            Target::Slot { depth, slot, .. } => Op::BindThis { src, this: slot, depth },
            Target::Register { reg, .. } => Op::BindThis { src, this: reg, depth: NO_REG },
            _ => return,
        };
        self.emit_for(op, span);
    }

    /// Crea los campos que la clase añade a cada instancia, si los hay. El constructor está en `func`, el primero de dos
    /// registros reservados para la llamada.
    pub(super) fn init_fields(&mut self, func: Reg, this: Reg, span: Span) {
        let end = self.label();
        self.emit(Op::GetFields { dst: func, class: func });
        self.jump(Op::JumpUndefined { src: func, to: 0 }, end);
        self.copy(func + 1, this);
        self.emit_for(Op::Call { dst: func, func, argc: 0 }, span);
        self.place(end);
    }

    pub(super) fn tagged_template(&mut self, tag: &Expr, template: &Template, e: &Expr, dst: Reg) -> Result {
        let func = self.alloc_many(2)?;
        let receiver = self.callee(tag, func)?;
        self.set_receiver(receiver, func);
        let argc = u16::try_from(template.exprs.len() + 1).map_err(|_| CompileError::TooLarge)?;
        let first = self.alloc_many(usize::from(argc))?;
        self.templates.push(Rc::new(TaggedTemplate {
            cooked: template.parts.iter().map(|p| p.cooked.as_deref().map(JsString::from_utf16)).collect(),
            raw: template.parts.iter().map(|p| JsString::from_utf16(&p.raw)).collect(),
        }));
        self.emit(Op::TemplateObject { dst: first, index: self.templates.len() as u32 - 1 });
        for (dst, e) in (first + 1..).zip(&template.exprs) {
            self.expr(e, dst)?;
        }
        self.emit_for(Op::Call { dst, func, argc }, Blame { span: self.cited_callee(tag, e), ..self.blame(e) });
        Ok(())
    }

    // ------------------------------------------------------------------ generadores

    /// `yield`: entrega el valor de `dst` y deja ahí el que se reciba.
    pub(super) fn yield_value(&mut self, dst: Reg, e: &Expr) -> Result {
        if self.is_async {
            self.emit_unplaced(self.await_op(dst, dst), e.span);
        }
        let resumed = self.label();
        let at = self.emit_for(Op::Yield { dst, live: self.mark(), to: Near::ZERO }, e);
        self.patch(at, resumed);
        // Aquí se llega si en vez de `next` se pide `return`.
        if self.is_async {
            self.emit_for(self.await_op(dst, dst), e);
        }
        self.return_value(dst)?;
        self.place(resumed);
        Ok(())
    }

    /// `yield* iterable`: hace de intermediario entre quien usa este generador y otro iterador.
    pub(super) fn yield_star(&mut self, iterable: &Expr, e: &Expr, dst: Reg) -> Result {
        const NEXT: i32 = 0;
        const THROW: i32 = 1;
        const RETURN: i16 = 2;
        let base = self.alloc_many(5)?;
        let (received, mode, result) = (base + 2, base + 3, base + 4);
        self.will_iterate(iterable, DELEGATED_VALUE);
        let src = self.operand(iterable)?;
        let get = if self.is_async {
            Op::GetAsyncIterator { dst: base, src }
        } else {
            Op::GetIterator { dst: base, src, is_loop: false, is_part: false }
        };
        // V8 encuentra la expresión por su posición: si lo último que se ha evaluado no es ella misma, no la cita.
        let at = self.positions.current();
        let is_itself =
            at == statement_point(iterable, &self.source.text) && !matches!(iterable.kind, ExprKind::Chain(_));
        let blame = if is_itself { Blame { at, span: DELEGATED_VALUE } } else { Blame::at(at) };
        self.emit_for(get, blame);
        self.emit(Op::LoadUndefined { dst: received });
        self.emit(Op::LoadInt { dst: mode, value: NEXT });
        let (done, returned, end) = (self.label(), self.label(), self.label());
        let next = self.label_here();
        let at = self.emit_for(Op::Delegate { base, to: Near::ZERO }, blame);
        self.patch(at, returned);
        if self.is_async {
            self.emit_for(self.await_op(result, result), e);
        }
        let at = self.emit_unplaced(Op::DelegateDone { base, to: Near::ZERO }, e.span);
        self.patch(at, done);
        self.emit_for(Op::DelegateYield { base }, e);
        if self.is_async {
            // Lo que se recibe con `return` se espera antes de pasarlo. Si falla, al iterador le llega un `throw`.
            self.jump(Op::JumpNotStrictEqInt { a: mode, value: RETURN, to: Near::ZERO }, next);
            let start = self.here();
            self.emit_for(self.await_op(received, received), e);
            let failed = self.label();
            self.add_handler(start, self.here(), failed, received);
            self.go(next);
            self.place(failed);
            self.emit(Op::LoadInt { dst: mode, value: THROW });
        }
        self.go(next);
        // El iterador no tiene `return`: se vuelve directamente.
        self.place(returned);
        if self.is_async {
            self.emit_for(self.await_op(received, received), e);
        }
        self.return_value(received)?;
        self.place(done);
        self.jump(Op::JumpNotStrictEqInt { a: mode, value: RETURN, to: Near::ZERO }, end);
        self.return_value(received)?;
        self.place(end);
        self.copy(dst, received);
        Ok(())
    }
}
