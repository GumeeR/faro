//! Dónde vive cada variable y cómo se lee y se escribe.

use faro_base::hash::HashMap;
use std::rc::Rc;

use faro_js_syntax::ast::{Name, Span};

use super::blame::{Blame, Culprit};
use super::emit::{Compiler, MAX_LOCALS};
use super::resolve::{Binding, NodeKey};
use super::scope::{BindingKind, Scope, ScopeKind, ScopeVar, hidden};
use super::{CompileError, Result};
use crate::code::{ErrorKind, Op, Reg};

/// Ámbito abierto mientras se compila.
pub(super) struct Frame {
    locals: Vec<Local>,
    index: HashMap<Name, usize>,
    kind: ScopeKind,
    /// El ámbito que existe en ejecución, si alguna variable lo necesita.
    pub(super) scope: Option<Rc<Scope>>,
    /// Ámbito que rodea a este.
    outer: Option<Rc<Scope>>,
    /// Registros que se devuelven al cerrarlo.
    mark: Reg,
}

/// Variable de un ámbito abierto.
#[derive(Debug, Clone)]
pub(super) struct Local {
    pub(super) name: Name,
    pub(super) kind: BindingKind,
    pub(super) place: Place,
    pub(super) needs_check: bool,
    pub(super) assigned: bool,
}

/// Dónde está una variable.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Place {
    Register(Reg),
    /// Hueco del ámbito.
    Slot(u16),
}

/// A qué se refiere un nombre en el punto actual.
#[derive(Debug, Clone, Copy)]
pub(super) enum Target {
    Register {
        reg: Reg,
        kind: BindingKind,
        check: bool,
    },
    Slot {
        depth: u16,
        slot: u16,
        kind: BindingKind,
    },
    Import {
        depth: u16,
        index: u16,
    },
    Global,
    /// Solo se sabrá al ejecutar.
    Dynamic,
}

/// Verdadero para los nombres que JavaScript no puede escribir: ni un `with` ni un `eval` pueden cambiar lo que significan.
fn is_hidden(name: &str) -> bool {
    hidden::ALL.contains(&name) || name.starts_with(['%', '#'])
}

