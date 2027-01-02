//! El principio y el final de cada función: parámetros, `this`, `arguments` y declaraciones.

use std::rc::Rc;

use faro_js_syntax::ast::*;

use super::blame::Blame;
use super::declared::params_have_expressions;
use super::emit::Compiler;
use super::names::{Local, Place, Target};
use super::pattern::Origin;
use super::resolve::{Binding, NodeKey, Part};
use super::scope::{BindingKind, ScopeKind, hidden};
use super::{CompileError, Result};
use crate::code::{Body, Code, Field, FieldKey, Near, Op, Reg, Template};
use crate::key::PropertyKey;

impl Compiler<'_> {
    /// Compila una función entera.
    pub(super) fn function(mut self, template: &Template, body: &Body) -> Result<Rc<Code>> {
        self.is_async = template.is_async;
        self.is_generator = template.is_generator;
        self.is_derived = template.kind == FunctionKind::DerivedConstructor;
        // Donde V8 dice que empieza una función: en el paréntesis de sus parámetros, salvo las funciones flecha.
        let text = self.source.slice(template.span);
        let is_arrow = template.kind == FunctionKind::Arrow;
        self.start = template.span.start + if is_arrow { 0 } else { text.find('(').unwrap_or(0) as u32 };
        self.strict = true;
        let params = match body {
            Body::Function(function) => self.function_body(function, template.has_fields)?,
            Body::DefaultConstructor(is_derived) => {
                self.default_constructor(*is_derived, template.has_fields, template.span)?;
                0
            }
            Body::Fields(steps) => {
                steps.iter().try_for_each(|step| self.field_step(step, template.span))?;
                0
            }
        };
        self.finish(params)
    }

    fn function_body(&mut self, function: &Function, has_fields: bool) -> Result<Reg> {
        self.strict = function.strict;
        let count = u16::try_from(function.params.len()).map_err(|_| CompileError::TooLarge)?;
        self.alloc_many(function.params.len())?;
        if has_fields && function.kind == FunctionKind::Constructor {
            let func = self.alloc_many(2)?;
            self.emit(Op::LoadCallee { dst: func });
            self.init_fields(func, 0, function.span);
            self.release(func);
        }
        let mut bindings = self.bindings(NodeKey::new(function, Part::Params));
        let is_mapped = !function.strict
            && function.has_simple_params()
            && bindings.iter().any(|b| b.kind == BindingKind::Arguments);
        if is_mapped {
            // `arguments[0]` y el primer parámetro son la misma variable: tiene que estar donde lo vean los dos.
            bindings.iter_mut().filter(|b| b.kind == BindingKind::Param).for_each(|b| b.captured = true);
        }
        let dynamic = function.facts.has_direct_eval && !function.strict;
        let kind = ScopeKind::Function { dynamic };
        self.enter_with(&bindings, kind, |binding| own_register(function, binding))?;
        self.implicit_variables(function.strict)?;
        self.params(function, is_mapped)?;
        if self.is_generator {
            self.emit(Op::StartGenerator);
        }
        let separate = params_have_expressions(function);
        if separate {
            self.enter_body(function, kind)?;
        }
        match &function.body {
            FunctionBody::Block(body) => {
                self.hoist_functions(body)?;
                self.statements(body)?;
                self.return_nothing()?;
            }
            FunctionBody::Expr(e) => {
                self.begin_with(e);
                let value = self.operand(e)?;
                self.return_value(value)?;
            }
        }
        if separate {
            self.leave();
        }
        self.leave();
        Ok(count)
    }

    /// Da valor a lo que una función tiene sin escribirlo y pone a `undefined` sus variables.
    fn implicit_variables(&mut self, is_strict: bool) -> Result {
        let locals = self.frame_locals();
        for local in &locals {
            let mark = self.mark();
            match local.kind {
                BindingKind::This => {
                    if !is_strict {
                        self.emit(Op::CoerceThis);
                    }
                    self.init_place(local, 0);
                }
                BindingKind::NewTarget => {
                    let dst = self.place_register(local)?;
                    self.emit(Op::LoadNewTarget { dst });
                    self.init_place(local, dst);
                }
                BindingKind::Home => {
                    let dst = self.place_register(local)?;
                    self.emit(Op::LoadHome { dst });
                    self.init_place(local, dst);
                }
                BindingKind::Callee | BindingKind::FunctionName => {
                    let dst = self.place_register(local)?;
                    self.emit(Op::LoadCallee { dst });
                    self.init_place(local, dst);
                }
                _ => {}
            }
            self.release(mark);
        }
        self.clear_variables(&locals);
        Ok(())
    }

    /// Pone a `undefined` los registros de las variables `var`: los dejó como estaban lo último que los usó.
    fn clear_variables(&mut self, locals: &[Local]) {
        let mut registers: Vec<Reg> = locals
            .iter()
            .filter(|l| matches!(l.kind, BindingKind::Var | BindingKind::Function))
            .filter_map(|l| if let Place::Register(reg) = l.place { Some(reg) } else { None })
            .collect();
        registers.sort_unstable();
        for run in registers.chunk_by(|a, b| a + 1 == *b) {
            self.emit(Op::Clear { first: run[0], count: run.len() as u16 });
        }
    }

    /// El registro de una variable, o uno temporal si vive en un ámbito.
    fn place_register(&mut self, local: &Local) -> Result<Reg> {
        match local.place {
            Place::Register(reg) => Ok(reg),
            Place::Slot(_) => self.alloc(),
        }
    }

    /// Da su primer valor a una variable del ámbito que se acaba de abrir.
    fn init_place(&mut self, local: &Local, src: Reg) {
        match local.place {
            Place::Register(reg) => self.copy(reg, src),
            Place::Slot(slot) => {
                self.emit(Op::InitEnv { src, depth: 0, slot });
            }
        }
    }

    fn params(&mut self, function: &Function, is_mapped: bool) -> Result {
        let locals = self.frame_locals();
        // Los que son solo un nombre se colocan primero. Si hay dos iguales, cuenta el último.
        let find = |name: &Name| locals.iter().find(|l| l.name == *name && l.kind == BindingKind::Param);
        let has_expressions = params_have_expressions(function);
        if !has_expressions {
            for (src, param) in (1..).zip(&function.params) {
                if let PatternKind::Ident(name) = &param.target.kind
                    && let Some(local) = find(name)
                    && !matches!(local.place, Place::Register(_))
                {
                    self.init_place(local, src);
                }
            }
        }
        if let Some(arguments) = locals.iter().find(|l| l.kind == BindingKind::Arguments) {
            self.needs_arguments = true;
            if is_mapped {
                let last_index = |name: &Name| {
                    function.params.iter().rposition(|p| matches!(&p.target.kind, PatternKind::Ident(n) if n == name))
                };
                let slots = function.params.iter().enumerate().map(|(i, param)| match &param.target.kind {
                    PatternKind::Ident(name) if last_index(name) == Some(i) => match find(name)?.place {
                        Place::Slot(slot) => Some(slot),
                        Place::Register(_) => None,
                    },
                    _ => None,
                });
                self.mapped_params = Some(slots.collect());
            }
            let mark = self.mark();
            let dst = self.place_register(arguments)?;
            self.emit(Op::MakeArguments { dst });
            self.init_place(arguments, dst);
            if let Place::Register(reg) = arguments.place {
                self.argument_lists[0] = reg;
            }
            self.release(mark);
        }
        for (reg, param) in (1..).zip(&function.params) {
            let is_done = !has_expressions && matches!(param.target.kind, PatternKind::Ident(_));
            if !is_done {
                self.param(param, reg)?;
            }
        }
        if let Some(rest) = &function.rest {
            self.needs_arguments = true;
            if let PatternKind::Ident(name) = &rest.kind
                && let Some(&Local { place: Place::Register(dst), .. }) = find(name)
            {
                self.emit(Op::MakeRest { dst });
                self.argument_lists[1] = dst;
                return Ok(());
            }
            let mark = self.mark();
            let dst = self.alloc()?;
            self.emit(Op::MakeRest { dst });
            self.bind_pattern(rest, dst, true, Origin::Argument { has_default: false })?;
            self.release(mark);
        }
        Ok(())
    }

    /// Coloca un parámetro que ha llegado en `reg`.
    fn param(&mut self, param: &PatternItem, reg: Reg) -> Result {
        if let Some(default) = &param.default {
            let skip = self.label();
            self.jump(Op::JumpNotUndefined { src: reg, to: 0 }, skip);
            let name = match &param.target.kind {
                PatternKind::Ident(name) => Some(&**name),
                _ => None,
            };
            self.named_value(default, name, reg)?;
            self.place(skip);
        }
        self.bind_pattern(&param.target, reg, true, Origin::Argument { has_default: param.default.is_some() })
    }

    /// Abre el ámbito del cuerpo cuando los parámetros llevan expresiones. Una variable que se llame como un parámetro es
    /// otra distinta, que empieza valiendo lo mismo.
    fn enter_body(&mut self, function: &Function, kind: ScopeKind) -> Result {
        let bindings = self.bindings(NodeKey::new(function, Part::Body));
        let outer = self.frame_locals();
        let shared: Vec<&Binding> =
            bindings.iter().filter(|b| b.kind == BindingKind::Var && outer.iter().any(|l| l.name == b.name)).collect();
        let first = self.alloc_many(shared.len())?;
        for (dst, binding) in (first..).zip(&shared) {
            self.load_name(dst, &binding.name, Span::default());
        }
        self.enter_with(&bindings, kind, |_| None)?;
        let locals = self.frame_locals();
        self.clear_variables(&locals);
        for (src, binding) in (first..).zip(&shared) {
            self.init_name(&binding.name, src);
        }
        Ok(())
    }

    // ------------------------------------------------------------------ final

    /// Emite el `return` definitivo, cuando ya no queda nada por cerrar.
    pub(super) fn emit_return(&mut self, src: Reg) -> Result {
        if self.is_derived {
            let is_object = self.label();
            self.jump_for(Op::CheckReturn { src, to: Near::ZERO }, is_object, Blame::at(self.start));
            self.return_this()?;
            self.place(is_object);
        }
        self.emit(Op::Return { src });
        Ok(())
    }

    fn return_this(&mut self) -> Result {
        let this = self.alloc()?;
        self.load_name(this, hidden::THIS, Blame::at(self.start).span);
        self.emit(Op::Return { src: this });
        self.release(this);
        Ok(())
    }

    /// Lo que pasa al llegar al final de una función, o con `return;`.
    pub(super) fn return_nothing(&mut self) -> Result {
        if !self.control.is_empty() {
            let value = self.alloc()?;
            self.emit(Op::LoadUndefined { dst: value });
            self.return_value(value)?;
            self.release(value);
            return Ok(());
        }
        if self.is_derived {
            return self.return_this();
        }
        self.emit(Op::ReturnUndefined);
        Ok(())
    }

    // ------------------------------------------------------------------ clases

    /// El constructor que tiene una clase si no escribe ninguno.
    fn default_constructor(&mut self, is_derived: bool, has_fields: bool, span: Span) -> Result {
        if !is_derived {
            if has_fields {
                let func = self.alloc_many(2)?;
                self.emit(Op::LoadCallee { dst: func });
                self.init_fields(func, 0, span);
            }
            self.emit(Op::ReturnUndefined);
            return Ok(());
        }
        self.needs_arguments = true;
        let this = self.alloc()?;
        let func = self.alloc_many(2)?;
        self.emit(Op::LoadCallee { dst: func });
        self.emit_for(Op::GetSuperConstructor { dst: func, class: func }, span);
        self.emit_for(Op::SuperCallForward { dst: this, func }, span);
        if has_fields {
            self.emit(Op::LoadCallee { dst: func });
            self.init_fields(func, this, span);
        }
        self.emit(Op::Return { src: this });
        Ok(())
    }

    /// Crea un campo de la instancia que está en `this`, o ejecuta un bloque `static`.
    fn field_step(&mut self, step: &Field, span: Span) -> Result {
        let mark = self.mark();
        match step {
            &Field::PrivateMethod(kind, ref name, ref function) => {
                let first = self.alloc_many(2)?;
                self.load_name(first, name, span);
                self.load_name(first + 1, function, span);
                self.emit_for(Op::AddPrivateMethod { kind, object: 0, name: first, func: first + 1 }, span);
            }
            Field::Block(function) => {
                self.inline_function(function, None)?;
            }
            Field::Value(key, value) => {
                let src = self.alloc()?;
                match value {
                    Some(function) => self.inline_function(function, Some((key, src)))?,
                    None => {
                        self.emit(Op::LoadUndefined { dst: src });
                    }
                }
                match key {
                    FieldKey::Static(key) => match self.prop_cache(&key.text()) {
                        Some(cache) => {
                            self.emit_for(Op::InitProp { object: 0, src, cache }, span);
                        }
                        None => {
                            let name = self.alloc()?;
                            self.load_string(name, key.text());
                            self.emit_for(Op::InitElem { object: 0, key: name, src }, span);
                        }
                    },
                    FieldKey::Computed(variable) => {
                        let key = self.alloc()?;
                        self.load_name(key, variable, span);
                        self.emit_for(Op::InitElem { object: 0, key, src }, span);
                    }
                    FieldKey::Private(name) => {
                        let private = self.alloc()?;
                        self.load_name(private, name, span);
                        self.emit_for(Op::AddPrivate { object: 0, name: private, src }, span);
                    }
                }
            }
        }
        self.release(mark);
        Ok(())
    }

    /// Compila dentro de la función actual el valor inicial de un campo o un bloque `static`: en la norma son funciones, y
    /// tienen sus propias variables, pero solo se ejecutan una vez cada una y seguidas.
    fn inline_function(&mut self, function: &Function, field: Option<(&FieldKey, Reg)>) -> Result {
        let bindings = self.bindings(NodeKey::new(function, Part::Params));
        let kind = ScopeKind::Function { dynamic: false };
        self.enter_with(&bindings, kind, |binding| own_register(function, binding))?;
        self.implicit_variables(true)?;
        match (&function.body, field) {
            (FunctionBody::Expr(e), Some((key, dst))) => {
                let name = match key {
                    FieldKey::Static(PropertyKey::Symbol(_)) | FieldKey::Computed(_) => None,
                    FieldKey::Static(key) => Some(key.text().to_std_string()),
                    FieldKey::Private(name) => Some(name.to_string()),
                };
                self.begin_with(e);
                self.named_value(e, name.as_deref(), dst)?;
                if let FieldKey::Computed(variable) = key
                    && super::assign::is_anonymous_function(e)
                {
                    let name = self.alloc()?;
                    self.load_name(name, variable, e.span);
                    let kind = crate::code::MethodKind::ClassMethod;
                    self.emit(Op::SetFunctionName { kind, func: dst, key: name });
                }
            }
            (FunctionBody::Expr(e), None) => self.effect(e)?,
            (FunctionBody::Block(body), _) => {
                self.hoist_functions(body)?;
                self.statements(body)?;
            }
        }
        self.leave();
        Ok(())
    }

    /// Crea las funciones declaradas en una lista de sentencias, que existen desde el principio.
    pub(super) fn hoist_functions(&mut self, body: &[Stmt]) -> Result {
        for stmt in body {
            let StmtKind::Function(function) = &stmt.kind else { continue };
            let Some(name) = &function.name else { continue };
            self.hoist_function(function, name)?;
        }
        Ok(())
    }

    pub(super) fn hoist_function(&mut self, function: &Rc<Function>, name: &Name) -> Result {
        if let Target::Register { reg, .. } = self.lookup(name) {
            return self.function_value(function, None, reg);
        }
        let mark = self.mark();
        let dst = self.alloc()?;
        self.function_value(function, None, dst)?;
        self.init_name(name, dst);
        self.release(mark);
        Ok(())
    }
}

/// Registro que ya ocupa una variable al empezar: `this` el 0 y cada parámetro el suyo.
fn own_register(function: &Function, binding: &Binding) -> Option<Reg> {
    match binding.kind {
        BindingKind::This | BindingKind::DerivedThis => Some(0),
        // Si se puede mencionar antes de tiempo, tiene que parecer vacío hasta que le toque.
        BindingKind::Param if !binding.needs_check => {
            let is_it = |p: &PatternItem| matches!(&p.target.kind, PatternKind::Ident(name) if *name == binding.name);
            function.params.iter().rposition(is_it).map(|at| at as Reg + 1)
        }
        _ => None,
    }
}
