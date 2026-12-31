//! Sentencias.

use std::rc::Rc;

use faro_js_syntax::ast::*;

use super::Result;
use super::assign::{pattern_writes, writes_last};
use super::blame::{Blame, statement_point};
use super::emit::Compiler;
use super::expr::{is_comparison, small_int};
use super::pattern::{ITERATOR_REGISTERS, Origin, inferred_name, start_of_value};
use super::resolve::{DEFAULT_EXPORT, NodeKey, Part};
use crate::code::{INTERMEDIATE_VALUE, Near, Op, Reg};

impl Compiler<'_> {
    pub(super) fn statements(&mut self, body: &[Stmt]) -> Result {
        body.iter().try_for_each(|stmt| self.stmt(stmt, &[]))
    }

    /// Compila una sentencia. `labels` son las etiquetas que lleva delante.
    fn stmt(&mut self, stmt: &Stmt, labels: &[Name]) -> Result {
        self.check_depth()?;
        let mark = self.mark();
        self.positions.begin(stmt.span.start);
        match &stmt.kind {
            StmtKind::Empty | StmtKind::Debugger | StmtKind::Import(_) => {}
            StmtKind::Expr(e) => match self.completion {
                Some(dst) => self.expr(e, dst)?,
                None => self.effect(e)?,
            },
            StmtKind::Var(decl) => self.var_decl(decl)?,
            StmtKind::Function(function) => self.function_in_block(function, stmt.span)?,
            StmtKind::Class(class) => {
                let dst = self.alloc()?;
                self.class(class, None, dst)?;
                if let Some(name) = &class.name {
                    self.init_name(name, dst);
                }
            }
            StmtKind::Return(value) => match value {
                Some(value) => {
                    let mut src = self.operand(value)?;
                    if self.is_async && self.is_generator {
                        let dst = self.alloc()?;
                        self.emit_for(self.await_op(dst, src), value);
                        src = dst;
                    }
                    self.return_value(src)?;
                }
                None => self.return_nothing()?,
            },
            StmtKind::If(test, yes, no) => {
                self.reset_completion();
                let (other, end) = (self.label(), self.label());
                self.branch(test, false, other)?;
                self.branch_stmt(yes)?;
                if let Some(no) = no {
                    self.go(end);
                    self.place(other);
                    self.branch_stmt(no)?;
                } else {
                    self.place(other);
                }
                self.place(end);
            }
            StmtKind::For(node) => self.for_loop(node, labels)?,
            StmtKind::ForIn(node) => self.for_in(node, labels)?,
            StmtKind::ForOf(node, is_await) => self.for_of(node, *is_await, labels)?,
            StmtKind::While(test, body) => {
                self.reset_completion();
                let limits = self.load_limit(Some(test))?;
                let (next, body_start, end) = (self.label(), self.label(), self.label());
                self.go(next);
                self.place(body_start);
                self.loop_body(body, labels, next, end)?;
                self.place(next);
                self.begin_with(test);
                self.branch(test, true, body_start)?;
                self.place(end);
                self.loop_limits.truncate(limits);
            }
            StmtKind::DoWhile(body, test) => {
                self.reset_completion();
                let (next, end) = (self.label(), self.label());
                let body_start = self.label_here();
                self.loop_body(body, labels, next, end)?;
                self.place(next);
                self.begin_with(test);
                self.branch(test, true, body_start)?;
                self.place(end);
            }
            StmtKind::Block(body) => self.block(body)?,
            StmtKind::Break(label) => self.jump_out(label.as_ref(), true)?,
            StmtKind::Continue(label) => self.jump_out(label.as_ref(), false)?,
            StmtKind::Throw(value) => {
                let src = self.operand(value)?;
                self.emit_for(Op::Throw { src }, stmt.span);
            }
            StmtKind::Try(node) => self.try_stmt(node)?,
            StmtKind::Switch(value, cases) => self.switch(value, cases, labels)?,
            StmtKind::Labeled(name, body) => self.labeled(name, body, labels)?,
            StmtKind::With(object, body) => {
                self.reset_completion();
                let src = self.operand(object)?;
                // Entrar puede fallar: `with (null)`.
                self.enter_object(src, object);
                self.stmt(body, &[])?;
                self.leave();
            }
            StmtKind::Export(export) => self.export(export)?,
        }
        self.release(mark);
        Ok(())
    }

    /// Un `eval` devuelve el valor de la última sentencia que tenga uno. Las que no siempre lo tienen, como `if`, valen
    /// `undefined` cuando no hacen nada.
    fn reset_completion(&mut self) {
        if let Some(dst) = self.completion {
            let start = self.positions.statement();
            self.emit(Op::LoadUndefined { dst });
            start.into_iter().for_each(|at| self.positions.begin(at));
        }
    }

    pub(super) fn block(&mut self, body: &Vec<Stmt>) -> Result {
        self.enter(NodeKey::new(body, Part::Block))?;
        self.hoist_functions(body)?;
        self.statements(body)?;
        self.leave();
        Ok(())
    }

    /// Cuerpo de un `if` o de una etiqueta: si es una declaración de función, tiene su propio bloque.
    fn branch_stmt(&mut self, stmt: &Stmt) -> Result {
        if !matches!(stmt.kind, StmtKind::Function(_)) {
            return self.stmt(stmt, &[]);
        }
        self.enter(NodeKey::new(stmt, Part::Block))?;
        self.hoist_functions(std::slice::from_ref(stmt))?;
        self.stmt(stmt, &[])?;
        self.leave();
        Ok(())
    }

    /// Una declaración de función ya está hecha cuando se llega a ella. Queda copiarla a la variable de la función, si es
    /// de las que se ven fuera de su bloque.
    fn function_in_block(&mut self, function: &Rc<Function>, span: Span) -> Result {
        let Some(name) = &function.name else { return Ok(()) };
        if !self.analysis.is_hoisted(function) || self.unhoisted.contains(name) {
            return Ok(());
        }
        let src = self.alloc()?;
        self.load_name(src, name, span);
        self.store_hoisted(name, src, span);
        self.release(src);
        Ok(())
    }

    fn var_decl(&mut self, decl: &VarDecl) -> Result {
        let declares = decl.kind != VarKind::Var;
        for (pattern, init) in &decl.items {
            let mark = self.mark();
            if init.is_some() {
                self.positions.begin(start_of_value(&self.source.text, pattern));
            }
            match (&pattern.kind, init) {
                (PatternKind::Ident(name), Some(value)) if declares => match self.init_register(name) {
                    Some(reg) if writes_last(value) => {
                        self.named_value(value, inferred_name(pattern, value), reg)?;
                    }
                    _ => {
                        let src = self.alloc()?;
                        self.named_value(value, inferred_name(pattern, value), src)?;
                        self.init_name(name, src);
                    }
                },
                (PatternKind::Ident(name), None) => {
                    if declares {
                        let src = self.alloc()?;
                        self.emit(Op::LoadUndefined { dst: src });
                        self.init_name(name, src);
                    }
                }
                (PatternKind::Ident(_), Some(value)) => {
                    self.assign(pattern, value, pattern.span)?;
                }
                (_, Some(value)) => {
                    let src = self.pattern_operand(pattern, value)?;
                    self.bind_pattern(pattern, src, declares, Origin::Declared(value))?;
                }
                // El analizador exige un valor inicial para los demás patrones.
                (_, None) => {}
            }
            self.release(mark);
        }
        Ok(())
    }

    /// Evalúa el valor que se va a repartir en un patrón. En `var {a, b} = a` hace falta una copia.
    fn pattern_operand(&mut self, pattern: &Pattern, value: &Expr) -> Result<Reg> {
        self.will_unpack(pattern, value);
        match &value.kind {
            ExprKind::Ident(name) if pattern_writes(pattern, name) => {
                let src = self.alloc()?;
                self.expr(value, src)?;
                Ok(src)
            }
            _ => self.operand(value),
        }
    }

    fn export(&mut self, export: &Export) -> Result {
        match export {
            Export::Declaration(stmt) => self.stmt(stmt, &[]),
            Export::DefaultExpr(e) => {
                let src = self.alloc()?;
                self.named_value(e, Some("default"), src)?;
                self.init_name(DEFAULT_EXPORT, src);
                Ok(())
            }
            Export::DefaultDeclaration(stmt) => {
                if let StmtKind::Class(class) = &stmt.kind {
                    let dst = self.alloc()?;
                    self.class(class, Some("default"), dst)?;
                    self.init_name(class.name.as_deref().unwrap_or(DEFAULT_EXPORT), dst);
                }
                Ok(())
            }
            Export::Names(_) | Export::From(..) | Export::All(..) => Ok(()),
        }
    }

    // ------------------------------------------------------------------ bucles

    fn loop_body(&mut self, body: &Stmt, labels: &[Name], next: super::emit::Label, end: super::emit::Label) -> Result {
        self.open_break(labels, end, false);
        self.open_continue(labels, next);
        self.stmt(body, &[])?;
        self.close_control();
        self.close_control();
        Ok(())
    }

    fn for_loop(&mut self, node: &For, labels: &[Name]) -> Result {
        self.reset_completion();
        self.enter(NodeKey::new(node, Part::Loop))?;
        match &node.init {
            Some(ForInit::Var(decl)) => self.var_decl(decl)?,
            Some(ForInit::Expr(e)) => {
                self.begin_with(e);
                self.effect(e)?;
            }
            None => {}
        }
        // Cada vuelta tiene sus propias variables. Solo se nota si alguien las captura.
        let copies =
            self.frame_has_scope() && matches!(&node.init, Some(ForInit::Var(decl)) if decl.kind == VarKind::Let);
        if copies {
            self.emit(Op::CopyEnv);
        }
        let limits = self.load_limit(node.test.as_ref())?;
        let (body_start, next, test, end) = (self.label(), self.label(), self.label(), self.label());
        if node.test.is_some() {
            self.go(test);
        }
        self.place(body_start);
        self.loop_body(&node.body, labels, next, end)?;
        self.place(next);
        if copies {
            self.emit(Op::CopyEnv);
        }
        if let Some(update) = &node.update {
            self.begin_with(update);
            self.effect(update)?;
        }
        self.place(test);
        match &node.test {
            Some(e) => {
                self.begin_with(e);
                self.branch(e, true, body_start)?;
            }
            None => self.go(body_start),
        }
        self.place(end);
        self.loop_limits.truncate(limits);
        self.leave();
        Ok(())
    }

    /// Si la condición de un bucle compara con una constante que no cabe en la instrucción, la carga antes de entrar: así no hay que
    /// hacerlo en cada vuelta. Devuelve cuántas constantes había cargadas.
    fn load_limit(&mut self, test: Option<&Expr>) -> Result<usize> {
        let count = self.loop_limits.len();
        if let Some(ExprKind::Binary(op, _, limit)) = test.map(|test| &test.kind)
            && is_comparison(*op)
            && let ExprKind::Number(n) = limit.kind
            && small_int(limit).is_none()
        {
            let dst = self.alloc()?;
            self.load_number(dst, n);
            self.loop_limits.push((limit.span, dst));
        }
        Ok(count)
    }

    /// Evalúa lo que se va a recorrer. En `for (let x of x)`, la segunda `x` es la nueva variable, que aún no tiene valor.
    fn loop_source(&mut self, node: &ForEach) -> Result<Reg> {
        if let ForTarget::Var(VarKind::Var, pattern, Some(init)) = &node.left {
            self.assign(pattern, init, pattern.span)?;
        }
        let key = NodeKey::new(node, Part::Loop);
        let src = self.alloc()?;
        let hides_names = self.analysis.bindings(key).iter().any(|b| b.needs_check);
        if hides_names {
            self.enter(key)?;
        }
        self.begin_with(&node.right);
        self.expr(&node.right, src)?;
        if hides_names {
            self.leave();
        }
        Ok(src)
    }

    /// Da el elemento a las variables del bucle y ejecuta el cuerpo una vez.
    fn iteration(&mut self, node: &ForEach, value: Reg, labels: &[Name]) -> Result {
        self.enter(NodeKey::new(node, Part::Loop))?;
        match &node.left {
            ForTarget::Var(kind, pattern, _) => {
                self.bind_pattern(pattern, value, *kind != VarKind::Var, Origin::Loop)?;
            }
            ForTarget::Pattern(pattern) => {
                if let PatternKind::Expr(e) = &pattern.kind {
                    self.begin_with(e);
                }
                self.bind_pattern(pattern, value, false, Origin::Nested)?;
            }
        }
        let next = self.label();
        self.open_continue(labels, next);
        self.stmt(&node.body, &[])?;
        self.close_control();
        self.place(next);
        self.leave();
        Ok(())
    }

    fn for_in(&mut self, node: &ForEach, labels: &[Name]) -> Result {
        self.reset_completion();
        let src = self.loop_source(node)?;
        let iter = self.alloc()?;
        self.emit_for(Op::ForIn { dst: iter, src }, &node.right);
        let value = self.alloc()?;
        let end = self.label();
        let next = self.label_here();
        self.jump(Op::ForInNext { dst: value, iter, to: Near::ZERO }, end);
        self.open_break(labels, end, false);
        self.iteration(node, value, labels)?;
        self.close_control();
        self.go(next);
        self.place(end);
        Ok(())
    }

    fn for_of(&mut self, node: &ForEach, is_await: bool, labels: &[Name]) -> Result {
        self.reset_completion();
        let is_new = matches!(node.right.kind, ExprKind::New(..));
        self.will_iterate(&node.right, if is_new && is_await { INTERMEDIATE_VALUE } else { node.right.span });
        let src = self.loop_source(node)?;
        let iter = self.alloc_many(ITERATOR_REGISTERS)?;
        let get = if is_await {
            Op::GetAsyncIterator { dst: iter, src }
        } else {
            Op::GetIterator { dst: iter, src, is_loop: true, is_part: false }
        };
        let blame = match &node.right.kind {
            // V8 no apunta dónde está una cadena opcional.
            ExprKind::Chain(_) => Blame::at(self.blame(&node.right).at),
            _ => self.blame(&node.right),
        };
        // Con `for await`, V8 señala a lo último que se ha evaluado, y solo cita la expresión si es ella misma.
        let at = self.positions.current();
        match is_await && at != blame.at {
            true => self.emit_for(get, Blame::at(at)),
            false => self.emit_for(get, blame),
        };
        let blame = Blame { at: loop_variable_point(&node.left, &self.source.text), ..blame };
        let value = self.alloc()?;
        let end = self.label();
        let next = self.label_here();
        if is_await {
            let func = self.alloc_many(2)?;
            self.copy(func, iter + 1);
            self.copy(func + 1, iter);
            self.emit_for(Op::Call { dst: func, func, argc: 0 }, Blame::at(blame.at));
            self.emit_for(self.await_op(func, func), blame);
            self.jump_for(Op::IterResult { dst: value, result: func, to: Near::ZERO }, end, blame);
            self.release(func);
        } else {
            self.step(iter, Some(value), end, blame)?;
        }
        self.open_break(labels, end, false);
        self.open_iteration(iter, is_await, None);
        self.iteration(node, value, labels)?;
        self.close_iteration(next)?;
        self.close_control();
        self.place(end);
        Ok(())
    }

    // ------------------------------------------------------------------ lo demás

    fn switch(&mut self, value: &Expr, cases: &Vec<Case>, labels: &[Name]) -> Result {
        self.reset_completion();
        let discriminant = self.alloc()?;
        self.expr(value, discriminant)?;
        self.enter(NodeKey::new(cases, Part::Switch))?;
        for case in cases {
            self.hoist_functions(&case.body)?;
        }
        let end = self.label();
        let starts: Vec<_> = cases.iter().map(|_| self.label()).collect();
        for (case, &start) in cases.iter().zip(&starts) {
            let Some(test) = &case.test else { continue };
            let mark = self.mark();
            if let Some(value) = super::expr::small_int(test) {
                self.jump(Op::JumpStrictEqInt { a: discriminant, value, to: Near::ZERO }, start);
            } else {
                let b = self.operand(test)?;
                self.jump(Op::JumpStrictEq { a: discriminant, b, to: Near::ZERO }, start);
            }
            self.release(mark);
        }
        let default = cases.iter().position(|case| case.test.is_none());
        self.go(default.map_or(end, |at| starts[at]));
        self.open_break(labels, end, false);
        for (case, start) in cases.iter().zip(starts) {
            self.place(start);
            self.statements(&case.body)?;
        }
        self.close_control();
        self.place(end);
        self.leave();
        Ok(())
    }

    fn labeled(&mut self, name: &Name, body: &Stmt, outer: &[Name]) -> Result {
        let mut labels = outer.to_vec();
        labels.push(name.clone());
        match &body.kind {
            StmtKind::Labeled(..)
            | StmtKind::For(_)
            | StmtKind::ForIn(_)
            | StmtKind::ForOf(..)
            | StmtKind::While(..)
            | StmtKind::DoWhile(..)
            | StmtKind::Switch(..) => self.stmt(body, &labels),
            _ => {
                let end = self.label();
                self.open_break(&labels, end, true);
                self.branch_stmt(body)?;
                self.close_control();
                self.place(end);
                Ok(())
            }
        }
    }

    fn try_stmt(&mut self, node: &Try) -> Result {
        self.reset_completion();
        let Some(finalizer) = &node.finalizer else { return self.try_catch(node) };
        let registers = self.open_finally()?;
        self.try_catch(node)?;
        self.close_finally(&registers, |this| {
            // El valor de un `finally` no cuenta si termina normalmente.
            let Some(completion) = this.completion else { return this.block(finalizer) };
            let saved = this.alloc()?;
            this.copy(saved, completion);
            this.emit(Op::LoadUndefined { dst: completion });
            this.block(finalizer)?;
            this.copy(completion, saved);
            this.release(saved);
            Ok(())
        })
    }

    fn try_catch(&mut self, node: &Try) -> Result {
        let Some((param, handler)) = &node.handler else { return self.block(&node.block) };
        let error = self.alloc()?;
        let (caught, end) = (self.label(), self.label());
        self.guarded(caught, error, |this| this.block(&node.block))?;
        self.go(end);
        self.place(caught);
        self.reset_completion();
        self.enter(NodeKey::new(node, Part::Catch))?;
        if let Some(param) = param {
            self.bind_pattern(param, error, true, Origin::Caught)?;
        }
        self.block(handler)?;
        self.leave();
        self.place(end);
        self.release(error);
        Ok(())
    }
}

/// A dónde señala avanzar en un `for…of`: a la variable del bucle o, si lo que se declara es un patrón, a donde acaba.
fn loop_variable_point(target: &ForTarget, source: &str) -> u32 {
    match target {
        ForTarget::Pattern(Pattern { kind: PatternKind::Expr(e), .. }) => statement_point(e, source),
        ForTarget::Var(_, Pattern { kind: PatternKind::Array(..) | PatternKind::Object(..), span }, _) => span.end - 1,
        ForTarget::Pattern(pattern) | ForTarget::Var(_, pattern, _) => pattern.span.start,
    }
}
