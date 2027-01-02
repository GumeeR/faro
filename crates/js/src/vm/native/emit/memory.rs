//! Copiar valores, variables, propiedades y elementos.

use super::*;

impl<'a> Emitter<'a> {
    pub(super) fn copy(&mut self, dst: Reg, src: Reg) -> Flow {
        if dst == src {
            return Flow::Next(self.pc + 1);
        }
        let var = self.var(src);
        let seen = self.seen[usize::from(src)];
        match var.ty {
            Ty::Int if matches!(var.place, Place::Const(_)) => {
                self.claim(dst, Ty::Int);
                self.set_var(dst, Var { dirty: true, ..var });
            }
            Ty::Int | Ty::Bool => {
                let x = self.x(src, X(14));
                self.set_x(dst, x, var.ty);
            }
            Ty::Number => {
                let d = self.d(src, D(2));
                self.set_d(dst, d);
            }
            Ty::Undefined | Ty::Null => self.set_empty(dst, var.ty),
            Ty::Any | Ty::Text | Ty::Object => {
                self.load_pair(REGS, slot(src));
                self.add_owner(var.ty == Ty::Any);
                self.set_words(dst, var.ty);
            }
        }
        self.seen[usize::from(dst)] = seen;
        Flow::Next(self.pc + 1)
    }

    /// Lleva a un registro el valor que hay en `base + offset`, comprobando que sea de la clase `ty`. Si es `Any` vale cualquiera, menos un hueco o unas
    /// funciones de acceso. `base` tiene que ser `x14` o `x15`.
    pub(super) fn load(&mut self, dst: Reg, base: X, offset: u32, ty: Ty) {
        let fail = self.fail();
        self.asm.ldr_b(X(9), base, offset);
        if ty == Ty::Any {
            self.asm.cmp_imm_w(X(9), tag::EMPTY);
            self.asm.b_if(Cond::Hs, fail);
            self.load_pair(base, offset);
            self.add_owner(true);
            self.set_words(dst, Ty::Any);
            return;
        }
        self.asm.cmp_imm_w(X(9), ty.tag());
        self.asm.b_if(Cond::Ne, fail);
        match ty {
            Ty::Int => {
                self.asm.ldr_w(X(14), base, offset + INT_AT);
                self.set_x(dst, X(14), ty);
            }
            Ty::Bool => {
                self.asm.ldr_b(X(14), base, offset + BOOL_AT);
                self.set_x(dst, X(14), ty);
            }
            Ty::Number => {
                self.asm.ldr_d(D(2), base, offset + WIDE_AT);
                self.set_d(dst, D(2));
            }
            Ty::Undefined | Ty::Null => self.set_empty(dst, ty),
            Ty::Text | Ty::Object | Ty::Any => {
                self.load_pair(base, offset);
                self.add_owner(false);
                self.set_words(dst, ty);
            }
        }
    }

    /// Escribe un registro en `base + offset`, donde había otro valor. `base` tiene que ser `x14` o `x15`.
    pub(super) fn store(&mut self, src: Reg, base: X, offset: u32) {
        let var = self.var(src);
        match var.ty {
            Ty::Int | Ty::Bool => {
                let x = self.x(src, X(10));
                self.asm.ldr_b(X(11), base, offset);
                self.asm.ldr_x(X(12), base, offset + WIDE_AT);
                self.asm.mov_imm_w(X(9), var.ty.tag() as i32);
                self.asm.str_b(X(9), base, offset);
                if var.ty == Ty::Int {
                    self.asm.str_w(x, base, offset + INT_AT);
                } else {
                    self.asm.str_b(x, base, offset + BOOL_AT);
                }
            }
            Ty::Number => {
                let d = self.d(src, D(2));
                self.asm.ldr_b(X(11), base, offset);
                self.asm.ldr_x(X(12), base, offset + WIDE_AT);
                self.asm.mov_imm_w(X(9), tag::NUMBER as i32);
                self.asm.str_b(X(9), base, offset);
                self.asm.str_d(d, base, offset + WIDE_AT);
            }
            Ty::Undefined | Ty::Null => {
                self.asm.ldr_b(X(11), base, offset);
                self.asm.ldr_x(X(12), base, offset + WIDE_AT);
                self.asm.mov_imm_w(X(9), var.ty.tag() as i32);
                self.asm.str_b(X(9), base, offset);
            }
            Ty::Any | Ty::Text | Ty::Object => {
                self.load_pair(REGS, slot(src));
                self.add_owner(var.ty == Ty::Any);
                self.asm.ldr_b(X(11), base, offset);
                self.asm.ldr_x(X(12), base, offset + WIDE_AT);
                self.asm.str_x(X(9), base, offset);
                self.asm.str_x(X(10), base, offset + WIDE_AT);
            }
        }
        self.drop_old(true);
    }

