//! Dónde está cada valor: en la memoria o en un registro del procesador, y qué se sabe de él.

use super::*;

impl<'a> Emitter<'a> {
    pub(super) fn free(&self, range: std::ops::RangeInclusive<u8>, make: fn(u8) -> Place) -> Option<Place> {
        range.map(make).find(|place| self.state.owner(*place).is_none())
    }

    /// Suelta los registros del procesador que tienen valores que ya nadie va a leer.
    pub(super) fn forget_dead(&mut self) {
        for reg in 0..self.state.0.len() as Reg {
            let var = self.var(reg);
            if var.place != Place::Memory && !self.is_live(reg) {
                self.state.0[usize::from(reg)] = Var::stored(var.ty);
            }
        }
    }

    /// Un registro del procesador. Si no queda ninguno libre, el de un valor que no se esté usando.
    pub(super) fn take(&mut self, range: std::ops::RangeInclusive<u8>, make: fn(u8) -> Place) -> u8 {
        for n in range.clone() {
            if self.state.owner(make(n)).is_none() {
                return n;
            }
        }
        for n in range {
            let owner = self.state.owner(make(n)).expect("están todos ocupados");
            if !self.pins.contains(&owner) {
                let var = self.var(owner);
                if var.dirty {
                    self.save(owner, var);
                }
                self.state.0[usize::from(owner)] = Var::stored(var.ty);
                return n;
            }
        }
        unreachable!("una instrucción no usa tantos valores")
    }

    /// Escribe en la memoria lo que hay en el procesador. La clase ya está.
    pub(super) fn save(&mut self, reg: Reg, var: Var) {
        match (var.place, var.ty) {
            (Place::X(x), Ty::Bool) => self.asm.str_b(X(x), REGS, slot(reg) + BOOL_AT),
            (Place::X(x), _) => self.asm.str_w(X(x), REGS, slot(reg) + INT_AT),
            (Place::D(d), _) => self.asm.str_d(D(d), REGS, slot(reg) + WIDE_AT),
            (Place::Const(n), _) => {
                self.asm.mov_imm_w(X(9), n);
                self.asm.str_w(X(9), REGS, slot(reg) + INT_AT);
            }
            (Place::Memory, _) => {}
        }
    }

    /// Pone al día en la memoria todo lo que pueda leer alguien.
    pub(super) fn flush(&mut self) {
        for reg in 0..self.state.0.len() as Reg {
            let var = self.var(reg);
            if var.dirty {
                if self.is_live(reg) {
                    self.save(reg, var);
                }
                self.state.0[usize::from(reg)].dirty = false;
            }
        }
    }

    pub(super) fn set_tag(&mut self, reg: Reg, ty: Ty) {
        if ty.tag() == 0 {
            self.asm.str_b(XZR, REGS, slot(reg));
        } else {
            self.asm.mov_imm_w(X(9), ty.tag() as i32);
            self.asm.str_b(X(9), REGS, slot(reg));
        }
    }

    /// Prepara un registro para tener otro valor: suelta el de antes y apunta la clase del nuevo.
    pub(super) fn claim(&mut self, reg: Reg, ty: Ty) {
        let old = self.var(reg).ty;
        if !old.may_own() {
            if old != ty {
                self.set_tag(reg, ty);
            }
            return;
        }
        self.asm.ldr_b(X(11), REGS, slot(reg));
        self.asm.ldr_x(X(12), REGS, slot(reg) + WIDE_AT);
        self.set_tag(reg, ty);
        self.drop_old(old == Ty::Any);
    }

    /// Suelta el valor cuya clase está en `x11` y cuyo puntero está en `x12`.
    pub(super) fn drop_old(&mut self, is_unsure: bool) {
        let (from, back) = (self.asm.label(), self.asm.label());
        if is_unsure {
            self.asm.subs_imm_w(X(13), X(11), tag::STRING);
            self.asm.cmp_imm_w(X(13), tag::OBJECT - tag::STRING);
            self.asm.b_if(Cond::Hi, back);
        }
        self.asm.ldr_x(X(13), X(12), 0);
        self.asm.sub_imm_x(X(13), X(13), 1);
        self.asm.cbz_x(X(13), from);
        self.asm.str_x(X(13), X(12), 0);
        self.asm.bind(back);
        self.slow.push(Slow::Release { from, back });
    }

    /// Apunta otro dueño del valor cuya clase está en `x9` y cuyo puntero está en `x10`.
    pub(super) fn add_owner(&mut self, is_unsure: bool) {
        let done = self.asm.label();
        if is_unsure {
            self.asm.lsl_imm_w(X(13), X(9), 24);
            self.asm.lsr_imm_w(X(13), X(13), 24);
            self.asm.subs_imm_w(X(13), X(13), tag::STRING);
            self.asm.cmp_imm_w(X(13), tag::OBJECT - tag::STRING);
            self.asm.b_if(Cond::Hi, done);
        }
        self.asm.ldr_x(X(13), X(10), 0);
        self.asm.add_imm_x(X(13), X(13), 1);
        self.asm.str_x(X(13), X(10), 0);
        self.asm.bind(done);
    }

