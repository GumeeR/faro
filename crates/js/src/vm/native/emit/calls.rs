//! Llamar a otras funciones y volver de ellas.

use super::*;

impl<'a> Emitter<'a> {
    pub(super) fn call(&mut self, op: Op) -> Step {
        let (dst, func, argc) = match op {
            Op::Call { dst, func, argc } | Op::CallPlain { dst, func, argc } => (dst, func, argc),
            Op::CallForward { .. } => return Ok(self.leave_to(apply as *const () as usize)),
            _ => return Ok(self.call_in_rust()),
        };
        self.call_at(func, argc, dst, matches!(op, Op::CallPlain { .. }))
    }

    /// Llama a lo que hay en `func`. Con `is_plain`, su `this` aún no está puesto.
    fn call_at(&mut self, func: Reg, argc: Reg, dst: Reg, is_plain: bool) -> Step {
        if self.guesses >= MAX_GUESSES {
            return Ok(self.call_in_rust());
        }
        let value = self.peek(func).ok_or(Look)?;
        let Value::Object(function) = value else { return Ok(self.call_in_rust()) };
        if argc > 0 && !is_plain && forwards_as(self.input.ctx, value, Forward::Call) {
            // `f.call(x, a)` es la llamada que empieza un registro más allá: ahí está `f`, con `this` y lo demás detrás.
            let _ = self.object(func)?;
            self.flush();
            self.check_function(func, function);
            return self.call_at(func + 1, argc - 1, dst, false);
        }
        if argc == 2 && !is_plain && forwards_as(self.input.ctx, value, Forward::Apply) {
            return Ok(self.leave_to(apply as *const () as usize));
        }
        if let Some(flow) = self.call_bound(function, func, argc, dst)? {
            return Ok(flow);
        }
        if let Some(native) = native_call(self.input.ctx, function) {
            let _ = self.object(func)?;
            if is_plain {
                self.set_empty(func + 1, Ty::Undefined);
            }
            return Ok(self.call_native(function, native, func, argc, dst));
        }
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
                Ok(self.call_directly(callee, dst, func, argc, is_plain))
            }
        }
    }

    /// Llama a la función de Rust que hay en un registro sin averiguar otra vez qué es.
    fn call_native(&mut self, function: &Object, native: NativeCall, func: Reg, argc: Reg, dst: Reg) -> Flow {
        self.flush();
        let fail = self.fail();
        self.pointer(func, X(1));
        self.invoke(function, native, X(1), (func + 1, argc), dst, fail)
    }

    /// Llama a una función de Rust que está en `found`, después de comprobar que sea la que se espera. Su `this` está en el registro `first`, con `argc`
    /// argumentos detrás.
    fn invoke(
        &mut self,
        function: &Object,
        native: NativeCall,
        found: X,
        (first, argc): (Reg, Reg),
        dst: Reg,
        fail: Label,
    ) -> Flow {
        self.asm.mov_imm(X(9), address(function) as u64);
        self.asm.cmp_x(found, X(9));
        self.asm.b_if(Cond::Ne, fail);
        self.natives.push(function.downgrade());
        self.asm.mov_x(X(1), found);
        self.asm.mov_imm_w(X(9), i32::from(first) * 16);
        self.asm.add_x(X(2), REGS, X(9));
        self.asm.mov_imm(X(3), u64::from(argc) | u64::from(dst) << 16 | (self.pc as u64) << 32);
        self.asm.mov_imm(X(4), native.code as u64);
        self.asm.mov_x(X(0), BRIDGE);
        let invoke = if native.is_host { invoke::<true> as *const () } else { invoke::<false> as *const () };
        self.call_rust(invoke as usize);
        let error = self.error();
        self.asm.cbnz_x(X(0), error);
        self.after_call();
        Flow::Next(self.pc + 1)
    }

    /// Salta a otra función traducida. Es lo mismo que hace `hop` en Rust.
    pub(super) fn call_directly(&mut self, callee: Callee, dst: Reg, func: Reg, argc: Reg, is_plain: bool) -> Flow {
        self.flush();
        let fail = self.fail();
        self.pointer(func, X(15));
        self.check_callee(callee, fail);
        // Desde aquí la función es la que se esperaba. Los argumentos que faltan son `undefined`, y los que sobran no los va a leer
        // nadie, salvo que los guarde.
        let first = func + 1;
        if is_plain {
            self.set_empty(first, Ty::Undefined);
        }
        let size = self.state.0.len() as Reg;
        let missing = first + argc + 1..=first + callee.params;
        for reg in missing.clone().filter(|reg| *reg < size) {
            self.set_empty(reg, Ty::Undefined);
        }
        if !callee.keeps_arguments {
            for reg in first + callee.params + 1..=first + argc {
                self.set_empty(reg, Ty::Undefined);
            }
        }
        let slow = self.asm.label();
        self.check_room(first + callee.registers, slow);
        // Los que están más allá de los de esta función no se pueden tocar hasta saber que existen.
        for reg in missing.filter(|reg| *reg >= size) {
            self.asm.ldr_b(X(11), REGS, slot(reg));
            self.asm.ldr_x(X(12), REGS, slot(reg) + WIDE_AT);
            self.asm.str_b(XZR, REGS, slot(reg));
            self.drop_old(true);
        }
        self.pointer(func, X(15));
        let this = self.var(first).ty;
        let in_rust = call as *const () as usize;
        self.pass_to(callee, &Site { first, argc, dst, this, in_rust, is_setter: false }, slow)
    }

    /// Comprueba que la función de `x15` sea la que se espera.
    fn check_callee(&mut self, callee: Callee, fail: Label) {
        let layout = self.input.layout;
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
    }

    /// Comprueba que en la pila quepan `size` registros, contando desde el primero de esta función.
    fn check_room(&mut self, size: Reg, slow: Label) {
        self.asm.mov_imm_w(X(11), i32::from(size) * 16);
        self.asm.add_x(X(11), X(11), REGS);
        self.asm.ldr_x(X(14), BRIDGE, offset_of!(Bridge, limit) as u32);
        self.asm.cmp_x(X(11), X(14));
        self.asm.b_if(Cond::Hi, slow);
    }

    /// Apila el marco de la función de `x15`, que ya está comprobada y con sitio para sus registros, y salta a ella. Si no cabe otro marco o toca hacer algún
    /// control, sale por `slow`.
    fn pass_to(&mut self, callee: Callee, site: &Site, slow: Label) -> Flow {
        const FRAME: u32 = size_of::<Frame>() as u32;
        let layout = self.input.layout;
        let &Site { first, argc, dst, this, in_rust, is_setter } = site;
        let (resume, back) = (self.asm.label(), self.asm.label());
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
        // Lo que hay detrás del registro no es de nadie.
        self.asm.mov_imm_w(X(9), i32::from(dst));
        self.asm.str_w(X(9), new, at!(dst));
        // Las cuatro marcas de una vez.
        if is_setter {
            self.asm.mov_imm_w(X(9), 1);
            self.asm.str_w(XZR, new, at!(is_entry));
            self.asm.str_b(X(9), new, at!(is_setter));
        } else {
            self.asm.str_w(XZR, new, at!(is_entry));
        }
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
        if callee.keeps_arguments {
            self.asm.mov_x(X(0), BRIDGE);
            self.asm.mov_imm_w(X(1), i32::from(argc));
            self.asm.mov_imm_w(X(2), i32::from(callee.params));
            self.call_rust(keep_arguments as *const () as usize);
        }
        self.asm.b_to(callee.start);
        // Por aquí se vuelve, con los registros de JavaScript y el ámbito ya recuperados.
        self.asm.bind(resume);
        self.after_call();
        let state = self.state.clone();
        load_places(&mut self.asm, &state);
        self.asm.bind(back);
        self.slow.push(Slow::Call { from: slow, resume, back, pc: self.pc, in_rust });
        Flow::Next(self.pc + 1)
    }

    /// Lee o escribe una propiedad de `object` que tiene funciones para eso. Está en el puesto `at`, suyo o de `holder`, del que hereda.
    pub(super) fn call_accessor(&mut self, access: Access, object: &Object, holder: Option<Object>, at: usize) -> Step {
        let Access { object: reg, src, dst } = access;
        let function = match holder.as_ref().unwrap_or(object).props().borrow().slots.get(at) {
            Some(Slot::Accessor(pair)) if src.is_some() => pair.set.clone(),
            Some(Slot::Accessor(pair)) => pair.get.clone(),
            _ => None,
        };
        let Some(function) = function else { return Ok(self.access()) };
        let first = self.state.0.len() as Reg;
        let argc = Reg::from(src.is_some());
        // Lo que se asigna tendría que ir detrás del objeto, y solo por casualidad está ahí.
        let native = native_call(self.input.ctx, &function).filter(|_| src.is_none());
        let callee = match reach(self.input.ctx, &function) {
            _ if native.is_some() => None,
            Reach::NotYet => {
                let label = self.stub(Why::Later, self.pc);
                self.asm.b(label);
                return Ok(Flow::End);
            }
            Reach::Direct(callee)
                if callee.params >= argc
                    && !callee.keeps_arguments
                    && usize::from(first + callee.params + 1) * 16 <= FAR =>
            {
                Some(callee)
            }
            Reach::Direct(_) | Reach::Never => return Ok(self.access()),
        };
        self.flush();
        // Mientras no cambien sus prototipos, quien tenga esta forma llega a este objeto. La función sí puede ser otra.
        let fail = if let Some(holder) = &holder {
            let fail = self.check_lineage(reg, object);
            self.asm.mov_imm(X(15), address(holder) as u64);
            fail
        } else {
            let fail = self.fail();
            self.pointer(reg, X(15));
            self.check_shape(object.cacheable_shape_id(), fail);
            fail
        };
        self.object_slots(at, fail);
        let offset = self.reach(X(14), at * 16);
        self.asm.ldr_x(X(14), X(14), offset + WIDE_AT);
        let layout = self.input.layout;
        self.asm.ldr_x(X(15), X(14), if src.is_some() { layout.setter } else { layout.getter });
        if let Some(native) = native {
            return Ok(self.invoke(&function, native, X(15), (reg, 0), dst, fail));
        }
        let Some(callee) = callee else { unreachable!("es de Rust o de JavaScript") };
        self.asm.cbz_x(X(15), fail);
        self.check_callee(callee, fail);
        if let Kind::Closure(closure) = &*function.kind() {
            self.callees.push(Rc::downgrade(&closure.template));
        }
        let values = [Some(Source::Register(reg)), src.map(Source::Register)];
        let in_rust = super::access as *const () as usize;
        Ok(self.call_beyond(callee, values.into_iter().flatten(), dst, in_rust, src.is_some()))
    }

    /// Llama a la función de `x15`, ya comprobada, con unos valores que no están seguidos: se colocan detrás de los registros de esta función. El primero es
    /// `this`.
    fn call_beyond<'v>(
        &mut self,
        callee: Callee,
        values: impl Iterator<Item = Source<'v>>,
        dst: Reg,
        in_rust: usize,
        is_setter: bool,
    ) -> Flow {
        let first = self.state.0.len() as Reg;
        let slow = self.asm.label();
        self.check_room(first + callee.registers, slow);
        // Si donde van a ir quedara algo por soltar, que lo haga Rust.
        for reg in first..=first + callee.params {
            self.asm.ldr_b(X(11), REGS, slot(reg));
            self.asm.subs_imm_w(X(13), X(11), tag::STRING);
            self.asm.cmp_imm_w(X(13), tag::OBJECT - tag::STRING);
            self.asm.b_if(Cond::Ls, slow);
        }
        let (mut to, mut this) = (first, Ty::Any);
        // Los que sobran no los va a leer nadie.
        for value in values.take(usize::from(callee.params) + 1) {
            let ty = match value {
                Source::Register(from) => {
                    self.load_pair(REGS, slot(from));
                    self.var(from).ty
                }
                Source::Fixed(value) => {
                    self.asm.mov_imm(X(14), std::ptr::from_ref(value).addr() as u64);
                    self.load_pair(X(14), 0);
                    Ty::of(value)
                }
            };
            self.asm.str_x(X(9), REGS, slot(to));
            self.asm.str_x(X(10), REGS, slot(to) + WIDE_AT);
            if ty.may_own() {
                self.add_owner(ty == Ty::Any);
            }
            if to == first {
                this = ty;
            }
            to += 1;
        }
        let argc = to - first - 1;
        for reg in to..=first + callee.params {
            self.asm.str_b(XZR, REGS, slot(reg));
        }
        self.pass_to(callee, &Site { first, argc, dst, this, in_rust, is_setter }, slow)
    }

    /// Llama a una función atada sin pasar por ella. `None` si tiene que hacerlo Rust.
    fn call_bound(&mut self, function: &Object, func: Reg, argc: Reg, dst: Reg) -> Step<Option<Flow>> {
        let kind = function.kind();
        let Kind::Native(NativeFunction { code: NativeCode::Bound(bound), .. }) = &*kind else { return Ok(None) };
        let size = self.state.0.len() as Reg;
        let callee = match reach(self.input.ctx, &bound.target) {
            Reach::Direct(callee) if !callee.keeps_arguments && usize::from(size + callee.params + 1) * 16 <= FAR => {
                callee
            }
            Reach::NotYet => {
                let label = self.stub(Why::Later, self.pc);
                self.asm.b(label);
                return Ok(Some(Flow::End));
            }
            _ => return Ok(None),
        };
        let _ = self.object(func)?;
        self.flush();
        self.check_function(func, function);
        // Lo que lleva una función atada no cambia nunca, y vive tanto como ella.
        self.asm.mov_imm(X(15), address(&bound.target) as u64);
        if let Kind::Closure(closure) = &*bound.target.kind() {
            self.callees.push(Rc::downgrade(&closure.template));
        }
        let fixed = std::iter::once(&bound.this).chain(bound.args.iter()).map(Source::Fixed);
        let given = (func + 2..func + 2 + argc).map(Source::Register);
        let in_rust = call as *const () as usize;
        Ok(Some(self.call_beyond(callee, fixed.chain(given), dst, in_rust, false)))
    }

    /// Comprueba que en un registro esté precisamente esa función, y evita que otra cosa ocupe su sitio en la memoria.
    fn check_function(&mut self, func: Reg, function: &Object) {
        let fail = self.fail();
        self.pointer(func, X(15));
        self.asm.mov_imm(X(9), address(function) as u64);
        self.asm.cmp_x(X(15), X(9));
        self.asm.b_if(Cond::Ne, fail);
        self.natives.push(function.downgrade());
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
        self.leave_to(call as *const () as usize)
    }

    /// Deja que Rust lea o escriba una propiedad con nombre, que puede ser llamar a una función.
    pub(super) fn access(&mut self) -> Flow {
        self.leave_to(access as *const () as usize)
    }

    /// Deja la instrucción a una función de Rust que puede pasar a otra de JavaScript.
    fn leave_to(&mut self, function: usize) -> Flow {
        self.flush();
        let (hop, resume, back) = (self.asm.label(), self.asm.label(), self.asm.label());
        self.asm.adr(X(2), resume);
        self.call_with_pc(function, self.pc);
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
        // Se entró desde Rust, con `new` o para escribir una propiedad: cada cosa termina a su manera.
        self.asm.ldr_w(X(9), own, at!(is_entry));
        self.asm.cbnz_w(X(9), slow);
        self.asm.ldr_x(X(9), own, at!(owner));
        self.asm.ldr_x(X(10), own, at!(caller_realm));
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
        if code.needs_arguments {
            self.asm.add_imm_x(X(0), own_kept, at!(args));
            self.call_rust(release_arguments as *const () as usize);
        }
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
