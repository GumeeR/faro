//! Módulos.
//!
//! El ámbito de un módulo no lo crea su código: existe desde que se enlaza, porque otros módulos pueden leer sus variables
//! y llamar a sus funciones antes de que empiece a ejecutarse.

use std::rc::Rc;

use faro_js_syntax::ast::*;

use super::declared::pattern_names;
use super::emit::Compiler;
use super::names::{Place, Target};
use super::resolve::{DEFAULT_EXPORT, NodeKey, Part};
use super::scope::{Scope, ScopeKind};
use super::{Analysis, Env, ProgramKind, Result};
use crate::JsString;
use crate::code::{Code, Op, Source};

/// Módulo compilado.
pub(crate) struct ModuleInfo {
    pub(crate) code: Rc<Code>,
    pub(crate) scope: Rc<Scope>,
    /// Funciones que existen antes de ejecutarlo: su hueco en el ámbito y su puesto en `code.functions`.
    pub(crate) functions: Vec<(u32, u32)>,
    /// Módulos de los que depende, sin repetir y en el orden en que aparecen.
    pub(crate) requests: Vec<Dependency>,
    /// Lo que importa, en el orden de `scope.imports`: de qué módulo y con qué nombre.
    pub(crate) imports: Vec<(usize, ImportedName)>,
    pub(crate) exports: Vec<(JsString, ExportSource)>,
    /// Módulos que se reexportan enteros con `export * from`.
    pub(crate) stars: Vec<usize>,
}

/// Dependencia de un módulo.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Dependency {
    pub(crate) specifier: JsString,
    pub(crate) attributes: Vec<(JsString, JsString)>,
}

/// Qué se toma de otro módulo.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum ImportedName {
    /// Todo, como un objeto.
    Namespace,
    Named(JsString),
}

/// De dónde sale algo que se exporta.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum ExportSource {
    /// Hueco del ámbito.
    Local(u32),
    /// De otro módulo.
    Indirect(usize, ImportedName),
}

/// Compila un módulo.
pub(crate) fn compile_module(env: &Env<'_>, source: &Rc<Source>, program: &Program) -> Result<ModuleInfo> {
    let analysis = Analysis::of(program, ProgramKind::Script, env)?;
    let info = Compiler::new(env, source.clone(), analysis, None).module(program)?;
    source.forget_tree();
    Ok(info)
}

/// Las dependencias, mientras se recogen.
#[derive(Default)]
struct Links {
    requests: Vec<Dependency>,
    names: Vec<Name>,
    imports: Vec<(usize, ImportedName)>,
}

impl Links {
    fn request(&mut self, specifier: &Text, attributes: &[(Text, Text)]) -> usize {
        let text = |t: &Text| JsString::from_utf16(t);
        let request = Dependency {
            specifier: text(specifier),
            attributes: attributes.iter().map(|(k, v)| (text(k), text(v))).collect(),
        };
        self.requests.iter().position(|r| *r == request).unwrap_or_else(|| {
            self.requests.push(request);
            self.requests.len() - 1
        })
    }

    fn gather(program: &Program) -> Links {
        let mut links = Links::default();
        for stmt in &program.body {
            match &stmt.kind {
                StmtKind::Import(import) => {
                    let request = links.request(&import.source, &import.attributes);
                    for item in &import.items {
                        let name = match &item.imported {
                            ImportName::Default => ImportedName::Named(JsString::new("default")),
                            ImportName::Namespace => ImportedName::Namespace,
                            ImportName::Named(text) => ImportedName::Named(JsString::from_utf16(text)),
                        };
                        links.names.push(item.local.clone());
                        links.imports.push((request, name));
                    }
                }
                StmtKind::Export(export) => match &**export {
                    Export::From(_, source, attributes) | Export::All(_, source, attributes) => {
                        links.request(source, attributes);
                    }
                    _ => {}
                },
                _ => {}
            }
        }
        links
    }
}