    /// Lee un valor entero en `x9` y `x10`.
    pub(super) fn load_pair(&mut self, base: X, offset: u32) {
        self.asm.ldr_x(X(9), base, offset);
        self.asm.ldr_x(X(10), base, offset + WIDE_AT);
    }

    /// Da a un registro un entero o un booleano que está en `from`.
    pub(super) fn set_x(&mut self, dst: Reg, from: X, ty: Ty) {
        self.pins.push(dst);
        let x = if let Place::X(x) = self.var(dst).place { x } else { self.take(INTS, Place::X) };
        if x != from.0 {
            self.asm.mov_w(X(x), from);
        }
        self.claim(dst, ty);
        self.set_var(dst, Var { ty, place: Place::X(x), dirty: true });
    }

    pub(super) fn set_d(&mut self, dst: Reg, from: D) {
        self.pins.push(dst);
        let d = if let Place::D(d) = self.var(dst).place { d } else { self.take(FLOATS, Place::D) };
        if d != from.0 {
            self.asm.fmov_d(D(d), from);
        }
        self.claim(dst, Ty::Number);
        self.set_var(dst, Var { ty: Ty::Number, place: Place::D(d), dirty: true });
    }

    /// Le da un valor sin contenido.
    pub(super) fn set_empty(&mut self, dst: Reg, ty: Ty) {
        self.claim(dst, ty);
        self.set_var(dst, Var::stored(ty));
    }

    /// Le da el valor que está en `x9` y `x10`, que ya cuenta con este dueño.
    pub(super) fn set_words(&mut self, dst: Reg, ty: Ty) {
        let old = self.var(dst).ty;
        if old.may_own() {
            self.asm.ldr_b(X(11), REGS, slot(dst));
            self.asm.ldr_x(X(12), REGS, slot(dst) + WIDE_AT);
        }
        self.asm.str_x(X(9), REGS, slot(dst));
        self.asm.str_x(X(10), REGS, slot(dst) + WIDE_AT);
        if old.may_own() {
            self.drop_old(old == Ty::Any);
        }
        self.set_var(dst, Var::stored(ty));
    }

    /// Un entero o un booleano, en un registro. Si es un número conocido, en `spare`.
    pub(super) fn x(&mut self, reg: Reg, spare: X) -> X {
        self.pins.push(reg);
        let var = self.var(reg);
        match var.place {
            Place::X(x) => X(x),
            Place::Const(n) => {
                self.asm.mov_imm_w(spare, n);
                spare
            }
            _ => {
                let x = self.take(INTS, Place::X);
                self.state.0[usize::from(reg)].place = Place::X(x);
                let var = self.var(reg);
                load_place(&mut self.asm, reg, var);
                X(x)
            }
        }
    }

    /// Un número como decimal. Si era un entero, en `spare`.
    pub(super) fn d(&mut self, reg: Reg, spare: D) -> D {
        self.pins.push(reg);
        let var = self.var(reg);
        if var.ty == Ty::Int {
            let x = self.x(reg, X(9));
            self.asm.scvtf_w(spare, x);
            return spare;
        }
        if let Place::D(d) = var.place {
            return D(d);
        }
        let d = self.take(FLOATS, Place::D);
        self.state.0[usize::from(reg)].place = Place::D(d);
        let var = self.var(reg);
        load_place(&mut self.asm, reg, var);
        D(d)
    }

    /// Un número convertido en entero como hacen los operadores de bits. Si era un decimal, en `spare`.
    pub(super) fn bits(&mut self, reg: Reg, spare: X) -> X {
        if self.var(reg).ty == Ty::Int {
            return self.x(reg, spare);
        }
        let d = self.d(reg, D(0));
        self.asm.fjcvtzs(spare, d);
        spare
    }

    /// El puntero de un objeto o de una cadena, en `to`.
    pub(super) fn pointer(&mut self, reg: Reg, to: X) {
        self.asm.ldr_x(to, REGS, slot(reg) + WIDE_AT);
    }

