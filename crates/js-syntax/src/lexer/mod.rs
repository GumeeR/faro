//! De texto a símbolos.
//!
//! El analizador sintáctico pide los símbolos de uno en uno, y el léxico no decide nada que dependa del contexto. Una
//! barra se lee siempre como división, y es el analizador, cuando esperaba un operando, quien pide volver a leerla como
//! expresión regular ([`Lexer::regex`]). Lo mismo pasa con la llave que cierra el hueco de una plantilla
//! ([`Lexer::template_after`]).
//!
//! Un texto incorrecto da un símbolo `Illegal` y el error se guarda aparte: solo importa si el analizador llega hasta él.

mod chars;
mod escapes;
#[rustfmt::skip]
mod identifiers;
mod numbers;

use std::borrow::Cow;

use crate::ast::{Span, TemplatePart, Text};
use crate::names::Names;
use crate::token::{Legacy, TemplateEnd, Tok, Token, Value, classify_word};
use chars::{is_identifier_part, is_identifier_start, is_line_end, is_wide_space, is_word_byte};
use escapes::{Escape, read_escape, read_unicode_escape};

pub(crate) struct Lexer<'s> {
    source: &'s str,
    bytes: &'s [u8],
    /// Primer byte sin leer.
    pos: usize,
    /// En los módulos no existen los comentarios de HTML.
    is_module: bool,
    pub(crate) names: Names,
    /// Explicación del último símbolo `Illegal`, si hay algo que explicar.
    pub(crate) error: Option<(Span, &'static str)>,
}

/// Por qué no se ha podido leer una expresión regular.
pub(crate) enum RegexError {
    Unterminated,
    Flags,
}

impl<'s> Lexer<'s> {
    pub(crate) fn new(source: &'s str, is_module: bool) -> Lexer<'s> {
        let mut lexer = Lexer { source, bytes: source.as_bytes(), pos: 0, is_module, names: Names::new(), error: None };
        if source.starts_with("#!") {
            lexer.skip_line();
        }
        lexer
    }

    /// Sigue leyendo desde otro sitio, que tiene que ser el principio de un símbolo.
    pub(crate) fn seek(&mut self, at: u32) {
        self.pos = at as usize;
    }

    pub(crate) fn source(&self) -> &'s str {
        self.source
    }

