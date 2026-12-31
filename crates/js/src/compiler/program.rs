//! Guiones y `eval`: qué variables crean fuera de sí mismos.

use std::rc::Rc;

use faro_js_syntax::ast::*;

use super::declared::lexical_names;
use super::emit::Compiler;
use super::resolve::{NodeKey, Part};
use super::scope::{BindingKind, ScopeKind};
use super::{ProgramKind, Result};
use crate::JsString;
use crate::code::{Code, Declarations, Op};

impl Compiler<'_> {
    /// Compila un guion o el código de un `eval`.
    pub(super) fn program(mut self, program: &Program, kind: ProgramKind) -> Result<Rc<Code>> {
        self.strict = program.strict;
        let completion = self.alloc()?;
        self.completion = Some(completion);
        self.emit(Op::LoadUndefined { dst: completion });
        let is_eval = kind != ProgramKind::Script;
        // Un `eval` estricto no crea nada fuera: sus variables son suyas.
        let owns_vars = is_eval && program.strict;
        if is_eval {
            let bindings = self.bindings(NodeKey::new(program, Part::Program));
            let scope = if owns_vars { ScopeKind::Function { dynamic: false } } else { ScopeKind::Block };
            self.enter_with(&bindings, scope, |_| None)?;
            for local in self.frame_locals() {
                if let (BindingKind::Var, super::names::Place::Register(first)) = (local.kind, local.place) {
                    self.emit(Op::Clear { first, count: 1 });
                }
            }
        }
        if owns_vars {
            self.hoist_functions(&program.body)?;
        } else {
            self.declare_outside(program, kind)?;
        }
        self.statements(&program.body)?;
        self.emit(Op::Return { src: completion });
        if is_eval {
            self.leave();
        }
        self.finish(0)
    }

    /// Prepara las variables que el programa crea en el entorno global o en la función que llama a `eval`.
    fn declare_outside(&mut self, program: &Program, kind: ProgramKind) -> Result {
        let mut declarations = Declarations { from_eval: kind != ProgramKind::Script, ..Declarations::default() };
        for stmt in &program.body {
            let StmtKind::Function(function) = &stmt.kind else { continue };
            let Some(name) = &function.name else { continue };
            let key = self.key(name);
            let template = self.function_template(function, JsString::new(name))?;
            let index = self.add_function(template);
            // De dos con el mismo nombre solo cuenta la última.
            declarations.functions.retain(|(other, _)| *other != key);
            declarations.functions.push((key, index));
        }
        let analysis = self.analysis.clone();
        declarations.vars = analysis.vars.iter().map(|name| self.key(name)).collect();
        if kind == ProgramKind::Script {
            lexical_names(&program.body, &mut |name, is_const| {
                declarations.lexicals.push((self.key(name), is_const));
            });
        }
        if kind == (ProgramKind::Eval { direct: true }) {
            // Entre el `eval` y la función que lo contiene puede haber un bloque con una variable de ese nombre.
            let blocks: Vec<_> = self
                .scope
                .iter()
                .flat_map(|scope| scope.chain())
                .take_while(|scope| matches!(scope.kind, ScopeKind::Block | ScopeKind::With))
                .cloned()
                .collect();
            let own = usize::from(self.frame_has_scope());
            let is_taken = |name: &Name| blocks.iter().skip(own).any(|scope| scope.find(name).is_some());
            self.unhoisted = analysis.hoisted_names.iter().filter(|name| is_taken(name)).cloned().collect();
        }
        let hoisted = analysis.hoisted_names.iter().filter(|name| !self.unhoisted.contains(name));
        declarations.annex_b = hoisted.map(|name| self.key(name)).collect();
        if !declarations.is_empty() {
            self.declarations.push(declarations);
            self.emit(Op::Declare { index: 0 });
        }
        Ok(())
    }
}

impl Declarations {
    fn is_empty(&self) -> bool {
        self.functions.is_empty() && self.vars.is_empty() && self.lexicals.is_empty() && self.annex_b.is_empty()
    }
}
