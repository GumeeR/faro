//! Clases y nombres privados.

use std::collections::hash_map::Entry;
use std::mem::{replace, swap};
use std::rc::Rc;

use super::context::{ClassNames, FunctionContext, PrivateMember};
use super::expression::STRICT_EVAL_ARGUMENTS;
use super::literal::{Modifier, PropertyHead};
use super::{Parse, Parser, expr};
use crate::ast::{
    Class, ClassMember, ClassMemberKind, Expr, ExprKind, Function, FunctionBody, FunctionKind, Name, PropertyName, Span,
};
use crate::names::NameId;
use crate::token::{Tok, Token};

impl Parser<'_> {
    pub(super) fn class_expression(&mut self) -> Parse<Expr> {
        let start = self.tok.start;
        self.next();
        let name = if self.tok.kind.is_identifier() { Some(self.class_name()?.1) } else { None };
        let class = self.class(start, name)?;
        Ok(expr(ExprKind::Class(Box::new(class)), self.since(start)))
    }

    /// Nombre de una clase. Todo su código es estricto, y el nombre también.
    pub(super) fn class_name(&mut self) -> Parse<(NameId, Name)> {
        let token = self.tok;
        self.check_identifier(&token)?;
        match token.kind {
            Tok::Eval | Tok::Arguments => return self.fail(token.span(), STRICT_EVAL_ARGUMENTS),
            Tok::Let | Tok::Static | Tok::Yield | Tok::StrictReserved | Tok::EscapedStrictReserved => {
                return self.fail(token.span(), "Unexpected strict mode reserved word");
            }
            _ => {}
        }
        let name = self.word();
        self.next();
        Ok((name, self.name(name)))
    }

    /// Lo que sigue al nombre: `extends` y el cuerpo.
    pub(super) fn class(&mut self, start: u32, name: Option<Name>) -> Parse<Class> {
        let outer_strict = replace(&mut self.strict, true);
        let superclass = if self.eat(Tok::Extends) { Some(self.superclass()?) } else { None };
        self.expect(Tok::LeftBrace)?;
        // Lo que va detrás de `extends` no ve los nombres privados de la clase: por eso se abre ahora.
        self.classes.push(ClassNames::default());
        let outer_in = replace(&mut self.allow_in, true);
        let mut class = Class { name, superclass, constructor: None, members: Vec::new(), span: Span::default() };
        while self.tok.kind != Tok::RightBrace {
            if !self.eat(Tok::Semicolon) {
                self.class_member(&mut class)?;
            }
        }
        self.next();
        self.allow_in = outer_in;
        self.strict = outer_strict;
        self.resolve_private_names()?;
        class.span = self.since(start);
        Ok(class)
    }

    /// `LeftHandSideExpression`: ni operadores ni flechas sin paréntesis.
    fn superclass(&mut self) -> Parse<Expr> {
        self.enter()?;
        let start = self.tok.start;
        let operand = self.primary()?;
        let superclass = self.member_tail(operand, start, true)?;
        self.settle()?;
        self.leave();
        Ok(superclass)
    }

    fn class_member(&mut self, class: &mut Class) -> Parse<()> {
        let first = self.tok;
        let mut is_static = false;
        let head = if first.kind == Tok::Static {
            self.next();
            match self.tok.kind {
                // Aquí `static` es el nombre del miembro.
                Tok::LeftParen | Tok::Assign | Tok::Semicolon | Tok::RightBrace => {
                    let name = self.word_of(&first);
                    let name = PropertyName::Ident(self.name(name));
                    PropertyHead { start: first.start, modifier: Modifier::None, token: first, name }
                }
                Tok::LeftBrace => {
                    let kind = ClassMemberKind::StaticBlock(self.static_block(first.start)?);
                    class.members.push(ClassMember { is_static: true, kind });
                    return Ok(());
                }
                _ => {
                    is_static = true;
                    self.property_head()?
                }
            }
        } else {
            self.property_head()?
        };

        let is_method = head.modifier != Modifier::None || self.tok.kind == Tok::LeftParen;
        self.check_member_name(&head, is_static, is_method, class.constructor.is_some())?;
        if !is_method {
            let value = self.field_value()?;
            self.end_field(&first, &head)?;
            self.declare_if_private(&head, is_static)?;
            class.members.push(ClassMember { is_static, kind: ClassMemberKind::Field(head.name, value) });
            return Ok(());
        }
        let is_constructor = !is_static && is_plain_name(&head.name, "constructor");
        let kind = match head.modifier {
            Modifier::Get => FunctionKind::Getter,
            Modifier::Set => FunctionKind::Setter,
            _ if is_constructor && class.superclass.is_some() => FunctionKind::DerivedConstructor,
            _ if is_constructor => FunctionKind::Constructor,
            _ => FunctionKind::Method,
        };
        let function = self.method(&head, kind)?;
        self.declare_if_private(&head, is_static)?;
        if is_constructor {
            class.constructor = Some(function);
            return Ok(());
        }
        let kind = match kind {
            FunctionKind::Getter => ClassMemberKind::Getter(head.name, function),
            FunctionKind::Setter => ClassMemberKind::Setter(head.name, function),
            _ => ClassMemberKind::Method(head.name, function),
        };
        class.members.push(ClassMember { is_static, kind });
        Ok(())
    }

    /// Un campo acaba como una sentencia: con punto y coma o con un salto de línea.
    fn end_field(&mut self, first: &Token, head: &PropertyHead) -> Parse<()> {
        if self.prev.end == head.token.end && matches!(self.tok.kind, Tok::Colon | Tok::Comma) {
            // `a: 1` y `a, b` son de un objeto. El error señala el nombre, que es donde se ve la confusión.
            return self.unexpected_token(if first.kind == Tok::Static { &head.token } else { first });
        }
        self.semicolon()
    }

    /// Nombres que una clase reserva.
    fn check_member_name(
        &mut self,
        head: &PropertyHead,
        is_static: bool,
        is_method: bool,
        has_constructor: bool,
    ) -> Parse<()> {
        let is_private = matches!(&head.name, PropertyName::Private(name) if &**name == "constructor");
        let is_constructor = is_plain_name(&head.name, "constructor");
        let message = if is_static && is_plain_name(&head.name, "prototype") {
            "Classes may not have a static property named 'prototype'"
        } else if !is_method && (is_private || is_constructor) {
            "Classes may not have a field named 'constructor'"
        } else if is_private {
            "Class constructor may not be a private method"
        } else if is_static || !is_constructor {
            return Ok(());
        } else {
            match head.modifier {
                Modifier::Get | Modifier::Set => "Class constructor may not be an accessor",
                Modifier::Method { is_generator: true, .. } => "Class constructor may not be a generator",
                Modifier::Method { .. } => "Class constructor may not be an async method",
                Modifier::None if has_constructor => "A class may only have one constructor",
                Modifier::None => return Ok(()),
            }
        };
        self.fail(head.token.span(), message)
    }

    /// `= valor` de un campo, que es el cuerpo de una función: se evalúa una vez por instancia.
    fn field_value(&mut self) -> Parse<Option<Rc<Function>>> {
        if !self.eat(Tok::Assign) {
            return Ok(None);
        }
        let context = FunctionContext::function(FunctionKind::FieldInit, false, false, self.labels.len());
        self.hidden_function(FunctionKind::FieldInit, context, |parser| {
            let start = parser.tok.start;
            let value = parser.assign()?;
            Ok((FunctionBody::Expr(Box::new(value)), parser.since(start)))
        })
        .map(Some)
    }

    /// `static { … }`, con el `static` ya consumido.
    fn static_block(&mut self, start: u32) -> Parse<Rc<Function>> {
        let context = FunctionContext::function(FunctionKind::StaticBlock, false, false, self.labels.len());
        self.hidden_function(FunctionKind::StaticBlock, context, |parser| {
            parser.next();
            let mut body = Vec::new();
            while parser.tok.kind != Tok::RightBrace {
                body.push(parser.statement_list_item()?);
            }
            parser.next();
            Ok((FunctionBody::Block(body), parser.since(start)))
        })
    }

    /// Función sin parámetros que el programa no escribe como tal.
    fn hidden_function(
        &mut self,
        kind: FunctionKind,
        context: FunctionContext,
        body: impl FnOnce(&mut Self) -> Parse<(FunctionBody, Span)>,
    ) -> Parse<Rc<Function>> {
        let outer = replace(&mut self.context, context);
        self.scopes.enter_function();
        let (body, span) = body(self)?;
        self.scopes.leave_function();
        let facts = replace(&mut self.context, outer).facts;
        self.context.facts.include(facts, false);
        Ok(Rc::new(Function {
            name: None,
            kind,
            is_async: false,
            is_generator: false,
            strict: true,
            params: Vec::new(),
            rest: None,
            body,
            facts,
            span,
            params_start: u32::MAX,
        }))
    }

    // ------------------------------------------------------------------------------------------ nombres privados

    /// Declara el nombre del miembro que se acaba de leer, si es privado.
    fn declare_if_private(&mut self, head: &PropertyHead, is_static: bool) -> Parse<()> {
        if head.token.kind != Tok::PrivateName {
            return Ok(());
        }
        let id = self.word_of(&head.token);
        let member = match head.modifier {
            Modifier::Get => PrivateMember::Getter { is_static },
            Modifier::Set => PrivateMember::Setter { is_static },
            _ => PrivateMember::Complete,
        };
        let class = self.classes.last_mut().expect("los miembros se leen con la clase abierta");
        let is_repeated = match class.declared.entry(id) {
            Entry::Vacant(entry) => {
                entry.insert(member);
                false
            }
            Entry::Occupied(mut entry) => {
                // `get #a` y `set #a` forman una pareja, si los dos son de la misma parte de la clase.
                let is_pair = match (*entry.get(), member) {
                    (PrivateMember::Getter { is_static: a }, PrivateMember::Setter { is_static: b })
                    | (PrivateMember::Setter { is_static: a }, PrivateMember::Getter { is_static: b }) => a == b,
                    _ => false,
                };
                entry.insert(PrivateMember::Complete);
                !is_pair
            }
        };
        if !is_repeated {
            return Ok(());
        }
        let message = format!("Identifier '#{}' has already been declared", self.lexer.names.get(id));
        self.fail(self.prev, message)
    }

    /// Uso de un nombre privado, que es el símbolo en curso. Puede declararse más abajo en la clase, de modo que se
    /// comprueba al cerrarla.
    pub(super) fn private_reference(&mut self, token: &Token) -> Parse<Name> {
        // Si no existe, los navegadores señalan lo que tiene delante, que casi siempre es el punto.
        let place = self.prev;
        let id = self.word_of(token);
        self.next();
        match self.classes.last_mut() {
            Some(class) => {
                class.used.entry(id).or_insert(place);
            }
            None if self.is_known || self.outer_private_names.contains(&id) => {}
            None => return self.undeclared_private(id, place),
        }
        Ok(self.name(id))
    }

    /// Cierra una clase: los nombres usados que no declara tienen que ser de alguna de las de fuera.
    fn resolve_private_names(&mut self) -> Parse<()> {
        let Some(ClassNames { declared, mut used }) = self.classes.pop() else { return Ok(()) };
        for id in declared.keys() {
            used.remove(id);
        }
        let Some(outer) = self.classes.last_mut() else {
            used.retain(|id, _| !self.is_known && !self.outer_private_names.contains(id));
            return match used.into_iter().min_by_key(|(_, place)| place.start) {
                Some((id, place)) => self.undeclared_private(id, place),
                None => Ok(()),
            };
        };
        // Se vuelca la tabla pequeña en la grande. Así, aunque haya miles de clases anidadas, cada nombre se mueve pocas
        // veces.
        if used.len() > outer.used.len() {
            swap(&mut used, &mut outer.used);
        }
        for (id, place) in used {
            let first = outer.used.entry(id).or_insert(place);
            if place.start < first.start {
                *first = place;
            }
        }
        Ok(())
    }

    #[cold]
    fn undeclared_private<T>(&mut self, id: NameId, span: Span) -> Parse<T> {
        let message = format!("Private field '#{}' must be declared in an enclosing class", self.lexer.names.get(id));
        self.fail(span, message)
    }
}

/// El nombre es este, escrito como palabra o como cadena. Un nombre calculado no cuenta, aunque valga lo mismo.
fn is_plain_name(name: &PropertyName, expected: &str) -> bool {
    match name {
        PropertyName::Ident(name) => &**name == expected,
        PropertyName::String(text) => text.iter().copied().eq(expected.encode_utf16()),
        _ => false,
    }
}
