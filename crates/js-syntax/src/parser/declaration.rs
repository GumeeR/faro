//! Declaraciones: `var`, `let`, `const`, funciones y clases.

use std::rc::Rc;

use super::function::FunctionHead;
use super::pattern::Binding;
use super::{Parse, Parser};
use crate::ast::{Class, Function, FunctionKind, PatternKind, Span, StmtKind, VarDecl, VarKind};
use crate::names::NameId;
use crate::scopes::Lexical;
use crate::token::Tok;

/// Dónde está una lista de variables.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum VarPlace {
    /// Es una sentencia.
    Statement,
    /// Es la primera parte de un `for`, y podría seguirla un `in` o un `of`.
    ForHead,
}

/// Lo que solo le importa a un `for` de la lista de variables que tiene delante.
pub(super) struct ForHeadNotes {
    /// Desde la primera variable hasta la última.
    pub(super) bindings: Span,
    /// Desde el final de la primera variable con valor inicial hasta el final de este.
    pub(super) initializer: Option<Span>,
}

impl Parser<'_> {
    /// `let` empieza una declaración si detrás viene algo que se pueda declarar, aunque sea en otra línea. Si no, es una
    /// variable que se llama así.
    pub(super) fn is_let_declaration(&mut self) -> bool {
        if self.tok.kind != Tok::Let {
            return false;
        }
        match self.lexer.peek().kind {
            Tok::LeftBrace | Tok::LeftBracket => true,
            Tok::StrictReserved | Tok::EscapedStrictReserved => !self.strict,
            kind => kind.is_identifier(),
        }
    }

    pub(super) fn variable_statement(&mut self) -> Parse<StmtKind> {
        let (declaration, _) = self.variables(VarPlace::Statement)?;
        self.semicolon()?;
        Ok(StmtKind::Var(declaration))
    }

    /// `var a = 1, {b} = c`, sin el punto y coma. El símbolo en curso es `var`, `let` o `const`.
    pub(super) fn variables(&mut self, place: VarPlace) -> Parse<(VarDecl, ForHeadNotes)> {
        let (kind, how) = match self.tok.kind {
            Tok::Var => (VarKind::Var, Binding::Var),
            Tok::Let => (VarKind::Let, Binding::Lexical),
            _ => (VarKind::Const, Binding::Lexical),
        };
        self.next();
        let first = self.tok.start;
        let mut items = Vec::with_capacity(1);
        let mut initializer = None;
        loop {
            let start = self.tok.start;
            let target = self.binding_target(how)?;
            let target_end = self.prev;
            let mut value = None;
            if self.eat(Tok::Assign) {
                value = Some(self.assign()?);
                initializer.get_or_insert(self.since(target_end.start));
            } else if place == VarPlace::Statement || !self.at_in_or_of() {
                let is_pattern = !matches!(target.kind, PatternKind::Ident(_));
                if is_pattern || kind == VarKind::Const {
                    let what = if is_pattern { "destructuring" } else { "const" };
                    return self.fail(self.since(start), format!("Missing initializer in {what} declaration"));
                }
            }
            items.push((target, value));
            if !self.eat(Tok::Comma) {
                break;
            }
        }
        Ok((VarDecl { kind, items }, ForHeadNotes { bindings: self.since(first), initializer }))
    }

    /// El símbolo en curso separa las dos partes de un `for…in` o de un `for…of`.
    pub(super) fn at_in_or_of(&self) -> bool {
        self.tok.kind == Tok::In || self.tok.kind == Tok::Of && !self.tok.has_escape
    }

    /// Declaración de función. `start` es donde empieza el `async`, si lo hay, y el símbolo en curso es `function`.
    ///
    /// Con `allows_anonymous` se admite `export default function () {}`.
    pub(super) fn function_declaration(
        &mut self,
        start: u32,
        is_async: bool,
        allows_anonymous: bool,
    ) -> Parse<Rc<Function>> {
        self.next();
        let is_generator = self.eat(Tok::Mul);
        let (mut id, mut strict_name) = (None, None);
        let token = self.tok;
        if token.kind != Tok::LeftParen {
            strict_name = self.check_function_name(&token)?;
            id = Some(self.word());
            self.next();
        } else if !allows_anonymous {
            return self.fail(self.prev, "Function statements require a function name");
        }
        let name = id.map(|id| self.name(id));
        let kind = FunctionKind::Normal;
        let function = self.function(FunctionHead { start, kind, is_async, is_generator, name, strict_name })?;
        if let Some(id) = id {
            self.declare_function(id, function.span, !is_async && !is_generator)?;
        }
        Ok(function)
    }

    /// En lo más alto de una función o de un guion, una función se declara como un `var`; en un bloque o en un módulo, como
    /// un `let`. Las corrientes se pueden repetir dentro de un bloque si el código no es estricto (anexo B).
    fn declare_function(&mut self, id: NameId, span: Span, is_plain: bool) -> Parse<()> {
        let is_module_top = self.is_module && self.context.is_module_top;
        let result = if self.scopes.is_function_top() && !is_module_top {
            self.scopes.declare_var(id, span.start)
        } else if is_plain && !self.strict {
            self.scopes.declare_lexical(id, Lexical::SloppyFunction)
        } else {
            self.scopes.declare_lexical(id, Lexical::Plain)
        };
        result.or_else(|conflict| self.redeclared(id, span, conflict))
    }

    /// Declaración de clase. Con `allows_anonymous` se admite `export default class {}`.
    pub(super) fn class_declaration(&mut self, allows_anonymous: bool) -> Parse<Class> {
        let start = self.tok.start;
        self.next();
        if allows_anonymous && matches!(self.tok.kind, Tok::Extends | Tok::LeftBrace) {
            return self.class(start, None);
        }
        let (id, name) = self.class_name()?;
        let class = self.class(start, Some(name))?;
        let result = self.scopes.declare_lexical(id, Lexical::Plain);
        result.or_else(|conflict| self.redeclared(id, class.span, conflict))?;
        Ok(class)
    }
}