    /// El valor que tiene ahora un registro, si es uno de los que ya estaban al empezar esta parte.
    pub(super) fn peek(&self, reg: Reg) -> Option<&'a Value> {
        let regs = self.input.regs;
        self.seen[usize::from(reg)].map(|at| &regs[usize::from(at)])
    }

    /// De qué clase es un valor. Si no se sabe, se mira el que hay y se comprueba que los siguientes sean iguales. `Any` si hay que tratarlos a todos.
    pub(super) fn kind(&mut self, reg: Reg) -> Step<Ty> {
        let known = self.var(reg).ty;
        if known != Ty::Any || self.guesses >= MAX_GUESSES {
            return Ok(known);
        }
        let ty = Ty::of(self.peek(reg).ok_or(Look)?);
        if ty != Ty::Any {
            let fail = self.fail();
            self.asm.ldr_b(X(9), REGS, slot(reg));
            self.asm.cmp_imm_w(X(9), ty.tag());
            self.asm.b_if(Cond::Ne, fail);
            self.state.0[usize::from(reg)].ty = ty;
        }
        Ok(ty)
    }

    /// Las clases de dos números, o `None` si alguno no lo es.
    pub(super) fn numbers(&mut self, a: Reg, b: Operand) -> Step<Option<(Ty, Ty)>> {
        let is_number = |ty: Ty| matches!(ty, Ty::Int | Ty::Number);
        // Antes de comprobar nada, por si no va a servir.
        for reg in [Some(a), if let Operand::Reg(b) = b { Some(b) } else { None }].into_iter().flatten() {
            let ty = match self.var(reg).ty {
                Ty::Any if self.guesses >= MAX_GUESSES => return Ok(None),
                Ty::Any => Ty::of(self.peek(reg).ok_or(Look)?),
                ty => ty,
            };
            if !is_number(ty) {
                return Ok(None);
            }
        }
        let first = self.kind(a)?;
        let second = if let Operand::Reg(b) = b { self.kind(b)? } else { Ty::Int };
        Ok(Some((first, second)))
    }

    pub(super) fn is_wide(&self) -> bool {
        self.input.wide.contains(&(self.pc as u32))
    }

    pub(super) fn operand_x(&mut self, operand: Operand, spare: X) -> X {
        match operand {
            Operand::Reg(reg) => self.x(reg, spare),
            Operand::Int(n) => {
                self.asm.mov_imm_w(spare, n);
                spare
            }
        }
    }

    pub(super) fn operand_d(&mut self, operand: Operand, spare: D) -> D {
        match operand {
            Operand::Reg(reg) => self.d(reg, spare),
            Operand::Int(n) => {
                self.asm.mov_imm_w(X(9), n);
                self.asm.scvtf_w(spare, X(9));
                spare
            }
        }
    }

    pub(super) fn call_rust(&mut self, function: usize) {
        self.asm.mov_imm(X(16), function as u64);
        self.asm.blr(X(16));
    }

    pub(super) fn call_with_pc(&mut self, function: usize, pc: usize) {
        self.asm.mov_x(X(0), BRIDGE);
        self.asm.mov_imm_w(X(1), pc as i32);
        self.call_rust(function);
    }

    /// Olvida lo que se sabía de los registros que escribe la instrucción actual.
    pub(super) fn forget_written(&mut self) {
        let mut written = Vec::new();
        writes(self.input.code, self.pc, |write| written.push(write));
        for write in written {
            for reg in write.first..write.first.saturating_add(write.count).min(self.state.0.len() as Reg) {
                self.set_var(reg, Var::UNKNOWN);
            }
        }
    }

    /// Deja que Rust haga la instrucción entera.
    pub(super) fn perform(&mut self, op: Op) -> Flow {
        self.flush();
        self.call_with_pc(perform as *const () as usize, self.pc);
        let error = self.error();
        self.asm.cbnz_x(X(0), error);
        self.forget_written();
        let known = match op {
            Op::NewObject { dst }
            | Op::NewLiteral { dst, .. }
            | Op::NewArray { dst, .. }
            | Op::MakeFunction { dst, .. }
            | Op::Regex { dst, .. } => Some((dst, Ty::Object)),
            Op::Typeof { dst, .. } | Op::ToText { dst, .. } | Op::Concat { dst, .. } => Some((dst, Ty::Text)),
            _ => None,
        };
        if let Some((dst, ty)) = known {
            self.state.0[usize::from(dst)].ty = ty;
        }
        if matches!(op, Op::PushEnv { .. } | Op::PushWith { .. } | Op::PopEnv { .. } | Op::CopyEnv) {
            self.asm.ldr_x(ENV, BRIDGE, offset_of!(Bridge, env) as u32);
            self.env_seen = false;
        }
        Flow::Next(self.pc + 1)
    }

    /// Deja que Rust decida si se salta.
    pub(super) fn decide(&mut self) -> Test {
        self.flush();
        self.call_with_pc(decide as *const () as usize, self.pc);
        self.asm.cmp_imm_w(X(0), 1);
        let error = self.error();
        self.asm.b_if(Cond::Hi, error);
        self.forget_written();
        self.has_decided = true;
        // Olvidar no escribe nada, así que la comparación sigue valiendo.
        Test::When(Cond::Eq)
    }
}
