//! De símbolos a árbol: un analizador descendente recursivo con un símbolo de anticipación.
//!
//! **Nunca vuelve atrás.** Al leer `(a, b)` no se sabe si son los parámetros de una flecha, y al leer `{a: 1}` no se sabe
//! si es un patrón: se analiza como expresión y, al ver el `=>` o el `=`, se convierte ([`pattern`]). Cada nodo se
//! convierte como mucho una vez, y por eso el coste es lineal por mucho que se anide. Lo que solo vale en una de las dos
//! lecturas (`{a = 1}`, `[(a)]`) se anota en un [`Cover`] hasta saber cuál era.
//!
//! **Los errores son definitivos.** El primero acaba el análisis, así que las funciones devuelven un `Err` vacío, que no
//! ocupa sitio, y el mensaje se guarda en el analizador.

mod class;
mod context;
mod declaration;
mod expression;
mod function;
mod literal;
mod module;
mod pattern;
mod primary;
mod statement;

use std::borrow::Cow;
use std::collections::{HashMap, HashSet};
use std::rc::Rc;

use crate::ast::{Expr, ExprKind, Facts, Function, Name, Program, Span};
use crate::error::SyntaxError;
use crate::lexer::Lexer;
use crate::names::NameId;
use crate::scopes::{Conflict, Scopes};
use crate::token::{Legacy, Tok, Token, Value, text_of};
use crate::{DynamicFunction, DynamicKind, FunctionPlace, ScriptOptions};

use context::{ClassNames, Cover, FunctionContext, Label};
use module::Exports;

/// Construcciones anidadas que se admiten.
///
/// Cada nivel gasta pila aquí, en quien recorra el árbol y al liberarlo. Con este tope, el peor caso cabe de sobra en los
/// 256 MB del hilo de la página, y ningún programa escrito por una persona o por una herramienta se acerca.
const MAX_DEPTH: u32 = 16_000;

/// Eslabones seguidos de `a + b + c…` o de `a.b().c()…` que se admiten en un mismo camino del árbol.
///
/// Se leen en un bucle, sin gastar pila, pero dejan un árbol tan alto como larga es la cadena, y alguien tendrá que
/// recorrerlo.
const MAX_LINKS: u32 = 100_000;

/// El análisis ha fallado. El motivo está en [`Parser::failure`].
#[derive(Debug)]
pub(crate) struct Failed;

type Parse<T> = Result<T, Failed>;

struct Failure {
    span: Span,
    message: Cow<'static, str>,
    is_limit: bool,
}

pub(crate) struct Parser<'s> {
    lexer: Lexer<'s>,
    /// Símbolo que toca analizar.
    tok: Token,
    /// Último símbolo consumido.
    prev: Span,
    is_module: bool,
    strict: bool,
    /// `in` es un operador. No lo es en la primera parte de un `for`.
    allow_in: bool,
    /// Lo que depende de la función en curso.
    context: FunctionContext,
    scopes: Scopes,
    /// Etiquetas visibles. Las de las funciones de fuera están delante de `context.first_label`.
    labels: Vec<Label>,
    /// Dónde está en `labels` la más interna de cada nombre. Una función puede repetir las de fuera.
    label_places: HashMap<NameId, u32>,
    /// Clases abiertas, de fuera adentro.
    classes: Vec<ClassNames>,
    /// Nombres privados visibles desde fuera del texto (`eval` directo dentro de una clase).
    outer_private_names: HashSet<NameId>,
    /// El texto ya se analizó entero y no tenía errores: esto es solo un trozo, y lo que mencione de fuera está bien.
    is_known: bool,
    exports: Exports,
    /// Lo irregular de la expresión que se acaba de analizar, si puede ser un patrón.
    cover: Cover,
    /// Última expresión entre paréntesis, con ellos.
    parenthesized: Span,
    has_top_level_await: bool,
    /// Solo con `new Function`: dónde tienen que acabar los parámetros de la primera función.
    params_end: Option<u32>,
    /// Construcciones abiertas.
    depth: u32,
    /// Eslabones que hay, como mucho, en un camino de la expresión que se está analizando.
    links: u32,
    failure: Option<Failure>,
}

