//! Sentencias.

use std::mem::replace;

use super::context::Label;
use super::declaration::{ForHeadNotes, VarPlace};
use super::expression::{INVALID_TARGET, is_property, simple_pattern};
use super::pattern::Binding;
use super::{Parse, Parser};
use crate::ast::{
    Case, Expr, ExprKind, For, ForEach, ForInit, ForTarget, Name, PatternKind, Stmt, StmtKind, Try, VarDecl, VarKind,
};
use crate::names::NameId;
use crate::token::{Tok, Token};

/// Dónde va una sentencia, y por tanto qué puede ser.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Place {
    /// En una lista de sentencias: cualquiera, y si es una etiqueta, también delante de una función.
    List,
    /// Es el cuerpo de un `if`, de un bucle o de un `with`: no puede ser una declaración.
    Body,
}

impl Parser<'_> {
    /// `StatementListItem`: una sentencia o una declaración.
    pub(super) fn statement_list_item(&mut self) -> Parse<Stmt> {
        let Token { start, kind: first, .. } = self.tok;
        let kind = match first {
            Tok::Var | Tok::Const => self.variable_statement()?,
            Tok::Let if self.is_let_declaration() => self.variable_statement()?,
            Tok::Function => self.nested_function_declaration(start, false)?,
            Tok::Async if self.is_async_function() => {
                self.next();
                self.nested_function_declaration(start, true)?
            }
            Tok::Class => {
                self.enter()?;
                let class = self.class_declaration(false)?;
                self.leave();
                StmtKind::Class(Box::new(class))
            }
            _ => return self.statement(Place::List),
        };
        Ok(Stmt { kind, span: self.since(start) })
    }

    fn nested_function_declaration(&mut self, start: u32, is_async: bool) -> Parse<StmtKind> {
        self.enter()?;
        let function = self.function_declaration(start, is_async, false)?;
        self.leave();
        Ok(StmtKind::Function(function))
    }

    /// `Statement`
    fn statement(&mut self, place: Place) -> Parse<Stmt> {
        self.labeled_or_statement(place, self.labels.len())
    }

    /// Una sentencia cuyas etiquetas son las de `self.labels` a partir de `own_labels`.
    fn labeled_or_statement(&mut self, place: Place, own_labels: usize) -> Parse<Stmt> {
        self.enter()?;
        let start = self.tok.start;
        let kind = self.statement_kind(place, own_labels)?;
        self.leave();
        Ok(Stmt { kind, span: self.since(start) })
    }

    fn statement_kind(&mut self, place: Place, own_labels: usize) -> Parse<StmtKind> {
        match self.tok.kind {
            Tok::LeftBrace => Ok(StmtKind::Block(self.block()?)),
            Tok::Semicolon => {
                self.next();
                Ok(StmtKind::Empty)
            }
            Tok::If => self.if_statement(),
            Tok::For => self.for_statement(own_labels),
            Tok::While => {
                self.next();
                let test = self.parenthesized_condition()?;
                Ok(StmtKind::While(test, Box::new(self.loop_body(own_labels)?)))
            }
            Tok::Do => self.do_while_statement(own_labels),
            Tok::Return => self.return_statement(),
            Tok::Break => self.break_statement(),
            Tok::Continue => self.continue_statement(),
            Tok::Throw => self.throw_statement(),
            Tok::Try => self.try_statement(),
            Tok::Switch => self.switch_statement(),
            Tok::With => self.with_statement(),
            Tok::Debugger => {
                self.next();
                self.semicolon()?;
                Ok(StmtKind::Debugger)
            }
            Tok::Var => self.variable_statement(),
            Tok::Function | Tok::Class | Tok::Let | Tok::Async => {
                self.check_declaration()?;
                self.expression_statement(place, own_labels)
            }
            _ => self.expression_statement(place, own_labels),
        }
    }

    /// Rechaza las declaraciones donde solo cabe una sentencia. En una lista no llegan hasta aquí.
    fn check_declaration(&mut self) -> Parse<()> {
        let first = self.tok.kind;
        let message = match first {
            Tok::Function if self.strict => {
                "In strict mode code, functions can only be declared at top level or inside a block."
            }
            Tok::Function => {
                "In non-strict mode code, functions can only be declared at top level, inside a block, or as the body of an if statement."
            }
            Tok::Class => return self.unexpected(),
            Tok::Async if self.is_async_function() => {
                "Async functions can only be declared at the top level or inside a block."
            }
            Tok::Let => {
                let next = self.lexer.peek();
                // Con un salto de línea, `let` es una variable y lo que sigue es otra sentencia; pero `let [` nunca puede
                // empezar una expresión.
                let is_name = matches!(next.kind, Tok::Ident | Tok::Eval | Tok::Arguments);
                let is_declaration =
                    next.kind == Tok::LeftBracket || (is_name || next.kind == Tok::LeftBrace) && !next.newline_before;
                if !is_declaration {
                    return Ok(());
                }
                "Lexical declaration cannot appear in a single-statement context"
            }
            _ => return Ok(()),
        };
        self.fail(self.tok.span(), message)
    }

    /// Una expresión y su punto y coma, o una etiqueta con su sentencia.
    fn expression_statement(&mut self, place: Place, own_labels: usize) -> Parse<StmtKind> {
        let token = self.tok;
        let facts = self.context.facts;
        let value = self.expression()?;
        if self.tok.kind == Tok::Colon
            && token.kind.is_identifier()
            && matches!(value.kind, ExprKind::Ident(_))
            && value.span == token.span()
        {
            // Una etiqueta que se llame `arguments` no es la variable.
            self.context.facts = facts;
            return self.labeled_statement(&token, place, own_labels);
        }
        self.semicolon()?;
        Ok(StmtKind::Expr(value))
    }

    /// `etiqueta: sentencia`, con la etiqueta ya consumida.
    fn labeled_statement(&mut self, label: &Token, place: Place, own_labels: usize) -> Parse<StmtKind> {
        let name = self.word_of(label);
        if self.find_label(name).is_some() {
            let message = format!("Label '{}' has already been declared", self.lexer.names.get(name));
            return self.fail(label.span(), message);
        }
        self.next();
        let shadowed = self.label_places.insert(name, self.labels.len() as u32);
        self.labels.push(Label { is_loop: false });
        let body = if self.tok.kind == Tok::Function && !self.strict && place == Place::List {
            // Anexo B: `etiqueta: function f() {}`, que se declara en el ámbito en el que está la etiqueta.
            let start = self.tok.start;
            self.check_plain_function()?;
            let kind = self.nested_function_declaration(start, false)?;
            Stmt { kind, span: self.since(start) }
        } else {
            self.labeled_or_statement(place, own_labels)?
        };
        self.labels.pop();
        match shadowed {
            Some(place) => self.label_places.insert(name, place),
            None => self.label_places.remove(&name),
        };
        Ok(StmtKind::Labeled(self.name(name), Box::new(body)))
    }

    /// Los sitios donde el anexo B admite una función no admiten un generador.
    fn check_plain_function(&mut self) -> Parse<()> {
        let next = self.lexer.peek();
        if next.kind != Tok::Mul {
            return Ok(());
        }
        self.fail(next.span(), "Generators can only be declared at the top level or inside a block.")
    }

    fn find_label(&self, name: NameId) -> Option<&Label> {
        let place = *self.label_places.get(&name)?;
        if place >= self.context.first_label { self.labels.get(place as usize) } else { None }
    }

    // ------------------------------------------------------------------------------------------------- bloques

    /// `{ … }`, con su propio ámbito.
    fn block(&mut self) -> Parse<Vec<Stmt>> {
        self.scopes.enter_block();
        let body = self.braced_statements()?;
        self.scopes.leave_block();
        Ok(body)
    }

    /// `{ … }`, en el ámbito que ya está abierto.
    fn braced_statements(&mut self) -> Parse<Vec<Stmt>> {
        self.expect(Tok::LeftBrace)?;
        let mut body = Vec::new();
        while self.tok.kind != Tok::RightBrace {
            body.push(self.statement_list_item()?);
        }
        self.next();
        Ok(body)
    }

    // --------------------------------------------------------------------------------------- `if`, `switch`, `with`

    /// `(expresión)`
    fn parenthesized_condition(&mut self) -> Parse<Expr> {
        self.expect(Tok::LeftParen)?;
        let test = self.expression()?;
        self.expect(Tok::RightParen)?;
        Ok(test)
    }

    /// `if`, con todos los `else if` que lo sigan. Se leen en un bucle porque el código generado encadena miles.
    fn if_statement(&mut self) -> Parse<StmtKind> {
        let outer_links = replace(&mut self.links, 0);
        let mut branches: Vec<(u32, Expr, Stmt)> = Vec::new();
        let last = loop {
            let start = self.tok.start;
            self.next();
            let test = self.parenthesized_condition()?;
            let consequent = self.if_body()?;
            branches.push((start, test, consequent));
            self.add_link()?;
            if !self.eat(Tok::Else) {
                break None;
            }
            if self.tok.kind != Tok::If {
                break Some(self.if_body()?);
            }
        };
        self.links = self.links.max(outer_links);
        // Se montan de atrás adelante: cada uno es la rama `else` del anterior, y todos acaban en el mismo sitio.
        let mut alternate = last.map(Box::new);
        while let Some((start, test, consequent)) = branches.pop() {
            let kind = StmtKind::If(test, Box::new(consequent), alternate.take());
            if branches.is_empty() {
                return Ok(kind);
            }
            alternate = Some(Box::new(Stmt { kind, span: self.since(start) }));
        }
        self.unexpected()
    }

    /// Una rama de un `if`. El anexo B admite una función, que se comporta como si estuviera en un bloque.
    fn if_body(&mut self) -> Parse<Stmt> {
        if self.tok.kind != Tok::Function || self.strict {
            return self.statement(Place::Body);
        }
        let start = self.tok.start;
        self.check_plain_function()?;
        self.scopes.enter_block();
        let kind = self.nested_function_declaration(start, false)?;
        self.scopes.leave_block();
        Ok(Stmt { kind, span: self.since(start) })
    }

    fn switch_statement(&mut self) -> Parse<StmtKind> {
        self.next();
        let subject = self.parenthesized_condition()?;
        self.expect(Tok::LeftBrace)?;
        self.scopes.enter_block();
        self.context.breakables += 1;
        let (mut cases, mut has_default) = (Vec::new(), false);
        while self.tok.kind != Tok::RightBrace {
            let test = if self.eat(Tok::Case) {
                Some(self.expression()?)
            } else {
                self.expect(Tok::Default)?;
                if replace(&mut has_default, true) {
                    return self.fail(self.prev, "More than one default clause in switch statement");
                }
                None
            };
            self.expect(Tok::Colon)?;
            let mut body = Vec::new();
            while !matches!(self.tok.kind, Tok::Case | Tok::Default | Tok::RightBrace) {
                body.push(self.statement_list_item()?);
            }
            cases.push(Case { test, body });
        }
        self.next();
        self.context.breakables -= 1;
        self.scopes.leave_block();
        Ok(StmtKind::Switch(subject, cases))
    }

    fn with_statement(&mut self) -> Parse<StmtKind> {
        self.next();
        if self.strict {
            return self.fail(self.prev, "Strict mode code may not include a with statement");
        }
        self.context.facts.has_with = true;
        let object = self.parenthesized_condition()?;
        Ok(StmtKind::With(object, Box::new(self.statement(Place::Body)?)))
    }

    // ------------------------------------------------------------------------------------------------- bucles

    /// Cuerpo de un bucle cuyas etiquetas son las de `self.labels` a partir de `own_labels`.
    fn loop_body(&mut self, own_labels: usize) -> Parse<Stmt> {
        for label in &mut self.labels[own_labels..] {
            label.is_loop = true;
        }
        self.context.loops += 1;
        self.context.breakables += 1;
        let body = self.statement(Place::Body)?;
        self.context.loops -= 1;
        self.context.breakables -= 1;
        Ok(body)
    }

    fn do_while_statement(&mut self, own_labels: usize) -> Parse<StmtKind> {
        self.next();
        let body = self.loop_body(own_labels)?;
        self.expect(Tok::While)?;
        let test = self.parenthesized_condition()?;
        // Es la única sentencia que no necesita ni punto y coma ni salto de línea: `do {} while (0) a()` vale.
        self.eat(Tok::Semicolon);
        Ok(StmtKind::DoWhile(Box::new(body), test))
    }

    fn for_statement(&mut self, own_labels: usize) -> Parse<StmtKind> {
        self.next();
        let is_await = self.context.is_async && self.eat(Tok::Await);
        if is_await {
            self.has_top_level_await |= self.context.is_module_top;
        }
        self.expect(Tok::LeftParen)?;
        self.scopes.enter_block();
        let kind = self.for_head_and_body(is_await, own_labels)?;
        self.scopes.leave_block();
        Ok(kind)
    }

    fn for_head_and_body(&mut self, is_await: bool, own_labels: usize) -> Parse<StmtKind> {
        let first = self.tok;
        if matches!(first.kind, Tok::Var | Tok::Const) || self.is_let_declaration() {
            let outer_in = replace(&mut self.allow_in, false);
            let (declaration, notes) = self.variables(VarPlace::ForHead)?;
            self.allow_in = outer_in;
            if !is_await && !self.at_in_or_of() {
                return self.for_classic(Some(ForInit::Var(declaration)), own_labels);
            }
            let target = self.for_declaration(declaration, &notes, is_await)?;
            return self.for_each(target, is_await, own_labels);
        }
        if first.kind == Tok::Semicolon && !is_await {
            return self.for_classic(None, own_labels);
        }
        if first.kind == Tok::Let && is_await {
            return self.fail(first.span(), FOR_OF_LET);
        }
        // Puede ser el destino de un `for…of`, que se escribe como una expresión.
        let outer_in = replace(&mut self.allow_in, false);
        let value = self.assign_cover()?;
        self.allow_in = outer_in;
        if !self.at_in_or_of() && !is_await {
            self.settle()?;
            let outer_in = replace(&mut self.allow_in, false);
            let value = self.sequence(value, first.start)?;
            self.allow_in = outer_in;
            return if self.at_in_or_of() {
                self.fail(self.since(first.start), INVALID_FOR_TARGET)
            } else {
                self.for_classic(Some(ForInit::Expr(value)), own_labels)
            };
        }
        if self.tok.kind == Tok::Of {
            if first.kind == Tok::Let {
                return self.fail(first.span(), FOR_OF_LET);
            }
            // `for (async of` podría ser el principio de una flecha, y por eso se prohíbe. Con `await` no hay duda.
            let is_async = first.kind == Tok::Async && !first.has_escape && self.prev == first.span();
            if is_async && !is_await {
                return self.fail(first.span(), "The left-hand side of a for-of loop may not be 'async'.");
            }
        }
        let target = self.for_target(value, first.start)?;
        self.for_each(target, is_await, own_labels)
    }

    /// Destino de un `for…in` o un `for…of` que no declara nada.
    fn for_target(&mut self, value: Expr, start: u32) -> Parse<ForTarget> {
        let cover = std::mem::take(&mut self.cover);
        if matches!(value.kind, ExprKind::Array(_) | ExprKind::Object(_)) {
            if self.is_parenthesized(start) {
                return self.fail(self.since(start), INVALID_TARGET);
            }
            return self.literal_to_pattern(value, cover).map(ForTarget::Pattern);
        }
        let target = self.simple_target(value, start, INVALID_FOR_TARGET, true)?;
        debug_assert!(matches!(target.kind, ExprKind::Ident(_)) || is_property(&target.kind));
        Ok(ForTarget::Pattern(simple_pattern(target)))
    }

    /// Comprueba lo que se ha declarado delante de un `in` o de un `of`.
    fn for_declaration(&mut self, declaration: VarDecl, notes: &ForHeadNotes, is_await: bool) -> Parse<ForTarget> {
        let what = match self.tok.kind {
            _ if is_await => "for-await-of",
            Tok::In => "for-in",
            _ => "for-of",
        };
        let kind = declaration.kind;
        let mut items = declaration.items;
        let Some((target, value)) = items.pop().filter(|_| items.is_empty()) else {
            let message = format!("Invalid left-hand side in {what} loop: Must have a single binding.");
            return self.fail(notes.bindings, message);
        };
        if let Some(span) = notes.initializer {
            // El anexo B conserva `for (var a = 1 in b)`, y solo eso.
            let is_old_form = self.tok.kind == Tok::In
                && !self.strict
                && kind == VarKind::Var
                && matches!(target.kind, PatternKind::Ident(_));
            if !is_old_form {
                return self.fail(span, format!("{what} loop variable declaration may not have an initializer."));
            }
        }
        Ok(ForTarget::Var(kind, target, value))
    }

    fn for_classic(&mut self, init: Option<ForInit>, own_labels: usize) -> Parse<StmtKind> {
        self.expect(Tok::Semicolon)?;
        let test = if self.tok.kind == Tok::Semicolon { None } else { Some(self.expression()?) };
        self.expect(Tok::Semicolon)?;
        let update = if self.tok.kind == Tok::RightParen { None } else { Some(self.expression()?) };
        self.expect(Tok::RightParen)?;
        let body = self.loop_body(own_labels)?;
        Ok(StmtKind::For(Box::new(For { init, test, update, body })))
    }

    /// Lo que sigue al destino: `in lista) cuerpo` u `of lista) cuerpo`.
    fn for_each(&mut self, left: ForTarget, is_await: bool, own_labels: usize) -> Parse<StmtKind> {
        let is_in = self.tok.kind == Tok::In && !is_await;
        if !is_in && self.tok.kind != Tok::Of {
            return self.unexpected();
        }
        self.next();
        let right = if is_in { self.expression()? } else { self.assign()? };
        self.expect(Tok::RightParen)?;
        let body = self.loop_body(own_labels)?;
        let each = Box::new(ForEach { left, right, body });
        Ok(if is_in { StmtKind::ForIn(each) } else { StmtKind::ForOf(each, is_await) })
    }

    // ------------------------------------------------------------------------------------------------- saltos

    fn return_statement(&mut self) -> Parse<StmtKind> {
        self.next();
        if !self.context.allows_return {
            return self.fail(self.prev, "Illegal return statement");
        }
        let value = if self.ends_statement() { None } else { Some(self.expression()?) };
        self.semicolon()?;
        Ok(StmtKind::Return(value))
    }

    fn throw_statement(&mut self) -> Parse<StmtKind> {
        self.next();
        if self.tok.newline_before {
            return self.fail(self.prev, "Illegal newline after throw");
        }
        let value = self.expression()?;
        self.semicolon()?;
        Ok(StmtKind::Throw(value))
    }

    /// La etiqueta de un `break` o de un `continue`, si está en la misma línea.
    fn jump_label(&mut self) -> Parse<Option<NameId>> {
        self.next();
        if self.ends_statement() {
            return Ok(None);
        }
        if !self.is_valid_identifier(self.tok.kind) {
            return self.unexpected();
        }
        let name = self.word();
        self.next();
        Ok(Some(name))
    }

    fn break_statement(&mut self) -> Parse<StmtKind> {
        let label = self.jump_label()?;
        match label {
            None if self.context.breakables == 0 => return self.fail(self.prev, "Illegal break statement"),
            Some(name) if self.find_label(name).is_none() => return self.undefined_label(name),
            _ => {}
        }
        self.semicolon()?;
        Ok(StmtKind::Break(self.optional_name(label)))
    }

    fn continue_statement(&mut self) -> Parse<StmtKind> {
        let label = self.jump_label()?;
        match label {
            None if self.context.loops == 0 => {
                let message = "Illegal continue statement: no surrounding iteration statement";
                return self.fail(self.prev, message);
            }
            None => {}
            Some(name) => match self.find_label(name) {
                None => return self.undefined_label(name),
                Some(Label { is_loop: false, .. }) => {
                    let name = self.lexer.names.get(name);
                    let message =
                        format!("Illegal continue statement: '{name}' does not denote an iteration statement");
                    return self.fail(self.prev, message);
                }
                Some(_) => {}
            },
        }
        self.semicolon()?;
        Ok(StmtKind::Continue(self.optional_name(label)))
    }

    #[cold]
    fn undefined_label<T>(&mut self, name: NameId) -> Parse<T> {
        let message = format!("Undefined label '{}'", self.lexer.names.get(name));
        self.fail(self.prev, message)
    }

    fn optional_name(&self, name: Option<NameId>) -> Option<Name> {
        name.map(|name| self.name(name))
    }

    // ------------------------------------------------------------------------------------------------- `try`

    fn try_statement(&mut self) -> Parse<StmtKind> {
        self.next();
        let block = self.block()?;
        if !matches!(self.tok.kind, Tok::Catch | Tok::Finally) {
            return self.fail(self.prev, "Missing catch or finally after try");
        }
        let handler = if self.eat(Tok::Catch) {
            // El parámetro y el cuerpo comparten ámbito: así `catch (e) { let e }` es una repetición.
            self.scopes.enter_block();
            let param = if self.eat(Tok::LeftParen) {
                let how = if self.tok.kind.is_identifier() { Binding::CatchParam } else { Binding::Lexical };
                let param = self.binding_target(how)?;
                self.expect(Tok::RightParen)?;
                Some(param)
            } else {
                None
            };
            let body = self.braced_statements()?;
            self.scopes.leave_block();
            Some((param, body))
        } else {
            None
        };
        let finalizer = if self.eat(Tok::Finally) { Some(self.block()?) } else { None };
        Ok(StmtKind::Try(Box::new(Try { block, handler, finalizer })))
    }
}

const FOR_OF_LET: &str = "The left-hand side of a for-of loop may not start with 'let'.";
const INVALID_FOR_TARGET: &str = "Invalid left-hand side in for-loop";
