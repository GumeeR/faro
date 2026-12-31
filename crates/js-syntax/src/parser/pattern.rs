//! Patrones: los que se escriben en una declaración y los que resultan de reinterpretar una expresión.

use super::context::{Cover, Note};
use super::expression::{INVALID_TARGET, STRICT_EVAL_ARGUMENTS, is_property, simple_pattern};
use super::{Parse, Parser};
use crate::ast::{Element, Expr, ExprKind, Pattern, PatternItem, PatternKind, PatternProperty, Property, Span};
use crate::names::NameId;
use crate::scopes::Lexical;
use crate::token::{Tok, Token, classify_word};

/// Cómo se declaran los nombres de un patrón.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Binding {
    Var,
    /// `let`, `const`, `class`, `import` y los patrones de `catch`.
    Lexical,
    /// Parámetro de una función.
    Param,
    /// `catch (e)`, sin desestructurar.
    CatchParam,
    /// No se declaran todavía: son de una flecha cuyo ámbito aún no se ha abierto.
    Deferred,
}

/// Qué va a ser una expresión que se reinterpreta.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Usage {
    /// Destino de una asignación: admite `a.b`.
    Assignment,
    /// Parámetro de una flecha: solo admite nombres.
    Binding,
}

pub(super) const REST_NOT_LAST: &str = "Rest element must be last element";
const PROPERTY_IN_DECLARATION: &str = "Illegal property in declaration context";

