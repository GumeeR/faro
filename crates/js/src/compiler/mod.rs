//! De árbol sintáctico a bytecode.
//!
//! El trabajo se reparte así:
//!
//! - [`resolve`]: antes de nada, averigua qué variables captura cada función. Lo que pregunta sobre el árbol está en [`declared`].
//! - [`emit`]: instrucciones, saltos, registros y tablas.
//! - [`names`]: dónde vive cada variable y cómo se lee y se escribe.
//! - [`program`], [`module`] y [`function`]: el principio de cada programa y de cada función: parámetros, `arguments`,
//!   declaraciones.
//! - [`expr`], [`assign`], [`call`], [`literal`], [`pattern`] y [`class`]: expresiones.
//! - [`blame`] y [`position`]: qué parte del programa se señala cuando algo falla.
//! - [`stmt`] y [`control`]: sentencias, y los saltos que atraviesan un `finally` o un `for…of`.

mod assign;
mod blame;
mod call;
mod class;
mod control;
mod declared;
mod emit;
mod expr;
mod function;
mod literal;
mod module;
mod names;
mod pattern;
mod position;
mod program;
mod resolve;
mod scope;
mod stmt;

use std::rc::Rc;

use faro_base::lifespan::short_lived;
use faro_js_syntax::ast::Program;
use faro_js_syntax::parse_again;

pub(crate) use module::{Dependency, ExportSource, ImportedName, ModuleInfo, compile_module};
pub(crate) use resolve::Analysis;
pub(crate) use scope::{BindingKind, Scope, ScopeKind, ScopeVar, hidden};

use crate::code::{Body, Code, Source, Template, Tree};
use crate::gc::Heap;

/// Por qué no se puede compilar un programa correcto: algo pasa de lo que cabe en una instrucción.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum CompileError {
    /// Anida demasiado para la pila disponible.
    TooDeep,
    /// Una sola función tiene demasiadas variables, constantes o instrucciones.
    TooLarge,
    /// Una expresión regular no es correcta: el mensaje y dónde está.
    BadRegex(String, u32),
}

pub(crate) type Result<T = ()> = std::result::Result<T, CompileError>;

/// Lo que el compilador necesita del motor.
#[derive(Clone)]
pub(crate) struct Env<'a> {
    pub(crate) heap: &'a Rc<Heap>,
    /// Dirección de la pila de Rust que no hay que pasar.
    pub(crate) stack_limit: usize,
}

/// Clase de programa que se compila.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum ProgramKind {
    Script,
    /// `eval`. Es directo si puede ver las variables de quien lo llama.
    Eval {
        direct: bool,
    },
    /// Una función creada a partir de textos. Su nombre no es una variable que ella pueda usar.
    Function,
}

/// Compila un guion o el código de un `eval`. `scope` son los ámbitos que rodean a un `eval` directo.
pub(crate) fn compile_program(
    env: &Env<'_>,
    source: &Rc<Source>,
    program: &Program,
    kind: ProgramKind,
    scope: Option<Rc<Scope>>,
) -> Result<Rc<Code>> {
    let analysis = Analysis::of(program, kind, env)?;
    let code = emit::Compiler::new(env, source.clone(), analysis, scope).program(program, kind)?;
    source.forget_tree();
    Ok(code)
}

/// Compila una función, si no lo estaba ya.
pub(crate) fn compile_function(env: &Env<'_>, template: &Template) -> Result<Rc<Code>> {
    if let Some(code) = template.code.get() {
        return Ok(code.clone());
    }
    let source = &template.source;
    let (body, analysis) = match &*template.tree.borrow() {
        Some(Tree::Whole { body, analysis, .. }) => (body.clone(), analysis.clone()),
        Some(Tree::Released { place, names_itself }) => {
            // Ya se analizó una vez, así que solo puede fallar por falta de pila.
            let function = short_lived(|| parse_again(&source.text, source.is_module.get(), place));
            let function = function.map_err(|_| CompileError::TooDeep)?;
            let analysis = Analysis::of_function(&function, *names_itself, env)?;
            (Body::Function(function), analysis)
        }
        None => return Err(CompileError::TooLarge),
    };
    let compiler = emit::Compiler::new(env, source.clone(), analysis, template.scope.clone());
    let code = compiler.function(template, &body)?;
    let code = template.code.get_or_init(|| code).clone();
    // El árbol ya no hace falta: ocupa bastante más que el bytecode.
    template.tree.take();
    Ok(code)
}