impl Compiler<'_> {
    fn module(mut self, program: &Program) -> Result<ModuleInfo> {
        self.strict = true;
        self.is_async = program.has_top_level_await;
        let mut links = Links::gather(program);
        let bindings = self.bindings(NodeKey::new(program, Part::Program));
        let mark = self.mark();
        let (locals, vars) = self.place_variables(&bindings, |_| None)?;
        let imports = links.names.iter().map(|name| self.env.heap.lasting_name(name)).collect();
        let scope = Scope::new(None, ScopeKind::Module, vars, imports);
        self.open_frame(locals, Some(scope.clone()), None, mark, ScopeKind::Module);
        let functions = self.module_functions(program)?;
        let (exports, stars) = self.exports(program, &mut links);
        for local in self.frame_locals() {
            if let Place::Register(dst) = local.place {
                self.emit(if local.needs_check { Op::LoadEmpty { dst } } else { Op::LoadUndefined { dst } });
            }
        }
        self.statements(&program.body)?;
        self.emit(Op::ReturnUndefined);
        let code = self.finish(0)?;
        let Links { requests, imports, .. } = links;
        Ok(ModuleInfo { code, scope, functions, requests, imports, exports, stars })
    }

    /// Hueco del ámbito del módulo en el que está una variable.
    fn module_slot(&self, name: &str) -> Option<u32> {
        match self.lookup(name) {
            Target::Slot { slot, .. } => Some(u32::from(slot)),
            _ => None,
        }
    }

    fn module_functions(&mut self, program: &Program) -> Result<Vec<(u32, u32)>> {
        let mut functions = Vec::new();
        for stmt in &program.body {
            let (function, fallback) = match &stmt.kind {
                StmtKind::Function(function) => (function, ""),
                StmtKind::Export(export) => match &**export {
                    Export::Declaration(Stmt { kind: StmtKind::Function(function), .. }) => (function, ""),
                    Export::DefaultDeclaration(Stmt { kind: StmtKind::Function(function), .. }) => {
                        (function, "default")
                    }
                    _ => continue,
                },
                _ => continue,
            };
            let variable = function.name.as_deref().unwrap_or(DEFAULT_EXPORT);
            let Some(slot) = self.module_slot(variable) else { continue };
            let name = JsString::new(function.name.as_deref().unwrap_or(fallback));
            let template = self.function_template(function, name)?;
            functions.push((slot, self.add_function(template)));
        }
        Ok(functions)
    }

    fn exports(&self, program: &Program, links: &mut Links) -> (Vec<(JsString, ExportSource)>, Vec<usize>) {
        let mut exports = Vec::new();
        let mut stars = Vec::new();
        let text = |t: &Text| JsString::from_utf16(t);
        for stmt in &program.body {
            let StmtKind::Export(export) = &stmt.kind else { continue };
            let mut local = |name: &str, exported: JsString| {
                // Reexportar algo importado enlaza directamente con el módulo del que viene.
                let source = match self.lookup(name) {
                    Target::Import { index, .. } => {
                        let (request, name) = links.imports[usize::from(index)].clone();
                        ExportSource::Indirect(request, name)
                    }
                    Target::Slot { slot, .. } => ExportSource::Local(u32::from(slot)),
                    _ => return,
                };
                exports.push((exported, source));
            };
            match &**export {
                Export::Declaration(stmt) => match &stmt.kind {
                    StmtKind::Var(decl) => decl
                        .items
                        .iter()
                        .for_each(|(pattern, _)| pattern_names(pattern, &mut |name| local(name, JsString::new(name)))),
                    StmtKind::Function(function) => {
                        function.name.iter().for_each(|name| local(name, JsString::new(name)));
                    }
                    StmtKind::Class(class) => class.name.iter().for_each(|name| local(name, JsString::new(name))),
                    _ => {}
                },
                Export::DefaultExpr(_) => local(DEFAULT_EXPORT, JsString::new("default")),
                Export::DefaultDeclaration(stmt) => {
                    let name = match &stmt.kind {
                        StmtKind::Function(function) => function.name.as_deref(),
                        StmtKind::Class(class) => class.name.as_deref(),
                        _ => None,
                    };
                    local(name.unwrap_or(DEFAULT_EXPORT), JsString::new("default"));
                }
                Export::Names(names) => names.iter().for_each(|(name, exported)| local(name, text(exported))),
                Export::From(names, source, attributes) => {
                    let request = links.request(source, attributes);
                    exports.extend(names.iter().map(|(name, exported)| {
                        (text(exported), ExportSource::Indirect(request, ImportedName::Named(text(name))))
                    }));
                }
                Export::All(Some(name), source, attributes) => {
                    let request = links.request(source, attributes);
                    exports.push((text(name), ExportSource::Indirect(request, ImportedName::Namespace)));
                }
                Export::All(None, source, attributes) => stars.push(links.request(source, attributes)),
            }
        }
        (exports, stars)
    }
}