    /// La clase que se va a esperar de un valor que está en un objeto: la que tiene ahora, o cualquiera si ya se ha probado bastante.
    pub(super) fn guess(&self, value: &Value) -> Ty {
        if self.guesses >= MAX_GUESSES { Ty::Any } else { Ty::of(value) }
    }

    /// Verdadero si ya no compensa hacer nada especial.
    pub(super) fn gives_up(&self) -> bool {
        self.guesses > MAX_GUESSES
    }

    /// Deja en `x14` la lista de variables del ámbito que está `depth` niveles por encima.
    pub(super) fn env_slots(&mut self, depth: u16) {
        let mut from = ENV;
        for _ in 0..depth {
            self.asm.ldr_x(X(14), from, self.input.layout.env_parent);
            from = X(14);
        }
        self.asm.ldr_x(X(14), from, self.input.layout.env_slots);
    }

    pub(super) fn get_env(&mut self, op: Op, dst: Reg, depth: u16, index: u16) -> Step {
        if self.gives_up() || depth > 12 {
            return Ok(self.perform(op));
        }
        if !self.env_seen {
            return Err(Look);
        }
        let ctx = self.input.ctx;
        let env = ctx.frames.last().and_then(|frame| frame.env.as_ref()).ok_or(Look)?;
        let ty = match env.up(depth).initialized(usize::from(index)) {
            Some(value) => self.guess(&value),
            None => return Ok(self.perform(op)),
        };
        self.env_slots(depth);
        let offset = self.reach(X(14), usize::from(index) * 16);
        self.load(dst, X(14), offset, ty);
        Ok(Flow::Next(self.pc + 1))
    }

    pub(super) fn set_env(&mut self, op: Op, src: Reg, depth: u16, index: u16, is_init: bool) -> Flow {
        if self.guesses > 0 || depth > 12 {
            return self.perform(op);
        }
        self.env_slots(depth);
        let offset = self.reach(X(14), usize::from(index) * 16);
        if !is_init {
            let fail = self.fail();
            self.asm.ldr_b(X(9), X(14), offset);
            self.asm.cmp_imm_w(X(9), tag::EMPTY);
            self.asm.b_if(Cond::Eq, fail);
        }
        self.store(src, X(14), offset);
        Flow::Next(self.pc + 1)
    }

    pub(super) fn get_global(&mut self, op: Op, dst: Reg, cache: &PropCache) -> Step {
        let state = cache.state.get();
        if self.gives_up() {
            return Ok(self.perform(op));
        }
        let ctx = self.input.ctx;
        let realm = ctx.current_realm();
        if state.kind == CacheKind::Lexical && state.epoch == u64::from(realm.id()) {
            let lexicals = realm.lexicals();
            let all = lexicals.borrow();
            let offset = state.slot as usize * LEXICAL_SIZE + self.input.layout.lexical_value as usize;
            let Some((value, _)) = all.get(state.slot).filter(|(value, _)| !value.is_empty_marker()) else {
                return Ok(self.perform(op));
            };
            let ty = self.guess(value);
            self.asm.mov_imm(X(14), std::ptr::from_ref(lexicals).addr() as u64);
            self.asm.ldr_x(X(14), X(14), self.input.layout.lexicals);
            let offset = self.reach(X(14), offset);
            self.load(dst, X(14), offset, ty);
            return Ok(Flow::Next(self.pc + 1));
        }
        let global = realm.global();
        if state.kind != CacheKind::Own || state.shape != global.shape_id() || state.slot as usize * 16 > FAR * 4 {
            return Ok(self.perform(op));
        }
        self.asm.mov_imm(X(15), address(global) as u64);
        Ok(self.load_slot(dst, global, state.slot as usize, Some(state.shape)))
    }

