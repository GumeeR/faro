//! Llamar a otras funciones y volver de ellas.

use super::*;

impl<'a> Emitter<'a> {
    pub(super) fn call(&mut self, op: Op) -> Step {
        let (Op::Call { dst, func, argc } | Op::CallPlain { dst, func, argc }) = op else {
            return Ok(self.call_in_rust());
        };
        if self.guesses >= MAX_GUESSES {
            return Ok(self.call_in_rust());
        }
        let Value::Object(function) = self.peek(func).ok_or(Look)? else { return Ok(self.call_in_rust()) };
        match reach(self.input.ctx, function) {
            Reach::Never => Ok(self.call_in_rust()),
            Reach::NotYet => {
                let label = self.stub(Why::Later, self.pc);
                self.asm.b(label);
                Ok(Flow::End)
            }
            Reach::Direct(callee) if usize::from(func + callee.params + 2) * 16 > FAR => Ok(self.call_in_rust()),
            Reach::Direct(callee) => {
                let _ = self.object(func)?;
                if let Kind::Closure(closure) = &*function.kind() {
                    self.callees.push(Rc::downgrade(&closure.template));
                }
                Ok(self.call_directly(callee, dst, func, argc, matches!(op, Op::CallPlain { .. })))
            }
        }
    }

    /// Salta a otra función traducida. Es lo mismo que hace `hop` en Rust.
    pub(super) fn call_directly(&mut self, callee: Callee, dst: Reg, func: Reg, argc: Reg, is_plain: bool) -> Flow {
        const FRAME: u32 = size_of::<Frame>() as u32;
        self.flush();
        let layout = self.input.layout;
        let fail = self.fail();
        self.pointer(func, X(15));
        self.asm.ldr_b(X(9), X(15), layout.kind_tag);
        self.asm.cmp_imm_w(X(9), CLOSURE);
        self.asm.b_if(Cond::Ne, fail);
        for (offset, want) in [
            (layout.closure_template, callee.template),
            (layout.closure_realm, self.input.ctx.current_realm().address() - 16),
        ] {
            self.asm.ldr_x(X(9), X(15), offset);
            self.asm.mov_imm(X(10), want as u64);
            self.asm.cmp_x(X(9), X(10));
            self.asm.b_if(Cond::Ne, fail);
        }
        // Desde aquí la función es la que se esperaba. Los argumentos que faltan son `undefined`, y los que sobran no los va a leer nadie.
        let first = func + 1;
        if is_plain {
            self.set_empty(first, Ty::Undefined);
        }
        let size = self.state.0.len() as Reg;
        let missing = first + argc + 1..=first + callee.params;
        for reg in missing.clone().filter(|reg| *reg < size) {
            self.set_empty(reg, Ty::Undefined);
        }
        for reg in first + callee.params + 1..=first + argc {
            self.set_empty(reg, Ty::Undefined);
        }
        let (slow, resume, back) = (self.asm.label(), self.asm.label(), self.asm.label());
        // ¿Hay sitio para los registros y para el marco, y no toca hacer ningún control?
        self.asm.mov_imm_w(X(11), i32::from(first + callee.registers) * 16);
        self.asm.add_x(X(11), X(11), REGS);
        self.asm.ldr_x(X(14), BRIDGE, offset_of!(Bridge, limit) as u32);
        self.asm.cmp_x(X(11), X(14));
        self.asm.b_if(Cond::Hi, slow);
        // Los que están más allá de los de esta función no se pueden tocar hasta saber que existen.
        for reg in missing.filter(|reg| *reg >= size) {
            self.asm.ldr_b(X(11), REGS, slot(reg));
            self.asm.ldr_x(X(12), REGS, slot(reg) + WIDE_AT);
            self.asm.str_b(XZR, REGS, slot(reg));
            self.drop_old(true);
        }
        let frames = X(8);
        self.asm.ldr_w(X(9), FUEL, 0);
        self.asm.subs_imm_w(X(9), X(9), 1);
        self.asm.b_if(Cond::Ls, slow);
        self.asm.ldr_x(frames, BRIDGE, offset_of!(Bridge, frames) as u32);
        self.asm.ldr_x(X(12), frames, layout.vec[1]);
        self.asm.ldr_x(X(11), frames, layout.vec[2]);
        self.asm.cmp_x(X(12), X(11));
        self.asm.b_if(Cond::Hs, slow);
        self.asm.mov_imm_w(X(11), MAX_FRAMES as i32);
        self.asm.cmp_x(X(12), X(11));
        self.asm.b_if(Cond::Hs, slow);
        self.asm.str_w(X(9), FUEL, 0);
        self.pointer(func, X(15));
        // El marco nuevo, en `x10`, y el de esta función, en `x14`.
        let (new, own) = (X(10), X(14));
        self.asm.ldr_x(X(14), frames, layout.vec[0]);
        self.asm.mov_imm_w(X(11), FRAME as i32);
        self.asm.umaddl(new, X(12), X(11), X(14));
        self.asm.add_imm_x(X(12), X(12), 1);
        self.asm.str_x(X(12), frames, layout.vec[1]);
        self.asm.sub_imm_x(own, new, FRAME);
        macro_rules! at {
            ($field:ident) => {
                offset_of!(Frame, $field) as u32
            };
        }
        self.asm.mov_imm_w(X(9), self.pc as i32 + 1);
        self.asm.str_w(X(9), own, at!(pc));
        self.asm.adr(X(9), resume);
        self.asm.str_x(X(9), own, at!(resume));
        self.asm.ldr_w(X(9), own, at!(base));
        self.asm.adds_imm_w(X(9), X(9), u32::from(first));
        self.asm.str_w(X(9), new, at!(base));
        self.asm.str_w(XZR, new, at!(pc));
        // Con los que faltaban, que ya están puestos: si la función empieza por un bucle, no hay que volver a borrarlos.
        self.asm.mov_imm_w(X(9), i32::from(argc.max(callee.params)));
        self.asm.str_w(X(9), new, at!(argc));
        // Con el registro van las dos marcas, que son falsas.
        self.asm.mov_imm_w(X(9), i32::from(dst));
        self.asm.str_w(X(9), new, at!(dst));
        self.asm.str_b(XZR, new, at!(is_detached));
        for field in [at!(new_target), at!(owner), at!(caller_realm), at!(args), at!(resume)] {
            self.asm.str_x(XZR, new, field);
        }
        self.asm.mov_imm(X(9), callee.code as u64 - 16);
        self.asm.str_x(X(9), new, at!(code));
        self.add_owner_of(X(9));
        self.asm.str_x(X(15), new, at!(function));
        self.add_owner_of(X(15));
        self.asm.ldr_x(ENV, X(15), layout.closure_env);
        self.asm.str_x(ENV, new, at!(env));
        let no_env = self.asm.label();
        self.asm.cbz_x(ENV, no_env);
        self.add_owner_of(ENV);
        self.asm.bind(no_env);
        let this = self.var(first).ty;
        self.asm.ldr_x(X(9), REGS, slot(first));
        self.asm.ldr_x(X(11), REGS, slot(first) + WIDE_AT);
        self.asm.str_x(X(9), new, at!(this));
        self.asm.str_x(X(11), new, at!(this) + WIDE_AT);
        if this.may_own() {
            let is_plain = self.asm.label();
            if this == Ty::Any {
                self.asm.lsl_imm_w(X(9), X(9), 24);
                self.asm.lsr_imm_w(X(9), X(9), 24);
                self.asm.subs_imm_w(X(9), X(9), tag::STRING);
                self.asm.cmp_imm_w(X(9), tag::OBJECT - tag::STRING);
                self.asm.b_if(Cond::Hi, is_plain);
            }
            self.add_owner_of(X(11));
            self.asm.bind(is_plain);
        }
        self.asm.mov_imm_w(X(9), i32::from(first) * 16);
        self.asm.add_x(REGS, REGS, X(9));
        self.asm.mov_imm(X(9), callee.code as u64);
        self.asm.str_x(REGS, BRIDGE, offset_of!(Bridge, regs) as u32);
        self.asm.str_x(ENV, BRIDGE, offset_of!(Bridge, env) as u32);
        self.asm.str_x(X(9), BRIDGE, offset_of!(Bridge, code) as u32);
        self.asm.b_to(callee.start);
        // Por aquí se vuelve, con los registros de JavaScript y el ámbito ya recuperados.
        self.asm.bind(resume);
        self.after_call();
        let state = self.state.clone();
        load_places(&mut self.asm, &state);
        self.asm.bind(back);
        self.slow.push(Slow::Call { from: slow, resume, back, pc: self.pc });
        Flow::Next(self.pc + 1)
    }

