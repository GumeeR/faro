//! Funciones de todas las clases: parámetros, cuerpo, directivas y flechas.

use std::mem::replace;
use std::rc::Rc;

use super::context::{Cover, FunctionContext, Note};
use super::expression::{INVALID_TARGET, STRICT_EVAL_ARGUMENTS, is_property, simple_pattern};
use super::pattern::{Binding, Usage};
use super::{Parse, Parser, expr};
use crate::FunctionPlace;
use crate::ast::{
    Element, Expr, ExprKind, Facts, Function, FunctionBody, FunctionKind, Name, Pattern, PatternItem, PatternKind,
    Program, Span, Stmt, StmtKind,
};
use crate::token::{Legacy, Tok, Token, Value};

/// Lo que ya se sabe de una función al llegar a sus parámetros.
pub(super) struct FunctionHead {
    /// Donde empieza su texto.
    pub(super) start: u32,
    pub(super) kind: FunctionKind,
    pub(super) is_async: bool,
    pub(super) is_generator: bool,
    pub(super) name: Option<Name>,
    /// Error que supondría su nombre si la función resulta ser estricta.
    pub(super) strict_name: Option<Note>,
}

/// Lo que ya se sabe de una flecha al llegar al `=>`, además de sus parámetros.
pub(super) struct ArrowHead {
    pub(super) start: u32,
    pub(super) is_async: bool,
    /// Lo irregular de los parámetros, que se leyeron como expresiones.
    pub(super) cover: Cover,
    /// Lo visto en sus parámetros.
    pub(super) facts: Facts,
    /// `...resto`, si ya se leyó como patrón.
    pub(super) rest: Option<Pattern>,
}

/// Lo que hay que recuperar al salir de una función.
struct Outer {
    context: FunctionContext,
    strict: bool,
    allow_in: bool,
}

