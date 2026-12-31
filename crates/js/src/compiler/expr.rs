//! Expresiones: operadores, condiciones y todo lo que no tiene archivo propio.
//!
//! Hay cuatro maneras de compilar una expresión, según lo que se vaya a hacer con su valor:
//!
//! - [`expr`](Compiler::expr) lo deja en un registro concreto.
//! - [`operand`](Compiler::operand) lo deja donde le resulte más barato. Si es una variable que ya está en un registro, no
//!   emite nada.
//! - [`effect`](Compiler::effect) lo descarta.
//! - [`branch`](Compiler::branch) salta según sea cierto o falso, sin llegar a construir un booleano.

use faro_js_syntax::ast::*;

use super::Result;
use super::blame::Blame;
use super::blame::Culprit;
use super::emit::{Compiler, Label};
use super::names::Target;
use super::scope::hidden;
use crate::builtins::regexp::RegexLiteral;
use crate::code::{ErrorKind, Near, Op, Reg};
use crate::{BigInt, JsString, Value};

impl Compiler<'_> {
    /// Evalúa una expresión y deja el resultado en `dst`, que puede recibir antes valores intermedios.
    pub(super) fn expr(&mut self, e: &Expr, dst: Reg) -> Result {
        self.check_depth()?;
        let mark = self.mark();
        match &e.kind {
            ExprKind::Null => {
                self.emit(Op::LoadNull { dst });
            }
            &ExprKind::Bool(value) => {
                self.emit(Op::LoadBool { dst, value });
            }
            &ExprKind::Number(n) => self.load_number(dst, n),
            ExprKind::BigInt(digits) => {
                let value = BigInt::parse(digits, 10).unwrap_or_else(BigInt::zero);
                let index = self.constant(Value::BigInt(value));
                self.emit(Op::LoadConst { dst, index });
            }
            ExprKind::String(text) => self.load_string(dst, JsString::from_utf16(text)),
            ExprKind::Regex(pattern, flags) => {
                self.regexes.push(RegexLiteral::new(pattern, flags));
                let index = self.regexes.len() as u32 - 1;
                self.emit_for(Op::Regex { dst, index }, e);
            }
            ExprKind::Template(template) => self.template(template, dst)?,
            ExprKind::Ident(name) => self.load_name(dst, name, e.span),
            ExprKind::This => self.load_this(dst, e.span),
            ExprKind::Array(items) => self.array(items, dst)?,
            ExprKind::Object(props) => self.object(props, dst)?,
            ExprKind::Function(function) => self.function_value(function, None, dst)?,
            ExprKind::Class(class) => self.class(class, None, dst)?,
            ExprKind::Unary(op, operand) => self.unary(*op, operand, e, dst)?,
            ExprKind::Update { increment, prefix, target } => {
                self.update(*increment, *prefix, target, e, Some(dst))?;
            }
            ExprKind::Binary(..) => self.binary(e, dst)?,
            ExprKind::PrivateIn(name, object) => {
                let object = self.operand(object)?;
                let name = self.private_operand(name, e.span)?;
                self.emit_for(Op::HasPrivate { dst, object, name }, e);
            }
            ExprKind::Logical(op, a, b) => {
                let end = self.label();
                self.expr(a, dst)?;
                self.short_circuit(*op, dst, end);
                self.expr(b, dst)?;
                self.place(end);
            }
            ExprKind::Assign(target, value) => {
                let value = self.assign(target, value, e.span)?;
                self.copy(dst, value);
            }
            ExprKind::AssignOp(op, target, value) => {
                let value = self.assign_op(*op, target, value)?;
                self.copy(dst, value);
            }
            ExprKind::AssignLogical(op, target, value) => self.assign_logical(*op, target, value, e, dst)?,
            ExprKind::Conditional(test, yes, no) => {
                let (other, end) = (self.label(), self.label());
                self.branch(test, false, other)?;
                self.expr(yes, dst)?;
                self.go(end);
                self.place(other);
                self.expr(no, dst)?;
                self.place(end);
            }
            ExprKind::Call(callee, args) => self.call(callee, args, e, dst)?,
            ExprKind::New(callee, args) => self.new_object(callee, args, e, dst)?,
            ExprKind::SuperCall(args) => self.super_call(args, e, dst)?,
            ExprKind::TaggedTemplate(tag, template) => self.tagged_template(tag, template, e, dst)?,
            ExprKind::Member(object, name) => {
                // `f.arguments` casi siempre está dentro de la propia `f`.
                self.needs_arguments |= &**name == "arguments";
                let object = self.operand(object)?;
                self.get_member(dst, object, &JsString::new(name), e)?;
            }
            ExprKind::Index(object, key) => {
                let object = self.operand_before(object, &[key])?;
                let key = self.operand(key)?;
                self.emit_for(Op::GetElem { dst, object, key }, e);
            }
            ExprKind::PrivateMember(object, name) => {
                let object = self.operand(object)?;
                let name = self.private_operand(name, e.span)?;
                self.emit_for(Op::GetPrivate { dst, object, name }, e);
            }
            ExprKind::SuperMember(_) | ExprKind::SuperIndex(_) => {
                let base = self.super_reference(e)?;
                self.emit_for(Op::GetSuper { dst, base }, e);
            }
            ExprKind::Chain(inner) => {
                let (nullish, end) = (self.label(), self.label());
                self.chains.push(nullish);
                self.expr(inner, dst)?;
                self.chains.pop();
                self.go(end);
                self.place(nullish);
                self.emit(Op::LoadUndefined { dst });
                self.place(end);
            }
            ExprKind::Optional(inner) => {
                self.expr(inner, dst)?;
                self.leave_chain(dst);
            }
            ExprKind::Sequence(items) => {
                if let Some((last, others)) = items.split_last() {
                    self.effects(others)?;
                    if !others.is_empty() {
                        self.begin_with(last);
                    }
                    self.expr(last, dst)?;
                }
            }
            ExprKind::Yield(value) => {
                match value {
                    Some(value) => self.expr(value, dst)?,
                    None => {
                        self.emit(Op::LoadUndefined { dst });
                    }
                }
                self.yield_value(dst, e)?;
            }
            ExprKind::YieldStar(iterable) => self.yield_star(iterable, e, dst)?,
            ExprKind::Await(value) => {
                let src = self.operand(value)?;
                self.emit_for(self.await_op(dst, src), e);
            }
            ExprKind::NewTarget => match self.lookup(hidden::NEW_TARGET) {
                Target::Global => {
                    self.emit(Op::LoadUndefined { dst });
                }
                _ => self.load_name(dst, hidden::NEW_TARGET, e.span),
            },
            ExprKind::ImportMeta => {
                self.emit_for(Op::ImportMeta { dst }, e);
            }
            ExprKind::ImportCall(source, options) => {
                let src = self.alloc_many(2)?;
                self.expr(source, src)?;
                match options {
                    Some(options) => self.expr(options, src + 1)?,
                    None => {
                        self.emit(Op::LoadUndefined { dst: src + 1 });
                    }
                }
                self.emit_for(Op::ImportCall { dst, src }, e);
            }
        }
        self.release(mark);
        Ok(())
    }

    pub(super) fn load_this(&mut self, dst: Reg, span: Span) {
        match self.lookup(hidden::THIS) {
            // Fuera de cualquier función: el objeto global en un guion, nada en un módulo.
            Target::Global => {
                self.emit(if self.is_in_module() { Op::LoadUndefined { dst } } else { Op::LoadGlobalThis { dst } });
            }
            _ => self.load_name(dst, hidden::THIS, span),
        }
    }

    /// Sale de la cadena opcional actual si `src` es `null` o `undefined`.
    pub(super) fn leave_chain(&mut self, src: Reg) {
        if let Some(&exit) = self.chains.last() {
            self.jump(Op::JumpNullish { src, to: 0 }, exit);
        }
    }

    /// Salta a `end` si con el primer operando ya se sabe el resultado.
    pub(super) fn short_circuit(&mut self, op: LogicalOp, src: Reg, end: Label) {
        let jump = match op {
            LogicalOp::And => Op::JumpIfNot { src, to: 0 },
            LogicalOp::Or => Op::JumpIf { src, to: 0 },
            LogicalOp::Nullish => Op::JumpNotNullish { src, to: 0 },
        };
        self.jump(jump, end);
    }

    /// Evalúa una expresión y dice en qué registro está el valor. Si es una variable que ya vive en uno, es el suyo: no hay
    /// que escribir en él.
    pub(super) fn operand(&mut self, e: &Expr) -> Result<Reg> {
        self.operand_before(e, &[])
    }

    /// Como [`operand`](Compiler::operand), sabiendo que antes de usar el valor se van a evaluar las expresiones `later`. Si
    /// alguna puede cambiar la variable, hay que quedarse con una copia: en `x + (x = 1)`, el primer operando es el valor
    /// antiguo.
    pub(super) fn operand_before(&mut self, e: &Expr, later: &[&Expr]) -> Result<Reg> {
        let name = match &e.kind {
            ExprKind::Ident(name) => Some(&**name),
            ExprKind::This => Some(hidden::THIS),
            _ => None,
        };
        if let Some((reg, assigned)) = name.and_then(|name| self.plain_register(name))
            && !(assigned && later.iter().any(|e| super::assign::writes(e, name.unwrap_or_default())))
        {
            match e.kind {
                ExprKind::This => self.positions.pass_unmarked(),
                _ => self.positions.pass(e.span.start),
            }
            return Ok(reg);
        }
        if let ExprKind::Number(_) = e.kind
            && let Some((_, reg)) = self.loop_limits.iter().find(|(span, _)| *span == e.span)
        {
            return Ok(*reg);
        }
        let dst = self.alloc()?;
        self.expr(e, dst)?;
        Ok(dst)
    }

    /// Evalúa las expresiones de `a, b, c` solo por lo que hacen. Cada una cuenta como una sentencia.
    fn effects(&mut self, items: &[Expr]) -> Result {
        for (i, item) in items.iter().enumerate() {
            if i > 0 {
                self.begin_with(item);
            }
            self.effect(item)?;
        }
        Ok(())
    }

    /// Evalúa una expresión solo por lo que hace.
    pub(super) fn effect(&mut self, e: &Expr) -> Result {
        let mark = self.mark();
        match &e.kind {
            ExprKind::Update { increment, prefix, target } => {
                self.update(*increment, *prefix, target, e, None)?;
            }
            ExprKind::Assign(target, value) => {
                self.assign(target, value, e.span)?;
            }
            ExprKind::AssignOp(op, target, value) => {
                self.assign_op(*op, target, value)?;
            }
            ExprKind::Sequence(items) => self.effects(items)?,
            ExprKind::Unary(UnaryOp::Void | UnaryOp::Not, inner) => self.effect(inner)?,
            ExprKind::Logical(op @ (LogicalOp::And | LogicalOp::Or), a, b) => {
                let end = self.label();
                self.branch(a, *op == LogicalOp::Or, end)?;
                self.effect(b)?;
                self.place(end);
            }
            ExprKind::Conditional(test, yes, no) => {
                let (other, end) = (self.label(), self.label());
                self.branch(test, false, other)?;
                self.effect(yes)?;
                self.go(end);
                self.place(other);
                self.effect(no)?;
                self.place(end);
            }
            _ => {
                let dst = self.alloc()?;
                self.expr(e, dst)?;
            }
        }
        self.release(mark);
        Ok(())
    }

    /// Salta a `to` si la expresión vale como `when` en una condición. Si no, sigue.
    pub(super) fn branch(&mut self, e: &Expr, when: bool, to: Label) -> Result {
        self.check_depth()?;
        let mark = self.mark();
        match &e.kind {
            &ExprKind::Bool(value) => {
                if value == when {
                    self.go(to);
                }
            }
            ExprKind::Unary(UnaryOp::Not, inner) => self.branch(inner, !when, to)?,
            ExprKind::Logical(op @ (LogicalOp::And | LogicalOp::Or), a, b) => {
                // `a && b` es falso en cuanto uno lo es; `a || b` es cierto en cuanto uno lo es.
                let decisive = *op == LogicalOp::Or;
                if when == decisive {
                    self.branch(a, when, to)?;
                    self.branch(b, when, to)?;
                } else {
                    let skip = self.label();
                    self.branch(a, decisive, skip)?;
                    self.branch(b, when, to)?;
                    self.place(skip);
                }
            }
            ExprKind::Binary(op, a, b) if is_comparison(*op) => self.compare_and_jump(*op, a, b, e, when, to)?,
            _ => {
                let src = self.operand(e)?;
                self.jump(if when { Op::JumpIf { src, to: 0 } } else { Op::JumpIfNot { src, to: 0 } }, to);
            }
        }
        self.release(mark);
        Ok(())
    }

    fn compare_and_jump(&mut self, op: BinaryOp, a: &Expr, b: &Expr, e: &Expr, when: bool, to: Label) -> Result {
        use BinaryOp::{Eq, Ge, Gt, Le, Lt, Ne, StrictEq, StrictNe};
        // Con la constante a la derecha caben más casos en una sola instrucción.
        if small_int(a).is_some() {
            self.skip_start();
        }
        let (op, a, b) = match (op, small_int(a)) {
            (Lt, Some(_)) => (Gt, b, a),
            (Gt, Some(_)) => (Lt, b, a),
            (StrictEq | StrictNe, Some(_)) => (op, b, a),
            _ => (op, a, b),
        };
        let (op, when) = match op {
            Ne => (Eq, !when),
            StrictNe => (StrictEq, !when),
            _ => (op, when),
        };
        let left = self.operand_before(a, &[b])?;
        if let (Lt | Gt | StrictEq, Some(value)) = (op, small_int(b)) {
            let jump = match (op, when) {
                (Lt, true) => Op::JumpLtInt { a: left, value, to: Near::ZERO },
                (Lt, false) => Op::JumpNotLtInt { a: left, value, to: Near::ZERO },
                (Gt, true) => Op::JumpGtInt { a: left, value, to: Near::ZERO },
                (Gt, false) => Op::JumpNotGtInt { a: left, value, to: Near::ZERO },
                (_, true) => Op::JumpStrictEqInt { a: left, value, to: Near::ZERO },
                (_, false) => Op::JumpNotStrictEqInt { a: left, value, to: Near::ZERO },
            };
            self.jump_for(jump, to, e);
            return Ok(());
        }
        let (a, b) = (left, self.operand(b)?);
        let jump = match (op, when) {
            (Lt, true) => Op::JumpLt { a, b, to: Near::ZERO },
            (Lt, false) => Op::JumpNotLt { a, b, to: Near::ZERO },
            (Le, true) => Op::JumpLe { a, b, to: Near::ZERO },
            (Le, false) => Op::JumpNotLe { a, b, to: Near::ZERO },
            (Gt, true) => Op::JumpGt { a, b, to: Near::ZERO },
            (Gt, false) => Op::JumpNotGt { a, b, to: Near::ZERO },
            (Ge, true) => Op::JumpGe { a, b, to: Near::ZERO },
            (Ge, false) => Op::JumpNotGe { a, b, to: Near::ZERO },
            (StrictEq, true) => Op::JumpStrictEq { a, b, to: Near::ZERO },
            (StrictEq, false) => Op::JumpNotStrictEq { a, b, to: Near::ZERO },
            (_, true) => Op::JumpEq { a, b, to: Near::ZERO },
            (_, false) => Op::JumpNotEq { a, b, to: Near::ZERO },
        };
        self.jump_for(jump, to, e);
        Ok(())
    }

    /// `a op b op c…`: como agrupan por la izquierda, la cadena se recorre con un bucle y no con recursión. Hay programas
    /// generados que suman miles de textos seguidos.
    fn binary(&mut self, e: &Expr, dst: Reg) -> Result {
        let mut steps = Vec::new();
        let mut first = e;
        while let ExprKind::Binary(op, a, b) = &first.kind {
            steps.push((*op, &**b, first));
            first = a;
        }
        let Some(&(_, second, _)) = steps.last() else { return Ok(()) };
        let mark = self.mark();
        let mut left = self.operand_before(first, &[second])?;
        for (i, &(op, right, whole)) in steps.iter().enumerate().rev() {
            // Los resultados intermedios van a un temporal, porque `dst` puede ser una variable que aún se va a leer.
            let out = if i == 0 { dst } else { mark };
            if out == mark && self.mark() == mark {
                self.alloc()?;
            }
            let inner = self.mark();
            self.binary_op(op, out, left, right, Some(self.blame(whole)))?;
            self.release(inner.max(if i == 0 { mark } else { mark + 1 }));
            left = out;
        }
        Ok(())
    }

    /// Emite `dst = a op right`.
    pub(super) fn binary_op(&mut self, op: BinaryOp, dst: Reg, a: Reg, right: &Expr, blame: Option<Blame>) -> Result {
        if let Some(value) = small_int(right) {
            let short = match op {
                BinaryOp::Add => Some(Op::AddInt { dst, a, value }),
                BinaryOp::Sub => Some(Op::SubInt { dst, a, value }),
                BinaryOp::BitAnd => Some(Op::BitAndInt { dst, a, value }),
                BinaryOp::BitOr => Some(Op::BitOrInt { dst, a, value }),
                BinaryOp::Shl => Some(Op::ShlInt { dst, a, value }),
                BinaryOp::Shr => Some(Op::ShrInt { dst, a, value }),
                BinaryOp::UShr => Some(Op::UShrInt { dst, a, value }),
                _ => None,
            };
            if let Some(short) = short {
                self.emit_operation(short, blame);
                return Ok(());
            }
        }
        let b = self.operand(right)?;
        self.emit_operation(binary_instruction(op, dst, a, b), blame);
        Ok(())
    }

    fn emit_operation(&mut self, op: Op, blame: Option<Blame>) {
        let blame = blame.unwrap_or(Blame::at(self.positions.current()));
        self.emit_for(op, blame);
    }

    fn unary(&mut self, op: UnaryOp, inner: &Expr, e: &Expr, dst: Reg) -> Result {
        match op {
            UnaryOp::Delete => return self.delete(inner, e, dst),
            UnaryOp::Typeof => {
                if let ExprKind::Ident(name) = &inner.kind {
                    // `typeof` de una variable que no existe no es un error.
                    match self.lookup(name) {
                        Target::Global => {
                            let cache = self.global_cache(name);
                            self.emit_for(Op::TypeofGlobal { dst, cache }, inner);
                            return Ok(());
                        }
                        Target::Dynamic => {
                            let name = self.name_constant(name);
                            self.emit_for(Op::TypeofName { dst, name }, inner);
                            return Ok(());
                        }
                        _ => {}
                    }
                }
            }
            UnaryOp::Neg => {
                if let ExprKind::Number(n) = inner.kind {
                    self.load_number(dst, -n);
                    return Ok(());
                }
            }
            UnaryOp::Void => {
                self.effect(inner)?;
                self.emit(Op::LoadUndefined { dst });
                return Ok(());
            }
            UnaryOp::Plus | UnaryOp::Not | UnaryOp::BitNot => {}
        }
        let src = self.operand(inner)?;
        let instruction = match op {
            UnaryOp::Neg => Op::Neg { dst, src },
            UnaryOp::Plus => Op::ToNumber { dst, src },
            UnaryOp::BitNot => Op::BitNot { dst, src },
            // Estas no fallan nunca.
            UnaryOp::Not | UnaryOp::Typeof => {
                self.emit(if op == UnaryOp::Not { Op::Not { dst, src } } else { Op::Typeof { dst, src } });
                return Ok(());
            }
            UnaryOp::Void | UnaryOp::Delete => unreachable!("ya se han tratado"),
        };
        self.emit_for(instruction, e);
        Ok(())
    }

    fn delete(&mut self, target: &Expr, e: &Expr, dst: Reg) -> Result {
        match &target.kind {
            ExprKind::Member(object, name) => {
                let object = self.operand(object)?;
                let key = self.alloc()?;
                self.load_string(key, JsString::new(name));
                self.emit_unplaced(Op::DeleteElem { dst, object, key }, e.span);
            }
            ExprKind::Index(object, key) => {
                let object = self.operand_before(object, &[key])?;
                let key = self.operand(key)?;
                self.emit_unplaced(Op::DeleteElem { dst, object, key }, e.span);
            }
            ExprKind::SuperMember(_) | ExprKind::SuperIndex(_) => {
                self.super_reference(target)?;
                self.throw_error(ErrorKind::Reference, "Unsupported reference to 'super'".to_owned(), e.span);
            }
            // `delete a?.b` es `true` si `a` no existe.
            ExprKind::Chain(inner) => {
                let (nullish, end) = (self.label(), self.label());
                self.chains.push(nullish);
                self.delete(inner, e, dst)?;
                self.chains.pop();
                self.go(end);
                self.place(nullish);
                self.emit(Op::LoadBool { dst, value: true });
                self.place(end);
            }
            ExprKind::Ident(name) => match self.lookup(name) {
                Target::Global | Target::Dynamic => {
                    let name = self.name_constant(name);
                    self.emit_for(Op::DeleteName { dst, name }, e);
                }
                _ => {
                    self.emit(Op::LoadBool { dst, value: false });
                }
            },
            _ => {
                self.effect(target)?;
                self.emit(Op::LoadBool { dst, value: true });
            }
        }
        Ok(())
    }

    /// Emite la lectura de `object.name`.
    pub(super) fn get_member(&mut self, dst: Reg, object: Reg, name: &JsString, blame: impl Culprit) -> Result {
        match self.prop_cache(name) {
            Some(cache) if *name == *"length" => {
                self.emit_for(Op::GetLength { dst, object, cache }, blame);
            }
            Some(cache) => {
                self.emit_for(Op::GetProp { dst, object, cache }, blame);
            }
            None => {
                let key = self.alloc()?;
                self.load_string(key, name.clone());
                self.emit_for(Op::GetElem { dst, object, key }, blame);
                self.release(key);
            }
        }
        Ok(())
    }

    /// Emite `object.name = src`.
    pub(super) fn set_member(&mut self, object: Reg, name: &JsString, src: Reg, blame: impl Culprit) -> Result {
        match self.prop_cache(name) {
            Some(cache) => {
                self.emit_for(Op::SetProp { object, src, cache }, blame);
            }
            None => {
                let key = self.alloc()?;
                self.load_string(key, name.clone());
                self.emit_for(Op::SetElem { object, key, src }, blame);
                self.release(key);
            }
        }
        Ok(())
    }

    /// Registro con el símbolo de un nombre privado.
    pub(super) fn private_operand(&mut self, name: &str, span: Span) -> Result<Reg> {
        let name = super::declared::private_name(name);
        if let Some((reg, _)) = self.plain_register(&name) {
            return Ok(reg);
        }
        let dst = self.alloc()?;
        self.load_name(dst, &name, span);
        Ok(dst)
    }

    /// Prepara `super.x` o `super[x]`: tres registros seguidos con el objeto del método, `this` y la clave.
    pub(super) fn super_reference(&mut self, e: &Expr) -> Result<Reg> {
        let base = self.alloc_many(3)?;
        self.load_name(base + 1, hidden::THIS, e.span);
        match &e.kind {
            ExprKind::SuperMember(name) => self.load_string(base + 2, JsString::new(name)),
            ExprKind::SuperIndex(key) => self.expr(key, base + 2)?,
            _ => {}
        }
        self.load_name(base, hidden::HOME, e.span);
        Ok(base)
    }
}

