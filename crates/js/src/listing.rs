//! El bytecode escrito para leerlo: sirve para entender qué hace el compilador y para saber dónde se va el tiempo.

use std::fmt::Write;
use std::rc::Rc;

use faro_js_syntax::parse_script;

use crate::code::{Code, Op, Source};
use crate::compiler::{self, ProgramKind};
use crate::{Context, JsResult, Script};

impl Context {
    /// Compila un guion con todas sus funciones, sin ejecutarlo, y escribe sus instrucciones.
    ///
    /// ```
    /// use faro_js::{Context, Script};
    ///
    /// let mut ctx = Context::new();
    /// let script = Script { source: "function next(n) { return n + 1; }", name: "a.js", first_line: 1 };
    /// let listing = ctx.disassemble(&script).unwrap();
    /// assert!(listing.contains("function next") && listing.contains("AddInt"));
    /// ```
    ///
    /// # Errors
    ///
    /// Los de [`eval`](Context::eval) cuando el programa no se puede analizar o es demasiado grande.
    pub fn disassemble(&mut self, script: &Script<'_>) -> JsResult<String> {
        let source = Source::at_line(script.name, script.source.to_owned(), script.first_line);
        let program = parse_script(&source.text, &Default::default()).map_err(|e| self.syntax_failure(&source, &e))?;
        let heap = self.heap().clone();
        let env = compiler::Env { heap: &heap, stack_limit: self.stack_limit() };
        let mut out = String::new();
        let result = compiler::compile_program(&env, &source, &program, ProgramKind::Script, None)
            .and_then(|code| write_code(&mut out, &env, &format!("guion {}", script.name), &code));
        result.map_err(|error| self.compile_error(&source, &error))?;
        Ok(out)
    }
}

/// Escribe una función y las que contiene.
fn write_code(out: &mut String, env: &compiler::Env<'_>, title: &str, code: &Rc<Code>) -> compiler::Result {
    // Escribir en un `String` no falla.
    let _ = writeln!(out, "{title}: {} parámetros, {} registros", code.params, code.registers);
    let mut line = 0;
    for (pc, op) in code.ops.iter().enumerate() {
        let here = code.position(pc).map_or(line, |position| code.source.locate(position.at).0);
        let shown = if here == line { String::new() } else { here.to_string() };
        line = here;
        let text = format!("{op:?}").replace(" { ", " ").replace(" }", "");
        let note = note(code, pc, *op).map(|note| format!("  ; {note}")).unwrap_or_default();
        let _ = writeln!(out, "{shown:>5} {pc:>5}  {text}{note}");
    }
    for handler in &code.handlers {
        let (start, end, target) = (handler.start, handler.end, handler.target);
        let _ = writeln!(out, "      try de {start} a {end}: sigue en {target}, con la excepción en {}", handler.dst);
    }
    for template in &code.functions {
        let title = format!("\nfunction {}", template.name);
        write_code(out, env, &title, &compiler::compile_function(env, template)?)?;
    }
    Ok(())
}

/// Lo que no se ve en los números de una instrucción: la propiedad, la constante o el destino del salto.
fn note(code: &Code, pc: usize, op: Op) -> Option<String> {
    let near = |to: crate::code::Near| Some(format!("a {}", pc as i64 + 1 + i64::from(to.get())));
    match op {
        Op::GetProp { cache, .. }
        | Op::GetLength { cache, .. }
        | Op::SetProp { cache, .. }
        | Op::InitProp { cache, .. } => Some(code.caches[usize::from(cache)].key.to_string()),
        Op::GetGlobal { cache, .. }
        | Op::TypeofGlobal { cache, .. }
        | Op::SetGlobal { cache, .. }
        | Op::InitGlobal { cache, .. } => Some(code.caches[cache as usize].key.to_string()),
        Op::LoadConst { index, .. } => Some(format!("{:?}", code.constants[index as usize])),
        Op::MakeFunction { index, .. } => Some(code.functions[index as usize].name.to_string()),
        Op::JumpLt { to, .. }
        | Op::JumpLe { to, .. }
        | Op::JumpGt { to, .. }
        | Op::JumpGe { to, .. }
        | Op::JumpEq { to, .. }
        | Op::JumpStrictEq { to, .. }
        | Op::JumpNotLt { to, .. }
        | Op::JumpNotLe { to, .. }
        | Op::JumpNotGt { to, .. }
        | Op::JumpNotGe { to, .. }
        | Op::JumpNotEq { to, .. }
        | Op::JumpNotStrictEq { to, .. }
        | Op::JumpLtInt { to, .. }
        | Op::JumpNotLtInt { to, .. }
        | Op::JumpGtInt { to, .. }
        | Op::JumpNotGtInt { to, .. }
        | Op::JumpStrictEqInt { to, .. }
        | Op::JumpNotStrictEqInt { to, .. }
        | Op::IterNext { to, .. }
        | Op::IterResult { to, .. }
        | Op::ForInNext { to, .. } => near(to),
        _ => None,
    }
}
