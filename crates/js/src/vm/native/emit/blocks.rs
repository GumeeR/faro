//! Salidas del código traducido y paso de un bloque a otro.

use super::*;

impl Emitter<'_> {
    pub(super) fn stub(&mut self, why: Why, pc: usize) -> Label {
        let label = self.asm.label();
        let state = self.state.clone();
        self.stubs.push(Stub { why, pc, state, label, site: None });
        label
    }

    /// Adónde ir si lo que se sabe de los prototipos ya no es cierto. Nunca volverá a serlo, así que lo que empieza en `site` se cambiará entero por otro: de ahí
    /// a la comprobación no puede haber nada que cambie lo que se sabe de los registros.
    pub(super) fn stale(&mut self, site: Label) -> Label {
        let why = if self.renewals < MAX_RENEWALS && self.input.can_renew {
            Why::Stale(self.guesses, self.renewals + 1)
        } else {
            Why::Guess(MAX_GUESSES + 1)
        };
        let (label, state) = (self.asm.label(), self.state.clone());
        self.stubs.push(Stub { why, pc: self.pc, state, label, site: Some(site) });
        label
    }

    /// Adónde ir si los valores no son como se esperaba.
    pub(super) fn fail(&mut self) -> Label {
        let why = Why::Guess(self.guesses + 1);
        // Una instrucción hace varias comprobaciones, y desde todas se sale igual si entre una y otra no se ha movido nada.
        let is_same = |stub: &&Stub| {
            (stub.why, stub.pc) == (why, self.pc) && stub.site.is_none() && stub.state.still_describes(&self.state)
        };
        // La última puede ser la de los prototipos.
        if let Some(known) = self.stubs.iter().rev().take(2).find(is_same) {
            return known.label;
        }
        self.stub(why, self.pc)
    }

    pub(super) fn too_wide(&mut self) -> Label {
        self.stub(Why::Wide, self.pc)
    }

    pub(super) fn look(&mut self) {
        let label = self.stub(Why::Look, self.pc);
        self.asm.b(label);
    }

    pub(super) fn interpret(&mut self) -> Flow {
        let label = self.stub(Why::Interpret, self.pc);
        self.asm.b(label);
        Flow::End
    }

    pub(super) fn error(&mut self) -> Label {
        let asm = &mut self.asm;
        *self.error.get_or_insert_with(|| asm.label())
    }

    /// Escribe todo lo que se había dejado para el final.
    pub(super) fn close(&mut self) {
        while let Some(edge) = self.edges.pop() {
            self.asm.bind(edge.label);
            self.state = edge.state;
            let from = self.pc;
            if edge.is_back {
                self.tick(from);
            }
            self.pc = edge.to;
            self.go();
            self.pc = from;
        }
        for slow in std::mem::take(&mut self.slow) {
            match slow {
                Slow::Release { from, back } => {
                    self.asm.bind(from);
                    self.asm.mov_x(X(0), X(11));
                    self.asm.mov_x(X(1), X(12));
                    self.call_rust(release as *const () as usize);
                    self.asm.b(back);
                }
                Slow::Checkpoint { from, back, pc } => {
                    self.asm.bind(from);
                    self.call_with_pc(checkpoint as *const () as usize, pc);
                    let error = self.error();
                    self.asm.cbnz_x(X(0), error);
                    self.asm.b(back);
                }
                Slow::Hop { from, resume, back, state } => {
                    self.asm.bind(from);
                    self.reload();
                    self.asm.br(X(0));
                    // Quien vuelve ya ha recuperado los registros de JavaScript y el ámbito.
                    self.asm.bind(resume);
                    load_places(&mut self.asm, &state);
                    self.asm.b(back);
                }
                Slow::Call { from, resume, back, pc, in_rust } => {
                    self.asm.bind(from);
                    self.asm.adr(X(2), resume);
                    self.call_with_pc(in_rust, pc);
                    self.asm.cbz_x(X(0), back);
                    self.reload();
                    self.asm.br(X(0));
                }
                Slow::Finish { from, src } => {
                    self.asm.bind(from);
                    if let Some((reg, var)) = src
                        && var.dirty
                    {
                        self.save(reg, var);
                    }
                    self.finish_in_rust(src.map(|(reg, _)| reg));
                }
            }
        }
        for at in 0..self.stubs.len() {
            let (label, pc) = (self.stubs[at].label, self.stubs[at].pc);
            self.asm.bind(label);
            let state = self.stubs[at].state.clone();
            for (reg, var) in (0..).zip(&state.0) {
                if var.dirty && self.input.facts.is_live(pc, reg) {
                    self.save(reg, *var);
                }
            }
            self.asm.mov_imm_w(X(0), (self.input.first_stub + at) as i32);
            self.asm.b_to(self.input.stub_exit);
        }
        if let Some(error) = self.error {
            self.asm.bind(error);
            self.asm.b_to(self.input.exits.error);
        }
    }

    /// Vuelve a leer lo que cambia al pasar de una función a otra.
    pub(super) fn reload(&mut self) {
        self.asm.ldr_x(REGS, BRIDGE, offset_of!(Bridge, regs) as u32);
        self.asm.ldr_x(ENV, BRIDGE, offset_of!(Bridge, env) as u32);
    }

    /// Cuenta una vuelta.
    pub(super) fn tick(&mut self, pc: usize) {
        let (from, back) = (self.asm.label(), self.asm.label());
        self.asm.ldr_w(X(9), FUEL, 0);
        self.asm.subs_imm_w(X(9), X(9), 1);
        self.asm.b_if(Cond::Ls, from);
        self.asm.str_w(X(9), FUEL, 0);
        self.asm.bind(back);
        self.slow.push(Slow::Checkpoint { from, back, pc });
    }

    pub(super) fn versions_at(&self, pc: usize) -> impl Iterator<Item = (&State, Target)> {
        let old = self.input.versions.iter().filter(move |v| v.pc == pc).map(|v| (&v.state, Target::Outside(v.at)));
        let new = self.versions.iter().filter(move |v| v.0 == pc).map(|v| (&v.1, Target::Here(v.2)));
        old.chain(new)
    }

    /// La versión a la que menos cuesta pasar, y lo que cuesta.
    pub(super) fn best(&self) -> Option<(State, Target, u32)> {
        let facts = self.input.facts;
        self.versions_at(self.pc)
            .filter_map(|(state, target)| {
                let cost = self.state.distance(state, |reg| facts.is_live(self.pc, reg))?;
                Some((state, target, cost))
            })
            .min_by_key(|(_, _, cost)| *cost)
            .map(|(state, target, cost)| (state.clone(), target, cost))
    }

    /// Salta a la instrucción actual, si ya está traducida para lo que se sabe. Si no, deja una salida.
    pub(super) fn go(&mut self) {
        let count = self.versions_at(self.pc).count();
        if let Some((state, target, cost)) = self.best()
            && (cost == 0 || count >= MAX_VERSIONS)
        {
            self.pass(&state, target);
            return;
        }
        let label = self.stub(Why::Enter, self.pc);
        self.asm.b(label);
    }

    /// Empieza un bloque al que se puede llegar desde varios sitios. Verdadero si ya estaba traducido y se ha saltado a él.
    pub(super) fn enter_block(&mut self) -> bool {
        let count = self.versions_at(self.pc).count();
        if let Some((state, target, cost)) = self.best()
            && (cost == 0 || count >= MAX_VERSIONS)
        {
            self.pass(&state, target);
            return true;
        }
        self.forget_dead();
        self.pins.clear();
        if count >= MAX_VERSIONS {
            self.flush();
            self.state = State::unknown(self.state.0.len());
        } else {
            self.settle();
        }
        let label = self.asm.label();
        self.asm.bind(label);
        self.versions.push((self.pc, self.state.clone(), label));
        false
    }

    /// Deja los valores donde convenga que estén al empezar un bloque.
    pub(super) fn settle(&mut self) {
        let is_loop = self.input.facts.is_loop(self.pc);
        for reg in 0..self.state.0.len() as Reg {
            let var = self.var(reg);
            if !self.is_live(reg) || !var.ty.is_plain() {
                continue;
            }
            match var.place {
                // Un número conocido al entrar no lo será a la vuelta.
                Place::Const(n) => match self.free(INTS, Place::X) {
                    Some(place @ Place::X(x)) => {
                        self.asm.mov_imm_w(X(x), n);
                        self.state.0[usize::from(reg)].place = place;
                    }
                    _ => {
                        self.save(reg, var);
                        self.state.0[usize::from(reg)] = Var::stored(var.ty);
                    }
                },
                Place::Memory if is_loop => {
                    let free =
                        if var.ty == Ty::Number { self.free(FLOATS, Place::D) } else { self.free(INTS, Place::X) };
                    if let Some(place) = free {
                        self.state.0[usize::from(reg)].place = place;
                        load_place(&mut self.asm, reg, self.state.0[usize::from(reg)]);
                    }
                }
                _ => {}
            }
        }
        if is_loop {
            // Lo que se cambie en el bucle no hace falta guardarlo en cada vuelta: ya se hará al salir.
            for var in &mut self.state.0 {
                var.dirty |= matches!(var.place, Place::X(_) | Place::D(_));
            }
        }
    }

    /// Pone cada cosa donde la espera una versión y salta a ella.
    pub(super) fn pass(&mut self, to: &State, target: Target) {
        let from = self.state.clone();
        let live: Vec<Reg> = (0..from.0.len() as Reg).filter(|reg| self.is_live(*reg)).collect();
        for reg in 0..from.0.len() as Reg {
            let (a, b) = (from.0[usize::from(reg)], to.0[usize::from(reg)]);
            if !self.is_live(reg) {
                if b.ty != Ty::Any && a.ty != b.ty {
                    self.set_tag(reg, b.ty);
                }
                continue;
            }
            let stays = b.dirty && a.ty == b.ty;
            if a.dirty && !stays && !(a.ty == Ty::Int && b.ty == Ty::Number) {
                self.save(reg, a);
            }
        }
        let mut floats = Vec::new();
        let mut ints = Vec::new();
        let mut wider = Vec::new();
        for reg in &live {
            let (a, b) = (from.0[usize::from(*reg)], to.0[usize::from(*reg)]);
            match (a.place, b.place) {
                (Place::D(a), Place::D(b)) => floats.push((a, b)),
                (Place::X(a), Place::X(b)) => ints.push((a, b)),
                _ => {}
            }
            if a.ty == Ty::Int && b.ty == Ty::Number {
                wider.push((*reg, a, b));
            }
        }
        shuffle(floats, |to, from| self.asm.fmov_d(D(to.unwrap_or(7)), D(from.unwrap_or(7))));
        for (reg, a, b) in wider {
            self.set_tag(reg, Ty::Number);
            let x = match a.place {
                Place::X(x) => X(x),
                Place::Const(n) => {
                    self.asm.mov_imm_w(X(9), n);
                    X(9)
                }
                _ => {
                    self.asm.ldr_w(X(9), REGS, slot(reg) + INT_AT);
                    X(9)
                }
            };
            let d = if let Place::D(d) = b.place { D(d) } else { D(0) };
            self.asm.scvtf_w(d, x);
            if b.place == Place::Memory || !b.dirty {
                self.asm.str_d(d, REGS, slot(reg) + WIDE_AT);
            }
        }
        shuffle(ints, |to, from| self.asm.mov_x(X(to.unwrap_or(9)), X(from.unwrap_or(9))));
        for reg in live {
            let (a, b) = (from.0[usize::from(reg)], to.0[usize::from(reg)]);
            if a.ty != b.ty {
                continue;
            }
            match (a.place, b.place) {
                (Place::Memory, Place::X(_) | Place::D(_)) => load_place(&mut self.asm, reg, b),
                (Place::Const(n), Place::X(x)) => self.asm.mov_imm_w(X(x), n),
                _ => {}
            }
        }
        match target {
            Target::Here(label) => self.asm.b(label),
            Target::Outside(at) => self.asm.b_to(at),
        }
    }
}