    /// Acerca `base` a lo que está en `base + offset`, y devuelve la distancia que queda.
    pub(super) fn reach(&mut self, base: X, offset: usize) -> u32 {
        if offset <= FAR {
            return offset as u32;
        }
        let far = offset & !0xfff;
        self.asm.mov_imm(X(13), far as u64);
        self.asm.add_x(base, base, X(13));
        // Lo que queda llega hasta donde alcanza una lectura: todo está en múltiplos de 16.
        (offset - far) as u32
    }

    /// Comprueba que el objeto de `x15` tenga una forma.
    pub(super) fn check_shape(&mut self, shape: u64, fail: Label) {
        self.asm.ldr_x(X(9), X(15), self.input.layout.shape);
        self.asm.mov_imm(X(10), shape);
        self.asm.cmp_x(X(9), X(10));
        self.asm.b_if(Cond::Ne, fail);
    }

    /// Deja en `x15` el objeto de un registro, después de comprobar que tenga la forma de `object` y que sus prototipos sigan como ahora.
    pub(super) fn check_lineage(&mut self, reg: Reg, object: &Object) -> Label {
        let site = self.asm.label();
        self.asm.bind(site);
        let proto = object.raw_proto();
        let stale = proto.is_some().then(|| self.stale(site));
        let fail = self.fail();
        self.pointer(reg, X(15));
        self.check_shape(object.cacheable_shape_id(), fail);
        if let (Some(proto), Some(stale)) = (proto, stale) {
            // Quien tiene esta forma tiene este prototipo, y lo mantiene vivo.
            self.asm.mov_imm(X(9), proto.watched_place().addr() as u64);
            self.asm.ldr_x(X(9), X(9), 0);
            self.asm.mov_imm(X(10), proto.changed_at());
            self.asm.cmp_x(X(9), X(10));
            self.asm.b_if(Cond::Ne, stale);
        }
        fail
    }

    /// Deja en `x14` la lista de propiedades del objeto de `x15`, después de comprobar que tiene la número `index`.
    pub(super) fn object_slots(&mut self, index: usize, fail: Label) {
        // Una función que aún no ha creado sus propiedades tiene la forma pero no los huecos.
        self.asm.ldr_x(X(9), X(15), self.input.layout.slots_len);
        self.asm.mov_imm(X(10), index as u64);
        self.asm.cmp_x(X(9), X(10));
        self.asm.b_if(Cond::Ls, fail);
        self.asm.ldr_x(X(14), X(15), self.input.layout.slots);
    }

    /// Lee la propiedad `index` del objeto que está en `x15`, que ahora es `object`.
    pub(super) fn load_slot(&mut self, dst: Reg, object: &Object, index: usize, shape: Option<u64>) -> Flow {
        let ty = match object.props().borrow().slots.get(index) {
            Some(Slot::Data(value)) => self.guess(value),
            _ => {
                return match self.input.code.ops[self.pc] {
                    op @ Op::GetGlobal { .. } => self.perform(op),
                    _ => self.access(),
                };
            }
        };
        let fail = self.fail();
        if let Some(shape) = shape {
            self.check_shape(shape, fail);
        }
        self.object_slots(index, fail);
        let offset = self.reach(X(14), index * 16);
        self.load(dst, X(14), offset, ty);
        Flow::Next(self.pc + 1)
    }

    /// Busca una propiedad sin ejecutar nada. Da también el objeto en el que está, si no es el primero.
    pub(super) fn find(&self, object: &Object, cache: &PropCache) -> Option<(Found, Option<Object>)> {
        let key = &cache.key;
        if key.is_numeric() {
            return None;
        }
        let mut holder = object.clone();
        let mut hops = 0;
        loop {
            let is_length = holder.is_array() && *key == self.input.ctx.names_ref().length;
            if holder.has_any_flag(Flags::UNCACHEABLE) || is_length || holder.hides(key) {
                return None;
            }
            if let Some((at, attrs)) = holder.find_own(key) {
                if attrs.is_accessor() {
                    return Some((Found::Accessor(at), (hops > 0).then_some(holder)));
                }
                if hops == 0 {
                    return Some((Found::Own(at), None));
                }
                return Some((Found::Inherited(address(&holder), at), Some(holder)));
            }
            hops += 1;
            let Some(proto) = holder.raw_proto() else { return Some((Found::Absent, None)) };
            holder = proto;
        }
    }