impl Compiler<'_> {
    /// Abre el ámbito de un nodo y pone sus variables en su valor inicial.
    pub(super) fn enter(&mut self, key: NodeKey) -> Result {
        let bindings = self.bindings(key);
        self.enter_with(&bindings, ScopeKind::Block, |_| None)
    }

    /// Abre un ámbito con estas variables. `preset` dice cuáles tienen ya un registro.
    pub(super) fn enter_with(
        &mut self,
        bindings: &[Binding],
        kind: ScopeKind,
        preset: impl Fn(&Binding) -> Option<Reg>,
    ) -> Result {
        let mark = self.mark();
        let outer = self.scope.clone();
        let (locals, vars) = self.place_variables(bindings, preset)?;
        // Donde un `eval` puede crear variables hace falta un ámbito aunque aún no haya ninguna.
        let exists = !vars.is_empty() || kind == ScopeKind::Function { dynamic: true };
        let scope = exists.then(|| Scope::new(outer.clone(), kind, vars, Vec::new()));
        if let Some(scope) = &scope {
            let index = self.add_scope(scope.clone());
            self.emit(Op::PushEnv { scope: index });
        }
        self.open_frame(locals, scope, outer, mark, kind);
        self.reset_locals();
        Ok(())
    }

    /// Reparte las variables entre registros y huecos de un ámbito.
    pub(super) fn place_variables(
        &mut self,
        bindings: &[Binding],
        preset: impl Fn(&Binding) -> Option<Reg>,
    ) -> Result<(Vec<Local>, Vec<ScopeVar>)> {
        let mut locals = Vec::with_capacity(bindings.len());
        let mut vars = Vec::new();
        for binding in bindings {
            let place = if binding.captured || self.mark() >= MAX_LOCALS {
                vars.push(ScopeVar {
                    name: self.env.heap.lasting_name(&binding.name),
                    kind: binding.kind,
                    starts_empty: binding.needs_check || binding.kind.is_lexical(),
                });
                Place::Slot(u16::try_from(vars.len() - 1).map_err(|_| CompileError::TooLarge)?)
            } else if let Some(reg) = preset(binding) {
                Place::Register(reg)
            } else {
                Place::Register(self.alloc()?)
            };
            locals.push(Local {
                name: binding.name.clone(),
                kind: binding.kind,
                place,
                needs_check: binding.needs_check,
                assigned: binding.assigned,
            });
        }
        Ok((locals, vars))
    }

    /// Hace actual un ámbito que ya existe en ejecución.
    pub(super) fn open_frame(
        &mut self,
        locals: Vec<Local>,
        scope: Option<Rc<Scope>>,
        outer: Option<Rc<Scope>>,
        mark: Reg,
        kind: ScopeKind,
    ) {
        if let Some(scope) = &scope {
            self.scope = Some(scope.clone());
        }
        let index = locals.iter().enumerate().map(|(i, l)| (l.name.clone(), i)).collect();
        self.frames.push(Frame { locals, index, kind, scope, outer, mark });
    }

    /// Marca como sin inicializar los registros de las variables que lo comprueban.
    fn reset_locals(&mut self) {
        let empty: Vec<Reg> = self.frames.last().map_or(Vec::new(), |frame| {
            let checked = frame.locals.iter().filter(|l| l.needs_check && l.kind != BindingKind::DerivedThis);
            checked.filter_map(|l| if let Place::Register(reg) = l.place { Some(reg) } else { None }).collect()
        });
        for dst in empty {
            self.emit(Op::LoadEmpty { dst });
        }
    }

    /// Entra en un `with` cuyo objeto está en `object`.
    pub(super) fn enter_object(&mut self, object: Reg, blame: impl Culprit) {
        let outer = self.scope.clone();
        let scope = Scope::new(outer.clone(), ScopeKind::With, Vec::new(), Vec::new());
        let index = self.add_scope(scope.clone());
        self.emit_for(Op::PushWith { src: object, scope: index }, blame);
        let mark = self.mark();
        self.open_frame(Vec::new(), Some(scope), outer, mark, ScopeKind::With);
    }

    /// Cierra el último ámbito.
    pub(super) fn leave(&mut self) {
        let frame = self.frames.pop().expect("cada cierre corresponde a una apertura");
        if frame.scope.is_some() {
            self.emit(Op::PopEnv { depth: frame.outer.as_ref().map_or(0, |s| s.depth) });
        }
        self.scope = frame.outer;
        self.release(frame.mark);
    }

    /// Profundidad del ámbito actual en ejecución.
    pub(super) fn env_depth(&self) -> u32 {
        self.scope.as_ref().map_or(0, |s| s.depth)
    }

    fn levels_up(&self, scope: &Scope) -> u16 {
        // El analizador limita el anidamiento muy por debajo de 65 536 niveles.
        (self.env_depth() - scope.depth) as u16
    }

    /// Las variables del último ámbito abierto.
    pub(super) fn frame_locals(&self) -> Vec<Local> {
        self.frames.last().map_or(Vec::new(), |frame| frame.locals.clone())
    }

    /// Verdadero si el último ámbito abierto existe en ejecución.
    pub(super) fn frame_has_scope(&self) -> bool {
        self.frames.last().is_some_and(|frame| frame.scope.is_some())
    }

    /// Verdadero en el código de un módulo y en el de las funciones que contiene.
    pub(super) fn is_in_module(&self) -> bool {
        self.scope.iter().flat_map(|scope| scope.chain()).any(|scope| scope.kind == ScopeKind::Module)
    }

    /// A qué se refiere un nombre.
    pub(super) fn lookup(&self, name: &str) -> Target {
        self.lookup_from(self.frames.len(), name)
    }

    /// Lo mismo, sin contar los ámbitos que haya abiertos a partir del `count`.
    fn lookup_from(&self, count: usize, name: &str) -> Target {
        for frame in self.frames[..count].iter().rev() {
            // En un `with`, cualquier nombre puede ser una propiedad del objeto.
            if frame.kind == ScopeKind::With && !is_hidden(name) {
                return Target::Dynamic;
            }
            if let Some(&at) = frame.index.get(name) {
                let local = &frame.locals[at];
                return if frame.kind.can_shadow(local.kind) { Target::Dynamic } else { self.target_of(frame, local) };
            }
            if let Some(scope) = &frame.scope {
                if let Some(index) = scope.imports.iter().position(|n| &**n == name) {
                    return Target::Import { depth: self.levels_up(scope), index: index as u16 };
                }
                if scope.is_dynamic() && !is_hidden(name) {
                    return Target::Dynamic;
                }
            }
        }
        let outer = self.frames.first().map_or(&self.scope, |f| &f.outer);
        for scope in outer.iter().flat_map(|s| s.chain()) {
            if let Some(slot) = scope.find(name) {
                let kind = scope.vars[slot].kind;
                if scope.kind.can_shadow(kind) {
                    return Target::Dynamic;
                }
                return Target::Slot { depth: self.levels_up(scope), slot: slot as u16, kind };
            }
            if let Some(index) = scope.imports.iter().position(|n| &**n == name) {
                return Target::Import { depth: self.levels_up(scope), index: index as u16 };
            }
            if scope.is_dynamic() && !is_hidden(name) {
                return Target::Dynamic;
            }
        }
        Target::Global
    }

    fn target_of(&self, frame: &Frame, local: &Local) -> Target {
        match (local.place, &frame.scope) {
            (Place::Slot(slot), Some(scope)) => Target::Slot { depth: self.levels_up(scope), slot, kind: local.kind },
            (Place::Register(reg), _) => Target::Register { reg, kind: local.kind, check: local.needs_check },
            (Place::Slot(_), None) => unreachable!("un ámbito con huecos existe en ejecución"),
        }
    }

    /// El registro de una variable que se puede leer sin comprobar nada, y si algo le puede cambiar el valor.
    pub(super) fn plain_register(&self, name: &str) -> Option<(Reg, bool)> {
        let Target::Register { reg, check: false, .. } = self.lookup(name) else { return None };
        let assigned = self.frames.iter().rev().find_map(|f| f.index.get(name).map(|&at| f.locals[at].assigned));
        Some((reg, assigned.unwrap_or(true)))
    }

    /// Lee una variable que aparece en `span`.
    pub(super) fn load_name(&mut self, dst: Reg, name: &str, span: Span) {
        self.load_name_at(dst, name, Some(span.start));
    }

    /// Lee una variable para llamarla o para cambiarla: en `f(1, g())`, V8 no apunta dónde está `g`, y si no existe señala a `f`.
    pub(super) fn load_target(&mut self, dst: Reg, name: &str) {
        self.load_name_at(dst, name, None);
    }

    fn load_name_at(&mut self, dst: Reg, name: &str, at: Option<u32>) {
        match self.lookup(name) {
            Target::Register { reg, kind, check } => {
                if check {
                    let check = self.init_check(reg, name, kind);
                    self.emit_load(check, at);
                }
                self.copy(dst, reg);
            }
            Target::Slot { depth, slot, .. } => {
                self.emit_load(Op::GetEnv { dst, depth, slot }, at);
            }
            Target::Import { depth, index } => self.emit_load(Op::GetImport { dst, depth, index }, at),
            // `undefined` es una propiedad del objeto global que no se puede cambiar.
            Target::Global if name == "undefined" => {
                self.emit(Op::LoadUndefined { dst });
            }
            Target::Global => {
                let cache = self.global_cache(name);
                self.emit_load(Op::GetGlobal { dst, cache }, at);
            }
            Target::Dynamic => {
                let name = self.name_constant(name);
                self.emit_load(Op::GetName { dst, name }, at);
            }
        }
    }

    /// La instrucción que falla si la variable del registro `src` aún no tiene valor.
    fn init_check(&mut self, src: Reg, name: &str, kind: BindingKind) -> Op {
        match kind {
            BindingKind::DerivedThis => Op::CheckThis { src },
            _ => Op::CheckInit { src, name: self.name_constant(name) },
        }
    }

    /// Asigna a una variable que ya existe. Las dinámicas no pasan por aquí: hay que resolverlas antes de evaluar el valor.
    pub(super) fn store_name(&mut self, name: &str, src: Reg, blame: Blame) {
        match self.lookup(name) {
            Target::Register { reg, kind, check } => {
                if check {
                    let check = self.init_check(reg, name, kind);
                    self.emit_for(check, blame);
                }
                if self.can_assign(kind, blame) {
                    self.copy(reg, src);
                }
            }
            Target::Slot { depth, slot, kind } => {
                if kind == BindingKind::Const {
                    // Si aún no tiene valor, el error es otro.
                    let Ok(dst) = self.alloc() else { return };
                    self.emit_for(Op::GetEnv { dst, depth, slot }, blame);
                    self.release(dst);
                }
                if self.can_assign(kind, blame) {
                    self.emit_for(Op::SetEnv { src, depth, slot }, blame);
                }
            }
            Target::Import { .. } => self.assignment_error(blame),
            Target::Global => {
                let cache = self.global_cache(name);
                self.emit_for(Op::SetGlobal { src, cache }, blame);
            }
            Target::Dynamic => {
                // Solo llega aquí lo que no puede cambiar entre resolverlo y asignarlo.
                let name = self.name_constant(name);
                let Ok(base) = self.alloc_many(2) else { return };
                self.emit(Op::ResolveName { dst: base, name });
                self.copy(base + 1, src);
                self.emit_for(Op::SetName { base, name }, blame);
                self.release(base);
            }
        }
    }

    /// Verdadero si a esta clase de variable se le puede asignar algo. Si no, emite lo que corresponda.
    fn can_assign(&mut self, kind: BindingKind, blame: Blame) -> bool {
        match kind {
            BindingKind::Const => {
                self.assignment_error(blame);
                false
            }
            BindingKind::FunctionName => {
                if self.strict {
                    self.assignment_error(blame);
                }
                false
            }
            _ => true,
        }
    }

    pub(super) fn assignment_error(&mut self, blame: impl Culprit) {
        self.throw_error(ErrorKind::Type, "Assignment to constant variable.".to_owned(), blame);
    }

    /// Da su primer valor a una variable del ámbito actual o de uno que lo rodee.
    pub(super) fn init_name(&mut self, name: &str, src: Reg) {
        match self.lookup(name) {
            Target::Register { reg, .. } => self.copy(reg, src),
            Target::Slot { depth, slot, .. } => {
                self.emit(Op::InitEnv { src, depth, slot });
            }
            Target::Global => {
                let cache = self.global_cache(name);
                self.emit(Op::InitGlobal { src, cache });
            }
            Target::Import { .. } | Target::Dynamic => self.store_name(name, src, Blame::at(self.start)),
        }
    }

    /// Copia a la variable de la función el valor de una función declarada en un bloque (anexo B).
    pub(super) fn store_hoisted(&mut self, name: &Name, src: Reg, span: Span) {
        let owner = self.frames.iter().rposition(|f| matches!(f.kind, ScopeKind::Function { .. } | ScopeKind::Module));
        let Some(owner) = owner else {
            let name = self.name_constant(name);
            self.emit_for(Op::SetVar { src, name }, span);
            return;
        };
        match self.lookup_from(owner + 1, name) {
            Target::Register { reg, .. } => self.copy(reg, src),
            Target::Slot { depth, slot, .. } => {
                self.emit(Op::InitEnv { src, depth, slot });
            }
            // Un parámetro puede tener ese nombre si el cuerpo tiene un ámbito aparte.
            _ => self.store_name(name, src, self.blame(span)),
        }
    }

    /// Registro donde se puede construir directamente el primer valor de una variable, si vive en uno.
    pub(super) fn init_register(&self, name: &str) -> Option<Reg> {
        match self.lookup(name) {
            // Si se comprueba, tiene que seguir vacía hasta el final.
            Target::Register { reg, check: false, .. } => Some(reg),
            _ => None,
        }
    }
}