impl Parser<'_> {
    // --------------------------------------------------------------------------------------------- declaraciones

    /// Destino de una declaración: un nombre, `[…]` o `{…}`.
    pub(super) fn binding_target(&mut self, how: Binding) -> Parse<Pattern> {
        match self.tok.kind {
            Tok::LeftBracket => self.binding_array(how),
            Tok::LeftBrace => self.binding_object(how),
            _ => self.binding_identifier(how),
        }
    }

    /// Un nombre que se declara aquí.
    pub(super) fn binding_identifier(&mut self, how: Binding) -> Parse<Pattern> {
        let token = self.tok;
        self.check_identifier(&token)?;
        let name = self.word_of(&token);
        self.next();
        self.declare(name, token.kind, token.span(), how)?;
        Ok(Pattern { kind: PatternKind::Ident(self.name(name)), span: token.span() })
    }

    fn binding_array(&mut self, how: Binding) -> Parse<Pattern> {
        let open = self.tok;
        self.enter()?;
        self.next();
        let (mut items, mut rest) = (Vec::new(), None);
        while self.tok.kind != Tok::RightBracket {
            match self.tok.kind {
                Tok::Comma => items.push(None),
                Tok::Ellipsis => {
                    self.next();
                    if !self.starts_binding() {
                        return self.not_a_binding(&open);
                    }
                    rest = Some(Box::new(self.binding_target(how)?));
                    if self.tok.kind != Tok::RightBracket {
                        return self.not_a_binding(&open);
                    }
                    break;
                }
                _ => items.push(Some(self.binding_element(&open, how)?)),
            }
            if !self.eat(Tok::Comma) && self.tok.kind != Tok::RightBracket {
                return self.not_a_binding(&open);
            }
        }
        self.next();
        self.leave();
        Ok(Pattern { kind: PatternKind::Array(items, rest), span: self.since(open.start) })
    }

    fn binding_object(&mut self, how: Binding) -> Parse<Pattern> {
        let open = self.tok;
        self.enter()?;
        self.next();
        let (mut items, mut rest) = (Vec::new(), None);
        while self.tok.kind != Tok::RightBrace {
            if self.eat(Tok::Ellipsis) {
                if !self.is_bindable(self.tok.kind) {
                    return self.not_a_binding(&open);
                }
                rest = Some(Box::new(self.binding_identifier(how)?));
                if self.tok.kind != Tok::RightBrace {
                    return self.not_a_binding(&open);
                }
                break;
            }
            let first = self.tok;
            if first.kind == Tok::PrivateName {
                return self.unexpected();
            }
            let key = self.property_name()?;
            let item = if self.eat(Tok::Colon) {
                self.binding_element(&open, how)?
            } else {
                // `{a}` y `{a = 1}`: la clave es también el nombre que se declara.
                if !self.is_bindable(first.kind) || !matches!(self.tok.kind, Tok::Comma | Tok::RightBrace | Tok::Assign)
                {
                    return self.not_a_binding(&open);
                }
                self.check_identifier(&first)?;
                let name = self.word_of(&first);
                self.declare(name, first.kind, first.span(), how)?;
                let target = Pattern { kind: PatternKind::Ident(self.name(name)), span: first.span() };
                PatternItem { target, default: self.initializer()? }
            };
            items.push(PatternProperty { key, item });
            if !self.eat(Tok::Comma) && self.tok.kind != Tok::RightBrace {
                return self.not_a_binding(&open);
            }
        }
        self.next();
        self.leave();
        Ok(Pattern { kind: PatternKind::Object(items, rest), span: self.since(open.start) })
    }

    /// Parte de un patrón, con su valor por defecto si lo tiene. `open` es el signo que abre el patrón.
    fn binding_element(&mut self, open: &Token, how: Binding) -> Parse<PatternItem> {
        if !self.starts_binding() {
            return self.not_a_binding(open);
        }
        let target = self.binding_target(how)?;
        Ok(PatternItem { target, default: self.initializer()? })
    }

    /// `= valor`, si lo hay.
    pub(super) fn initializer(&mut self) -> Parse<Option<Expr>> {
        if self.eat(Tok::Assign) { self.assign().map(Some) } else { Ok(None) }
    }

    fn starts_binding(&self) -> bool {
        self.is_bindable(self.tok.kind) || matches!(self.tok.kind, Tok::LeftBracket | Tok::LeftBrace)
    }

    /// Una palabra de esta clase se puede declarar aquí. No lo mira todo: `declare` dice lo demás.
    fn is_bindable(&self, kind: Tok) -> bool {
        self.is_valid_identifier(kind) && !(self.strict && matches!(kind, Tok::Eval | Tok::Arguments))
    }

    /// El patrón que empieza en `open` tiene algo que no cabe en una declaración, como `let [a.b] = c`. Se vuelve a leer
    /// como literal para explicarlo como los navegadores, que siempre los leen así. Solo pasa una vez por análisis,
    /// porque siempre acaba en error.
    #[cold]
    fn not_a_binding<T>(&mut self, open: &Token) -> Parse<T> {
        self.lexer.rewind(open.start);
        self.next();
        let literal = self.primary()?;
        let cover = std::mem::take(&mut self.cover);
        let converted = self.pattern_from(literal, Usage::Binding);
        self.first_error(converted, cover)?;
        self.unexpected()
    }

    /// Declara un nombre. `kind` es la clase de su símbolo.
    pub(super) fn declare(&mut self, name: NameId, kind: Tok, span: Span, how: Binding) -> Parse<()> {
        if kind != Tok::Ident {
            self.check_restricted_name(name, kind, span, how)?;
        }
        let result = match how {
            Binding::Var => self.scopes.declare_var(name, span.start),
            Binding::Lexical => self.scopes.declare_lexical(name, Lexical::Plain),
            Binding::CatchParam => self.scopes.declare_lexical(name, Lexical::CatchParam),
            Binding::Param => {
                // Repetir un parámetro solo es un error en algunas funciones, y aún puede no saberse si esta lo es.
                if self.scopes.declare_lexical(name, Lexical::Param).is_err() {
                    self.context.duplicate_param.get_or_insert(span);
                }
                Ok(())
            }
            Binding::Deferred => Ok(()),
        };
        result.or_else(|conflict| self.redeclared(name, span, conflict))
    }

    /// Nombres que no siempre se pueden declarar.
    fn check_restricted_name(&mut self, name: NameId, kind: Tok, span: Span, how: Binding) -> Parse<()> {
        let message = match kind {
            Tok::Eval | Tok::Arguments => STRICT_EVAL_ARGUMENTS,
            Tok::Let | Tok::EscapedStrictReserved
                if how == Binding::Lexical && &**self.lexer.names.get(name) == "let" =>
            {
                return self.fail(span, "let is disallowed as a lexically bound name");
            }
            Tok::EscapedStrictReserved => "Keyword must not contain escaped characters",
            Tok::Let | Tok::Static | Tok::StrictReserved | Tok::Yield => "Unexpected strict mode reserved word",
            _ => return Ok(()),
        };
        if self.strict {
            return self.fail(span, message);
        }
        if how == Binding::Param {
            // La función aún puede declararse estricta en su cuerpo.
            self.context.strict_param.get_or_insert(Note { span, message });
        }
        Ok(())
    }

    /// Declara todos los nombres de un patrón que se analizó como expresión.
    pub(super) fn declare_pattern(&mut self, pattern: &Pattern, how: Binding) -> Parse<()> {
        match &pattern.kind {
            PatternKind::Ident(name) => {
                let id = self.lexer.names.intern(name);
                self.declare(id, classify_word(name), pattern.span, how)
            }
            PatternKind::Expr(_) => self.fail(pattern.span, PROPERTY_IN_DECLARATION),
            PatternKind::Object(items, rest) => {
                for item in items {
                    self.declare_pattern(&item.item.target, how)?;
                }
                rest.iter().try_for_each(|rest| self.declare_pattern(rest, how))
            }
            PatternKind::Array(items, rest) => {
                for item in items.iter().flatten() {
                    self.declare_pattern(&item.target, how)?;
                }
                rest.iter().try_for_each(|rest| self.declare_pattern(rest, how))
            }
        }
    }

    // -------------------------------------------------------------------------------------------- reinterpretación

    /// Convierte en patrón de asignación un literal que ha resultado ir delante de un `=`, de un `of` o de un `in`.
    pub(super) fn literal_to_pattern(&mut self, literal: Expr, cover: Cover) -> Parse<Pattern> {
        let converted = self.pattern_from(literal, Usage::Assignment);
        self.first_error(converted, Cover { binding: None, ..cover })
    }

    /// De entre el error de una conversión y los que ya estaban anotados, comunica el que aparece antes en el texto.
    pub(super) fn first_error<T>(&mut self, converted: Parse<T>, cover: Cover) -> Parse<T> {
        let failed_at = match &self.failure {
            Some(failure) if converted.is_err() => failure.span.start,
            _ => u32::MAX,
        };
        let noted = cover.pattern.into_iter().chain(cover.binding).min_by_key(|note| note.span.start);
        match noted {
            Some(note) if note.span.start <= failed_at => self.fail(note.span, note.message),
            _ => converted,
        }
    }

    /// Convierte una expresión en el patrón que se escribe igual.
    ///
    /// Los `a = 1` de dentro ya llevan convertido su lado izquierdo, y por eso cada nodo se convierte una sola vez.
    pub(super) fn pattern_from(&mut self, value: Expr, usage: Usage) -> Parse<Pattern> {
        let span = value.span;
        let kind = match value.kind {
            ExprKind::Array(elements) => self.array_pattern_from(elements, usage)?,
            ExprKind::Object(properties) => self.object_pattern_from(properties, usage)?,
            ExprKind::Ident(ref name) if self.strict && matches!(&**name, "eval" | "arguments") => {
                return self.fail(span, INVALID_TARGET);
            }
            ExprKind::Ident(_) => return Ok(simple_pattern(value)),
            ref kind if is_property(kind) => {
                return match usage {
                    Usage::Assignment => Ok(simple_pattern(value)),
                    Usage::Binding => self.fail(span, PROPERTY_IN_DECLARATION),
                };
            }
            _ => return self.fail(span, INVALID_TARGET),
        };
        Ok(Pattern { kind, span })
    }

    /// Lo mismo con una parte de un patrón, que puede llevar un valor por defecto.
    pub(super) fn item_from(&mut self, value: Expr, usage: Usage) -> Parse<PatternItem> {
        match value.kind {
            ExprKind::Assign(target, default) => Ok(PatternItem { target: *target, default: Some(*default) }),
            _ => Ok(PatternItem { target: self.pattern_from(value, usage)?, default: None }),
        }
    }

    fn array_pattern_from(&mut self, elements: Vec<Element>, usage: Usage) -> Parse<PatternKind> {
        let count = elements.len();
        let (mut items, mut rest) = (Vec::with_capacity(count), None);
        for (i, element) in elements.into_iter().enumerate() {
            match element {
                Element::Hole => items.push(None),
                Element::Expr(value) => items.push(Some(self.item_from(value, usage)?)),
                Element::Spread(value) if i + 1 < count => return self.fail(value.span, REST_NOT_LAST),
                Element::Spread(value) => rest = Some(Box::new(self.pattern_from(value, usage)?)),
            }
        }
        Ok(PatternKind::Array(items, rest))
    }

    fn object_pattern_from(&mut self, properties: Vec<Property>, usage: Usage) -> Parse<PatternKind> {
        let count = properties.len();
        let (mut items, mut rest) = (Vec::with_capacity(count), None);
        for (i, property) in properties.into_iter().enumerate() {
            match property {
                Property::Value(key, value, _) => {
                    items.push(PatternProperty { key, item: self.item_from(value, usage)? })
                }
                Property::Method(_, function) | Property::Getter(_, function) | Property::Setter(_, function) => {
                    return self.fail(function.span, INVALID_TARGET);
                }
                Property::Spread(value) => {
                    let is_simple = match usage {
                        Usage::Assignment => matches!(value.kind, ExprKind::Ident(_)) || is_property(&value.kind),
                        Usage::Binding => matches!(value.kind, ExprKind::Ident(_)),
                    };
                    if !is_simple {
                        let message = match (&value.kind, usage) {
                            // Podrían ir en cualquier otra parte de un patrón.
                            (ExprKind::Array(_) | ExprKind::Object(_) | ExprKind::Assign(..), Usage::Assignment) => {
                                "`...` must be followed by an assignable reference in assignment contexts"
                            }
                            (ExprKind::Array(_) | ExprKind::Object(_) | ExprKind::Assign(..), Usage::Binding) => {
                                "`...` must be followed by an identifier in declaration contexts"
                            }
                            (kind, _) if is_property(kind) => PROPERTY_IN_DECLARATION,
                            _ => INVALID_TARGET,
                        };
                        return self.fail(value.span, message);
                    }
                    if i + 1 < count {
                        return self.fail(value.span, REST_NOT_LAST);
                    }
                    rest = Some(Box::new(self.pattern_from(value, usage)?));
                }
            }
        }
        Ok(PatternKind::Object(items, rest))
    }
}
