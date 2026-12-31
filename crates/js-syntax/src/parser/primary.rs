//! Operandos: nombres, literales, paréntesis, `new`, `super`, `import`… y el momento en que una lista entre paréntesis
//! resulta ser la de los parámetros de una flecha.

use std::mem::{replace, take};
use std::rc::Rc;

use super::context::{Cover, Note};
use super::expression::{INVALID_TARGET, is_property};
use super::function::ArrowHead;
use super::pattern::Binding;
use super::{Parse, Parser, expr};
use crate::ast::{
    Element, Expr, ExprKind, Facts, Function, FunctionBody, FunctionKind, Name, Pattern, Span, Stmt, StmtKind,
};
use crate::token::{Tok, Token, Value};

/// Lo que puede haber donde empieza una asignación.
pub(super) enum Operand {
    /// Un operando, que puede continuar con operadores.
    Value(Expr),
    /// Una flecha entera, detrás de la cual no puede ir ninguno.
    Arrow(Expr),
}

impl Parser<'_> {
    /// `PrimaryExpression`, y también `new`, `super` e `import()`, que ocupan el mismo sitio.
    pub(super) fn primary(&mut self) -> Parse<Expr> {
        let token = self.tok;
        let kind = match token.kind {
            Tok::Async if self.is_async_function() => return self.async_function_expression(),
            kind if kind.is_identifier() => {
                self.next();
                return self.reference(&token);
            }
            Tok::Number => {
                self.check_legacy(&token)?;
                match token.value {
                    Value::Number(value) | Value::LegacyNumber(_, value) => ExprKind::Number(value),
                    _ => return self.unexpected(),
                }
            }
            Tok::BigInt => ExprKind::BigInt(self.bigint(&token)),
            Tok::String => {
                self.check_legacy(&token)?;
                ExprKind::String(self.lexer.string_value(&token))
            }
            Tok::This => {
                self.context.facts.uses_this = true;
                ExprKind::This
            }
            Tok::Null => ExprKind::Null,
            Tok::True => ExprKind::Bool(true),
            Tok::False => ExprKind::Bool(false),
            Tok::LeftParen => return self.parenthesized(token.start),
            Tok::LeftBracket => return self.array(),
            Tok::LeftBrace => return self.object(),
            Tok::Function => return self.function_expression(token.start, false),
            Tok::Class => return self.class_expression(),
            Tok::New => return self.new_expression(),
            Tok::Super => return self.super_expression(),
            Tok::Import => return self.import_expression(),
            Tok::Template => {
                let template = self.template(false)?;
                return Ok(expr(ExprKind::Template(template), self.since(token.start)));
            }
            Tok::Div | Tok::DivAssign => return self.regex(),
            _ => return self.unexpected(),
        };
        self.next();
        Ok(expr(kind, token.span()))
    }

    /// Una variable, cuyo símbolo ya se ha consumido.
    pub(super) fn reference(&mut self, token: &Token) -> Parse<Expr> {
        self.check_identifier(token)?;
        let name = self.word_of(token);
        Ok(expr(ExprKind::Ident(self.name(name)), token.span()))
    }

    /// Comprueba que una palabra puede ser aquí un identificador, sea para usarlo o para declararlo.
    pub(super) fn check_identifier(&mut self, token: &Token) -> Parse<()> {
        if !self.is_valid_identifier(token.kind) {
            return self.unexpected_token(token);
        }
        if token.kind == Tok::Await {
            self.context.await_name.get_or_insert(token.span());
        }
        if token.kind == Tok::Arguments {
            if self.context.forbids_arguments {
                let message = "'arguments' is not allowed in class field initializer or static initialization block";
                return self.fail(token.span(), message);
            }
            self.context.facts.uses_arguments = true;
        }
        Ok(())
    }

    /// Verdadero si una palabra de esta clase no está reservada aquí.
    pub(super) fn is_valid_identifier(&self, kind: Tok) -> bool {
        match kind {
            Tok::Await => !self.is_module && !self.context.is_async && !self.context.reserves_await,
            Tok::Yield => !self.strict && !self.context.is_generator,
            Tok::Let | Tok::Static | Tok::StrictReserved | Tok::EscapedStrictReserved => !self.strict,
            kind => kind.is_identifier(),
        }
    }

    /// Cifras de un entero grande, sin la `n`.
    pub(super) fn bigint(&self, token: &Token) -> Name {
        let text = self.lexer.text(token.span());
        self.lexer.bigint_digits(&text[..text.len() - 1])
    }

    // ------------------------------------------------------------------------------------- paréntesis y flechas

    /// `(…)` donde no puede empezar una flecha.
    fn parenthesized(&mut self, start: u32) -> Parse<Expr> {
        match self.parentheses(start, false)? {
            Operand::Value(value) | Operand::Arrow(value) => Ok(value),
        }
    }

    /// `(…)` donde puede empezar una flecha.
    pub(super) fn parenthesized_or_arrow(&mut self, start: u32) -> Parse<Operand> {
        self.parentheses(start, true)
    }

    /// Lee una lista entre paréntesis como expresiones y, si detrás viene `=>`, las convierte en parámetros.
    fn parentheses(&mut self, start: u32, allows_arrow: bool) -> Parse<Operand> {
        self.next();
        let outer = self.open_possible_params();
        let inner_start = self.tok.start;
        let mut cover = Cover::default();
        // Lo corriente es que solo haya una expresión: se guarda aparte para no reservar memoria.
        let (mut single, mut items) = (None, Vec::new());
        let mut rest = None;
        // `()`, `(a, )` y `(...a)` solo valen como parámetros.
        let only_params = loop {
            match self.tok.kind {
                Tok::RightParen if self.lexer.peek().kind == Tok::Arrow => break true,
                Tok::Ellipsis => {
                    rest = Some(self.rest_param()?);
                    break true;
                }
                _ => {}
            }
            let item = self.param_candidate(&mut cover)?;
            if items.is_empty() && self.tok.kind != Tok::Comma {
                single = Some(item);
                break false;
            }
            items.push(item);
            if !self.eat(Tok::Comma) {
                break false;
            }
        };
        let inner = self.since(inner_start);
        self.expect(Tok::RightParen)?;
        let whole = self.since(start);
        let is_arrow = allows_arrow && self.tok.kind == Tok::Arrow && !self.tok.newline_before;
        let facts = self.close_possible_params(outer, is_arrow, false)?;
        if is_arrow {
            let head = ArrowHead { start, is_async: false, cover, facts, rest };
            let params = single.into_iter().chain(items).map(Element::Expr);
            return Ok(Operand::Arrow(self.arrow(head, params)?));
        }
        if only_params {
            return self.misplaced_arrow(start);
        }
        if let Some(note) = cover.expression {
            return self.fail(note.span, note.message);
        }
        self.parenthesized = whole;
        Ok(Operand::Value(single.unwrap_or_else(|| expr(ExprKind::Sequence(items), inner))))
    }

    /// `async` donde puede empezar una flecha: `async a => b`, `async (a) => b`, `async function () {}`, la llamada
    /// `async(a)` o una variable que se llama así.
    pub(super) fn async_or_arrow(&mut self) -> Parse<Operand> {
        if self.is_async_function() {
            return Ok(Operand::Value(self.async_function_expression()?));
        }
        let token = self.tok;
        self.next();
        if self.tok.kind == Tok::Arrow {
            return Ok(Operand::Arrow(self.single_param_arrow(token.start, &token, false)?));
        }
        let is_modifier = !token.has_escape && !self.tok.newline_before;
        if is_modifier && self.tok.kind.is_identifier() && self.lexer.peek().kind == Tok::Arrow {
            let param = self.tok;
            self.next();
            return Ok(Operand::Arrow(self.single_param_arrow(token.start, &param, true)?));
        }
        let name = self.reference(&token)?;
        if is_modifier && self.tok.kind == Tok::LeftParen {
            return self.async_call_or_arrow(token.start, name);
        }
        Ok(Operand::Value(name))
    }

    /// `async(…)`: una llamada, salvo que detrás venga `=>`.
    fn async_call_or_arrow(&mut self, start: u32, callee: Expr) -> Parse<Operand> {
        self.next();
        let outer = self.open_possible_params();
        let mut cover = Cover::default();
        let mut params = Vec::new();
        // Lo que está mal en `...resto` si esto es una flecha; en una llamada vale todo.
        let mut rest_error = None;
        while self.tok.kind != Tok::RightParen {
            if !self.eat(Tok::Ellipsis) {
                params.push(Element::Expr(self.param_candidate(&mut cover)?));
            } else {
                let value = self.param_candidate(&mut cover)?;
                if matches!(value.kind, ExprKind::Assign(..)) {
                    rest_error = Some((self.prev, "Rest parameter may not have a default initializer"));
                } else if self.tok.kind == Tok::Comma {
                    rest_error = Some((self.tok.span(), "Rest parameter must be last formal parameter"));
                }
                params.push(Element::Spread(value));
            }
            if !self.eat(Tok::Comma) {
                break;
            }
        }
        self.close_arguments()?;
        let is_arrow = self.tok.kind == Tok::Arrow && !self.tok.newline_before;
        let facts = self.close_possible_params(outer, is_arrow, true)?;
        if is_arrow {
            if let Some((span, message)) = rest_error {
                return self.fail(span, message);
            }
            let head = ArrowHead { start, is_async: true, cover, facts, rest: None };
            return Ok(Operand::Arrow(self.arrow(head, params.into_iter())?));
        }
        if let Some(note) = cover.expression {
            return self.fail(note.span, note.message);
        }
        Ok(Operand::Value(expr(ExprKind::Call(Box::new(callee), params), self.since(start))))
    }

    /// Una expresión que puede acabar siendo un parámetro.
    fn param_candidate(&mut self, cover: &mut Cover) -> Parse<Expr> {
        let start = self.tok.start;
        let value = self.assign_cover()?;
        if !self.cover.is_empty() {
            cover.absorb(take(&mut self.cover));
        }
        if self.is_parenthesized(start) {
            cover.not_a_binding(self.since(start), INVALID_TARGET);
        }
        Ok(value)
    }

    /// `...resto`, que solo puede ser el último parámetro de una flecha.
    fn rest_param(&mut self) -> Parse<Pattern> {
        let dots = self.tok;
        self.next();
        let target = self.binding_target(Binding::Deferred)?;
        match self.tok.kind {
            Tok::Assign => self.fail(self.prev, "Rest parameter may not have a default initializer"),
            Tok::Comma => self.fail(self.prev, "Rest parameter must be last formal parameter"),
            Tok::RightParen if self.lexer.peek().kind == Tok::Arrow => Ok(target),
            _ => self.unexpected_token(&dots),
        }
    }

    /// Empieza a leer lo que quizá sean unos parámetros. Lo que se vea dentro se cuenta aparte, porque si lo son pertenece
    /// a la flecha.
    fn open_possible_params(&mut self) -> OuterContext {
        OuterContext {
            allow_in: replace(&mut self.allow_in, true),
            facts: take(&mut self.context.facts),
            suspension: self.context.suspension.take(),
            await_name: self.context.await_name.take(),
        }
    }

    /// Termina de leerlos. Si son los de una flecha, comprueba lo que no puede haber en ellos y devuelve lo visto; si no,
    /// lo suma a la función en curso.
    fn close_possible_params(&mut self, outer: OuterContext, is_arrow: bool, is_async: bool) -> Parse<Facts> {
        self.allow_in = outer.allow_in;
        let facts = replace(&mut self.context.facts, outer.facts);
        if is_arrow {
            if let Some(note) = self.context.suspension {
                return self.fail(note.span, note.message);
            }
            if is_async && let Some(span) = self.context.await_name {
                return self.fail(span, "'await' is not a valid identifier name in an async function");
            }
        } else {
            self.context.facts.merge(facts);
        }
        self.context.suspension = outer.suspension.or(self.context.suspension);
        self.context.await_name = outer.await_name.or(self.context.await_name);
        Ok(facts)
    }

    // ------------------------------------------------------------------------------------- `new`, `super`, `import`

    /// `new C(a)`, `new C` y `new.target`
    fn new_expression(&mut self) -> Parse<Expr> {
        let start = self.tok.start;
        self.next();
        if self.tok.kind == Tok::Dot {
            return self.new_target(start);
        }
        self.enter()?;
        let first = self.tok;
        let callee = self.primary()?;
        // Se mira el primer símbolo porque, entre paréntesis, las dos llamadas valen.
        match callee.kind {
            ExprKind::SuperCall(_) if first.kind == Tok::Super => return self.fail(first.span(), UNEXPECTED_SUPER),
            ExprKind::ImportCall(..) if first.kind == Tok::Import => {
                return self.fail(self.prev, "Cannot use new with import");
            }
            _ => {}
        }
        let callee = self.member_tail(callee, first.start, false)?;
        self.settle()?;
        self.leave();
        let arguments = match self.tok.kind {
            Tok::LeftParen => self.arguments()?,
            Tok::QuestionDot => {
                return self.fail(self.tok.span(), "Invalid optional chain from new expression");
            }
            _ => Vec::new(),
        };
        Ok(expr(ExprKind::New(Box::new(callee), arguments), self.since(start)))
    }

    fn new_target(&mut self, start: u32) -> Parse<Expr> {
        self.next();
        self.expect_last_word("target", "new.target", start)?;
        if !self.context.allows_new_target {
            return self.fail(self.prev, "new.target expression is not allowed here");
        }
        self.context.facts.uses_new_target = true;
        Ok(expr(ExprKind::NewTarget, self.since(start)))
    }

    /// `super.a`, `super[a]` y `super(a)`
    fn super_expression(&mut self) -> Parse<Expr> {
        let token = self.tok;
        self.next();
        let is_call = self.tok.kind == Tok::LeftParen;
        let is_access = matches!(self.tok.kind, Tok::Dot | Tok::LeftBracket);
        let is_allowed = is_call && self.context.allows_super_call || is_access && self.context.allows_super_property;
        if !is_allowed {
            return self.fail(token.span(), UNEXPECTED_SUPER);
        }
        self.context.facts.uses_super = true;
        self.context.facts.uses_this = true;
        let kind = if is_call {
            ExprKind::SuperCall(self.arguments()?)
        } else if self.tok.kind == Tok::LeftBracket {
            ExprKind::SuperIndex(Box::new(self.bracketed()?))
        } else {
            self.next();
            if self.tok.kind == Tok::PrivateName {
                return self.fail(self.tok.span(), "Unexpected private field");
            }
            if !self.tok.kind.is_word() {
                return self.unexpected();
            }
            let name = self.word();
            self.next();
            ExprKind::SuperMember(self.name(name))
        };
        Ok(expr(kind, self.since(token.start)))
    }

    /// `import(a)`, `import(a, opciones)` e `import.meta`
    fn import_expression(&mut self) -> Parse<Expr> {
        let start = self.tok.start;
        self.next();
        if self.eat(Tok::Dot) {
            self.expect_last_word("meta", "import.meta", start)?;
            if !self.is_module {
                return self.fail(self.prev, "Cannot use 'import.meta' outside a module");
            }
            return Ok(expr(ExprKind::ImportMeta, self.since(start)));
        }
        if self.tok.kind != Tok::LeftParen {
            if self.is_module {
                return self.unexpected();
            }
            return self.fail(self.prev, "Cannot use import statement outside a module");
        }
        self.next();
        if self.tok.kind == Tok::RightParen {
            return self.fail(self.prev, "import() requires a specifier");
        }
        let outer_in = replace(&mut self.allow_in, true);
        let specifier = Box::new(self.assign()?);
        let mut options = None;
        if self.eat(Tok::Comma) && self.tok.kind != Tok::RightParen {
            options = Some(Box::new(self.assign()?));
            self.eat(Tok::Comma);
        }
        self.allow_in = outer_in;
        self.expect(Tok::RightParen)?;
        Ok(expr(ExprKind::ImportCall(specifier, options), self.since(start)))
    }

    // ------------------------------------------------------------------------------------------------- otros

    /// `call` está donde solo puede ir un destino de asignación. El árbol no tiene un nodo para eso porque nunca llega a
    /// asignarse nada: se traduce a `call[(() => { throw new ReferenceError(…) })()]`, que hace la llamada y falla justo
    /// después, como en los navegadores.
    #[cold]
    pub(super) fn throwing_target(&mut self, call: Expr, message: &str) -> Expr {
        let span = call.span;
        let message = expr(ExprKind::String(message.encode_utf16().collect::<Vec<u16>>().into()), span);
        let class = expr(ExprKind::Ident("ReferenceError".into()), span);
        let error = expr(ExprKind::New(Box::new(class), vec![Element::Expr(message)]), span);
        let arrow = Function {
            name: None,
            kind: FunctionKind::Arrow,
            is_async: false,
            is_generator: false,
            strict: self.strict,
            params: Vec::new(),
            rest: None,
            body: FunctionBody::Block(vec![Stmt { kind: StmtKind::Throw(error), span }]),
            facts: Facts::default(),
            span,
            params_start: u32::MAX,
        };
        let arrow = expr(ExprKind::Function(Rc::new(arrow)), span);
        let thrower = expr(ExprKind::Call(Box::new(arrow), Vec::new()), span);
        let target = ExprKind::Index(Box::new(call), Box::new(thrower));
        debug_assert!(is_property(&target));
        expr(target, span)
    }
}

const UNEXPECTED_SUPER: &str = "'super' keyword unexpected here";

/// Lo que hay que recuperar al cerrar un paréntesis que podía ser una lista de parámetros.
struct OuterContext {
    allow_in: bool,
    facts: Facts,
    suspension: Option<Note>,
    await_name: Option<Span>,
}
