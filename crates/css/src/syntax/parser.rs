//! Cursor sobre los tokens, con las operaciones que piden las gramáticas de las propiedades.

use super::tokenizer::{NumberToken, Spanned, Token, preprocess, tokenize};

/// Bloques anidados que se atreve a recorrer. Las gramáticas son recursivas, y sin tope una hoja con cien mil paréntesis
/// abiertos agotaría la pila. Ninguna hoja de verdad pasa de la decena.
pub(super) const MAX_DEPTH: u16 = 128;

/// Posición dentro de una lista de tokens. Copiarlo es guardar el sitio al que volver.
#[derive(Debug, Clone, Copy)]
pub(crate) struct Parser<'a> {
    source: &'a str,
    tokens: &'a [Spanned<'a>],
    at: usize,
    end: usize,
    depth: u16,
}

/// Tokeniza un texto y llama a `f` con el cursor al principio.
pub(crate) fn with_parser<T>(text: &str, f: impl FnOnce(&mut Parser<'_>) -> T) -> T {
    let source = preprocess(text);
    let tokens = tokenize(&source);
    f(&mut Parser { source: &source, tokens: &tokens, at: 0, end: tokens.len(), depth: 0 })
}

impl<'a> Parser<'a> {
    /// Token en el que está, sin saltar espacios.
    pub fn peek_raw(&self) -> Option<&'a Token<'a>> {
        self.tokens[self.at..self.end].first().map(|t| &t.token)
    }

    /// Avanza un valor componente: un token o un bloque entero. Los espacios cuentan.
    pub fn next_raw(&mut self) -> Option<&'a Token<'a>> {
        let spanned = self.tokens[self.at..self.end].first()?;
        self.at = if spanned.token.opens() { (spanned.close as usize + 1).min(self.end) } else { self.at + 1 };
        Some(&spanned.token)
    }

    /// Se salta los espacios y dice si había alguno.
    pub fn skip_space(&mut self) -> bool {
        let start = self.at;
        while self.peek_raw() == Some(&Token::Whitespace) {
            self.at += 1;
        }
        self.at > start
    }

    /// El próximo token que no es un espacio.
    pub fn peek(&self) -> Option<&'a Token<'a>> {
        let mut ahead = *self;
        ahead.skip_space();
        ahead.peek_raw()
    }

    /// Avanza un valor componente saltándose los espacios de delante.
    pub fn next(&mut self) -> Option<&'a Token<'a>> {
        self.skip_space();
        self.next_raw()
    }

    /// Verdadero si solo quedan espacios.
    pub fn is_done(&self) -> bool {
        self.peek().is_none()
    }

    /// `Some` si ya no queda nada: cierra las gramáticas que deben consumirlo todo.
    pub fn finish(&self) -> Option<()> {
        self.is_done().then_some(())
    }

    /// Prueba una gramática y, si no encaja, vuelve donde estaba.
    pub fn attempt<T>(&mut self, f: impl FnOnce(&mut Self) -> Option<T>) -> Option<T> {
        let saved = *self;
        let out = f(self);
        if out.is_none() {
            *self = saved;
        }
        out
    }

    /// Consume el próximo token si cumple la condición.
    fn take_if<T>(&mut self, f: impl FnOnce(&'a Token<'a>) -> Option<T>) -> Option<T> {
        let mut ahead = *self;
        let out = ahead.next().and_then(f)?;
        *self = ahead;
        Some(out)
    }

    /// Identificador.
    pub fn ident(&mut self) -> Option<&'a str> {
        self.take_if(|t| if let Token::Ident(name) = t { Some(&**name) } else { None })
    }

    /// Identificador que, en minúsculas, es `word`.
    pub fn keyword(&mut self, word: &str) -> bool {
        self.take_if(|t| matches!(t, Token::Ident(name) if name.eq_ignore_ascii_case(word)).then_some(())).is_some()
    }

    /// Cadena entre comillas.
    pub fn string(&mut self) -> Option<&'a str> {
        self.take_if(|t| if let Token::String(text) = t { Some(&**text) } else { None })
    }

    /// Un signo suelto.
    pub fn delim(&mut self, c: char) -> bool {
        self.take_if(|t| (*t == Token::Delim(c)).then_some(())).is_some()
    }

    /// Una coma.
    pub fn comma(&mut self) -> bool {
        self.take_if(|t| (*t == Token::Comma).then_some(())).is_some()
    }

    /// Dos puntos.
    pub fn colon(&mut self) -> bool {
        self.take_if(|t| (*t == Token::Colon).then_some(())).is_some()
    }

    /// Un número sin unidad.
    pub fn number(&mut self) -> Option<NumberToken> {
        self.take_if(|t| if let Token::Number(n) = t { Some(*n) } else { None })
    }

    /// Un entero escrito como tal.
    pub fn integer(&mut self) -> Option<i32> {
        self.take_if(|t| match t {
            Token::Number(n) if n.integer => Some(n.value as i32),
            _ => None,
        })
    }

    /// Cuántos bloques tiene alrededor.
    pub fn depth(&self) -> u16 {
        self.depth
    }

    /// Entra en el bloque que empieza aquí mismo: devuelve su contenido y avanza al otro lado.
    fn enter(&mut self) -> Option<Parser<'a>> {
        let spanned = self.tokens[self.at..self.end].first()?;
        if !spanned.token.opens() || self.depth >= MAX_DEPTH {
            return None;
        }
        let inside =
            Parser { at: self.at + 1, end: (spanned.close as usize).min(self.end), depth: self.depth + 1, ..*self };
        self.next_raw();
        Some(inside)
    }

    /// Cualquier función: su nombre y sus argumentos.
    pub fn function(&mut self) -> Option<(&'a str, Parser<'a>)> {
        self.attempt(|p| {
            p.skip_space();
            let Some(Token::Function(name)) = p.peek_raw() else { return None };
            Some((&**name, p.enter()?))
        })
    }

    /// Los argumentos de una función concreta.
    pub fn function_named(&mut self, expected: &str) -> Option<Parser<'a>> {
        self.attempt(|p| p.function().filter(|(name, _)| name.eq_ignore_ascii_case(expected)).map(|(_, args)| args))
    }

    /// El contenido de un bloque abierto por `(`, `[` o `{`.
    pub fn block(&mut self, open: &Token<'_>) -> Option<Parser<'a>> {
        self.attempt(|p| {
            p.skip_space();
            if p.peek_raw() != Some(open) {
                return None;
            }
            p.enter()
        })
    }

    /// Uno o más elementos separados por comas hasta el final.
    pub fn comma_list<T>(&mut self, mut item: impl FnMut(&mut Self) -> Option<T>) -> Option<Vec<T>> {
        let mut out = vec![item(self)?];
        while !self.is_done() {
            if !self.comma() {
                return None;
            }
            out.push(item(self)?);
        }
        Some(out)
    }

    /// Uno o más elementos seguidos, hasta que uno no encaja.
    pub fn sequence<T>(&mut self, mut item: impl FnMut(&mut Self) -> Option<T>) -> Option<Vec<T>> {
        let mut out = Vec::new();
        while let Some(value) = self.attempt(&mut item) {
            out.push(value);
        }
        (!out.is_empty()).then_some(out)
    }

    /// Separa en trozos por las comas del primer nivel. Un trozo puede quedar vacío.
    pub fn split_commas(&self) -> Vec<Parser<'a>> {
        let mut out = Vec::new();
        let (mut start, mut at) = (*self, *self);
        loop {
            let before = at.at;
            match at.next_raw() {
                Some(Token::Comma) => {
                    out.push(Parser { end: before, ..start });
                    start = at;
                }
                Some(_) => {}
                None => {
                    out.push(start);
                    return out;
                }
            }
        }
    }

    /// El tramo que va desde un cursor anterior hasta este.
    pub fn since(&self, start: &Parser<'a>) -> Parser<'a> {
        Parser { end: self.at, ..*start }
    }

    /// El texto original recorrido desde un cursor anterior, espacios incluidos.
    pub fn raw_since(&self, start: &Parser<'a>) -> &'a str {
        match self.tokens[start.at..self.at] {
            [ref first, .., ref last] => &self.source[first.start as usize..last.end as usize],
            [ref only] => &self.source[only.start as usize..only.end as usize],
            [] => "",
        }
    }

    /// Texto original de lo que queda, sin los espacios ni los comentarios de los extremos.
    pub fn text(&self) -> &'a str {
        let mut tokens = &self.tokens[self.at..self.end];
        while let [Spanned { token: Token::Whitespace, .. }, rest @ ..] = tokens {
            tokens = rest;
        }
        while let [rest @ .., Spanned { token: Token::Whitespace, .. }] = tokens {
            tokens = rest;
        }
        match (tokens.first(), tokens.last()) {
            (Some(first), Some(last)) => &self.source[first.start as usize..last.end as usize],
            _ => "",
        }
    }

    /// Posición en bytes del próximo token dentro del texto.
    pub fn offset(&self) -> usize {
        self.tokens.get(self.at).map_or(self.source.len(), |t| t.start as usize)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn saltar_y_entrar_en_bloques() {
        with_parser(" f(a, (b)) c", |p| {
            let mut skip = *p;
            assert!(matches!(skip.next(), Some(Token::Function(_))));
            assert_eq!(skip.ident(), Some("c"));
            let (name, mut args) = p.function().unwrap();
            assert_eq!(name, "f");
            assert_eq!(args.ident(), Some("a"));
            assert!(args.comma());
            let mut inner = args.block(&Token::OpenParen).unwrap();
            assert_eq!(inner.ident(), Some("b"));
            assert!(inner.is_done() && args.is_done());
            assert_eq!(p.ident(), Some("c"));
            assert!(p.finish().is_some());
        });
    }

    #[test]
    fn attempt_vuelve_atras() {
        with_parser("a b", |p| {
            assert_eq!(p.attempt(|p| p.ident().and_then(|_| p.number())), None);
            assert_eq!(p.ident(), Some("a"));
        });
    }

    #[test]
    fn trozos_entre_comas() {
        with_parser("a, f(b,c) , ,d", |p| {
            let parts: Vec<_> = p.split_commas().iter().map(|p| p.text().to_owned()).collect();
            assert_eq!(parts, ["a", "f(b,c)", "", "d"]);
        });
        with_parser("", |p| assert_eq!(p.split_commas().len(), 1));
    }

    #[test]
    fn el_texto_original_conserva_comentarios_interiores() {
        with_parser("  a/* x */ b  ", |p| assert_eq!(p.text(), "a/* x */ b"));
        with_parser("(sin cerrar", |p| assert_eq!(p.text(), "(sin cerrar"));
    }

    #[test]
    fn el_anidamiento_tiene_tope() {
        let text = "(".repeat(100_000);
        with_parser(&text, |p| {
            let mut inner = *p;
            let mut depth = 0;
            while let Some(next) = inner.block(&Token::OpenParen) {
                inner = next;
                depth += 1;
            }
            assert_eq!(depth, MAX_DEPTH as usize);
        });
    }
}
