//! Qué parte del programa se señala cuando falla una instrucción.
//!
//! Una traza dice línea y columna, y los navegadores están de acuerdo en cuál: la `b` de `a.b`, el corchete de `a[b]`, el
//! segundo paréntesis de `f()()`, el operador de `a + b`. El árbol no guarda dónde está un operador ni un paréntesis, pero van
//! justo detrás de una subexpresión, y ahí se buscan.

use faro_js_syntax::ast::{BinaryOp, Expr, ExprKind, LogicalOp, Span};

use super::expr::is_comparison;
use crate::code::INTERMEDIATE_VALUE;

/// Cuántos eslabones de `a.b.c…` se miran para saber si alguno es una llamada.
const MAX_CHAIN: usize = 16;

/// Parte del fuente a la que se culpa cuando falla una instrucción.
#[derive(Debug, Clone, Copy)]
pub(super) struct Blame {
    /// Punto que señala la traza de la pila.
    pub(super) at: u32,
    /// Expresión que aparece en el mensaje.
    pub(super) span: Span,
}

impl Blame {
    /// Señala un punto sin citar ninguna expresión: el mensaje describe el valor.
    pub(super) fn at(at: u32) -> Blame {
        Blame { at, span: Span { start: at, end: at } }
    }
}

/// Algo a lo que se puede culpar.
pub(super) trait Culprit {
    fn blame(self, source: &str) -> Blame;
}

impl Culprit for Blame {
    fn blame(self, _: &str) -> Blame {
        self
    }
}

impl Culprit for Span {
    fn blame(self, _: &str) -> Blame {
        Blame { at: self.start, span: self }
    }
}

impl Culprit for &Expr {
    fn blame(self, source: &str) -> Blame {
        Blame { at: point_of(self, source), span: quoted(self) }
    }
}

/// El trozo del programa que representa a una expresión en los mensajes. V8 no cita las cadenas opcionales enteras, ni incluye
/// el `?.` que va detrás de un eslabón.
pub(super) fn quoted(e: &Expr) -> Span {
    match &e.kind {
        ExprKind::Chain(_) => INTERMEDIATE_VALUE,
        ExprKind::Optional(inner) => quoted(inner),
        _ => e.span,
    }
}

/// Dónde empieza lo siguiente que hay en el programa a partir de `from`, sin contar blancos, comentarios ni los paréntesis que
/// cierran la expresión que acaba ahí.
pub(super) fn next_token(source: &str, from: u32) -> u32 {
    let mut at = from as usize;
    while let Some(rest) = source.get(at..) {
        let mut chars = rest.chars();
        let skipped = match chars.next() {
            Some(c) if c.is_whitespace() || c == ')' || c == '\u{feff}' => Some(c.len_utf8()),
            Some('/') => match chars.next() {
                Some('*') => rest.find("*/").map(|end| end + 2),
                Some('/') => rest.find(['\n', '\r', '\u{2028}', '\u{2029}']),
                _ => None,
            },
            _ => None,
        };
        match skipped {
            Some(length) => at += length,
            None => break,
        }
    }
    at as u32
}

/// Lo que señala V8 si una sentencia es esta expresión.
pub(super) fn statement_point(e: &Expr, source: &str) -> u32 {
    // `a + b + c` es para él una sola operación con tres operandos, y está donde el primero.
    let mut chain = e;
    while let Some(left) = same_operation(chain) {
        chain = left;
    }
    match &chain.kind {
        ExprKind::Binary(_, first, _) | ExprKind::Logical(_, first, _) if !std::ptr::eq(chain, e) => {
            return statement_point(first, source);
        }
        _ => {}
    }
    match &e.kind {
        ExprKind::Logical(LogicalOp::Nullish, _, right) => right.span.start,
        ExprKind::Logical(_, left, _) | ExprKind::Update { prefix: false, target: left, .. } => {
            next_token(source, left.span.end)
        }
        ExprKind::Update { target, .. } => point_of(target, source),
        ExprKind::Sequence(items) => match &items[..] {
            [_, second] => statement_point(second, source),
            [first, ..] => statement_point(first, source),
            [] => e.span.start,
        },
        _ => point_of(e, source),
    }
}

/// El primer operando, si es otra operación con el mismo operador.
fn same_operation(e: &Expr) -> Option<&Expr> {
    match &e.kind {
        ExprKind::Binary(op, left, _) if !is_comparison(*op) && *op != BinaryOp::Exp => {
            matches!(&left.kind, ExprKind::Binary(inner, ..) if inner == op).then_some(left)
        }
        ExprKind::Logical(op, left, _) => {
            matches!(&left.kind, ExprKind::Logical(inner, ..) if inner == op).then_some(left)
        }
        _ => None,
    }
}

