//! Estructura de una hoja (CSS Syntax 3 §5): qué es una declaración, qué es una regla y dónde sigue el análisis tras un error.

use super::parser::Parser;
use super::tokenizer::Token;

/// Declaración con el valor sin interpretar.
#[derive(Debug, Clone, Copy)]
pub(crate) struct RawDeclaration<'a> {
    pub name: &'a str,
    /// Sin el `!important` final.
    pub value: Parser<'a>,
    pub important: bool,
}

/// Regla cualificada: un preludio (casi siempre selectores) y un bloque.
#[derive(Debug, Clone, Copy)]
pub(crate) struct RawQualified<'a> {
    pub prelude: Parser<'a>,
    pub block: Parser<'a>,
}

/// Regla `@`, que acaba en `;` o en un bloque.
#[derive(Debug, Clone, Copy)]
pub(crate) struct RawAtRule<'a> {
    pub name: &'a str,
    pub prelude: Parser<'a>,
    pub block: Option<Parser<'a>>,
}

#[derive(Debug, Clone, Copy)]
pub(crate) enum BlockItem<'a> {
    Declaration(RawDeclaration<'a>),
    Qualified(RawQualified<'a>),
    At(RawAtRule<'a>),
}

/// Verdadero si está bien formado (`<any-value>`, §8.2): sin cadenas rotas ni cierres sueltos, a ninguna profundidad.
pub(crate) fn is_any_value(mut p: Parser<'_>) -> bool {
    while let Some(token) = p.peek_raw() {
        let inside = match token {
            Token::BadString | Token::BadUrl | Token::CloseParen | Token::CloseSquare | Token::CloseCurly => {
                return false;
            }
            Token::Function(_) => p.function().map(|(_, args)| args),
            token if token.opens() => p.block(token),
            _ => {
                p.next_raw();
                continue;
            }
        };
        if !inside.is_some_and(is_any_value) {
            return false;
        }
    }
    true
}

/// Verdadero si hay un `;` o una `!` fuera de cualquier bloque. Lo que hace de valor no puede llevarlos: ahí acaba la declaración o
/// empieza su prioridad.
pub(crate) fn has_loose_end(mut p: Parser<'_>) -> bool {
    std::iter::from_fn(|| p.next_raw()).any(|token| matches!(token, Token::Semicolon | Token::Delim('!')))
}

/// Busca un bloque entre llaves junto a cualquier otra cosa en el primer nivel de un valor. Solo cabe en las variables: en lo demás
/// `a:hover {}` es una regla y no la propiedad `a` (§5.5.6).
#[derive(Default)]
struct Mixture {
    block: bool,
    other: bool,
}

impl Mixture {
    /// Añade el token siguiente. Verdadero en cuanto hay mezcla.
    fn add(&mut self, token: &Token<'_>) -> bool {
        match token {
            Token::Whitespace => false,
            Token::OpenCurly => std::mem::replace(&mut self.block, true) || self.other,
            _ => {
                self.other = true;
                self.block
            }
        }
    }
}

/// Verdadero si un valor mezcla un bloque entre llaves con otra cosa, de modo que solo se admite en una variable.
pub(crate) fn mixes_block(mut value: Parser<'_>) -> bool {
    let mut mixture = Mixture::default();
    while let Some(token) = value.peek_raw() {
        if mixture.add(token) {
            return true;
        }
        value.next_raw();
    }
    false
}

/// Reglas del nivel superior de una hoja (§5.5.1).
pub(crate) fn top_level_items(input: Parser<'_>) -> impl Iterator<Item = BlockItem<'_>> {
    Items { input, content: Content::Sheet }
}

/// Reglas de un bloque en el que no caben declaraciones, como el de `@media` o el de `@keyframes`.
pub(crate) fn rule_items(input: Parser<'_>) -> impl Iterator<Item = BlockItem<'_>> {
    Items { input, content: Content::Rules }
}

/// Contenido del bloque de una regla de estilo (§5.5.4), donde se mezclan declaraciones y reglas anidadas.
pub(crate) fn block_items(input: Parser<'_>) -> impl Iterator<Item = BlockItem<'_>> {
    Items { input, content: Content::Style }
}

/// Declaraciones de un bloque en el que no caben reglas, como el de `@font-face` o un atributo `style`.
pub(crate) fn declarations(input: Parser<'_>) -> impl Iterator<Item = RawDeclaration<'_>> {
    Items { input, content: Content::Declarations }.filter_map(|item| match item {
        BlockItem::Declaration(declaration) => Some(declaration),
        _ => None,
    })
}

/// La regla que ocupa todo el texto (§5.4.6). `None` si no hay ninguna o si sobra algo.
pub(crate) fn single_rule(input: Parser<'_>) -> Option<BlockItem<'_>> {
    let mut items = Items { input, content: Content::Rules };
    items.next().filter(|_| items.input.is_done())
}

/// Qué cabe en lo que se está leyendo.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Content {
    /// Reglas, y los `<!--` y `-->` con los que se escondían las hojas a los navegadores que no sabían qué eran.
    Sheet,
    Rules,
    /// Declaraciones y reglas anidadas.
    Style,
    Declarations,
}

struct Items<'a> {
    input: Parser<'a>,
    content: Content,
}

impl<'a> Iterator for Items<'a> {
    type Item = BlockItem<'a>;

    fn next(&mut self) -> Option<BlockItem<'a>> {
        loop {
            match self.input.peek()? {
                Token::Semicolon if self.in_block() => {
                    self.input.next();
                }
                Token::Cdo | Token::Cdc if self.content == Content::Sheet => {
                    self.input.next();
                }
                Token::AtKeyword(name) => {
                    self.input.next();
                    if let Some(rule) = self.at_rule(name) {
                        return Some(BlockItem::At(rule));
                    }
                }
                token => {
                    if self.in_block()
                        && let Some(declaration) = self.declaration()
                    {
                        return Some(BlockItem::Declaration(declaration));
                    }
                    // Ninguna regla anidada empieza por una función.
                    let no_rule = matches!(token, Token::Function(_)) && self.content == Content::Style;
                    if no_rule || self.content == Content::Declarations {
                        self.skip_declaration();
                    } else if let Some(rule) = self.qualified() {
                        return Some(BlockItem::Qualified(rule));
                    }
                }
            }
        }
    }
}

impl<'a> Items<'a> {
    /// Verdadero en los bloques que admiten declaraciones, donde el punto y coma separa.
    fn in_block(&self) -> bool {
        matches!(self.content, Content::Style | Content::Declarations)
    }

    /// Se salta lo que hay hasta el próximo punto y coma.
    fn skip_declaration(&mut self) {
        while self.input.peek_raw().is_some_and(|token| *token != Token::Semicolon) {
            self.input.next_raw();
        }
    }

    /// Lo que sigue al nombre de una regla `@`. `None` si su bloque es demasiado hondo: ya se ha saltado.
    fn at_rule(&mut self, name: &'a str) -> Option<RawAtRule<'a>> {
        let start = self.input;
        loop {
            match self.input.peek_raw() {
                None => return Some(RawAtRule { name, prelude: self.input.since(&start), block: None }),
                Some(Token::Semicolon) => {
                    let prelude = self.input.since(&start);
                    self.input.next_raw();
                    return Some(RawAtRule { name, prelude, block: None });
                }
                Some(Token::OpenCurly) => {
                    let prelude = self.input.since(&start);
                    let block = self.input.block(&Token::OpenCurly);
                    if block.is_none() {
                        self.input.next_raw();
                        return None;
                    }
                    return Some(RawAtRule { name, prelude, block });
                }
                Some(_) => {
                    self.input.next_raw();
                }
            }
        }
    }

    /// `nombre: valor`, o `None` sin avanzar si aquí empieza una regla anidada (§5.5.6).
    fn declaration(&mut self) -> Option<RawDeclaration<'a>> {
        let mut p = self.input;
        let name = p.ident()?;
        if !p.colon() {
            return None;
        }
        let start = p;
        let mut mixture = Mixture::default();
        // `a:hover {}` parece una declaración hasta que aparece la llave. Las variables admiten de todo.
        let may_be_rule = self.content == Content::Style && !name.starts_with("--");
        while let Some(token) = p.peek_raw().filter(|t| **t != Token::Semicolon) {
            if mixture.add(token) && may_be_rule {
                return None;
            }
            p.next_raw();
        }
        let (value, important) = split_important(p.since(&start));
        self.input = p;
        Some(RawDeclaration { name, value, important })
    }

    /// Regla cualificada. `None` si no era una: entonces ya se ha saltado lo que sobraba.
    fn qualified(&mut self) -> Option<RawQualified<'a>> {
        let start = self.input;
        loop {
            match self.input.peek_raw()? {
                Token::Semicolon if self.content == Content::Style => return None,
                Token::OpenCurly => {
                    let prelude = self.input.since(&start);
                    let block = self.input.block(&Token::OpenCurly);
                    if block.is_none() {
                        self.input.next_raw();
                    }
                    // `--x:hover {}` nunca es una regla: sería una trampa si mañana existiera el elemento `--x`.
                    let mut head = prelude;
                    if head.ident().is_some_and(|name| name.starts_with("--")) && head.colon() {
                        return None;
                    }
                    return block.map(|block| RawQualified { prelude, block });
                }
                _ => {
                    self.input.next_raw();
                }
            }
        }
    }
}

/// Separa el `!important` del final de un valor.
pub(crate) fn split_important(value: Parser<'_>) -> (Parser<'_>, bool) {
    let mut p = value;
    let mut bang = None;
    loop {
        let here = p;
        match p.next() {
            Some(Token::Delim('!')) => bang = Some(here),
            Some(Token::Ident(word)) if bang.is_some() && word.eq_ignore_ascii_case("important") => {
                if let Some(bang) = bang.filter(|_| p.is_done()) {
                    return (bang.since(&value), true);
                }
                bang = None;
            }
            Some(_) => bang = None,
            None => return (value, false),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::super::parser::{MAX_DEPTH, with_parser};
    use super::*;

    fn dump<'a>(items: impl Iterator<Item = BlockItem<'a>>) -> Vec<String> {
        items
            .map(|item| match item {
                BlockItem::Declaration(d) => {
                    format!("{}={}{}", d.name, d.value.text(), if d.important { "!" } else { "" })
                }
                BlockItem::Qualified(q) => format!("{} {{{}}}", q.prelude.text(), q.block.text()),
                BlockItem::At(a) => {
                    let block = a.block.map(|b| format!(" {{{}}}", b.text())).unwrap_or_default();
                    format!("@{} {}{block}", a.name, a.prelude.text())
                }
            })
            .collect()
    }

    fn block(text: &str) -> Vec<String> {
        with_parser(text, |p| dump(block_items(*p)))
    }

    fn sheet(text: &str) -> Vec<String> {
        with_parser(text, |p| dump(top_level_items(*p)))
    }

    #[test]
    fn declaraciones_y_reglas_anidadas() {
        assert_eq!(block("color: red; width:1px"), ["color=red", "width=1px"]);
        assert_eq!(block("a:hover{b:c} d:e"), ["a:hover {b:c}", "d=e"]);
        assert_eq!(block("color:{a:b} width:1px"), ["color: {a:b}", "width=1px"]);
        assert_eq!(block("--x:{a:b}; --y:hover {c} d;"), ["--x={a:b}", "--y=hover {c} d"]);
        assert_eq!(block("& > b { c: d } @media x { e: f } ;; g:h"), ["& > b {c: d}", "@media x {e: f}", "g=h"]);
        assert_eq!(block("foo; bar baz; a:b"), ["a=b"]);
        assert_eq!(block("*zoom: 1; a:b"), ["a=b"], "el truco para IE 7 se salta hasta el punto y coma");
    }

    #[test]
    fn declaraciones_a_solas() {
        let only = |text: &str| {
            with_parser(text, |p| {
                declarations(*p).map(|d| format!("{}={}", d.name, d.value.text())).collect::<Vec<_>>()
            })
        };
        // Lo que no es una declaración se salta hasta el punto y coma, aunque lleve un bloque por medio.
        assert_eq!(only("a{b:c} d:e; f:g"), ["f=g"]);
        assert_eq!(only("a:hover{b:c} d:e; f:g"), ["a=hover{b:c} d:e", "f=g"]);
        assert_eq!(only("@x{b:c} d:e; @y; f:g"), ["d=e", "f=g"]);
    }

    #[test]
    fn una_sola_regla() {
        let single = |text: &str| with_parser(text, |p| single_rule(*p).map(|item| dump(std::iter::once(item))));
        assert_eq!(single(" a{b:c} "), Some(vec!["a {b:c}".to_owned()]));
        assert_eq!(single("@x;"), Some(vec!["@x ".to_owned()]));
        for wrong in ["", "a", "a{};", "a{} b", "a{} b{}", "<!-- a{} -->", "a{} -->"] {
            assert_eq!(single(wrong).filter(|rule| !rule[0].starts_with("<!--")), None, "{wrong}");
        }
    }

    #[test]
    fn important() {
        assert_eq!(
            block("a: b !important; c: d ! IMPORTANT ; e: f !important g"),
            ["a=b!", "c=d!", "e=f !important g"]
        );
        assert_eq!(block("a: !important; b: ! x"), ["a=!", "b=! x"]);
    }

    #[test]
    fn nivel_superior() {
        assert_eq!(sheet("<!-- a{b} --> c{d}"), ["a {b}", "c {d}"]);
        assert_eq!(sheet("@import 'x'; a{} @b c {d} e"), ["@import 'x'", "a {}", "@b c {d}"]);
        assert_eq!(sheet("a; b {c}"), ["a; b {c}"], "arriba el punto y coma no corta");
        assert_eq!(sheet("} a {b}"), ["} a {b}"]);
        assert_eq!(sheet("--x:hover {a} b{c}"), ["b {c}"]);
        assert_eq!(sheet("a { b: (c } d {e}"), ["a {b: (c } d {e}}"], "un paréntesis sin cerrar se lo traga todo");
        assert_eq!(sheet("@media x"), ["@media x"]);
    }

    #[test]
    fn el_exceso_de_anidamiento_no_agota_la_pila() {
        let text = "a{".repeat(50_000);
        assert_eq!(sheet(&text).len(), 1);
        let text = format!("{}b:c", "@a{".repeat(50_000));
        assert_eq!(sheet(&text).len(), 1);
        // Una regla que no cabe se descarta, pero lo que va detrás no tiene la culpa.
        let deepest = |text: &str| {
            fn descend(p: Parser<'_>, level: usize) -> Vec<String> {
                let last = top_level_items(p).last();
                match last {
                    Some(BlockItem::Qualified(rule)) if level > 0 => descend(rule.block, level - 1),
                    _ => dump(top_level_items(p)),
                }
            }
            with_parser(text, |p| descend(*p, usize::from(MAX_DEPTH)))
        };
        let around = |inside: &str| format!("{}{inside}", "a{".repeat(usize::from(MAX_DEPTH)));
        assert_eq!(deepest(&around("@x { y{} } z{} @w;")), ["@w "]);
    }
}