    /// Apunta otro dueño de lo que hay detrás de un puntero.
    pub(super) fn add_owner_of(&mut self, pointer: X) {
        self.asm.ldr_x(X(13), pointer, 0);
        self.asm.add_imm_x(X(13), X(13), 1);
        self.asm.str_x(X(13), pointer, 0);
    }

    /// Olvida lo que ha podido cambiar una llamada y lo que ya no se va a usar.
    pub(super) fn after_call(&mut self) {
        self.forget_written();
        let facts = self.input.facts;
        for reg in 0..self.state.0.len() as Reg {
            if !facts.is_live(self.pc + 1, reg) {
                self.state.0[usize::from(reg)] = Var::stored(self.var(reg).ty);
            }
        }
    }

    pub(super) fn call_in_rust(&mut self) -> Flow {
        self.flush();
        let (hop, resume, back) = (self.asm.label(), self.asm.label(), self.asm.label());
        self.asm.adr(X(2), resume);
        self.call_with_pc(call as *const () as usize, self.pc);
        self.asm.cbnz_x(X(0), hop);
        self.asm.bind(back);
        self.after_call();
        self.slow.push(Slow::Hop { from: hop, resume, back, state: self.state.clone() });
        Flow::Next(self.pc + 1)
    }

    /// Termina la función. Lo corriente es volver a otra traducida, y se hace aquí mismo.
    pub(super) fn finish(&mut self, src: Option<Reg>) -> Flow {
        const FRAME: u32 = size_of::<Frame>() as u32;
        /// Con más registros que mirar, que lo haga Rust.
        const MAX_OWNERS: usize = 10;
        let slow = self.asm.label();
        let source = src.map(|reg| (reg, self.var(reg)));
        self.slow.push(Slow::Finish { from: slow, src: source });
        let owners: Vec<Reg> = (0..self.state.0.len() as Reg).filter(|reg| self.var(*reg).ty.may_own()).collect();
        let code = self.input.code;
        if owners.len() > MAX_OWNERS || code.is_async || code.is_generator {
            self.asm.b(slow);
            return Flow::End;
        }
        macro_rules! at {
            ($field:ident) => {
                offset_of!(Frame, $field) as u32
            };
        }
        let layout = self.input.layout;
        // El marco de esta función y el de quien la llamó. Los valores que había en estos registros ya no hacen falta, salvo el que se devuelve.
        let (own, caller) = (X(8), X(17));
        self.asm.ldr_x(X(14), BRIDGE, offset_of!(Bridge, frames) as u32);
        self.asm.ldr_x(X(12), X(14), layout.vec[1]);
        self.asm.ldr_x(X(13), X(14), layout.vec[0]);
        self.asm.sub_imm_x(X(12), X(12), 1);
        self.asm.mov_imm_w(X(11), FRAME as i32);
        self.asm.umaddl(own, X(12), X(11), X(13));
        self.asm.sub_imm_x(caller, own, FRAME);
        // Con el registro del resultado van las marcas de que se entró desde Rust o con `new`.
        self.asm.ldr_w(X(9), own, at!(dst));
        self.asm.lsr_imm_w(X(9), X(9), 16);
        self.asm.cbnz_w(X(9), slow);
        self.asm.ldr_x(X(9), own, at!(owner));
        self.asm.ldr_x(X(10), own, at!(caller_realm));
        self.asm.orr_x(X(9), X(9), X(10));
        // Los argumentos juntos también hay que soltarlos.
        self.asm.ldr_x(X(10), own, at!(args));
        self.asm.orr_x(X(9), X(9), X(10));
        self.asm.cbnz_x(X(9), slow);
        self.asm.ldr_x(X(9), caller, at!(resume));
        self.asm.cbz_x(X(9), slow);
        // La función tiene que seguir viva después: así también lo está su código.
        self.asm.ldr_x(X(10), own, at!(function));
        self.asm.ldr_x(X(11), X(10), 0);
        self.asm.sub_imm_x(X(11), X(11), 1);
        self.asm.cbz_x(X(11), slow);
        let no_env = self.asm.label();
        self.asm.ldr_x(X(15), own, at!(env));
        self.asm.cbz_x(X(15), no_env);
        self.asm.ldr_x(X(16), X(15), 0);
        self.asm.sub_imm_x(X(16), X(16), 1);
        self.asm.cbz_x(X(16), slow);
        self.asm.str_x(X(16), X(15), 0);
        self.asm.bind(no_env);
        self.asm.str_x(X(11), X(10), 0);
        self.asm.str_x(X(12), X(14), layout.vec[1]);
        self.asm.ldr_x(X(10), own, at!(code));
        self.asm.ldr_x(X(11), X(10), 0);
        self.asm.sub_imm_x(X(11), X(11), 1);
        self.asm.str_x(X(11), X(10), 0);
        // El resultado, como las dos palabras de un valor.
        let (own_kept, caller_kept, first, second) = (X(23), X(24), X(25), X(26));
        self.asm.mov_x(X(14), XZR);
        match source {
            Some((reg, var)) => match (var.ty, var.place) {
                (Ty::Int | Ty::Bool, Place::X(_) | Place::Const(_)) => {
                    let x = self.x(reg, X(10));
                    self.asm.mov_w(X(14), x);
                    self.asm.mov_imm_w(X(9), var.ty.tag() as i32);
                    self.asm.add_lsl_x(X(13), X(9), X(14), if var.ty == Ty::Int { 32 } else { 8 });
                }
                (Ty::Number, Place::D(d)) => {
                    self.asm.mov_imm_w(X(13), tag::NUMBER as i32);
                    self.asm.fmov_xd(X(14), D(d));
                }
                _ => {
                    self.asm.ldr_x(X(13), REGS, slot(reg));
                    self.asm.ldr_x(X(14), REGS, slot(reg) + WIDE_AT);
                    // Cambia de dueño: ya no es de este registro.
                    self.asm.str_b(XZR, REGS, slot(reg));
                }
            },
            None => self.asm.mov_x(X(13), XZR),
        }
        self.asm.mov_x(own_kept, own);
        self.asm.mov_x(caller_kept, caller);
        self.asm.mov_x(first, X(13));
        self.asm.mov_x(second, X(14));
        self.asm.ldr_b(X(11), own_kept, at!(this));
        self.asm.ldr_x(X(12), own_kept, at!(this) + WIDE_AT);
        self.drop_old(true);
        for reg in owners {
            if Some(reg) != src {
                self.asm.ldr_b(X(11), REGS, slot(reg));
                self.asm.ldr_x(X(12), REGS, slot(reg) + WIDE_AT);
                self.asm.str_b(XZR, REGS, slot(reg));
                self.drop_old(true);
            }
        }
        self.asm.ldr_w(X(9), own_kept, at!(base));
        self.asm.ldr_w(X(10), caller_kept, at!(base));
        self.asm.sub_w(X(9), X(9), X(10));
        self.asm.lsl_imm_w(X(9), X(9), 4);
        self.asm.sub_x(REGS, REGS, X(9));
        self.asm.ldr_h(X(9), own_kept, at!(dst));
        self.asm.add_uxtw(X(15), REGS, X(9), 4);
        self.asm.ldr_b(X(11), X(15), 0);
        self.asm.ldr_x(X(12), X(15), WIDE_AT);
        self.asm.str_x(first, X(15), 0);
        self.asm.str_x(second, X(15), WIDE_AT);
        self.drop_old(true);
        self.asm.ldr_x(ENV, caller_kept, at!(env));
        self.asm.ldr_x(X(9), caller_kept, at!(code));
        self.asm.add_imm_x(X(9), X(9), 16);
        self.asm.ldr_x(X(10), caller_kept, at!(resume));
        self.asm.str_x(XZR, caller_kept, at!(resume));
        self.asm.str_x(REGS, BRIDGE, offset_of!(Bridge, regs) as u32);
        self.asm.str_x(ENV, BRIDGE, offset_of!(Bridge, env) as u32);
        self.asm.str_x(X(9), BRIDGE, offset_of!(Bridge, code) as u32);
        self.asm.br(X(10));
        Flow::End
    }

    pub(super) fn finish_in_rust(&mut self, src: Option<Reg>) {
        self.asm.mov_x(X(0), BRIDGE);
        self.asm.mov_imm(X(1), src.map_or(SENTINEL, u64::from));
        self.call_rust(finish as *const () as usize);
        self.reload();
        self.asm.br(X(0));
    }

    /// Una comprobación que casi siempre va bien: que un registro no tenga un valor de una clase menor o igual que `limit`, o igual si es un hueco.
    pub(super) fn check(&mut self, op: Op, reg: Reg, bad: u32) -> Flow {
        if self.guesses > 0 {
            return self.perform(op);
        }
        match self.var(reg).ty {
            Ty::Any => {
                let fail = self.fail();
                self.asm.ldr_b(X(9), REGS, slot(reg));
                self.asm.cmp_imm_w(X(9), bad);
                self.asm.b_if(if bad == tag::EMPTY { Cond::Eq } else { Cond::Ls }, fail);
            }
            Ty::Undefined | Ty::Null if bad == tag::NULL => return self.perform(op),
            _ => {}
        }
        Flow::Next(self.pc + 1)
    }
}
