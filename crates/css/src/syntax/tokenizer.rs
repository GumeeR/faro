//! Tokenizador (CSS Syntax 3 §4).
//!
//! Convierte de una vez todo el texto en una lista plana. Cada token que abre un bloque sabe dónde está el que lo cierra, y
//! así saltarse un bloque o volver atrás cuesta mover un índice. El emparejamiento sigue la norma al pie de la letra: un
//! cierre solo cierra el bloque más interior, y si no le corresponde es un token cualquiera.

use std::borrow::Cow;

/// Número tal como lo ve la gramática: `an+b` y `z-index` distinguen `1` de `1.0`, y `+1` de `1`.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) struct NumberToken {
    pub value: f64,
    /// Escrito sin punto ni exponente.
    pub integer: bool,
    /// Lleva `+` o `-` delante.
    pub signed: bool,
}

#[derive(Debug, Clone, PartialEq)]
pub(crate) enum Token<'a> {
    Ident(Cow<'a, str>),
    /// `nombre(`: abre un bloque que se cierra con `)`.
    Function(Cow<'a, str>),
    AtKeyword(Cow<'a, str>),
    /// `#` seguido de un nombre que no podría ser un identificador, como `#123`.
    Hash(Cow<'a, str>),
    /// `#` seguido de un identificador: lo único que vale como selector de id.
    IdHash(Cow<'a, str>),
    String(Cow<'a, str>),
    BadString,
    Url(Cow<'a, str>),
    BadUrl,
    Delim(char),
    Number(NumberToken),
    /// El número escrito delante de `%`: `50%` guarda 50.
    Percentage(NumberToken),
    Dimension(NumberToken, Cow<'a, str>),
    Whitespace,
    Cdo,
    Cdc,
    Colon,
    Semicolon,
    Comma,
    OpenSquare,
    CloseSquare,
    OpenParen,
    CloseParen,
    OpenCurly,
    CloseCurly,
}

impl Token<'_> {
    /// Verdadero si abre un bloque.
    pub fn opens(&self) -> bool {
        matches!(self, Token::Function(_) | Token::OpenParen | Token::OpenSquare | Token::OpenCurly)
    }
}

/// Token con su sitio en el texto.
#[derive(Debug, Clone)]
pub(crate) struct Spanned<'a> {
    pub token: Token<'a>,
    /// Primer byte.
    pub start: u32,
    /// Byte siguiente al último.
    pub end: u32,
    /// Si abre un bloque, índice del token que lo cierra; el número de tokens si nadie lo cierra. Si no, el suyo propio.
    pub close: u32,
}

/// Cambia los fines de línea por `\n` y el carácter nulo por U+FFFD (§3.3). Casi nunca hay que tocar nada.
pub(crate) fn preprocess(text: &str) -> Cow<'_, str> {
    if !text.bytes().any(|b| matches!(b, b'\r' | b'\x0c' | 0)) {
        return Cow::Borrowed(text);
    }
    let mut out = String::with_capacity(text.len());
    let mut chars = text.chars().peekable();
    while let Some(c) = chars.next() {
        match c {
            '\r' => {
                chars.next_if_eq(&'\n');
                out.push('\n');
            }
            '\x0c' => out.push('\n'),
            '\0' => out.push(char::REPLACEMENT_CHARACTER),
            c => out.push(c),
        }
    }
    Cow::Owned(out)
}

fn is_name_start(b: u8) -> bool {
    b.is_ascii_alphabetic() || b == b'_' || b >= 0x80
}

fn is_name(b: u8) -> bool {
    is_name_start(b) || b.is_ascii_digit() || b == b'-'
}

fn is_space(b: u8) -> bool {
    matches!(b, b' ' | b'\n' | b'\t')
}

/// Tokeniza un texto ya preparado con [`preprocess`].
pub(crate) fn tokenize(source: &str) -> Vec<Spanned<'_>> {
    // Las posiciones son de 32 bits: lo que pase de 4 GB no se mira.
    let source = if source.len() < u32::MAX as usize { source } else { "" };
    let mut lexer = Lexer { source, bytes: source.as_bytes(), at: 0 };
    let mut tokens = Vec::with_capacity(source.len() / 4);
    let mut open: Vec<usize> = Vec::new();
    loop {
        lexer.skip_comments();
        let start = lexer.at;
        let Some(token) = lexer.token() else { break };
        let index = tokens.len();
        if token.opens() {
            open.push(index);
        } else if let Some(&last) = open.last()
            && closes(&token, &tokens[last])
        {
            tokens[last].close = index as u32;
            open.pop();
        }
        tokens.push(Spanned { token, start: start as u32, end: lexer.at as u32, close: index as u32 });
    }
    let end = tokens.len() as u32;
    for index in open {
        tokens[index].close = end;
    }
    tokens
}

fn closes(token: &Token<'_>, opener: &Spanned<'_>) -> bool {
    match opener.token {
        Token::OpenCurly => *token == Token::CloseCurly,
        Token::OpenSquare => *token == Token::CloseSquare,
        _ => *token == Token::CloseParen,
    }
}

struct Lexer<'a> {
    source: &'a str,
    bytes: &'a [u8],
    at: usize,
}

impl<'a> Lexer<'a> {
    fn byte(&self, ahead: usize) -> Option<u8> {
        self.bytes.get(self.at + ahead).copied()
    }

    fn eat(&mut self, byte: u8) -> bool {
        let hit = self.byte(0) == Some(byte);
        self.at += usize::from(hit);
        hit
    }

    fn skip_comments(&mut self) {
        while self.bytes[self.at..].starts_with(b"/*") {
            let body = &self.source[self.at + 2..];
            self.at = body.find("*/").map_or(self.bytes.len(), |end| self.at + 2 + end + 2);
        }
    }

    /// `\` que no va seguida de un fin de línea (§4.3.8). Al final del texto también vale: da U+FFFD.
    fn is_escape(&self, ahead: usize) -> bool {
        self.byte(ahead) == Some(b'\\') && self.byte(ahead + 1) != Some(b'\n')
    }

    /// ¿Empieza aquí un identificador? (§4.3.9)
    fn starts_ident(&self, ahead: usize) -> bool {
        match self.byte(ahead) {
            Some(b'-') => {
                self.byte(ahead + 1).is_some_and(|b| is_name_start(b) || b == b'-') || self.is_escape(ahead + 1)
            }
            Some(b) if is_name_start(b) => true,
            _ => self.is_escape(ahead),
        }
    }

    /// ¿Empieza aquí un número? (§4.3.10)
    fn starts_number(&self) -> bool {
        let digit = |ahead| self.byte(ahead).is_some_and(|b| b.is_ascii_digit());
        match self.byte(0) {
            Some(b'+' | b'-') => digit(1) || (self.byte(1) == Some(b'.') && digit(2)),
            Some(b'.') => digit(1),
            _ => digit(0),
        }
    }

    fn token(&mut self) -> Option<Token<'a>> {
        let first = self.byte(0)?;
        if is_space(first) {
            while self.byte(0).is_some_and(is_space) {
                self.at += 1;
            }
            return Some(Token::Whitespace);
        }
        if self.starts_number() {
            return Some(self.numeric());
        }
        if self.starts_ident(0) {
            if self.bytes[self.at..].starts_with(b"-->") {
                self.at += 3;
                return Some(Token::Cdc);
            }
            return Some(self.ident_like());
        }
        self.at += 1;
        Some(match first {
            b'"' | b'\'' => self.string(first),
            b'#' if self.byte(0).is_some_and(is_name) || self.is_escape(0) => {
                if self.starts_ident(0) {
                    Token::IdHash(self.name())
                } else {
                    Token::Hash(self.name())
                }
            }
            b'@' if self.starts_ident(0) => Token::AtKeyword(self.name()),
            b'<' if self.bytes[self.at..].starts_with(b"!--") => {
                self.at += 3;
                Token::Cdo
            }
            b'-' if self.bytes[self.at..].starts_with(b"->") => {
                self.at += 2;
                Token::Cdc
            }
            b':' => Token::Colon,
            b';' => Token::Semicolon,
            b',' => Token::Comma,
            b'[' => Token::OpenSquare,
            b']' => Token::CloseSquare,
            b'(' => Token::OpenParen,
            b')' => Token::CloseParen,
            b'{' => Token::OpenCurly,
            b'}' => Token::CloseCurly,
            other => Token::Delim(other as char),
        })
    }

    fn numeric(&mut self) -> Token<'a> {
        let number = self.number();
        if self.starts_ident(0) {
            Token::Dimension(number, self.name())
        } else if self.eat(b'%') {
            Token::Percentage(number)
        } else {
            Token::Number(number)
        }
    }

    fn digits(&mut self) {
        while self.byte(0).is_some_and(|b| b.is_ascii_digit()) {
            self.at += 1;
        }
    }

    fn number(&mut self) -> NumberToken {
        let start = self.at;
        let signed = self.eat(b'+') || self.eat(b'-');
        let mut integer = true;
        self.digits();
        if self.byte(0) == Some(b'.') && self.byte(1).is_some_and(|b| b.is_ascii_digit()) {
            integer = false;
            self.at += 1;
            self.digits();
        }
        if let Some(b'e' | b'E') = self.byte(0) {
            let sign = usize::from(matches!(self.byte(1), Some(b'+' | b'-')));
            if self.byte(1 + sign).is_some_and(|b| b.is_ascii_digit()) {
                integer = false;
                self.at += 1 + sign;
                self.digits();
            }
        }
        // Rust no admite el `+` inicial; todo lo demás coincide, y lo que no cabe da infinito.
        let text = self.source[start..self.at].trim_start_matches('+');
        let value: f64 = text.parse().unwrap_or(0.0);
        NumberToken { value: value.clamp(f64::MIN, f64::MAX), integer, signed }
    }

    /// Nombre a partir de aquí (§4.3.12). Solo reserva memoria si lleva escapes.
    fn name(&mut self) -> Cow<'a, str> {
        let start = self.at;
        while self.byte(0).is_some_and(is_name) {
            self.at += 1;
        }
        if !self.is_escape(0) {
            return Cow::Borrowed(&self.source[start..self.at]);
        }
        let mut out = self.source[start..self.at].to_owned();
        loop {
            let start = self.at;
            while self.byte(0).is_some_and(is_name) {
                self.at += 1;
            }
            out.push_str(&self.source[start..self.at]);
            if !self.is_escape(0) {
                return Cow::Owned(out);
            }
            self.at += 1;
            out.push(self.escape());
        }
    }

    /// Lo que representa un escape, con la barra ya leída (§4.3.7).
    fn escape(&mut self) -> char {
        let Some(c) = self.source[self.at..].chars().next() else { return char::REPLACEMENT_CHARACTER };
        if !c.is_ascii_hexdigit() {
            self.at += c.len_utf8();
            return c;
        }
        let mut code = 0;
        for _ in 0..6 {
            let Some(digit) = self.byte(0).and_then(|b| (b as char).to_digit(16)) else { break };
            code = code * 16 + digit;
            self.at += 1;
        }
        if self.byte(0).is_some_and(is_space) {
            self.at += 1;
        }
        // Los sustitutos y lo que pasa de U+10FFFF no son caracteres; el nulo se prohíbe expresamente.
        char::from_u32(code).filter(|&c| c != '\0').unwrap_or(char::REPLACEMENT_CHARACTER)
    }

    fn string(&mut self, quote: u8) -> Token<'a> {
        let start = self.at;
        while self.byte(0).is_some_and(|b| b != quote && b != b'\\' && b != b'\n') {
            self.at += 1;
        }
        if self.byte(0).is_none_or(|b| b == quote) {
            let text = &self.source[start..self.at];
            self.eat(quote);
            return Token::String(Cow::Borrowed(text));
        }
        let mut out = self.source[start..self.at].to_owned();
        while let Some(c) = self.source[self.at..].chars().next() {
            match c {
                // El salto de línea no se consume: así el error no se come la línea siguiente.
                '\n' => return Token::BadString,
                '\\' => {
                    self.at += 1;
                    match self.byte(0) {
                        None => {}
                        Some(b'\n') => self.at += 1,
                        Some(_) => out.push(self.escape()),
                    }
                }
                c => {
                    self.at += c.len_utf8();
                    if c as u32 == u32::from(quote) {
                        break;
                    }
                    out.push(c);
                }
            }
        }
        Token::String(Cow::Owned(out))
    }

    fn ident_like(&mut self) -> Token<'a> {
        let name = self.name();
        if !self.eat(b'(') {
            return Token::Ident(name);
        }
        if !name.eq_ignore_ascii_case("url") {
            return Token::Function(name);
        }
        let blank = self.bytes[self.at..].iter().take_while(|b| is_space(**b)).count();
        if matches!(self.byte(blank), Some(b'"' | b'\'')) {
            return Token::Function(name);
        }
        self.at += blank;
        self.unquoted_url()
    }

    fn unquoted_url(&mut self) -> Token<'a> {
        let start = self.at;
        let mut owned: Option<String> = None;
        let mut copied = start;
        loop {
            let end = self.at;
            let take = |owned: Option<String>, copied: usize| match owned {
                None => Cow::Borrowed(&self.source[start..end]),
                Some(text) => Cow::Owned(text + &self.source[copied..end]),
            };
            match self.byte(0) {
                None => return Token::Url(take(owned, copied)),
                Some(b')') => {
                    let text = take(owned, copied);
                    self.at += 1;
                    return Token::Url(text);
                }
                Some(b) if is_space(b) => {
                    let text = take(owned, copied);
                    while self.byte(0).is_some_and(is_space) {
                        self.at += 1;
                    }
                    if self.byte(0).is_none() || self.eat(b')') {
                        return Token::Url(text);
                    }
                    return self.bad_url();
                }
                // Los caracteres de control también estropean la URL.
                Some(b'"' | b'\'' | b'(' | 1..=8 | 0x0b | 0x0e..=0x1f | 0x7f) => return self.bad_url(),
                Some(b'\\') => {
                    if !self.is_escape(0) {
                        return self.bad_url();
                    }
                    let mut text = owned.take().unwrap_or_default();
                    text.push_str(&self.source[copied..end]);
                    self.at += 1;
                    text.push(self.escape());
                    copied = self.at;
                    owned = Some(text);
                }
                Some(_) => self.at += 1,
            }
        }
    }

    /// Se traga lo que queda de una URL mal escrita (§4.3.14).
    fn bad_url(&mut self) -> Token<'a> {
        while let Some(b) = self.byte(0) {
            self.at += 1;
            match b {
                b')' => break,
                b'\\' if self.byte(0).is_some_and(|b| b != b'\n') => {
                    self.escape();
                }
                _ => {}
            }
        }
        Token::BadUrl
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn kinds(text: &str) -> Vec<Token<'_>> {
        tokenize(text).into_iter().map(|t| t.token).collect()
    }

    fn ident(s: &str) -> Token<'_> {
        Token::Ident(s.into())
    }

    fn number(value: f64, integer: bool, signed: bool) -> NumberToken {
        NumberToken { value, integer, signed }
    }

    #[test]
    fn numeros_y_unidades() {
        assert_eq!(kinds("1"), [Token::Number(number(1.0, true, false))]);
        assert_eq!(kinds("+1.50"), [Token::Number(number(1.5, false, true))]);
        assert_eq!(kinds("1e3"), [Token::Number(number(1000.0, false, false))]);
        assert_eq!(kinds("1e"), [Token::Dimension(number(1.0, true, false), "e".into())]);
        assert_eq!(kinds("1e-x"), [Token::Dimension(number(1.0, true, false), "e-x".into())]);
        assert_eq!(kinds("5.px"), [Token::Number(number(5.0, true, false)), Token::Delim('.'), ident("px")]);
        assert_eq!(kinds("-.5%"), [Token::Percentage(number(-0.5, false, true))]);
        assert_eq!(kinds("1--x"), [Token::Dimension(number(1.0, true, false), "--x".into())]);
        assert_eq!(kinds("1e999"), [Token::Number(number(f64::MAX, false, false))]);
        assert_eq!(kinds("+-1"), [Token::Delim('+'), Token::Number(number(-1.0, true, true))]);
    }

    #[test]
    fn identificadores_y_escapes() {
        assert_eq!(kinds("-"), [Token::Delim('-')]);
        assert_eq!(kinds("--"), [ident("--")]);
        assert_eq!(kinds("-->"), [Token::Cdc]);
        assert_eq!(kinds("--a>"), [ident("--a"), Token::Delim('>')]);
        assert_eq!(kinds(r"\31 23"), [ident("123")]);
        assert_eq!(kinds(r"\000041b"), [ident("Ab")]);
        assert_eq!(kinds(r"a\ b"), [ident("a b")]);
        assert_eq!(kinds(r"\0"), [ident("\u{fffd}")]);
        assert_eq!(kinds(r"\d800x"), [ident("\u{fffd}x")]);
        assert_eq!(kinds(r"\110000"), [ident("\u{fffd}")]);
        assert_eq!(kinds("\\"), [ident("\u{fffd}")]);
        assert_eq!(kinds("\\\n"), [Token::Delim('\\'), Token::Whitespace]);
        assert_eq!(kinds("ñandú"), [ident("ñandú")]);
        assert_eq!(
            kinds("#1a #a1 #-1 #--"),
            [
                Token::Hash("1a".into()),
                Token::Whitespace,
                Token::IdHash("a1".into()),
                Token::Whitespace,
                Token::Hash("-1".into()),
                Token::Whitespace,
                Token::IdHash("--".into()),
            ]
        );
        assert_eq!(
            kinds("# @ @1 @-x"),
            [
                Token::Delim('#'),
                Token::Whitespace,
                Token::Delim('@'),
                Token::Whitespace,
                Token::Delim('@'),
                Token::Number(number(1.0, true, false)),
                Token::Whitespace,
                Token::AtKeyword("-x".into()),
            ]
        );
    }

    #[test]
    fn cadenas() {
        assert_eq!(kinds(r#""a'b""#), [Token::String("a'b".into())]);
        assert_eq!(kinds(r#""a\"b\A c""#), [Token::String("a\"b\nc".into())]);
        assert_eq!(kinds("'a\\\nb'"), [Token::String("ab".into())]);
        assert_eq!(kinds("'sin cerrar"), [Token::String("sin cerrar".into())]);
        assert_eq!(kinds("'sin cerrar\\"), [Token::String("sin cerrar".into())]);
        assert_eq!(kinds("'a\nb"), [Token::BadString, Token::Whitespace, ident("b")]);
        assert_eq!(kinds("'\\61\nb'"), [Token::String("ab".into())]);
    }

    #[test]
    fn direcciones() {
        assert_eq!(kinds("url(a.png)"), [Token::Url("a.png".into())]);
        assert_eq!(kinds("URL(  a.png  )"), [Token::Url("a.png".into())]);
        assert_eq!(kinds("url()"), [Token::Url("".into())]);
        assert_eq!(kinds("url(a"), [Token::Url("a".into())]);
        assert_eq!(kinds("url(a b)c"), [Token::BadUrl, ident("c")]);
        assert_eq!(kinds(r"url(a\)b)"), [Token::Url("a)b".into())]);
        assert_eq!(kinds(r"url(a\)b\ c)"), [Token::Url("a)b c".into())]);
        assert_eq!(kinds(r"url(a(\)b)c"), [Token::BadUrl, ident("c")]);
        assert_eq!(kinds("url( 'a' )").len(), 5, "con comillas es una función");
        assert_eq!(kinds(r"u\72l(a)"), [Token::Url("a".into())]);
    }

    #[test]
    fn comentarios_y_html() {
        assert_eq!(kinds("a/**/b"), [ident("a"), ident("b")]);
        assert_eq!(kinds("a/* sin cerrar"), [ident("a")]);
        assert_eq!(kinds("/*/ */a"), [ident("a")]);
        assert_eq!(kinds("<!--a-->"), [Token::Cdo, ident("a--"), Token::Delim('>')]);
        assert_eq!(
            kinds("<!- /"),
            [Token::Delim('<'), Token::Delim('!'), Token::Delim('-'), Token::Whitespace, Token::Delim('/')]
        );
    }

    #[test]
    fn un_cierre_solo_cierra_el_bloque_mas_interior() {
        let closes = |text| tokenize(text).iter().map(|t| t.close).collect::<Vec<_>>();
        assert_eq!(closes("(a)"), [2, 1, 2]);
        assert_eq!(closes("([)]"), [4, 3, 2, 3], "`)` no cierra nada dentro de `[`, y `(` queda abierto");
        assert_eq!(closes("f({)}"), [4, 3, 2, 3]);
    }

    #[test]
    fn preparar_el_texto() {
        assert_eq!(preprocess("a\r\nb\rc\x0cd\0"), "a\nb\nc\nd\u{fffd}");
        assert!(matches!(preprocess("a\nb"), Cow::Borrowed(_)));
    }

    #[test]
    fn la_basura_no_rompe_nada_y_los_trozos_cubren_el_texto() {
        faro_base::rng::check("tokenizador", 4000, |rng| {
            let n = rng.below(40);
            let pieces = [
                "a", "-", "\\", "\n", "'", "\"", "(", ")", "[", "]", "{", "}", "url(", "/*", "*/", "#", "@", "1", ".",
                "e", "+", "%", "é", "😀", " ", ";", ":", ",", "<!--", "-->", "\0", "\r", "0", "\u{7f}", "!", "u",
            ];
            let text: String = (0..n).map(|_| *rng.pick(&pieces)).collect();
            let text = preprocess(&text);
            let tokens = tokenize(&text);
            let mut end = 0;
            for (i, t) in tokens.iter().enumerate() {
                assert!(t.start >= end && t.end > t.start, "{text:?}: {t:?}");
                assert!(text.is_char_boundary(t.start as usize) && text.is_char_boundary(t.end as usize), "{text:?}");
                assert!(t.close as usize >= i && t.close as usize <= tokens.len());
                end = t.end;
            }
        });
    }
}