    /// Texto de un trozo del fuente.
    pub(crate) fn text(&self, span: Span) -> &'s str {
        &self.source[span.start as usize..span.end as usize]
    }

    /// Un byte, o 0 pasado el final. Un cero de verdad en el texto no confunde a nadie: tampoco es ningún símbolo.
    #[inline]
    fn byte(&self, at: usize) -> u8 {
        self.bytes.get(at).copied().unwrap_or(0)
    }

    fn char_at(&self, at: usize) -> Option<char> {
        self.source[at..].chars().next()
    }

    /// Vuelve a un sitio ya leído. El siguiente símbolo será el que empieza en `at`.
    pub(crate) fn rewind(&mut self, at: u32) {
        self.pos = at as usize;
    }

    /// El símbolo que sigue al último leído, sin avanzar.
    pub(crate) fn peek(&mut self) -> Token {
        let pos = self.pos;
        let token = self.next_token();
        self.pos = pos;
        token
    }

    /// Lee un símbolo.
    pub(crate) fn next_token(&mut self) -> Token {
        // Al principio del texto también se admite un comentario `-->`.
        let mut newline_before = self.pos == 0;
        let unfinished = self.skip_trivia(&mut newline_before);
        let start = self.pos;
        let (kind, value, has_escape) = if unfinished { (Tok::Illegal, Value::None, false) } else { self.scan(start) };
        Token { kind, newline_before, has_escape, start: start as u32, end: self.pos as u32, value }
    }

    /// Salta espacios y comentarios, y anota si hay algún final de línea entre ellos. Devuelve verdadero si se ha topado
    /// con un comentario que no se puede leer.
    #[inline]
    fn skip_trivia(&mut self, newline: &mut bool) -> bool {
        loop {
            match self.byte(self.pos) {
                b' ' | b'\t' | 0x0b | 0x0c => self.pos += 1,
                b'\n' | b'\r' => {
                    *newline = true;
                    self.pos += 1;
                }
                b'/' if self.byte(self.pos + 1) == b'/' => self.skip_line(),
                b'/' if self.byte(self.pos + 1) == b'*' => match self.skip_block_comment() {
                    Some(has_newline) => *newline |= has_newline,
                    None => return true,
                },
                b'<' if self.bytes[self.pos..].starts_with(b"<!--") => {
                    if self.html_comment(b"<!--".len()) {
                        return true;
                    }
                }
                b'-' if *newline && self.bytes[self.pos..].starts_with(b"-->") => {
                    if self.html_comment(b"-->".len()) {
                        return true;
                    }
                }
                0x80.. => match self.char_at(self.pos) {
                    Some(c) if is_wide_space(c) => self.pos += c.len_utf8(),
                    Some(c) if is_line_end(c) => {
                        *newline = true;
                        self.pos += c.len_utf8();
                    }
                    _ => return false,
                },
                _ => return false,
            }
        }
    }

    /// `<!--` y `-->`, de `length` bytes, empiezan un comentario de una línea (anexo B). En un módulo son un error, que
    /// los navegadores sitúan en el último carácter.
    fn html_comment(&mut self, length: usize) -> bool {
        if self.is_module {
            let end = (self.pos + length) as u32;
            self.error = Some((Span { start: end - 1, end }, "HTML comments are not allowed in modules"));
        } else {
            self.skip_line();
        }
        self.is_module
    }

    /// Salta hasta el final de la línea, sin incluirlo.
    fn skip_line(&mut self) {
        while let Some(&byte) = self.bytes.get(self.pos) {
            match byte {
                b'\n' | b'\r' => return,
                // U+2028 y U+2029 son E2 80 A8 y E2 80 A9.
                0xe2 if self.byte(self.pos + 1) == 0x80 && matches!(self.byte(self.pos + 2), 0xa8 | 0xa9) => return,
                _ => self.pos += 1,
            }
        }
    }

    /// Salta `/* … */` y dice si contiene un final de línea. `None` si no se cierra.
    fn skip_block_comment(&mut self) -> Option<bool> {
        let body = self.pos + 2;
        let length = self.bytes[body..].array_windows().position(|pair| pair == b"*/")?;
        self.pos = body + length + 2;
        Some(self.source[body..body + length].contains(is_line_end))
    }

    fn scan(&mut self, start: usize) -> (Tok, Value, bool) {
        let first = self.byte(start);
        let kind = match first {
            b'a'..=b'z' | b'A'..=b'Z' | b'$' | b'_' => return self.word(start),
            b'(' => self.sign(1, Tok::LeftParen),
            b')' => self.sign(1, Tok::RightParen),
            b'{' => self.sign(1, Tok::LeftBrace),
            b'}' => self.sign(1, Tok::RightBrace),
            b'[' => self.sign(1, Tok::LeftBracket),
            b']' => self.sign(1, Tok::RightBracket),
            b';' => self.sign(1, Tok::Semicolon),
            b',' => self.sign(1, Tok::Comma),
            b':' => self.sign(1, Tok::Colon),
            b'~' => self.sign(1, Tok::BitNot),
            b'.' => match (self.byte(start + 1), self.byte(start + 2)) {
                (b'0'..=b'9', _) => {
                    let (kind, value) = self.number(start);
                    return (kind, value, false);
                }
                (b'.', b'.') => self.sign(3, Tok::Ellipsis),
                _ => self.sign(1, Tok::Dot),
            },
            b'0'..=b'9' => {
                let (kind, value) = self.number(start);
                return (kind, value, false);
            }
            b'"' | b'\'' => return self.string(start, first),
            b'`' => return self.template(start + 1),
            b'=' => match (self.byte(start + 1), self.byte(start + 2)) {
                (b'=', b'=') => self.sign(3, Tok::StrictEq),
                (b'=', _) => self.sign(2, Tok::Eq),
                (b'>', _) => self.sign(2, Tok::Arrow),
                _ => self.sign(1, Tok::Assign),
            },
            b'!' => match (self.byte(start + 1), self.byte(start + 2)) {
                (b'=', b'=') => self.sign(3, Tok::StrictNe),
                (b'=', _) => self.sign(2, Tok::Ne),
                _ => self.sign(1, Tok::Not),
            },
            b'+' => match self.byte(start + 1) {
                b'+' => self.sign(2, Tok::Increment),
                b'=' => self.sign(2, Tok::AddAssign),
                _ => self.sign(1, Tok::Add),
            },
            b'-' => match self.byte(start + 1) {
                b'-' => self.sign(2, Tok::Decrement),
                b'=' => self.sign(2, Tok::SubAssign),
                _ => self.sign(1, Tok::Sub),
            },
            b'*' => match (self.byte(start + 1), self.byte(start + 2)) {
                (b'*', b'=') => self.sign(3, Tok::ExpAssign),
                (b'*', _) => self.sign(2, Tok::Exp),
                (b'=', _) => self.sign(2, Tok::MulAssign),
                _ => self.sign(1, Tok::Mul),
            },
            b'/' => match self.byte(start + 1) {
                b'=' => self.sign(2, Tok::DivAssign),
                _ => self.sign(1, Tok::Div),
            },
            b'%' => match self.byte(start + 1) {
                b'=' => self.sign(2, Tok::RemAssign),
                _ => self.sign(1, Tok::Rem),
            },
            b'&' => match (self.byte(start + 1), self.byte(start + 2)) {
                (b'&', b'=') => self.sign(3, Tok::AndAssign),
                (b'&', _) => self.sign(2, Tok::And),
                (b'=', _) => self.sign(2, Tok::BitAndAssign),
                _ => self.sign(1, Tok::BitAnd),
            },
            b'|' => match (self.byte(start + 1), self.byte(start + 2)) {
                (b'|', b'=') => self.sign(3, Tok::OrAssign),
                (b'|', _) => self.sign(2, Tok::Or),
                (b'=', _) => self.sign(2, Tok::BitOrAssign),
                _ => self.sign(1, Tok::BitOr),
            },
            b'^' => match self.byte(start + 1) {
                b'=' => self.sign(2, Tok::BitXorAssign),
                _ => self.sign(1, Tok::BitXor),
            },
            b'?' => match (self.byte(start + 1), self.byte(start + 2)) {
                (b'?', b'=') => self.sign(3, Tok::NullishAssign),
                (b'?', _) => self.sign(2, Tok::Nullish),
                // En `a?.5:b` hay un número, no un acceso.
                (b'.', next) if !next.is_ascii_digit() => self.sign(2, Tok::QuestionDot),
                _ => self.sign(1, Tok::Question),
            },
            b'<' => match (self.byte(start + 1), self.byte(start + 2)) {
                (b'<', b'=') => self.sign(3, Tok::ShlAssign),
                (b'<', _) => self.sign(2, Tok::Shl),
                (b'=', _) => self.sign(2, Tok::Le),
                _ => self.sign(1, Tok::Lt),
            },
            b'>' => match (self.byte(start + 1), self.byte(start + 2), self.byte(start + 3)) {
                (b'>', b'>', b'=') => self.sign(4, Tok::UShrAssign),
                (b'>', b'>', _) => self.sign(3, Tok::UShr),
                (b'>', b'=', _) => self.sign(3, Tok::ShrAssign),
                (b'>', _, _) => self.sign(2, Tok::Shr),
                (b'=', _, _) => self.sign(2, Tok::Ge),
                _ => self.sign(1, Tok::Gt),
            },
            b'#' => return self.private_name(start),
            b'\\' | 0x80.. => return self.word(start),
            0 if start >= self.bytes.len() => Tok::Eof,
            _ => self.sign(1, Tok::Illegal),
        };
        (kind, Value::None, false)
    }

    #[inline]
    fn sign(&mut self, length: usize, kind: Tok) -> Tok {
        self.pos += length;
        if kind == Tok::Illegal {
            self.error = None;
        }
        kind
    }

    /// Identificador o palabra clave.
    #[inline]
    fn word(&mut self, start: usize) -> (Tok, Value, bool) {
        let mut end = start;
        while is_word_byte(self.byte(end)) {
            end += 1;
        }
        if matches!(self.byte(end), b'\\' | 0x80..) {
            return self.wide_word(start);
        }
        self.pos = end;
        let text = &self.source[start..end];
        match classify_word(text) {
            Tok::Ident => (Tok::Ident, Value::Name(self.names.intern(text)), false),
            kind => (kind, Value::None, false),
        }
    }

    /// Lo mismo, si hay escapes o caracteres de fuera de ASCII.
    #[cold]
    fn wide_word(&mut self, start: usize) -> (Tok, Value, bool) {
        let Some((text, has_escape)) = self.identifier_name(start) else {
            if self.pos == start {
                self.pos += self.char_at(start).map_or(0, char::len_utf8);
            }
            return (Tok::Illegal, Value::None, false);
        };
        let kind = match classify_word(&text) {
            Tok::Ident => return (Tok::Ident, Value::Name(self.names.intern(&text)), has_escape),
            kind if !has_escape => kind,
            Tok::Let | Tok::Static | Tok::StrictReserved => Tok::EscapedStrictReserved,
            kind if kind.is_identifier() => kind,
            _ => Tok::EscapedKeyword,
        };
        (kind, Value::None, has_escape)
    }

    /// Lee un `IdentifierName`, con sus escapes ya resueltos, y dice si los tenía. `None` si en `start` no hay ninguno o
    /// si algún escape está mal; en este caso `error` lo explica.
    fn identifier_name(&mut self, start: usize) -> Option<(Cow<'s, str>, bool)> {
        self.error = None;
        self.pos = start;
        let mut decoded: Option<String> = None;
        while let Some(c) = self.char_at(self.pos) {
            let is_first = self.pos == start;
            let (c, end) = if c == '\\' {
                if self.byte(self.pos + 1) != b'u' {
                    return None;
                }
                match read_unicode_escape(self.source, self.pos) {
                    Ok((code, end)) => (char::from_u32(code)?, end),
                    Err(error) => {
                        self.error = Some(error);
                        return None;
                    }
                }
            } else {
                (c, self.pos + c.len_utf8())
            };
            let fits = if is_first { is_identifier_start(c) } else { is_identifier_part(c) };
            if !fits {
                if self.byte(self.pos) == b'\\' {
                    return None;
                }
                break;
            }
            if self.byte(self.pos) == b'\\' && decoded.is_none() {
                decoded = Some(self.source[start..self.pos].to_owned());
            }
            if let Some(text) = &mut decoded {
                text.push(c);
            }
            self.pos = end;
        }
        if self.pos == start {
            return None;
        }
        Some(match decoded {
            Some(text) => (Cow::Owned(text), true),
            None => (Cow::Borrowed(&self.source[start..self.pos]), false),
        })
    }

    /// `#nombre`. Lo que sigue a la almohadilla puede ser una palabra clave.
    fn private_name(&mut self, start: usize) -> (Tok, Value, bool) {
        match self.identifier_name(start + 1) {
            Some((text, has_escape)) => (Tok::PrivateName, Value::Name(self.names.intern(&text)), has_escape),
            None => (Tok::Illegal, Value::None, false),
        }
    }

    /// Texto de una palabra, con los escapes resueltos.
    pub(crate) fn word_text(&mut self, token: &Token) -> Cow<'s, str> {
        if !token.has_escape {
            return Cow::Borrowed(self.text(token.span()));
        }
        // El error guardado es del símbolo siguiente, que puede estar ya leído.
        let (pos, error) = (self.pos, self.error);
        let text = self.identifier_name(token.start as usize);
        (self.pos, self.error) = (pos, error);
        text.map_or(Cow::Borrowed(""), |(text, _)| text)
    }

    /// Cadena entre comillas. Aquí solo se busca dónde acaba y se comprueban los escapes; el valor lo calcula
    /// [`Lexer::string_value`] si hace falta.
    fn string(&mut self, start: usize, quote: u8) -> (Tok, Value, bool) {
        let (mut has_escape, mut value) = (false, Value::None);
        self.pos = start + 1;
        loop {
            match self.bytes.get(self.pos) {
                Some(&byte) if byte == quote => {
                    self.pos += 1;
                    return (Tok::String, value, has_escape);
                }
                Some(b'\\') if self.pos + 1 < self.bytes.len() => match read_escape(self.source, self.pos) {
                    Ok(escaped) => {
                        has_escape = true;
                        if let (Some((legacy, at)), Value::None) = (escaped.legacy, value) {
                            value = Value::Legacy(legacy, at);
                        }
                        self.pos = escaped.end;
                    }
                    Err(error) => {
                        self.error = Some(error);
                        return (Tok::Illegal, Value::None, false);
                    }
                },
                Some(b'\n' | b'\r' | b'\\') | None => {
                    self.error = None;
                    return (Tok::Illegal, Value::None, false);
                }
                Some(_) => self.pos += 1,
            }
        }
    }

    /// Contenido de una cadena, sin las comillas y con los escapes resueltos.
    pub(crate) fn string_value(&self, token: &Token) -> Text {
        let body = Span { start: token.start + 1, end: token.end - 1 };
        if token.has_escape {
            // Los escapes de una cadena ya se comprobaron al leerla.
            self.decode(body, |_, _| {}).unwrap_or_default().into()
        } else {
            to_utf16(self.text(body))
        }
    }

    /// Resuelve los escapes de un trozo de cadena o de plantilla. Avisa de los que el modo estricto prohíbe.
    fn decode(&self, body: Span, mut on_legacy: impl FnMut(Legacy, u32)) -> Result<Vec<u16>, (Span, &'static str)> {
        let (mut at, end) = (body.start as usize, body.end as usize);
        let mut out = Vec::with_capacity(end - at);
        while at < end {
            let plain = self.bytes[at..end].iter().position(|&b| b == b'\\' || b == b'\r').unwrap_or(end - at);
            out.extend(self.source[at..at + plain].encode_utf16());
            at += plain;
            if at == end {
                break;
            }
            if self.bytes[at] == b'\r' {
                // Solo puede salir en una plantilla, donde cualquier final de línea vale `\n`.
                out.push(u16::from(b'\n'));
                at += if self.byte(at + 1) == b'\n' { 2 } else { 1 };
                continue;
            }
            let escaped = read_escape(self.source, at)?;
            if let Some((legacy, at)) = escaped.legacy {
                on_legacy(legacy, at);
            }
            match escaped.escape {
                Escape::Continuation => {}
                Escape::Code(code) => match char::from_u32(code) {
                    Some(c) => out.extend_from_slice(c.encode_utf16(&mut [0; 2])),
                    None => out.push(code as u16),
                },
            }
            at = escaped.end;
        }
        Ok(out)
    }

    /// Trozo de plantilla cuyo contenido empieza en `start`. Si el texto se acaba antes de que se cierre, el símbolo es
    /// igualmente una plantilla: así el analizador busca una expresión y se queja de que no hay nada más.
    fn template(&mut self, start: usize) -> (Tok, Value, bool) {
        self.pos = start;
        let mut has_escape = false;
        let end = loop {
            match self.bytes.get(self.pos) {
                None => break TemplateEnd::Missing,
                Some(b'`') => {
                    self.pos += 1;
                    break TemplateEnd::Closed;
                }
                Some(b'$') if self.byte(self.pos + 1) == b'{' => {
                    self.pos += 2;
                    break TemplateEnd::Hole;
                }
                Some(b'\\') => {
                    has_escape = true;
                    // Lo que va detrás de la barra no puede cerrar la plantilla. Si es de varios bytes, los demás se
                    // saltan después como un carácter cualquiera.
                    self.pos = (self.pos + 2).min(self.bytes.len());
                }
                // Hay que normalizar los finales de línea: cuenta como si llevara escapes.
                Some(b'\r') => {
                    has_escape = true;
                    self.pos += 1;
                }
                Some(_) => self.pos += 1,
            }
        };
        (Tok::Template, Value::Template(end), has_escape)
    }

    /// Sigue leyendo una plantilla a partir de la llave que cierra un hueco, que es el símbolo `brace`.
    pub(crate) fn template_after(&mut self, brace: &Token) -> Token {
        let (kind, value, has_escape) = self.template(brace.start as usize + 1);
        Token { kind, value, has_escape, end: self.pos as u32, ..*brace }
    }

    /// Contenido de un trozo de plantilla. El segundo valor explica qué escape está mal, si lo está alguno.
    pub(crate) fn template_part(&self, token: &Token) -> (TemplatePart, Option<(Span, &'static str)>) {
        let closing = match token.value {
            Value::Template(TemplateEnd::Closed) => 1,
            Value::Template(TemplateEnd::Hole) => 2,
            _ => 0,
        };
        let body = Span { start: token.start + 1, end: token.end - closing };
        let source = self.text(body);
        if !token.has_escape {
            let raw = to_utf16(source);
            return (TemplatePart { cooked: Some(raw.clone()), raw }, None);
        }
        let raw = if source.contains('\r') {
            to_utf16(&source.replace("\r\n", "\n").replace('\r', "\n"))
        } else {
            to_utf16(source)
        };
        let mut error = None;
        let cooked = self.decode(body, |legacy, at| {
            let message = match legacy {
                Legacy::EightOrNine => "\\8 and \\9 are not allowed in template strings.",
                _ => "Octal escape sequences are not allowed in template strings.",
            };
            error.get_or_insert((Span { start: at, end: at + 1 }, message));
        });
        let error = match cooked {
            Err(invalid) => Some(error.unwrap_or(invalid)),
            Ok(_) => error,
        };
        let cooked = if error.is_some() { None } else { cooked.ok().map(Text::from) };
        (TemplatePart { cooked, raw }, error)
    }

    /// Vuelve a leer como expresión regular la barra (o el `/=`) que está en `start`. Devuelve dónde están el patrón y
    /// las marcas.
    pub(crate) fn regex(&mut self, start: u32) -> Result<(Span, Span), RegexError> {
        let body = start as usize + 1;
        self.pos = body;
        let mut in_class = false;
        loop {
            match self.char_at(self.pos) {
                None => return Err(RegexError::Unterminated),
                Some(c) if is_line_end(c) => return Err(RegexError::Unterminated),
                Some('/') if !in_class => break,
                Some('[') => in_class = true,
                Some(']') => in_class = false,
                Some('\\') => {
                    self.pos += 1;
                    if self.char_at(self.pos).is_none_or(is_line_end) {
                        return Err(RegexError::Unterminated);
                    }
                }
                Some(_) => {}
            }
            self.pos += self.char_at(self.pos).map_or(0, char::len_utf8);
        }
        let pattern = Span { start: body as u32, end: self.pos as u32 };
        self.pos += 1;
        let flags_start = self.pos;
        // Un escape también se cuenta como marca, para rechazarlo.
        while let Some(c) = self.char_at(self.pos).filter(|&c| is_identifier_part(c) || c == '\\') {
            self.pos += c.len_utf8();
        }
        let flags = Span { start: flags_start as u32, end: self.pos as u32 };
        if valid_flags(self.text(flags)) { Ok((pattern, flags)) } else { Err(RegexError::Flags) }
    }
}

/// Marcas conocidas, sin repetir, y sin `u` y `v` a la vez.
fn valid_flags(flags: &str) -> bool {
    let known = flags.bytes().enumerate().all(|(i, b)| b"dgimsuvy".contains(&b) && !flags.as_bytes()[..i].contains(&b));
    known && !(flags.contains('u') && flags.contains('v'))
}

fn to_utf16(text: &str) -> Text {
    if text.is_ascii() {
        text.bytes().map(u16::from).collect()
    } else {
        text.encode_utf16().collect::<Vec<u16>>().into()
    }
}