impl Parser<'_> {
    fn enter_function(&mut self, context: FunctionContext) -> Outer {
        self.scopes.enter_function();
        Outer { context: replace(&mut self.context, context), strict: self.strict, allow_in: self.allow_in }
    }

    /// Vuelve a la función de fuera, a la que suma lo visto en la que acaba. Devuelve eso mismo y si era estricta.
    fn leave_function(&mut self, outer: Outer, is_arrow: bool) -> (Facts, bool) {
        self.scopes.leave_function();
        let facts = replace(&mut self.context, outer.context).facts;
        self.context.facts.include(facts, is_arrow);
        self.allow_in = outer.allow_in;
        (facts, replace(&mut self.strict, outer.strict))
    }

    /// Una función que no es una flecha, desde el paréntesis de los parámetros hasta la llave que la cierra.
    pub(super) fn function(&mut self, head: FunctionHead) -> Parse<Rc<Function>> {
        let context = FunctionContext::function(head.kind, head.is_async, head.is_generator, self.labels.len());
        let outer = self.enter_function(context);
        let params_end = self.params_end.take();
        self.allow_in = true;
        self.context.strict_name = head.strict_name;
        self.check_strict_names()?;

        let open = self.tok.start;
        self.expect(Tok::LeftParen)?;
        self.context.in_params = true;
        let params = self.formal_params();
        let (params, rest) = self.check_params_end(params, params_end)?;
        self.context.in_params = false;
        self.expect(Tok::RightParen)?;
        self.check_accessor_params(head.kind, params.len(), rest.is_some(), open)?;

        let is_simple = has_only_names(&params, &rest);
        self.check_duplicate_params(!is_simple || head.kind != FunctionKind::Normal)?;
        self.expect(Tok::LeftBrace)?;
        let body = self.statements_with_directives(is_simple, Tok::RightBrace)?;
        self.next();
        let (facts, strict) = self.leave_function(outer, false);
        Ok(Rc::new(Function {
            name: head.name,
            kind: head.kind,
            is_async: head.is_async,
            is_generator: head.is_generator,
            strict,
            params,
            rest,
            body: FunctionBody::Block(body),
            facts,
            span: self.since(head.start),
            params_start: open,
        }))
    }

    /// `FormalParameters`, sin los paréntesis.
    fn formal_params(&mut self) -> Parse<(Vec<PatternItem>, Option<Pattern>)> {
        let (mut params, mut rest) = (Vec::new(), None);
        while self.tok.kind != Tok::RightParen {
            if self.eat(Tok::Ellipsis) {
                rest = Some(self.binding_target(Binding::Param)?);
                match self.tok.kind {
                    Tok::Assign => {
                        return self.fail(self.tok.span(), "Rest parameter may not have a default initializer");
                    }
                    Tok::Comma => return self.fail(self.tok.span(), "Rest parameter must be last formal parameter"),
                    _ => break,
                }
            }
            let target = self.binding_target(Binding::Param)?;
            params.push(PatternItem { target, default: self.initializer()? });
            if !self.eat(Tok::Comma) {
                break;
            }
        }
        Ok((params, rest))
    }

    /// Un `get` no tiene parámetros, y un `set` tiene exactamente uno.
    fn check_accessor_params(&mut self, kind: FunctionKind, count: usize, has_rest: bool, open: u32) -> Parse<()> {
        let message = match kind {
            FunctionKind::Getter if count > 0 || has_rest => "Getter must not have any formal parameters.",
            FunctionKind::Setter if has_rest && count == 0 => "Setter function argument must not be a rest parameter",
            FunctionKind::Setter if count != 1 || has_rest => "Setter must have exactly one formal parameter.",
            _ => return Ok(()),
        };
        self.fail(self.since(open), message)
    }

    /// Solo se pueden repetir en una función corriente, con parámetros sencillos y en modo no estricto.
    fn check_duplicate_params(&mut self, forbids_duplicates: bool) -> Parse<()> {
        match self.context.duplicate_param {
            Some(span) if forbids_duplicates || self.strict => {
                self.fail(span, "Duplicate parameter name not allowed in this context")
            }
            _ => Ok(()),
        }
    }

    /// El nombre y los parámetros de una función estricta. Se comprueban al empezar y otra vez si el cuerpo se declara
    /// estricto.
    fn check_strict_names(&mut self) -> Parse<()> {
        if !self.strict {
            return Ok(());
        }
        match self.context.strict_name.or(self.context.strict_param) {
            Some(note) => self.fail(note.span, note.message),
            None => self.check_duplicate_params(true),
        }
    }

    /// Lista de sentencias precedida quizá de directivas, hasta el símbolo `end`, que no consume.
    ///
    /// `is_simple` dice si los parámetros son solo nombres: si no lo son, no se admite `"use strict"`, porque sus valores
    /// por defecto ya se habrían analizado sin serlo.
    pub(super) fn statements_with_directives(&mut self, is_simple: bool, end: Tok) -> Parse<Vec<Stmt>> {
        let mut body = Vec::new();
        let mut legacy: Option<(Legacy, u32)> = None;
        while self.tok.kind == Tok::String {
            let token = self.tok;
            let statement = self.statement_list_item()?;
            // Una directiva es una cadena y nada más: ni `"use strict" + 1` ni `("use strict")` lo son.
            let is_directive = matches!(&statement.kind, StmtKind::Expr(value)
                if matches!(value.kind, ExprKind::String(_)) && value.span == token.span());
            body.push(statement);
            if !is_directive {
                break;
            }
            if let Value::Legacy(kind, at) = token.value {
                legacy.get_or_insert((kind, at));
            }
            if self.is_use_strict(&token) {
                if !is_simple {
                    let message = "Illegal 'use strict' directive in function with non-simple parameter list";
                    return self.fail(token.span(), message);
                }
                self.strict = true;
                self.check_strict_names()?;
            }
            if self.strict
                && let Some((legacy, at)) = legacy
            {
                return self.fail_legacy(legacy, at);
            }
        }
        while self.tok.kind != end {
            body.push(self.statement_list_item()?);
        }
        Ok(body)
    }

    /// Se compara el texto y no el valor: `"use\x20strict"` no es la directiva.
    fn is_use_strict(&self, token: &Token) -> bool {
        matches!(self.lexer.text(token.span()), "\"use strict\"" | "'use strict'")
    }

    // ----------------------------------------------------------------------------------- expresiones de función

    /// Verdadero si aquí empieza `async function`, que tiene que ir en una sola línea.
    pub(super) fn is_async_function(&mut self) -> bool {
        if self.tok.kind != Tok::Async || self.tok.has_escape {
            return false;
        }
        let next = self.lexer.peek();
        next.kind == Tok::Function && !next.newline_before
    }

    pub(super) fn async_function_expression(&mut self) -> Parse<Expr> {
        let start = self.tok.start;
        self.next();
        self.function_expression(start, true)
    }

    /// `function a() {}` como expresión. `start` es donde empieza el `async`, si lo hay.
    pub(super) fn function_expression(&mut self, start: u32, is_async: bool) -> Parse<Expr> {
        self.next();
        let is_generator = self.eat(Tok::Mul);
        let (mut name, mut strict_name) = (None, None);
        if self.tok.kind != Tok::LeftParen {
            // El nombre de una expresión es de dentro de la función: `(function* yield() {})` no vale.
            let token = self.tok;
            let own = FunctionContext { is_async, is_generator, reserves_await: false, ..self.context };
            let outer = replace(&mut self.context, own);
            strict_name = self.check_function_name(&token)?;
            self.context = FunctionContext { facts: self.context.facts, ..outer };
            name = Some(self.word());
            self.next();
        }
        let name = name.map(|name| self.name(name));
        let kind = FunctionKind::Normal;
        let function = self.function(FunctionHead { start, kind, is_async, is_generator, name, strict_name })?;
        Ok(expr(ExprKind::Function(function), self.since(start)))
    }

    /// Comprueba el nombre de una función. Devuelve el error que sería si la función se declara estricta.
    pub(super) fn check_function_name(&mut self, token: &Token) -> Parse<Option<Note>> {
        self.check_identifier(token)?;
        let message = match token.kind {
            Tok::Eval | Tok::Arguments => STRICT_EVAL_ARGUMENTS,
            Tok::Let | Tok::Static | Tok::Yield | Tok::StrictReserved | Tok::EscapedStrictReserved => {
                "Unexpected strict mode reserved word"
            }
            _ => return Ok(None),
        };
        Ok(Some(Note { span: token.span(), message }))
    }

    // ------------------------------------------------------------------------------------------------- flechas

    /// `a => …`, con el nombre ya consumido.
    pub(super) fn single_param_arrow(&mut self, start: u32, param: &Token, is_async: bool) -> Parse<Expr> {
        self.check_identifier(param)?;
        if is_async && param.kind == Tok::Await {
            return self.fail(param.span(), "'await' is not a valid identifier name in an async function");
        }
        let facts = Facts { uses_arguments: param.kind == Tok::Arguments, ..Facts::default() };
        let outer = self.enter_function(self.context.arrow(is_async, facts, self.labels.len()));
        let name = self.word_of(param);
        self.declare(name, param.kind, param.span(), Binding::Param)?;
        let target = Pattern { kind: PatternKind::Ident(self.name(name)), span: param.span() };
        self.arrow_body(start, is_async, vec![PatternItem { target, default: None }], None, outer)
    }

    /// Una flecha cuyos parámetros se han leído como expresiones. El símbolo en curso es el `=>`.
    pub(super) fn arrow(&mut self, head: ArrowHead, params: impl Iterator<Item = Element>) -> Parse<Expr> {
        let outer = self.enter_function(self.context.arrow(head.is_async, head.facts, self.labels.len()));
        let converted = self.params_from(params, head.rest);
        let (params, rest) = self.first_error(converted, head.cover)?;
        for target in params.iter().map(|param| &param.target).chain(&rest) {
            self.declare_pattern(target, Binding::Param)?;
        }
        self.arrow_body(head.start, head.is_async, params, rest, outer)
    }

    fn params_from(
        &mut self,
        params: impl Iterator<Item = Element>,
        mut rest: Option<Pattern>,
    ) -> Parse<(Vec<PatternItem>, Option<Pattern>)> {
        let mut items = Vec::with_capacity(params.size_hint().0);
        for param in params {
            match param {
                Element::Expr(value) if is_property(&value.kind) => return self.fail(value.span, INVALID_TARGET),
                // Si es `eval`, el error sale al declararlo.
                Element::Expr(value) if matches!(value.kind, ExprKind::Ident(_)) => {
                    items.push(PatternItem { target: simple_pattern(value), default: None });
                }
                Element::Expr(value) => items.push(self.item_from(value, Usage::Binding)?),
                Element::Spread(value) => rest = Some(self.pattern_from(value, Usage::Binding)?),
                Element::Hole => {}
            }
        }
        Ok((items, rest))
    }

    /// El `=>` y lo que sigue. Los parámetros ya están declarados.
    fn arrow_body(
        &mut self,
        start: u32,
        is_async: bool,
        params: Vec<PatternItem>,
        rest: Option<Pattern>,
        outer: Outer,
    ) -> Parse<Expr> {
        self.check_duplicate_params(true)?;
        if self.tok.newline_before {
            return self.unexpected();
        }
        self.next();
        let body = if self.eat(Tok::LeftBrace) {
            self.allow_in = true;
            let body = self.statements_with_directives(has_only_names(&params, &rest), Tok::RightBrace)?;
            self.next();
            FunctionBody::Block(body)
        } else {
            FunctionBody::Expr(Box::new(self.assign()?))
        };
        let (facts, strict) = self.leave_function(outer, true);
        let span = self.since(start);
        let function = Function {
            name: None,
            kind: FunctionKind::Arrow,
            is_async,
            is_generator: false,
            strict,
            params,
            rest,
            body,
            facts,
            span,
            params_start: start,
        };
        Ok(expr(ExprKind::Function(Rc::new(function)), span))
    }

    // --------------------------------------------------------------------------------------- analizar otra vez

    /// Analiza de nuevo una función de un texto que ya se dio por bueno.
    pub(super) fn known_function(&mut self, place: &FunctionPlace) -> Parse<Rc<Function>> {
        self.is_known = true;
        // Lo que se permite dentro de una flecha depende de lo que la rodea, que ya se miró la primera vez.
        self.context.allows_new_target = true;
        self.context.allows_super_property = true;
        self.context.allows_super_call = true;
        self.lexer.seek(place.params_start);
        self.tok = self.lexer.next_token();
        if place.kind == FunctionKind::Arrow {
            return match self.assign()?.kind {
                ExprKind::Function(function) => Ok(function),
                _ => self.unexpected(),
            };
        }
        self.function(FunctionHead {
            start: place.span.start,
            kind: place.kind,
            is_async: place.is_async,
            is_generator: place.is_generator,
            name: place.name.clone(),
            strict_name: None,
        })
    }

    // ------------------------------------------------------------------------------------------ `new Function(…)`

    /// El texto que construye `new Function`. Los parámetros tienen que acabar justo en `params_end`: si acaban antes o
    /// después, es que uno de los dos textos se sale de su sitio.
    pub(super) fn dynamic_function(&mut self, params_end: u32) -> Parse<Program> {
        self.scopes.enter_function();
        let start = self.tok.start;
        let is_async = self.eat(Tok::Async);
        self.expect(Tok::Function)?;
        let is_generator = self.eat(Tok::Mul);
        let name = if self.tok.kind == Tok::LeftParen {
            None
        } else {
            let name = self.word();
            self.next();
            Some(self.name(name))
        };
        self.params_end = Some(params_end);
        let kind = FunctionKind::Normal;
        let head = FunctionHead { start, kind, is_async, is_generator, name, strict_name: None };
        let function = self.function(head)?;
        if self.tok.kind != Tok::Eof {
            return self.unexpected();
        }
        let span = self.since(start);
        let value = expr(ExprKind::Function(function), span);
        Ok(Program {
            body: vec![Stmt { kind: StmtKind::Expr(value), span }],
            is_module: false,
            strict: false,
            has_top_level_await: false,
            facts: self.context.facts,
        })
    }

    /// Comprueba que los parámetros que se acaban de leer llegan justo hasta `expected`. Si lo que falla está más allá, es
    /// que su texto está a medias: `"/*"` o `"a = ("`.
    fn check_params_end<T>(&mut self, params: Parse<T>, expected: Option<u32>) -> Parse<T> {
        let Some(expected) = expected else { return params };
        let found = match &self.failure {
            Some(failure) if params.is_err() => failure.span.start,
            _ => self.tok.start,
        };
        if found > expected {
            let span = Span { start: expected - 1, end: expected };
            return self.fail(span, "Unexpected end of arg string");
        }
        if found < expected && params.is_ok() {
            return self.fail(Span { start: found, end: found + 1 }, "Arg string terminates parameters early");
        }
        params
    }
}

/// Verdadero si los parámetros son solo nombres: sin valores por defecto, sin desestructurar y sin resto.
fn has_only_names(params: &[PatternItem], rest: &Option<Pattern>) -> bool {
    rest.is_none() && params.iter().all(|p| p.default.is_none() && matches!(p.target.kind, PatternKind::Ident(_)))
}
