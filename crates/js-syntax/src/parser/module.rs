//! `import` y `export`.

use std::collections::HashSet;
use std::mem::take;

use super::pattern::Binding;
use super::{Parse, Parser};
use crate::ast::{
    Export, Import, ImportItem, ImportName, Name, Pattern, PatternKind, Span, Stmt, StmtKind, Text, VarDecl,
};
use crate::names::NameId;
use crate::token::{Tok, Token};

/// Lo que un módulo exporta. Se comprueba al acabarlo.
#[derive(Default)]
pub(super) struct Exports {
    /// Nombres con los que se exporta algo, que no pueden repetirse.
    names: Vec<(Text, Span)>,
    /// Nombres de `export {a}`, que pueden declararse más abajo.
    locals: Vec<(NameId, Span)>,
}

const RESERVED: &str = "Unexpected reserved word";

/// Un nombre de una lista de `import` o de `export`, que puede ser una cadena.
struct ModuleName {
    token: Token,
    text: Text,
}

impl Parser<'_> {
    pub(super) fn module_body(&mut self) -> Parse<Vec<Stmt>> {
        let mut body = Vec::new();
        while self.tok.kind != Tok::Eof {
            body.push(self.module_item()?);
        }
        self.check_exports()?;
        Ok(body)
    }

    fn check_exports(&mut self) -> Parse<()> {
        let exports = take(&mut self.exports);
        let mut seen = HashSet::with_capacity(exports.names.len());
        if let Some((name, span)) = exports.names.iter().find(|(name, _)| !seen.insert(name)) {
            return self.fail(*span, format!("Duplicate export of '{}'", String::from_utf16_lossy(name)));
        }
        // Si faltan varios, se comunica el primero por orden alfabético, como en V8.
        let undeclared = exports.locals.iter().filter(|(name, _)| !self.scopes.is_declared_at_top(*name));
        match undeclared.min_by_key(|(name, _)| self.lexer.names.get(*name)) {
            Some(&(name, span)) => {
                let message = format!("Export '{}' is not defined in module", self.lexer.names.get(name));
                self.fail(span, message)
            }
            None => Ok(()),
        }
    }

    fn module_item(&mut self) -> Parse<Stmt> {
        let start = self.tok.start;
        let kind = match self.tok.kind {
            // `import(a)` e `import.meta` son expresiones.
            Tok::Import if !matches!(self.lexer.peek().kind, Tok::LeftParen | Tok::Dot) => {
                self.next();
                StmtKind::Import(self.import()?)
            }
            Tok::Export => StmtKind::Export(Box::new(self.export()?)),
            _ => return self.statement_list_item(),
        };
        Ok(Stmt { kind, span: self.since(start) })
    }

    // ------------------------------------------------------------------------------------------------- `import`

    fn import(&mut self) -> Parse<Import> {
        let mut items = Vec::new();
        if self.tok.kind != Tok::String {
            let mut has_more = true;
            if !matches!(self.tok.kind, Tok::Mul | Tok::LeftBrace) {
                items.push(ImportItem { imported: ImportName::Default, local: self.import_binding()? });
                let comma = self.tok;
                has_more = self.eat(Tok::Comma);
                if has_more && !matches!(self.tok.kind, Tok::Mul | Tok::LeftBrace) {
                    return self.unexpected_token(&comma);
                }
            }
            match self.tok.kind {
                _ if !has_more => {}
                Tok::Mul => {
                    self.next();
                    self.expect_word("as")?;
                    items.push(ImportItem { imported: ImportName::Namespace, local: self.import_binding()? });
                }
                Tok::LeftBrace => self.import_names(&mut items)?,
                _ => return self.unexpected(),
            }
            self.expect_word("from")?;
        }
        let (source, attributes) = self.module_source()?;
        Ok(Import { items, source, attributes })
    }

    fn import_binding(&mut self) -> Parse<Name> {
        match self.binding_identifier(Binding::Lexical)?.kind {
            PatternKind::Ident(name) => Ok(name),
            _ => self.unexpected(),
        }
    }

    /// `{a, b as c, "d e" as f}`
    fn import_names(&mut self, items: &mut Vec<ImportItem>) -> Parse<()> {
        self.next();
        while self.tok.kind != Tok::RightBrace {
            let imported = self.module_name()?;
            // Sin `as`, el nombre es también el de la variable, y no todos pueden serlo.
            let mut token = imported.token;
            if self.at_word("as") {
                self.next();
                token = self.tok;
                if !token.kind.is_word() {
                    return self.unexpected();
                }
                self.next();
            }
            if !is_variable(token.kind) {
                return self.fail(token.span(), RESERVED);
            }
            let name = self.word_of(&token);
            self.declare(name, token.kind, token.span(), Binding::Lexical)?;
            items.push(ImportItem { imported: ImportName::Named(imported.text), local: self.name(name) });
            if !self.eat(Tok::Comma) {
                break;
            }
        }
        self.expect(Tok::RightBrace)
    }

    /// `ModuleExportName`: un nombre cualquiera, reservado o no, o una cadena sin sustitutos sueltos.
    fn module_name(&mut self) -> Parse<ModuleName> {
        let token = self.tok;
        let text = if token.kind == Tok::String {
            let text = self.lexer.string_value(&token);
            if char::decode_utf16(text.iter().copied()).any(|c| c.is_err()) {
                let message = "Invalid module export name: contains unpaired surrogate";
                return self.fail(token.span(), message);
            }
            text
        } else if token.kind.is_word() {
            self.lexer.word_text(&token).encode_utf16().collect::<Vec<u16>>().into()
        } else {
            return self.unexpected();
        };
        self.next();
        Ok(ModuleName { token, text })
    }

    /// El módulo de un `import` o de un `export … from`, con sus atributos y el punto y coma.
    fn module_source(&mut self) -> Parse<(Text, Vec<(Text, Text)>)> {
        let token = self.tok;
        if token.kind != Tok::String {
            return self.unexpected();
        }
        let source = self.lexer.string_value(&token);
        self.next();
        let attributes = if self.eat(Tok::With) { self.import_attributes()? } else { Vec::new() };
        self.semicolon()?;
        Ok((source, attributes))
    }

    /// `{type: "json"}`
    fn import_attributes(&mut self) -> Parse<Vec<(Text, Text)>> {
        self.expect(Tok::LeftBrace)?;
        let (mut attributes, mut seen) = (Vec::new(), HashSet::new());
        while self.tok.kind != Tok::RightBrace {
            let token = self.tok;
            let key = self.module_name()?.text;
            self.expect(Tok::Colon)?;
            if self.tok.kind != Tok::String {
                return self.unexpected();
            }
            let value = self.lexer.string_value(&{ self.tok });
            self.next();
            if !seen.insert(key.clone()) {
                let message = format!("Import attribute has duplicate key '{}'", String::from_utf16_lossy(&key));
                return self.fail(token.span(), message);
            }
            attributes.push((key, value));
            if !self.eat(Tok::Comma) {
                break;
            }
        }
        self.expect(Tok::RightBrace)?;
        Ok(attributes)
    }

    // ------------------------------------------------------------------------------------------------- `export`

    fn export(&mut self) -> Parse<Export> {
        let export = self.tok;
        self.next();
        match self.tok.kind {
            Tok::Default => self.export_default(),
            Tok::Mul => self.export_all(),
            Tok::LeftBrace => self.export_names(),
            _ => self.export_declaration(&export),
        }
    }

    fn export_default(&mut self) -> Parse<Export> {
        let span = self.tok.span();
        self.next();
        self.export_name("default".encode_utf16().collect::<Vec<u16>>().into(), span);
        let start = self.tok.start;
        let is_async = self.is_async_function();
        let kind = if is_async || self.tok.kind == Tok::Function {
            if is_async {
                self.next();
            }
            StmtKind::Function(self.function_declaration(start, is_async, true)?)
        } else if self.tok.kind == Tok::Class {
            StmtKind::Class(Box::new(self.class_declaration(true)?))
        } else {
            let value = self.assign()?;
            self.semicolon()?;
            return Ok(Export::DefaultExpr(value));
        };
        Ok(Export::DefaultDeclaration(Stmt { kind, span: self.since(start) }))
    }

    /// `* from "m"` y `* as a from "m"`
    fn export_all(&mut self) -> Parse<Export> {
        self.next();
        let mut exported = None;
        if self.at_word("as") {
            self.next();
            let name = self.module_name()?;
            self.export_name(name.text.clone(), name.token.span());
            exported = Some(name.text);
        }
        self.expect_word("from")?;
        let (source, attributes) = self.module_source()?;
        Ok(Export::All(exported, source, attributes))
    }

    /// `{a, b as c}`, con o sin `from "m"`. Hasta llegar al `from` no se sabe si los primeros nombres son variables de este
    /// módulo o nombres del otro, que pueden ser palabras reservadas o cadenas.
    fn export_names(&mut self) -> Parse<Export> {
        self.next();
        let mut names = Vec::new();
        while self.tok.kind != Tok::RightBrace {
            let local = self.module_name()?;
            let exported = if self.at_word("as") {
                self.next();
                self.module_name()?
            } else {
                ModuleName { token: local.token, text: local.text.clone() }
            };
            names.push((local, exported));
            if !self.eat(Tok::Comma) {
                break;
            }
        }
        self.expect(Tok::RightBrace)?;
        if self.at_word("from") {
            self.next();
            let (source, attributes) = self.module_source()?;
            let mut pairs = Vec::with_capacity(names.len());
            for (local, exported) in names {
                self.export_name(exported.text.clone(), local.token.span().to(exported.token.span()));
                pairs.push((local.text, exported.text));
            }
            return Ok(Export::From(pairs, source, attributes));
        }
        let find = |is_wrong: fn(Tok) -> bool| names.iter().map(|(local, _)| local.token).find(|t| is_wrong(t.kind));
        if let Some(token) = find(|kind| kind.is_word() && !is_variable(kind)) {
            return self.fail(token.span(), RESERVED);
        }
        if let Some(token) = find(|kind| kind == Tok::String) {
            let message = "String literal module export names must be followed by a 'from' clause";
            return self.fail(token.span(), message);
        }
        self.semicolon()?;
        let mut pairs = Vec::with_capacity(names.len());
        for (local, exported) in names {
            let id = self.word_of(&local.token);
            self.exports.locals.push((id, local.token.span()));
            self.export_name(exported.text.clone(), local.token.span().to(exported.token.span()));
            pairs.push((self.name(id), exported.text));
        }
        Ok(Export::Names(pairs))
    }

    /// `export let a = 1`, `export function f() {}`… Si no es una declaración, lo que sobra es el `export`.
    fn export_declaration(&mut self, export: &Token) -> Parse<Export> {
        let start = self.tok.start;
        let statement = if matches!(self.tok.kind, Tok::Var | Tok::Const | Tok::Let) {
            // Aquí `let` no puede ser una variable, aunque lo que siga no se pueda declarar.
            let kind = self.variable_statement()?;
            Stmt { kind, span: self.since(start) }
        } else if matches!(self.tok.kind, Tok::Function | Tok::Class) || self.is_async_function() {
            self.statement_list_item()?
        } else if self.tok.kind == Tok::Async {
            return self.unexpected();
        } else {
            return self.unexpected_token(export);
        };
        let mut names = Vec::new();
        match &statement.kind {
            StmtKind::Var(VarDecl { items, .. }) => {
                items.iter().for_each(|(target, _)| bound_names(target, &mut names))
            }
            StmtKind::Function(function) => names.extend(function.name.clone()),
            StmtKind::Class(class) => names.extend(class.name.clone()),
            _ => {}
        }
        for name in names {
            self.export_name(name.encode_utf16().collect::<Vec<u16>>().into(), statement.span);
        }
        Ok(Export::Declaration(statement))
    }

    fn export_name(&mut self, name: Text, span: Span) {
        self.exports.names.push((name, span));
    }
}

/// Una palabra de esta clase puede ser una variable de un módulo, donde `await` y `let` están reservados.
fn is_variable(kind: Tok) -> bool {
    matches!(kind, Tok::Ident | Tok::Eval | Tok::Arguments | Tok::Async | Tok::Get | Tok::Set | Tok::Of)
}

/// Nombres que declara un patrón.
fn bound_names(pattern: &Pattern, names: &mut Vec<Name>) {
    match &pattern.kind {
        PatternKind::Ident(name) => names.push(name.clone()),
        PatternKind::Expr(_) => {}
        PatternKind::Object(items, rest) => {
            items.iter().for_each(|item| bound_names(&item.item.target, names));
            rest.iter().for_each(|rest| bound_names(rest, names));
        }
        PatternKind::Array(items, rest) => {
            items.iter().flatten().for_each(|item| bound_names(&item.target, names));
            rest.iter().for_each(|rest| bound_names(rest, names));
        }
    }
}