fn point_of(e: &Expr, source: &str) -> u32 {
    match &e.kind {
        ExprKind::Member(object, name) => match is_after_call(object) {
            true => next_token(source, object.span.end),
            false => name_at_the_end(e, name),
        },
        ExprKind::PrivateMember(object, name) => match is_after_call(object) {
            true => next_token(source, object.span.end),
            false => name_at_the_end(e, name) - 1,
        },
        ExprKind::SuperMember(name) => name_at_the_end(e, name),
        ExprKind::Index(object, _) => bracket(source, object.span.end),
        ExprKind::Call(callee, _) => match &callee.kind {
            ExprKind::Ident(_) => callee.span.start,
            // En `promesa.catch(f)` señala al paréntesis, porque `catch` no es un identificador.
            ExprKind::Member(_, name) | ExprKind::SuperMember(name) if !is_reserved(name) => {
                name_at_the_end(callee, name)
            }
            _ => bracket(source, callee.span.end),
        },
        ExprKind::TaggedTemplate(left, _)
        | ExprKind::Binary(_, left, _)
        | ExprKind::AssignOp(_, left, _)
        | ExprKind::AssignLogical(_, left, _) => next_token(source, left.span.end),
        ExprKind::Assign(target, _) => next_token(source, target.span.end),
        // `#x in objeto`
        ExprKind::PrivateIn(name, _) => next_token(source, e.span.start + name.len() as u32 + 1),
        ExprKind::Chain(inner) | ExprKind::Optional(inner) => point_of(inner, source),
        _ => e.span.start,
    }
}

/// Verdadero para las palabras que no pueden ser el nombre de una variable, ni siquiera en código no estricto.
fn is_reserved(name: &str) -> bool {
    matches!(
        name,
        "break"
            | "case"
            | "catch"
            | "class"
            | "const"
            | "continue"
            | "debugger"
            | "default"
            | "delete"
            | "do"
            | "else"
            | "enum"
            | "export"
            | "extends"
            | "false"
            | "finally"
            | "for"
            | "function"
            | "if"
            | "import"
            | "in"
            | "instanceof"
            | "new"
            | "null"
            | "return"
            | "switch"
            | "this"
            | "throw"
            | "true"
            | "try"
            | "typeof"
            | "var"
            | "void"
            | "while"
            | "with"
    )
}

/// El nombre de `objeto.nombre` va justo al final.
fn name_at_the_end(e: &Expr, name: &str) -> u32 {
    e.span.end.saturating_sub(name.len() as u32).max(e.span.start)
}

/// El paréntesis o el corchete que hay detrás de una expresión, quizá con un `?.` en medio.
fn bracket(source: &str, end: u32) -> u32 {
    let at = next_token(source, end);
    let is_optional = source.get(at as usize..).is_some_and(|rest| rest.starts_with("?."));
    if is_optional { next_token(source, at + 2) } else { at }
}

/// Verdadero si detrás de este objeto V8 señala el punto y no el nombre: es lo que hace después de una llamada o de un `?.`.
fn is_after_call(object: &Expr) -> bool {
    let mut object = object;
    for _ in 0..MAX_CHAIN {
        object = match &object.kind {
            ExprKind::Call(..) | ExprKind::Optional(_) => return true,
            ExprKind::Member(inner, _) | ExprKind::PrivateMember(inner, _) | ExprKind::Index(inner, _) => inner,
            _ => return false,
        };
    }
    false
}

#[cfg(test)]
mod tests {
    use faro_js_syntax::ast::StmtKind;
    use faro_js_syntax::{ScriptOptions, parse_script};

    use super::*;

    #[test]
    fn se_senala_el_mismo_punto_que_en_v8() {
        // El acento circunflejo va delante del punto al que hay que culpar.
        for marked in [
            "a.b.^c",
            "a^[b]",
            "a[b] /* ( */ ^[c]",
            "^f(1)",
            "a.^f(1)",
            "a.catch^(1)",
            "a.delete ^(1)",
            "f()^(1)",
            "(f())^(2)",
            "a['b'] // (\n ^(1)",
            "(0, f) ^()",
            "a?.b?.^(1)",
            "a^?.b",
            "a?.b^.c",
            "a.b().c^.d",
            "a.b().^c()",
            "a ^+ b",
            "a * b ^- c",
            "(a) ^in b",
            "a.b ^= 1",
            "a.b ^+= 1",
            "f^`x`",
            "^new f(1)",
            "^-a",
        ] {
            let source = marked.replace('^', "");
            let program = parse_script(&source, &ScriptOptions::default()).expect("es un programa correcto");
            let Some(StmtKind::Expr(e)) = program.body.first().map(|s| &s.kind) else { panic!("{source}") };
            assert_eq!(e.blame(&source).at as usize, marked.find('^').unwrap(), "{marked}");
        }
    }
}