pub(super) fn is_comparison(op: BinaryOp) -> bool {
    use BinaryOp::{Eq, Ge, Gt, Le, Lt, Ne, StrictEq, StrictNe};
    matches!(op, Lt | Le | Gt | Ge | Eq | Ne | StrictEq | StrictNe)
}

/// El valor de un literal entero que cabe en 16 bits.
pub(super) fn small_int(e: &Expr) -> Option<i16> {
    let n = match &e.kind {
        ExprKind::Number(n) => *n,
        ExprKind::Unary(UnaryOp::Neg, inner) => match inner.kind {
            // `-0` no es un entero.
            ExprKind::Number(n) if n != 0.0 => -n,
            _ => return None,
        },
        _ => return None,
    };
    let int = n as i16;
    (f64::from(int) == n).then_some(int)
}

pub(super) fn binary_instruction(op: BinaryOp, dst: Reg, a: Reg, b: Reg) -> Op {
    match op {
        BinaryOp::Add => Op::Add { dst, a, b },
        BinaryOp::Sub => Op::Sub { dst, a, b },
        BinaryOp::Mul => Op::Mul { dst, a, b },
        BinaryOp::Div => Op::Div { dst, a, b },
        BinaryOp::Rem => Op::Rem { dst, a, b },
        BinaryOp::Exp => Op::Exp { dst, a, b },
        BinaryOp::Shl => Op::Shl { dst, a, b },
        BinaryOp::Shr => Op::Shr { dst, a, b },
        BinaryOp::UShr => Op::UShr { dst, a, b },
        BinaryOp::BitAnd => Op::BitAnd { dst, a, b },
        BinaryOp::BitOr => Op::BitOr { dst, a, b },
        BinaryOp::BitXor => Op::BitXor { dst, a, b },
        BinaryOp::Eq => Op::Eq { dst, a, b },
        BinaryOp::Ne => Op::Ne { dst, a, b },
        BinaryOp::StrictEq => Op::StrictEq { dst, a, b },
        BinaryOp::StrictNe => Op::StrictNe { dst, a, b },
        BinaryOp::Lt => Op::Lt { dst, a, b },
        BinaryOp::Le => Op::Le { dst, a, b },
        BinaryOp::Gt => Op::Gt { dst, a, b },
        BinaryOp::Ge => Op::Ge { dst, a, b },
        BinaryOp::In => Op::In { dst, a, b },
        BinaryOp::InstanceOf => Op::InstanceOf { dst, a, b },
    }
}
