//! Saltos, comparaciones y cuentas.

use super::*;

impl Emitter<'_> {
    pub(super) fn edge(&mut self, cond: Cond, to: usize) {
        let label = self.asm.label();
        self.asm.b_if(cond, label);
        self.edges.push(Edge { label, to, is_back: to <= self.pc, state: self.state.clone() });
    }

    pub(super) fn jump(&mut self, to: usize) -> Flow {
        if to > self.pc {
            return Flow::Next(to);
        }
        let label = self.asm.label();
        self.asm.b(label);
        self.edges.push(Edge { label, to, is_back: true, state: self.state.clone() });
        Flow::End
    }

    pub(super) fn jump_if(&mut self, test: Test) -> Flow {
        let to = targets(self.input.code.ops[self.pc], self.pc).0.expect("es un salto");
        match test {
            Test::Always => self.jump(to),
            Test::Never => Flow::Next(self.pc + 1),
            Test::When(cond) => {
                self.edge(cond, to);
                Flow::Next(self.pc + 1)
            }
        }
    }

    /// Guarda el resultado de una comparación.
    pub(super) fn set_test(&mut self, dst: Reg, test: Test) -> Flow {
        match test {
            Test::When(cond) => self.asm.cset(X(9), cond),
            Test::Always => self.asm.mov_imm_w(X(9), 1),
            Test::Never => self.asm.mov_imm_w(X(9), 0),
        }
        // `set_x` puede necesitar `x9` antes de leerlo si tiene que hacer sitio.
        self.asm.mov_w(X(10), X(9));
        self.set_x(dst, X(10), Ty::Bool);
        Flow::Next(self.pc + 1)
    }

    /// Compara. Si `is_not`, da lo contrario.
    pub(super) fn compare(&mut self, a: Reg, b: Operand, relation: Relation, is_not: bool) -> Step<Test> {
        self.has_decided = false;
        let test = self.relate(a, b, relation)?;
        // Si lo ha decidido Rust, ya ha tenido en cuenta que era al revés.
        Ok(if is_not && !self.has_decided { test.not() } else { test })
    }

    pub(super) fn relate(&mut self, a: Reg, b: Operand, relation: Relation) -> Step<Test> {
        use Relation::*;
        if let Some((first, second)) = self.numbers(a, b)? {
            if first == Ty::Int && second == Ty::Int {
                let x = self.x(a, X(9));
                match b {
                    Operand::Int(n) if (0..4096).contains(&n) => self.asm.cmp_imm_w(x, n as u32),
                    Operand::Int(n) if (-4095..0).contains(&n) => self.asm.cmn_imm_w(x, n.unsigned_abs()),
                    _ => {
                        let y = self.operand_x(b, X(10));
                        self.asm.cmp_w(x, y);
                    }
                }
                return Ok(Test::When(match relation {
                    Lt => Cond::Lt,
                    Le => Cond::Le,
                    Gt => Cond::Gt,
                    Ge => Cond::Ge,
                    Loose | Strict => Cond::Eq,
                }));
            }
            let x = self.d(a, D(0));
            let y = self.operand_d(b, D(1));
            self.asm.fcmp(x, y);
            // Con `NaN` ninguna se cumple.
            return Ok(Test::When(match relation {
                Lt => Cond::Mi,
                Le => Cond::Ls,
                Gt => Cond::Gt,
                Ge => Cond::Ge,
                Loose | Strict => Cond::Eq,
            }));
        }
        let Operand::Reg(b) = b else { return Ok(self.decide()) };
        if !matches!(relation, Loose | Strict) {
            return Ok(self.decide());
        }
        let (first, second) = (self.kind(a)?, self.kind(b)?);
        let is_nullish = |ty: Ty| matches!(ty, Ty::Undefined | Ty::Null);
        Ok(match (first, second) {
            (Ty::Any, Ty::Undefined | Ty::Null) if relation == Strict => self.is_tag(a, second),
            (Ty::Undefined | Ty::Null, Ty::Any) if relation == Strict => self.is_tag(b, first),
            (Ty::Any, _) | (_, Ty::Any) | (Ty::Text, Ty::Text) if relation == Strict => {
                for reg in [a, b] {
                    let var = self.var(reg);
                    if var.dirty {
                        self.save(reg, var);
                        self.state.0[usize::from(reg)].dirty = false;
                    }
                }
                self.asm.add_imm_x(X(0), REGS, slot(a));
                self.asm.add_imm_x(X(1), REGS, slot(b));
                self.call_rust(strict_equals as *const () as usize);
                self.asm.cmp_imm_w(X(0), 1);
                Test::When(Cond::Eq)
            }
            (Ty::Any | Ty::Text, _) | (_, Ty::Any | Ty::Text) if relation == Loose || first == second => self.decide(),
            (Ty::Object, Ty::Object) => {
                self.pointer(a, X(9));
                self.pointer(b, X(10));
                self.asm.cmp_x(X(9), X(10));
                Test::When(Cond::Eq)
            }
            (Ty::Bool, Ty::Bool) => {
                let (x, y) = (self.x(a, X(9)), self.x(b, X(10)));
                self.asm.cmp_w(x, y);
                Test::When(Cond::Eq)
            }
            (x, y) if is_nullish(x) && is_nullish(y) => Test::known(relation == Loose || x == y),
            _ if relation == Strict => Test::known(first == second),
            _ => self.decide(),
        })
    }

    /// Si un valor que puede ser cualquiera es `undefined`, o `null`.
    pub(super) fn is_tag(&mut self, reg: Reg, ty: Ty) -> Test {
        self.asm.ldr_b(X(9), REGS, slot(reg));
        self.asm.cmp_imm_w(X(9), ty.tag());
        Test::When(Cond::Eq)
    }

    /// Si un valor vale como cierto.
    pub(super) fn truth(&mut self, reg: Reg) -> Step<Option<Test>> {
        Ok(Some(match self.kind(reg)? {
            Ty::Bool | Ty::Int => {
                let x = self.x(reg, X(9));
                self.asm.cmp_imm_w(x, 0);
                Test::When(Cond::Ne)
            }
            Ty::Number => {
                let d = self.d(reg, D(0));
                self.asm.fabs(D(0), d);
                self.asm.fcmp_zero(D(0));
                Test::When(Cond::Gt)
            }
            Ty::Undefined | Ty::Null => Test::Never,
            Ty::Object => {
                self.pointer(reg, X(9));
                self.asm.ldr_h(X(9), X(9), self.input.layout.flags);
                self.asm.lsr_imm_w(X(9), X(9), Flags::PHANTOM.bit());
                self.asm.cmp_imm_w(X(9), 0);
                Test::When(Cond::Eq)
            }
            Ty::Any | Ty::Text => return Ok(None),
        }))
    }

    /// Si un valor es `undefined`, o también si es `null`.
    pub(super) fn is_missing(&mut self, reg: Reg, with_null: bool) -> Test {
        match self.var(reg).ty {
            Ty::Any => {
                self.asm.ldr_b(X(9), REGS, slot(reg));
                self.asm.cmp_imm_w(X(9), if with_null { tag::NULL } else { tag::UNDEFINED });
                Test::When(Cond::Ls)
            }
            ty => Test::known(ty == Ty::Undefined || (with_null && ty == Ty::Null)),
        }
    }

    pub(super) fn add(&mut self, op: Op, dst: Reg, a: Reg, b: Operand, is_sub: bool) -> Step {
        let Some((first, second)) = self.numbers(a, b)? else { return Ok(self.perform(op)) };
        if first == Ty::Int && second == Ty::Int && !self.is_wide() {
            let x = self.x(a, X(9));
            let b = match b {
                Operand::Int(n) if is_sub => Operand::Int(-n),
                b => b,
            };
            match b {
                Operand::Int(n) if (0..4096).contains(&n) => self.asm.adds_imm_w(X(14), x, n as u32),
                Operand::Int(n) if (-4095..0).contains(&n) => self.asm.subs_imm_w(X(14), x, n.unsigned_abs()),
                Operand::Int(_) => {
                    let y = self.operand_x(b, X(10));
                    self.asm.adds_w(X(14), x, y);
                }
                Operand::Reg(b) => {
                    let y = self.x(b, X(10));
                    if is_sub { self.asm.subs_w(X(14), x, y) } else { self.asm.adds_w(X(14), x, y) }
                }
            }
            let wide = self.too_wide();
            self.asm.b_if(Cond::Vs, wide);
            self.set_x(dst, X(14), Ty::Int);
        } else {
            let (x, y) = (self.d(a, D(0)), self.operand_d(b, D(1)));
            if is_sub {
                self.asm.fsub(D(2), x, y)
            } else {
                self.asm.fadd(D(2), x, y)
            }
            self.set_d(dst, D(2));
        }
        Ok(Flow::Next(self.pc + 1))
    }

    pub(super) fn multiply(&mut self, op: Op, dst: Reg, a: Reg, b: Reg) -> Step {
        let Some((first, second)) = self.numbers(a, Operand::Reg(b))? else { return Ok(self.perform(op)) };
        if first == Ty::Int && second == Ty::Int && !self.is_wide() {
            let (x, y) = (self.x(a, X(9)), self.x(b, X(10)));
            self.asm.smull(X(14), x, y);
            self.asm.cmp_sxtw(X(14), X(14));
            let wide = self.too_wide();
            self.asm.b_if(Cond::Ne, wide);
            // Un cero con algún negativo por medio es `-0`.
            let done = self.asm.label();
            self.asm.cbnz_w(X(14), done);
            self.asm.orr_w(X(13), x, y);
            self.asm.tbnz(X(13), 31, wide);
            self.asm.bind(done);
            self.set_x(dst, X(14), Ty::Int);
        } else {
            let (x, y) = (self.d(a, D(0)), self.d(b, D(1)));
            self.asm.fmul(D(2), x, y);
            self.set_d(dst, D(2));
        }
        Ok(Flow::Next(self.pc + 1))
    }

    pub(super) fn divide(&mut self, op: Op, dst: Reg, a: Reg, b: Reg) -> Step {
        if self.numbers(a, Operand::Reg(b))?.is_none() {
            return Ok(self.perform(op));
        }
        let (x, y) = (self.d(a, D(0)), self.d(b, D(1)));
        self.asm.fdiv(D(2), x, y);
        self.set_d(dst, D(2));
        Ok(Flow::Next(self.pc + 1))
    }

    pub(super) fn remainder(&mut self, op: Op, dst: Reg, a: Reg, b: Reg) -> Step {
        let Some((first, second)) = self.numbers(a, Operand::Reg(b))? else { return Ok(self.perform(op)) };
        if first == Ty::Int && second == Ty::Int && !self.is_wide() {
            let (x, y) = (self.x(a, X(9)), self.x(b, X(10)));
            let wide = self.too_wide();
            self.asm.tbnz(x, 31, wide);
            self.asm.cmp_imm_w(y, 0);
            self.asm.b_if(Cond::Le, wide);
            self.asm.udiv_w(X(14), x, y);
            self.asm.msub_w(X(14), X(14), y, x);
            self.set_x(dst, X(14), Ty::Int);
        } else {
            let (x, y) = (self.d(a, D(0)), self.d(b, D(1)));
            if x.0 != 0 {
                self.asm.fmov_d(D(0), x);
            }
            if y.0 != 1 {
                self.asm.fmov_d(D(1), y);
            }
            self.call_rust(remainder as *const () as usize);
            self.set_d(dst, D(0));
        }
        Ok(Flow::Next(self.pc + 1))
    }

    pub(super) fn bitwise(&mut self, op: Op, dst: Reg, a: Reg, b: Operand, how: Bits) -> Step {
        if self.numbers(a, b)?.is_none() {
            return Ok(self.perform(op));
        }
        let x = self.bits(a, X(14));
        if let (Operand::Int(n), Bits::Shl | Bits::Shr | Bits::UShr) = (b, how) {
            let n = (n & 31) as u8;
            match how {
                Bits::Shl => self.asm.lsl_imm_w(X(14), x, n),
                Bits::Shr => self.asm.asr_imm_w(X(14), x, n),
                _ => self.asm.lsr_imm_w(X(14), x, n),
            }
        } else {
            let y = match b {
                Operand::Reg(b) => self.bits(b, X(13)),
                Operand::Int(_) => self.operand_x(b, X(13)),
            };
            match how {
                Bits::And => self.asm.and_w(X(14), x, y),
                Bits::Or => self.asm.orr_w(X(14), x, y),
                Bits::Xor => self.asm.eor_w(X(14), x, y),
                Bits::Shl => self.asm.lsl_w(X(14), x, y),
                Bits::Shr => self.asm.asr_w(X(14), x, y),
                Bits::UShr => self.asm.lsr_w(X(14), x, y),
            }
        }
        if how == Bits::UShr {
            if self.is_wide() {
                self.asm.ucvtf_w(D(2), X(14));
                self.set_d(dst, D(2));
                return Ok(Flow::Next(self.pc + 1));
            }
            let wide = self.too_wide();
            self.asm.tbnz(X(14), 31, wide);
        }
        self.set_x(dst, X(14), Ty::Int);
        Ok(Flow::Next(self.pc + 1))
    }

    pub(super) fn negate(&mut self, op: Op, dst: Reg, src: Reg) -> Step {
        let Some((ty, _)) = self.numbers(src, Operand::Int(0))? else { return Ok(self.perform(op)) };
        if ty == Ty::Int && !self.is_wide() {
            let x = self.x(src, X(9));
            let wide = self.too_wide();
            self.asm.cbz_w(x, wide);
            self.asm.negs_w(X(14), x);
            self.asm.b_if(Cond::Vs, wide);
            self.set_x(dst, X(14), Ty::Int);
        } else {
            let d = self.d(src, D(0));
            self.asm.fneg(D(2), d);
            self.set_d(dst, D(2));
        }
        Ok(Flow::Next(self.pc + 1))
    }
}