impl<'s> Parser<'s> {
    fn new(source: &'s str, is_module: bool, context: FunctionContext, strict: bool) -> Parser<'s> {
        let mut lexer = Lexer::new(source, is_module);
        let tok = lexer.next_token();
        Parser {
            lexer,
            tok,
            prev: Span::default(),
            is_module,
            strict,
            allow_in: true,
            context,
            scopes: Scopes::default(),
            labels: Vec::new(),
            label_places: HashMap::new(),
            classes: Vec::new(),
            outer_private_names: HashSet::new(),
            is_known: false,
            exports: Exports::default(),
            cover: Cover::default(),
            // Ninguna expresión acaba en el byte 0.
            parenthesized: Span::default(),
            has_top_level_await: false,
            params_end: None,
            depth: 0,
            links: 0,
            failure: None,
        }
    }

    /// Convierte el fallo en un error con línea y columna.
    fn into_error(self) -> SyntaxError {
        let source = self.lexer.source();
        match self.failure {
            Some(failure) => SyntaxError::new(source, failure.span, failure.message.into_owned(), failure.is_limit),
            None => SyntaxError::new(source, self.tok.span(), "Invalid or unexpected token".into(), false),
        }
    }

    // ---------------------------------------------------------------------------------------------- símbolos

    /// Pasa al símbolo siguiente.
    #[inline]
    fn next(&mut self) {
        self.prev = self.tok.span();
        self.tok = self.lexer.next_token();
    }

    /// Consume el símbolo si es de la clase dada.
    #[inline]
    fn eat(&mut self, kind: Tok) -> bool {
        let hit = self.tok.kind == kind;
        if hit {
            self.next();
        }
        hit
    }

    /// Consume un símbolo obligatorio.
    #[inline]
    fn expect(&mut self, kind: Tok) -> Parse<()> {
        if self.eat(kind) { Ok(()) } else { self.unexpected() }
    }

    /// Consume un punto y coma, escrito o de los que se insertan solos.
    #[inline]
    fn semicolon(&mut self) -> Parse<()> {
        if self.eat(Tok::Semicolon) || self.ends_statement() {
            return Ok(());
        }
        if self.prev.end - self.prev.start == 5 && self.lexer.text(self.prev) == "await" && !self.context.is_async {
            let message = "await is only valid in async functions and the top level bodies of modules";
            return self.fail(self.prev, message);
        }
        self.unexpected()
    }

    /// Verdadero si aquí se insertaría un punto y coma: hay un salto de línea, una llave que cierra o el final.
    fn ends_statement(&self) -> bool {
        self.tok.newline_before || matches!(self.tok.kind, Tok::RightBrace | Tok::Eof | Tok::Semicolon)
    }

    /// Verdadero si el símbolo es esta palabra, sin escapes. Para las que solo significan algo en un sitio, como `from`.
    fn at_word(&self, word: &str) -> bool {
        self.tok.kind.is_word() && !self.tok.has_escape && self.lexer.text(self.tok.span()) == word
    }

    /// Consume una de esas palabras.
    fn expect_word(&mut self, word: &str) -> Parse<()> {
        self.expect_last_word(word, word, self.tok.start)
    }

    /// Consume la palabra con la que acaba `whole`, que empieza en `start`: el `meta` de `import.meta`.
    fn expect_last_word(&mut self, word: &str, whole: &str, start: u32) -> Parse<()> {
        if self.at_word(word) {
            self.next();
            return Ok(());
        }
        if self.tok.has_escape && self.lexer.word_text(&self.tok) == word {
            let span = Span { start, end: self.tok.end };
            return self.fail(span, format!("'{whole}' must not contain escaped characters"));
        }
        self.unexpected()
    }

    /// Nombre de la palabra en curso, sea o no reservada.
    fn word(&mut self) -> NameId {
        self.word_of(&{ self.tok })
    }

    fn word_of(&mut self, token: &Token) -> NameId {
        match token.value {
            Value::Name(name) => name,
            _ => {
                let text = self.lexer.word_text(token);
                self.lexer.names.intern(&text)
            }
        }
    }

    fn name(&self, id: NameId) -> Name {
        self.lexer.names.get(id).clone()
    }

    /// Trozo que va de `start` al último símbolo consumido.
    #[inline]
    fn since(&self, start: u32) -> Span {
        Span { start, end: self.prev.end }
    }

    /// Verdadero si lo analizado desde `start` va entero entre paréntesis.
    #[inline]
    fn is_parenthesized(&self, start: u32) -> bool {
        self.parenthesized == Span { start, end: self.prev.end }
    }

    // ---------------------------------------------------------------------------------------------- límites

    /// Entra en una construcción que puede contenerse a sí misma.
    #[inline]
    fn enter(&mut self) -> Parse<()> {
        self.depth += 1;
        if self.depth > MAX_DEPTH { self.too_deep() } else { Ok(()) }
    }

    #[inline]
    fn leave(&mut self) {
        self.depth -= 1;
    }

    /// Cuenta un eslabón más encima de lo que se acaba de analizar.
    #[inline]
    fn add_link(&mut self) -> Parse<()> {
        self.links += 1;
        if self.links > MAX_LINKS { self.too_deep() } else { Ok(()) }
    }

    #[cold]
    fn too_deep<T>(&mut self) -> Parse<T> {
        let failure =
            Failure { span: self.tok.span(), message: "Maximum call stack size exceeded".into(), is_limit: true };
        self.failure = Some(failure);
        Err(Failed)
    }

    // ---------------------------------------------------------------------------------------------- errores

    #[cold]
    fn fail<T>(&mut self, span: Span, message: impl Into<Cow<'static, str>>) -> Parse<T> {
        self.failure = Some(Failure { span, message: message.into(), is_limit: false });
        Err(Failed)
    }

    /// El símbolo en curso no puede ir aquí.
    #[cold]
    fn unexpected<T>(&mut self) -> Parse<T> {
        let token = self.tok;
        self.unexpected_token(&token)
    }

    #[cold]
    fn unexpected_token<T>(&mut self, token: &Token) -> Parse<T> {
        let mut span = token.span();
        let message = match token.kind {
            Tok::Eof => "Unexpected end of input".into(),
            Tok::Number | Tok::BigInt => "Unexpected number".into(),
            Tok::String => "Unexpected string".into(),
            Tok::Template => "Unexpected template string".into(),
            Tok::Ident | Tok::Eval | Tok::Arguments | Tok::PrivateName => self.unexpected_identifier(token).into(),
            Tok::Await | Tok::Enum => "Unexpected reserved word".into(),
            Tok::Let | Tok::Static | Tok::Yield | Tok::StrictReserved if self.strict => {
                "Unexpected strict mode reserved word".into()
            }
            Tok::Let | Tok::Static | Tok::Yield | Tok::StrictReserved => self.unexpected_identifier(token).into(),
            Tok::EscapedKeyword | Tok::EscapedStrictReserved => "Keyword must not contain escaped characters".into(),
            Tok::Illegal => match self.lexer.error {
                Some((place, message)) => {
                    span = place;
                    message.into()
                }
                None => "Invalid or unexpected token".into(),
            },
            kind => Cow::Owned(format!("Unexpected token '{}'", text_of(kind))),
        };
        self.fail(span, message)
    }

    fn unexpected_identifier(&mut self, token: &Token) -> String {
        let sign = if token.kind == Tok::PrivateName { "#" } else { "" };
        let name = self.word_of(token);
        format!("Unexpected identifier '{sign}{}'", self.lexer.names.get(name))
    }

    /// `name` ya estaba declarado; `span` es su aparición nueva.
    #[cold]
    fn redeclared<T>(&mut self, name: NameId, span: Span, conflict: Conflict) -> Parse<T> {
        let name = self.name(name);
        let span = match conflict {
            Conflict::Here => span,
            Conflict::EarlierVar(start) => Span { start, end: start + name.len() as u32 },
        };
        self.fail(span, format!("Identifier '{name}' has already been declared"))
    }

    /// Error si el símbolo es un número o una cadena de las que prohíbe el modo estricto.
    fn check_legacy(&mut self, token: &Token) -> Parse<()> {
        if !self.strict {
            return Ok(());
        }
        let (legacy, at) = match token.value {
            Value::Legacy(legacy, at) => (legacy, at),
            Value::LegacyNumber(legacy, _) => (legacy, token.start),
            _ => return Ok(()),
        };
        self.fail_legacy(legacy, at)
    }

    #[cold]
    fn fail_legacy<T>(&mut self, legacy: Legacy, at: u32) -> Parse<T> {
        self.fail(Span { start: at, end: at + 1 }, legacy.message())
    }

    // ---------------------------------------------------------------------------------------------- entrada

    /// Guion entero, hasta el final del texto.
    fn program(&mut self) -> Parse<Program> {
        self.scopes.enter_function();
        let body = if self.is_module { self.module_body()? } else { self.statements_with_directives(true, Tok::Eof)? };
        Ok(Program {
            body,
            is_module: self.is_module,
            strict: self.strict,
            has_top_level_await: self.has_top_level_await,
            facts: self.context.facts,
        })
    }
}

/// Los `Span` son de 32 bits.
fn check_length(source: &str) -> Result<(), SyntaxError> {
    if source.len() < u32::MAX as usize {
        return Ok(());
    }
    Err(SyntaxError::new("", Span::default(), "Invalid string length".into(), true))
}

pub(crate) fn parse_script(source: &str, options: &ScriptOptions) -> Result<Program, SyntaxError> {
    check_length(source)?;
    let mut parser = Parser::new(source, false, FunctionContext::script(options), options.strict);
    parser.outer_private_names = options.private_names.iter().map(|name| parser.lexer.names.intern(name)).collect();
    parser.program().map_err(|Failed| parser.into_error())
}

pub(crate) fn parse_module(source: &str) -> Result<Program, SyntaxError> {
    check_length(source)?;
    let mut parser = Parser::new(source, true, FunctionContext::module(), true);
    parser.program().map_err(|Failed| parser.into_error())
}

pub(crate) fn parse_again(source: &str, is_module: bool, place: &FunctionPlace) -> Result<Rc<Function>, SyntaxError> {
    let mut parser = Parser::new(source, is_module, FunctionContext::default(), place.strict);
    let mut function = match parser.known_function(place) {
        Ok(function) => function,
        Err(Failed) => return Err(parser.into_error()),
    };
    if function.span != place.span {
        // `for (let f = a => b in c;;)`: ahí la flecha acaba antes del `in`.
        let mut parser = Parser::new(source, is_module, FunctionContext::default(), place.strict);
        parser.allow_in = false;
        function = match parser.known_function(place) {
            Ok(function) => function,
            Err(Failed) => return Err(parser.into_error()),
        };
    }
    Ok(function)
}

pub(crate) fn parse_function(
    kind: DynamicKind,
    name: &str,
    params: &str,
    body: &str,
) -> Result<DynamicFunction, SyntaxError> {
    let prefix = match kind {
        DynamicKind::Normal => "function",
        DynamicKind::Generator => "function*",
        DynamicKind::Async => "async function",
        DynamicKind::AsyncGenerator => "async function*",
    };
    // El salto de línea que sigue a los parámetros deja que acaben en un comentario `//`.
    let head = format!("{prefix} {name}({params}\n");
    let source = format!("{head}) {{\n{body}\n}}");
    check_length(&source)?;
    let mut parser = Parser::new(&source, false, FunctionContext::script(&ScriptOptions::default()), false);
    match parser.dynamic_function(head.len() as u32) {
        Ok(program) => Ok(DynamicFunction { source, program }),
        Err(Failed) => Err(parser.into_error()),
    }
}

impl Facts {
    /// Suma a los datos de una función los de otra que contiene. Las flechas toman de fuera `this`, `arguments` y
    /// compañía; las demás funciones tienen los suyos y solo cuentan si llaman a `eval`.
    fn include(&mut self, inner: Facts, is_arrow: bool) {
        self.inner_direct_eval |= inner.has_direct_eval || inner.inner_direct_eval;
        if is_arrow {
            self.merge(Facts { inner_direct_eval: false, ..inner });
        }
    }

    /// Une lo visto en dos trozos de la misma función.
    fn merge(&mut self, other: Facts) {
        self.uses_this |= other.uses_this;
        self.uses_arguments |= other.uses_arguments;
        self.uses_super |= other.uses_super;
        self.uses_new_target |= other.uses_new_target;
        self.has_direct_eval |= other.has_direct_eval;
        self.inner_direct_eval |= other.inner_direct_eval;
        self.has_with |= other.has_with;
    }
}

impl Span {
    /// Desde el principio de este trozo hasta el final de otro.
    fn to(self, last: Span) -> Span {
        Span { start: self.start, end: last.end }
    }
}

/// Atajo para construir nodos.
fn expr(kind: ExprKind, span: Span) -> Expr {
    Expr { kind, span }
}