    /// El objeto que hay ahora en un registro, después de comprobar que los siguientes también lo sean. `None` si no lo es o hay que tratar todo igual.
    pub(super) fn object(&mut self, reg: Reg) -> Step<Option<&'a Object>> {
        if self.gives_up() {
            return Ok(None);
        }
        let Value::Object(object) = self.peek(reg).ok_or(Look)? else { return Ok(None) };
        if self.var(reg).ty == Ty::Any {
            let fail = self.fail();
            self.asm.ldr_b(X(9), REGS, slot(reg));
            self.asm.cmp_imm_w(X(9), tag::OBJECT);
            self.asm.b_if(Cond::Ne, fail);
            self.state.0[usize::from(reg)].ty = Ty::Object;
        }
        Ok(Some(object))
    }

    pub(super) fn get_prop(&mut self, dst: Reg, reg: Reg, cache: &PropCache) -> Step {
        let Some(object) = self.object(reg)? else { return Ok(self.access()) };
        let Some((found, holder)) = self.find(object, cache) else { return Ok(self.access()) };
        match (found, holder) {
            (Found::Own(at), _) if at * 16 <= FAR * 4 => {
                self.pointer(reg, X(15));
                Ok(self.load_slot(dst, object, at, Some(object.cacheable_shape_id())))
            }
            (Found::Inherited(place, at), Some(holder)) if at * 16 <= FAR * 4 => {
                self.check_lineage(reg, object);
                // Mientras no cambien sus prototipos, quien tenga esta forma llega a este objeto y lo mantiene vivo.
                self.asm.mov_imm(X(15), place as u64);
                Ok(self.load_slot(dst, &holder, at, None))
            }
            (Found::Accessor(at), holder) if at * 16 <= FAR * 4 => {
                self.call_accessor(Access { object: reg, src: None, dst }, object, holder, at)
            }
            (Found::Absent, _) => {
                self.check_lineage(reg, object);
                self.set_empty(dst, Ty::Undefined);
                Ok(Flow::Next(self.pc + 1))
            }
            _ => Ok(self.access()),
        }
    }

    fn write_in_rust(&mut self, op: Op) -> Flow {
        if matches!(op, Op::InitProp { .. }) { self.perform(op) } else { self.access() }
    }

    pub(super) fn set_prop(&mut self, op: Op, reg: Reg, src: Reg, cache: &PropCache) -> Step {
        let Some(object) = self.object(reg)? else { return Ok(self.write_in_rust(op)) };
        let special = Flags::UNCACHEABLE.with(Flags::LAZY);
        let is_length = object.is_array() && cache.key == self.input.ctx.names_ref().length;
        if object.has_any_flag(special) || is_length || cache.key.is_numeric() || object.hides(&cache.key) {
            return Ok(self.write_in_rust(op));
        }
        if object.is_callable() && cache.key == self.input.ctx.names_ref().prototype {
            return Ok(self.write_in_rust(op));
        }
        if matches!(op, Op::SetProp { .. })
            && let Some((Found::Accessor(at), holder)) = self.find(object, cache)
            && at * 16 <= FAR * 4
        {
            // Lo que devuelva se pierde, pero tiene su sitio: el que era de su `this`.
            let access = Access { object: reg, src: Some(src), dst: self.state.0.len() as Reg };
            return self.call_accessor(access, object, holder, at);
        }
        let index = match object.find_own(&cache.key) {
            // Crear una propiedad que ya existe con otros atributos, como `static x` después de un método `x`, también se los cambia.
            Some((_, attrs)) if matches!(op, Op::InitProp { .. }) && attrs != Attrs::ALL => {
                return Ok(self.write_in_rust(op));
            }
            Some((at, attrs)) if attrs.is_writable() && !attrs.is_accessor() && at * 16 <= FAR * 4 => at,
            _ => return Ok(self.write_in_rust(op)),
        };
        let shape = object.cacheable_shape_id();
        self.pointer(reg, X(15));
        let fail = self.fail();
        self.check_shape(shape, fail);
        self.object_slots(index, fail);
        let offset = self.reach(X(14), index * 16);
        self.store(src, X(14), offset);
        Ok(Flow::Next(self.pc + 1))
    }

    pub(super) fn get_length(&mut self, dst: Reg, reg: Reg, cache: &PropCache) -> Step {
        if self.gives_up() {
            return Ok(self.access());
        }
        let layout = self.input.layout;
        match self.peek(reg).ok_or(Look)? {
            Value::String(_) if self.kind(reg)? == Ty::Text => {
                self.pointer(reg, X(15));
                self.asm.ldr_w(X(14), X(15), layout.text_len);
                let fail = self.fail();
                self.asm.tbnz(X(14), 31, fail);
                self.set_x(dst, X(14), Ty::Int);
            }
            Value::Object(object) if object.is_array() => {
                let _ = self.object(reg)?;
                let fail = self.fail();
                self.pointer(reg, X(15));
                self.asm.ldr_h(X(9), X(15), layout.flags);
                self.asm.tbz(X(9), Flags::ARRAY.bit(), fail);
                self.asm.ldr_w(X(14), X(15), layout.length);
                self.asm.tbnz(X(14), 31, fail);
                self.set_x(dst, X(14), Ty::Int);
            }
            Value::Object(object) if self.is_builtin_length(object, cache) => {
                let _ = self.object(reg)?;
                let Some(element) = object.view().filter(|view| !view.is_tracking()).map(|view| view.element) else {
                    return Ok(self.access());
                };
                let fail = self.check_lineage(reg, object);
                self.check_view(element, fail);
                self.asm.mov_w(X(14), X(10));
                self.asm.tbnz(X(14), 31, fail);
                self.set_x(dst, X(14), Ty::Int);
            }
            _ => return Ok(self.access()),
        }
        Ok(Flow::Next(self.pc + 1))
    }

    /// Verdadero si la caché dice que `length` es la de siempre de los arrays con tipo.
    pub(super) fn is_builtin_length(&self, object: &Object, cache: &PropCache) -> bool {
        let state = cache.state.get();
        state.kind == CacheKind::TypedLength
            && state.shape == object.shape_id()
            && is_current(self.input.ctx, object, &cache.state)
    }

    /// Comprueba que el objeto de `x15` sea un array con tipo de esos elementos y que siga entero. Deja su longitud en `x10`, el principio de la vista en `x11` y los
    /// datos en `x14`.
    pub(super) fn check_view(&mut self, element: ElementType, fail: Label) {
        let layout = self.input.layout;
        self.asm.ldr_b(X(9), X(15), layout.kind_tag);
        self.asm.cmp_imm_w(X(9), TYPED);
        self.asm.b_if(Cond::Ne, fail);
        self.asm.ldr_b(X(9), X(15), layout.view_element);
        self.asm.cmp_imm_w(X(9), element as u32);
        self.asm.b_if(Cond::Ne, fail);
        self.asm.ldr_x(X(14), X(15), layout.view_data);
        self.asm.ldr_w(X(10), X(15), layout.view_length);
        self.asm.ldr_w(X(11), X(15), layout.view_offset);
        self.asm.ldr_x(X(12), X(14), layout.bytes_len);
        // La longitud de una vista que sigue a su búfer es mayor que cualquiera: aquí parece que se sale.
        self.asm.mov_imm_w(X(9), element.size() as i32);
        self.asm.umaddl(X(9), X(10), X(9), X(11));
        self.asm.cmp_x(X(9), X(12));
        self.asm.b_if(Cond::Hi, fail);
        self.asm.ldr_x(X(14), X(14), layout.bytes);
    }

    /// Un índice como entero, y si hay que dejar que lo haga Rust.
    pub(super) fn index(&mut self, key: Reg) -> Step<Option<X>> {
        Ok(match self.kind(key)? {
            Ty::Int => Some(self.x(key, X(13))),
            Ty::Number => {
                let d = self.d(key, D(0));
                let fail = self.fail();
                self.asm.fcvtzs_w(X(13), d);
                self.asm.scvtf_w(D(1), X(13));
                self.asm.fcmp(D(1), d);
                self.asm.b_if(Cond::Ne, fail);
                Some(X(13))
            }
            _ => None,
        })
    }

    /// Deja en `x15` la dirección del elemento `index` de la lista del objeto de `x15`.
    pub(super) fn dense_place(&mut self, index: X, fail: Label) {
        let layout = self.input.layout;
        self.asm.ldr_b(X(9), X(15), layout.kind_tag);
        self.asm.cmp_imm_w(X(9), DENSE);
        self.asm.b_if(Cond::Ne, fail);
        self.asm.ldr_w(X(9), X(15), layout.dense_start);
        self.asm.ldr_x(X(10), X(15), layout.dense_len);
        self.asm.ldr_x(X(14), X(15), layout.dense);
        // Un índice negativo es aquí uno enorme.
        self.asm.add_uxtw(X(9), X(9), index, 0);
        self.asm.cmp_x(X(9), X(10));
        self.asm.b_if(Cond::Hs, fail);
        self.asm.add_lsl_x(X(15), X(14), X(9), 4);
    }

    pub(super) fn get_elem(&mut self, op: Op, dst: Reg, reg: Reg, key: Reg) -> Step {
        let Some(object) = self.object(reg)? else { return Ok(self.perform(op)) };
        if object.has_flag(Flags::INTEGER_INDEXED) {
            return self.get_typed(op, dst, reg, key, object);
        }
        if object.kind().dense().is_none() {
            return Ok(self.perform(op));
        }
        // Antes de mirar el índice: puede que no se sepa cuál es.
        let position = match self.peek(key) {
            Some(value) => value.as_number(),
            None => None,
        };
        let sample = {
            let kind = object.kind();
            let dense = kind.dense();
            // Puede ser enorme, o infinito.
            let at = position.filter(|n| *n >= 0.0).map(|n| n as u32 as usize);
            let found = dense.and_then(|dense| dense.stored(at.unwrap_or(0)));
            match found {
                Some(value) => self.guess(value),
                // Lo que se lee no está: que lo haga Rust.
                None if at.is_some() => return Ok(self.perform(op)),
                None if self.seen[usize::from(key)].is_some() => return Ok(self.perform(op)),
                None => return Err(Look),
            }
        };
        let Some(index) = self.index(key)? else { return Ok(self.perform(op)) };
        let fail = self.fail();
        self.pointer(reg, X(15));
        self.dense_place(index, fail);
        self.load(dst, X(15), 0, sample);
        Ok(Flow::Next(self.pc + 1))
    }

    pub(super) fn get_typed(&mut self, op: Op, dst: Reg, reg: Reg, key: Reg, object: &Object) -> Step {
        let Some(element) = object.view().filter(|view| !view.is_tracking()).map(|view| view.element) else {
            return Ok(self.perform(op));
        };
        if matches!(element, ElementType::BigInt64 | ElementType::BigUint64 | ElementType::Float16) {
            return Ok(self.perform(op));
        }
        let Some(index) = self.index(key)? else { return Ok(self.perform(op)) };
        let fail = self.fail();
        self.typed_place(reg, index, element, fail);
        match element {
            ElementType::Float64 => {
                self.asm.ldr_d(D(2), X(15), 0);
                self.set_d(dst, D(2));
            }
            ElementType::Float32 => {
                self.asm.ldr_s_at(D(2), X(15), XZR);
                self.asm.fcvt_d_s(D(2), D(2));
                self.set_d(dst, D(2));
            }
            _ => {
                match element {
                    ElementType::Int8 => self.asm.ldrs_b_at(X(14), X(15), XZR),
                    ElementType::Int16 => self.asm.ldrs_h_at(X(14), X(15), XZR),
                    ElementType::Uint16 => self.asm.ldr_h_at(X(14), X(15), XZR),
                    ElementType::Int32 | ElementType::Uint32 => self.asm.ldr_w_at(X(14), X(15), XZR),
                    _ => self.asm.ldr_b_at(X(14), X(15), XZR),
                }
                if element == ElementType::Uint32 {
                    if self.is_wide() {
                        self.asm.ucvtf_w(D(2), X(14));
                        self.set_d(dst, D(2));
                        return Ok(Flow::Next(self.pc + 1));
                    }
                    let wide = self.too_wide();
                    self.asm.tbnz(X(14), 31, wide);
                }
                self.set_x(dst, X(14), Ty::Int);
            }
        }
        Ok(Flow::Next(self.pc + 1))
    }

    /// Deja en `x15` la dirección de un elemento de un array con tipo.
    pub(super) fn typed_place(&mut self, reg: Reg, index: X, element: ElementType, fail: Label) {
        self.pointer(reg, X(15));
        self.check_view(element, fail);
        self.asm.cmp_w(index, X(10));
        self.asm.b_if(Cond::Hs, fail);
        self.asm.add_x(X(14), X(14), X(11));
        self.asm.add_uxtw(X(15), X(14), index, element.size().trailing_zeros() as u8);
    }

    pub(super) fn set_elem(&mut self, op: Op, reg: Reg, key: Reg, src: Reg) -> Step {
        // Con un índice que no llega a existir, el objeto crece: eso lo hace Rust, y no hay que rendirse por ello.
        let Some(object) = self.object(reg)? else { return Ok(self.perform(op)) };
        if object.has_flag(Flags::INTEGER_INDEXED) {
            return self.set_typed(op, reg, key, src, object);
        }
        if self.guesses > 1 || object.has_flag(Flags::FROZEN) || object.kind().dense().is_none() {
            return Ok(self.perform(op));
        }
        let Some(index) = self.index(key)? else { return Ok(self.perform(op)) };
        let fail = self.fail();
        self.pointer(reg, X(15));
        self.asm.ldr_h(X(9), X(15), self.input.layout.flags);
        self.asm.tbnz(X(9), Flags::FROZEN.bit(), fail);
        self.dense_place(index, fail);
        self.asm.ldr_b(X(9), X(15), 0);
        self.asm.cmp_imm_w(X(9), tag::EMPTY);
        self.asm.b_if(Cond::Eq, fail);
        self.store(src, X(15), 0);
        Ok(Flow::Next(self.pc + 1))
    }

    pub(super) fn set_typed(&mut self, op: Op, reg: Reg, key: Reg, src: Reg, object: &Object) -> Step {
        use ElementType::*;
        let Some(element) = object.view().filter(|view| !view.is_tracking()).map(|view| view.element) else {
            return Ok(self.perform(op));
        };
        if matches!(element, BigInt64 | BigUint64 | Float16) || self.numbers(src, Operand::Int(0))?.is_none() {
            return Ok(self.perform(op));
        }
        if element == Uint8Clamped && self.var(src).ty != Ty::Int {
            return Ok(self.perform(op));
        }
        let Some(index) = self.index(key)? else { return Ok(self.perform(op)) };
        let fail = self.fail();
        self.typed_place(reg, index, element, fail);
        match element {
            Float64 => {
                let d = self.d(src, D(2));
                self.asm.str_d(d, X(15), 0);
            }
            Float32 => {
                let d = self.d(src, D(2));
                self.asm.fcvt_s_d(D(2), d);
                self.asm.str_s_at(D(2), X(15), XZR);
            }
            Uint8Clamped => {
                let x = self.x(src, X(14));
                self.asm.cmp_imm_w(x, 0);
                self.asm.csel_x(X(14), XZR, x, Cond::Lt);
                self.asm.mov_imm_w(X(9), 255);
                self.asm.cmp_w(X(14), X(9));
                self.asm.csel_x(X(14), X(9), X(14), Cond::Gt);
                self.asm.str_b_at(X(14), X(15), XZR);
            }
            _ => {
                let x = self.bits(src, X(14));
                match element.size() {
                    1 => self.asm.str_b_at(x, X(15), XZR),
                    2 => self.asm.str_h_at(x, X(15), XZR),
                    _ => self.asm.str_w_at(x, X(15), XZR),
                }
            }
        }
        Ok(Flow::Next(self.pc + 1))
    }
}
