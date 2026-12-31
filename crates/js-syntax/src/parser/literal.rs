//! Literales: listas, objetos, plantillas y expresiones regulares.

use std::mem::{replace, take};
use std::rc::Rc;

use super::context::Cover;
use super::expression::{INVALID_TARGET, STRICT_EVAL_ARGUMENTS, is_property};
use super::function::FunctionHead;
use super::pattern::REST_NOT_LAST;
use super::{Parse, Parser, expr};
use crate::ast::{
    Element, Expr, ExprKind, Function, FunctionKind, Pattern, PatternKind, Property, PropertyName, Span, Template, Text,
};
use crate::lexer::RegexError;
use crate::token::{Tok, Token, Value};

/// Lo que va delante del nombre de una propiedad.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Modifier {
    None,
    Get,
    Set,
    /// `*`, `async` o `async *`
    Method {
        is_async: bool,
        is_generator: bool,
    },
}

/// Principio de una propiedad de un objeto o de una clase.
pub(super) struct PropertyHead {
    /// Donde empieza, contando el modificador.
    pub(super) start: u32,
    pub(super) modifier: Modifier,
    /// Primer símbolo del nombre.
    pub(super) token: Token,
    pub(super) name: PropertyName,
}

impl Parser<'_> {
    /// `[a, , ...b]`. Puede acabar siendo un patrón: lo irregular queda en `self.cover`.
    pub(super) fn array(&mut self) -> Parse<Expr> {
        let start = self.tok.start;
        self.next();
        let outer_in = replace(&mut self.allow_in, true);
        let mut cover = Cover::default();
        let mut elements = Vec::new();
        while self.tok.kind != Tok::RightBracket {
            if self.eat(Tok::Comma) {
                elements.push(Element::Hole);
                continue;
            }
            let element_start = self.tok.start;
            if self.eat(Tok::Ellipsis) {
                let value = self.pattern_candidate(&mut cover)?;
                if matches!(value.kind, ExprKind::Assign(..)) {
                    cover.not_a_pattern(self.since(element_start), INVALID_TARGET);
                }
                if self.tok.kind == Tok::Comma {
                    cover.not_a_pattern(self.since(element_start), REST_NOT_LAST);
                }
                elements.push(Element::Spread(value));
            } else {
                elements.push(Element::Expr(self.pattern_candidate(&mut cover)?));
            }
            if self.tok.kind != Tok::RightBracket {
                self.expect(Tok::Comma)?;
            }
        }
        self.next();
        self.allow_in = outer_in;
        self.cover = cover;
        Ok(expr(ExprKind::Array(elements), self.since(start)))
    }

    /// Una expresión que puede acabar siendo parte de un patrón. Suma a `cover` lo que tenga de irregular.
    fn pattern_candidate(&mut self, cover: &mut Cover) -> Parse<Expr> {
        let start = self.tok.start;
        let value = self.assign_cover()?;
        if !self.cover.is_empty() {
            cover.absorb(take(&mut self.cover));
        }
        if self.is_parenthesized(start) {
            // `[(a)] = b` vale, pero `([(a)]) => b` y `[([a])] = b` no.
            let span = self.since(start);
            if matches!(value.kind, ExprKind::Ident(_)) || is_property(&value.kind) {
                cover.not_a_binding(span, INVALID_TARGET);
            } else {
                cover.not_a_pattern(span, INVALID_TARGET);
            }
        }
        Ok(value)
    }

    /// `{a, b: 1, [c]: 2, get d() {}, ...e}`. Puede acabar siendo un patrón: lo irregular queda en `self.cover`.
    pub(super) fn object(&mut self) -> Parse<Expr> {
        let start = self.tok.start;
        self.next();
        let outer_in = replace(&mut self.allow_in, true);
        let mut cover = Cover::default();
        let mut properties = Vec::new();
        let mut has_proto = false;
        while self.tok.kind != Tok::RightBrace {
            let property = if self.eat(Tok::Ellipsis) {
                let value = self.pattern_candidate(&mut cover)?;
                if self.tok.kind != Tok::RightBrace {
                    cover.not_a_pattern(self.prev, REST_NOT_LAST);
                }
                Property::Spread(value)
            } else {
                self.property(&mut cover, &mut has_proto)?
            };
            properties.push(property);
            if self.tok.kind != Tok::RightBrace {
                self.expect(Tok::Comma)?;
            }
        }
        self.next();
        self.allow_in = outer_in;
        self.cover = cover;
        Ok(expr(ExprKind::Object(properties), self.since(start)))
    }

    fn property(&mut self, cover: &mut Cover, has_proto: &mut bool) -> Parse<Property> {
        let head = self.property_head()?;
        if head.token.kind == Tok::PrivateName {
            return self.unexpected_token(&head.token);
        }
        if head.modifier != Modifier::None || self.tok.kind == Tok::LeftParen {
            let kind = match head.modifier {
                Modifier::Get => FunctionKind::Getter,
                Modifier::Set => FunctionKind::Setter,
                _ => FunctionKind::Method,
            };
            let function = self.method(&head, kind)?;
            return Ok(match kind {
                FunctionKind::Getter => Property::Getter(head.name, function),
                FunctionKind::Setter => Property::Setter(head.name, function),
                _ => Property::Method(head.name, function),
            });
        }
        if self.tok.kind == Tok::Colon {
            if is_proto(&head.name) && replace(has_proto, true) {
                let message = "Duplicate __proto__ fields are not allowed in object literals";
                cover.not_an_expression(self.prev, message);
            }
            self.next();
            let value = self.pattern_candidate(cover)?;
            return Ok(Property::Value(head.name, value, false));
        }
        self.shorthand(head, cover)
    }

    /// `{a}`, y también `{a = 1}`, que solo vale si el objeto resulta ser un patrón.
    fn shorthand(&mut self, head: PropertyHead, cover: &mut Cover) -> Parse<Property> {
        let token = head.token;
        if !matches!(self.tok.kind, Tok::Comma | Tok::RightBrace | Tok::Assign) {
            return self.unexpected();
        }
        if !token.kind.is_word() {
            // `{1}` o `{[a]}`: lo que está mal es el nombre, y se señala donde acaba.
            return self.unexpected_token(&Token { start: self.prev.start, end: self.prev.end, ..token });
        }
        let mut value = self.reference(&token)?;
        if self.strict && matches!(token.kind, Tok::Eval | Tok::Arguments) {
            cover.not_a_pattern(token.span(), STRICT_EVAL_ARGUMENTS);
        }
        if self.eat(Tok::Assign) {
            let default = self.assign()?;
            let span = self.since(token.start);
            cover.not_an_expression(span, "Invalid shorthand property initializer");
            if let ExprKind::Ident(name) = value.kind {
                let target = Pattern { kind: PatternKind::Ident(name), span: value.span };
                value = expr(ExprKind::Assign(Box::new(target), Box::new(default)), span);
            }
        }
        Ok(Property::Value(head.name, value, true))
    }

    /// Los parámetros y el cuerpo de un método de un objeto o de una clase.
    pub(super) fn method(&mut self, head: &PropertyHead, kind: FunctionKind) -> Parse<Rc<Function>> {
        let (is_async, is_generator) = match head.modifier {
            Modifier::Method { is_async, is_generator } => (is_async, is_generator),
            _ => (false, false),
        };
        let start = head.start;
        self.function(FunctionHead { start, kind, is_async, is_generator, name: None, strict_name: None })
    }

    /// Los modificadores y el nombre de una propiedad.
    ///
    /// `get`, `set` y `async` son modificadores o nombres según lo que venga detrás: `{get}`, `{get: 1}` y `{get() {}}`
    /// los usan como nombre.
    pub(super) fn property_head(&mut self) -> Parse<PropertyHead> {
        let first = self.tok;
        let mut modifier = Modifier::None;
        match first.kind {
            Tok::Async => {
                self.next();
                if self.tok.newline_before || self.tok.kind != Tok::Mul && self.ends_property_name() {
                    return Ok(self.head_from_word(first));
                }
                let is_generator = self.eat(Tok::Mul);
                modifier = Modifier::Method { is_async: true, is_generator };
            }
            Tok::Get | Tok::Set => {
                self.next();
                if self.ends_property_name() {
                    return Ok(self.head_from_word(first));
                }
                modifier = if first.kind == Tok::Get { Modifier::Get } else { Modifier::Set };
            }
            Tok::Mul => {
                self.next();
                modifier = Modifier::Method { is_async: false, is_generator: true };
            }
            _ => {}
        }
        if modifier != Modifier::None && first.has_escape {
            return self.fail(first.span(), "Keyword must not contain escaped characters");
        }
        let token = self.tok;
        let name = self.property_name()?;
        Ok(PropertyHead { start: first.start, modifier, token, name })
    }

    fn head_from_word(&mut self, token: Token) -> PropertyHead {
        let name = self.word_of(&token);
        let name = PropertyName::Ident(self.name(name));
        PropertyHead { start: token.start, modifier: Modifier::None, token, name }
    }

    /// El símbolo en curso solo puede ir detrás de un nombre de propiedad completo.
    fn ends_property_name(&self) -> bool {
        matches!(
            self.tok.kind,
            Tok::Colon | Tok::Comma | Tok::RightBrace | Tok::Assign | Tok::LeftParen | Tok::Mul | Tok::Semicolon
        )
    }

    /// Nombre de una propiedad, incluidos los privados, que solo valen en una clase.
    pub(super) fn property_name(&mut self) -> Parse<PropertyName> {
        let token = self.tok;
        let name = match token.kind {
            Tok::String => {
                self.check_legacy(&token)?;
                PropertyName::String(self.lexer.string_value(&token))
            }
            Tok::Number => {
                self.check_legacy(&token)?;
                match token.value {
                    Value::Number(value) | Value::LegacyNumber(_, value) => PropertyName::Number(value),
                    _ => return self.unexpected(),
                }
            }
            Tok::BigInt => PropertyName::BigInt(self.bigint(&token)),
            Tok::LeftBracket => {
                self.next();
                let outer_in = replace(&mut self.allow_in, true);
                let key = self.assign()?;
                self.allow_in = outer_in;
                self.expect(Tok::RightBracket)?;
                return Ok(PropertyName::Computed(Box::new(key)));
            }
            Tok::PrivateName => {
                let name = self.word();
                PropertyName::Private(self.name(name))
            }
            kind if kind.is_word() => {
                let name = self.word();
                PropertyName::Ident(self.name(name))
            }
            _ => return self.unexpected(),
        };
        self.next();
        Ok(name)
    }

    /// Plantilla, etiquetada o no. Solo en las etiquetadas puede haber escapes incorrectos.
    pub(super) fn template(&mut self, is_tagged: bool) -> Parse<Template> {
        let (mut parts, mut exprs) = (Vec::with_capacity(1), Vec::new());
        loop {
            let token = self.tok;
            let (part, error) = self.lexer.template_part(&token);
            if let Some((span, message)) = error
                && !is_tagged
            {
                return self.fail(span, message);
            }
            parts.push(part);
            self.next();
            if token.ends_template() {
                return Ok(Template { parts, exprs });
            }
            let start = self.tok.start;
            let outer_in = replace(&mut self.allow_in, true);
            exprs.push(self.expression()?);
            self.allow_in = outer_in;
            if self.tok.kind != Tok::RightBrace {
                let span = Span { start, end: self.tok.start };
                return self.fail(span, "Missing } in template expression");
            }
            // La llave no cierra un bloque, sino el hueco: lo que sigue vuelve a ser texto.
            self.tok = self.lexer.template_after(&{ self.tok });
        }
    }

    /// El símbolo en curso es una barra (o `/=`) donde solo puede empezar una expresión regular.
    pub(super) fn regex(&mut self) -> Parse<Expr> {
        let start = self.tok.start;
        let result = self.lexer.regex(start);
        // El símbolo pasa a ser la expresión entera.
        self.tok.end = match &result {
            Ok((_, flags)) => flags.end,
            Err(_) => start + 1,
        };
        let (pattern, flags) = match result {
            Ok(spans) => spans,
            Err(RegexError::Unterminated) => {
                return self.fail(self.tok.span(), "Invalid regular expression: missing /");
            }
            Err(RegexError::Flags) => return self.fail(self.tok.span(), "Invalid regular expression flags"),
        };
        let pattern: Text = self.lexer.text(pattern).encode_utf16().collect::<Vec<u16>>().into();
        let flags = self.lexer.text(flags);
        let flags = self.lexer.names.intern(flags);
        let flags = self.name(flags);
        self.next();
        Ok(expr(ExprKind::Regex(pattern, flags), self.since(start)))
    }
}

/// `__proto__` escrito como nombre o como cadena, pero no calculado.
fn is_proto(name: &PropertyName) -> bool {
    match name {
        PropertyName::Ident(name) => &**name == "__proto__",
        PropertyName::String(text) => text.iter().copied().eq("__proto__".encode_utf16()),
        _ => false,
    }
}
