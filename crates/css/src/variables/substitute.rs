//! Funciones que se sustituyen antes de analizar el valor: `var()`, `env()`, `attr()` e `if()` (CSS Variables 1 §3, CSS Values 5 §6
//! y §7).
//!
//! La sustitución se hace sobre el texto: el resultado se vuelve a analizar como si alguien lo hubiera escrito así. Es menos
//! elegante que sustituir tokens, pero la variable de un antepasado sobrevive a la hoja en la que estaba, y un texto no ata a
//! nada.

use std::borrow::Cow;

use super::Syntax;
use super::branch::branches;
use crate::conditions::MediaList;
use crate::syntax::{Parser, Token, has_loose_end, with_parser};
use crate::values::serialize_string;
use crate::values::units::Unit;

/// Mayor valor que se acepta tras sustituir, el mismo que en Chromium. Diez variables que se citan dos veces cada una multiplican por
/// mil el tamaño; con treinta se acabaría la memoria.
const MAX_LENGTH: usize = 1 << 21;

/// De dónde salen los valores.
pub(crate) trait References {
    /// Valor de una variable. `None` si no existe o no es válida. `depth` es cuántos bloques tiene alrededor la cita.
    fn variable(&mut self, name: &str, depth: u16) -> Option<&str>;

    /// Valor de un atributo del elemento.
    fn attribute(&mut self, name: &str) -> Option<String>;

    /// Lo que contesta el dispositivo a una consulta de medios.
    fn media(&self, media: &MediaList) -> bool;
}

/// Función de sustitución ya leída.
enum Reference<'a> {
    Variable(&'a str),
    Environment(&'a str),
    Attribute(&'a str, AttributeType<'a>),
}

impl Reference<'_> {
    /// `attr(x)` a secas vale una cadena vacía cuando no hay ningún atributo `x`.
    fn defaults_to_empty(&self) -> bool {
        matches!(self, Reference::Attribute(_, AttributeType::Text { requested: false }))
    }
}

/// Cómo se interpreta un atributo.
enum AttributeType<'a> {
    /// Una cadena. Si no se ha pedido expresamente, un atributo que falta es una cadena vacía.
    Text { requested: bool },
    /// Un número al que se le añade la unidad.
    Number(&'a str),
    /// `type(<sintaxis>)`.
    Syntax(Syntax),
    /// Una palabra que no es ninguna unidad: nunca hay valor.
    Unknown,
}

/// Lee los argumentos de una función de sustitución. `None` si no lo es, y `Some(None)` si está mal escrita.
#[allow(clippy::option_option, reason = "«no es» y «está mal» son respuestas distintas")]
fn reference<'a>(name: &str, mut args: Parser<'a>) -> Option<Option<(Reference<'a>, Option<Parser<'a>>)>> {
    let is = |word: &str| name.eq_ignore_ascii_case(word);
    let reference = if is("var") {
        args.ident().filter(|name| name.len() > 2 && name.starts_with("--")).map(Reference::Variable)
    } else if is("env") {
        let name = args.ident();
        // Los índices de las pantallas plegables: `env(viewport-segment-width 0 0)`.
        while args.integer().is_some() {}
        name.map(Reference::Environment)
    } else if is("attr") {
        args.ident().and_then(|name| attribute_type(&mut args).map(|kind| Reference::Attribute(name, kind)))
    } else {
        return None;
    };
    let Some(reference) = reference else { return Some(None) };
    if args.is_done() {
        return Some(Some((reference, None)));
    }
    // Detrás de la coma cabe cualquier cosa, también nada.
    Some(args.comma().then_some((reference, Some(args))))
}

fn attribute_type<'a>(args: &mut Parser<'a>) -> Option<AttributeType<'a>> {
    if let Some(syntax) = args.function_named("type") {
        return Syntax::from_parser(syntax).map(AttributeType::Syntax);
    }
    if args.keyword("raw-string") {
        return Some(AttributeType::Text { requested: true });
    }
    if args.keyword("number") {
        return Some(AttributeType::Number(""));
    }
    if args.delim('%') {
        return Some(AttributeType::Number("%"));
    }
    Some(match args.ident() {
        Some(unit) if Unit::from_name(unit).is_some() => AttributeType::Number(unit),
        Some(_) => AttributeType::Unknown,
        None => AttributeType::Text { requested: false },
    })
}

/// Mira si un valor lleva funciones de sustitución. `None` si alguna está mal escrita, que invalida la declaración entera.
pub(crate) fn has_references(mut p: Parser<'_>) -> Option<bool> {
    // Una alternativa o una rama: hace de valor, y lo que no cabe en un valor tampoco cabe en ella.
    let inner_value = |p: Parser<'_>| if has_loose_end(p) { None } else { has_references(p) };
    let mut found = false;
    while let Some(token) = p.peek_raw() {
        if let Token::Function(name) = token {
            let (_, args) = p.function()?;
            if name.eq_ignore_ascii_case("if") {
                found = true;
                for branch in branches(args)? {
                    inner_value(branch.value)?;
                }
            } else if let Some(reference) = reference(name, args) {
                let (_, fallback) = reference?;
                found = true;
                if let Some(fallback) = fallback {
                    inner_value(fallback)?;
                }
            } else {
                found |= has_references(args)?;
            }
        } else if token.opens() {
            let inside = p.block(token)?;
            found |= has_references(inside)?;
        } else {
            p.next_raw();
        }
    }
    Some(found)
}

/// Añade a `out` el valor con todo sustituido. `None` si alguna sustitución no tiene valor.
pub(crate) fn substitute(p: Parser<'_>, references: &mut dyn References, out: &mut String) -> Option<()> {
    let mut p = p;
    while let Some(token) = p.peek_raw() {
        if out.len() > MAX_LENGTH {
            return None;
        }
        if let Token::Function(name) = token {
            let (_, args) = p.function()?;
            if name.eq_ignore_ascii_case("if") {
                let mut value = String::new();
                // Si no toca ninguna rama no hay nada, que no es lo mismo que un valor vacío: la declaración no vale.
                let branch = branches(args)?.into_iter().find(|branch| branch.holds(references, p.depth()))?;
                substitute(branch.value, references, &mut value)?;
                push(out, value.trim());
            } else if let Some(reference) = reference(name, args) {
                let (reference, fallback) = reference?;
                if let Some(value) = resolve(&reference, references, p.depth()) {
                    push(out, value.trim());
                } else if fallback.is_none() && reference.defaults_to_empty() {
                    push(out, "''");
                } else {
                    let mut value = String::new();
                    substitute(fallback?, references, &mut value)?;
                    push(out, value.trim());
                }
            } else {
                push(out, "");
                let mut text = String::new();
                crate::values::serialize_identifier(&mut text, name);
                push(out, &text);
                out.push('(');
                substitute(args, references, out)?;
                out.push(')');
            }
        } else if token.opens() {
            let (open, close) = match token {
                Token::OpenSquare => ('[', ']'),
                Token::OpenCurly => ('{', '}'),
                _ => ('(', ')'),
            };
            let inside = p.block(token)?;
            out.push(open);
            substitute(inside, references, out)?;
            out.push(close);
        } else {
            let start = p;
            p.next_raw();
            push(out, p.raw_since(&start));
        }
    }
    (out.len() <= MAX_LENGTH).then_some(())
}

/// El valor de una cita, con los bloques que tiene alrededor.
fn resolve<'v>(reference: &Reference<'_>, references: &'v mut dyn References, depth: u16) -> Option<Cow<'v, str>> {
    match reference {
        Reference::Variable(name) => references.variable(name, depth).map(Cow::Borrowed),
        Reference::Environment(name) => environment(name).map(Cow::Borrowed),
        Reference::Attribute(name, kind) => {
            let value = references.attribute(name)?;
            match kind {
                AttributeType::Unknown => None,
                AttributeType::Text { .. } => {
                    let mut text = String::new();
                    serialize_string(&mut text, &value);
                    Some(text.into())
                }
                AttributeType::Number(unit) => with_parser(&value, |p| {
                    let start = *p;
                    p.number()?;
                    p.finish()?;
                    Some(format!("{}{unit}", p.since(&start).text()).into())
                }),
                AttributeType::Syntax(syntax) => {
                    with_parser(&value, |p| syntax.accepts(*p).then(|| p.text().to_owned().into()))
                }
            }
        }
    }
}

/// Variables del propio navegador: los márgenes que tapan la muesca o el teclado, que en un ordenador no existen.
fn environment(name: &str) -> Option<&'static str> {
    let sides = ["top", "right", "bottom", "left", "width", "height"];
    let prefixes = ["safe-area-inset-", "safe-area-max-inset-", "keyboard-inset-"];
    let side = prefixes.iter().find_map(|prefix| name.strip_prefix(prefix))?;
    sides.contains(&side).then_some("0px")
}

/// Añade un trozo, con un comentario en medio si al juntarse con lo anterior se leería como otra cosa: `var(--a)px` no es una
/// unidad aunque la variable valga `1`.
fn push(out: &mut String, piece: &str) {
    let name = |c: char| c.is_ascii_alphanumeric() || matches!(c, '-' | '_' | '\\') || !c.is_ascii();
    if let (Some(last), Some(first)) = (out.chars().next_back(), piece.chars().next()) {
        let joins = match last {
            '#' | '@' | '$' => name(first),
            '.' | '+' => first.is_ascii_digit(),
            '/' => first == '*',
            last if last.is_ascii_digit() => name(first) || matches!(first, '%' | '.'),
            last if name(last) => name(first) || first == '(',
            _ => false,
        };
        if joins {
            out.push_str("/**/");
        }
    }
    out.push_str(piece);
}

#[cfg(test)]
mod tests {
    use std::sync::LazyLock;

    use super::*;

    struct Fixed;

    impl References for Fixed {
        fn variable(&mut self, name: &str, _: u16) -> Option<&str> {
            static LONG: LazyLock<String> = LazyLock::new(|| "a".repeat(MAX_LENGTH / 2));
            match name {
                "--uno" => Some("1"),
                "--vacia" => Some(""),
                "--largo" => Some(&LONG),
                _ => None,
            }
        }

        fn attribute(&mut self, name: &str) -> Option<String> {
            match name {
                "ancho" => Some(" 12 ".to_owned()),
                "texto" => Some("a \"b\"".to_owned()),
                _ => None,
            }
        }

        fn media(&self, media: &MediaList) -> bool {
            media.to_string() == "(width)"
        }
    }

    fn run(text: &str) -> Option<String> {
        with_parser(text, |p| {
            assert_eq!(has_references(*p), Some(true), "{text}");
            let mut out = String::new();
            substitute(*p, &mut Fixed, &mut out).map(|()| out)
        })
    }

    #[test]
    fn sustituciones() {
        assert_eq!(run("var(--uno)px").as_deref(), Some("1/**/px"));
        assert_eq!(run("a var(--uno)  b").as_deref(), Some("a 1  b"));
        assert_eq!(run("calc(var(--uno) * (2 + var(--uno)))").as_deref(), Some("calc(1 * (2 + 1))"));
        assert_eq!(run("var(--no, var(--uno))").as_deref(), Some("1"));
        assert_eq!(run("var(--no,)").as_deref(), Some(""));
        assert_eq!(run("var(--no)"), None);
        assert_eq!(run("var(--uno, var(--no))").as_deref(), Some("1"));
        assert_eq!(run("[var(--vacia)]").as_deref(), Some("[]"));
        assert_eq!(run("env(safe-area-inset-top)").as_deref(), Some("0px"));
        assert_eq!(run("env(nada, 3px)").as_deref(), Some("3px"));
        assert_eq!(run("var(--largo)var(--largo)var(--largo)"), None);
    }

    #[test]
    fn atributos() {
        assert_eq!(run("attr(texto)").as_deref(), Some(r#""a \"b\"""#));
        assert_eq!(run("attr(ancho px)").as_deref(), Some("12px"));
        assert_eq!(run("attr(texto px, 1px)").as_deref(), Some("1px"));
        assert_eq!(run("attr(ancho type(<number>))").as_deref(), Some("12"));
        assert_eq!(run("attr(no, \"x\")").as_deref(), Some("\"x\""));
        assert_eq!(run("attr(no)").as_deref(), Some("''"));
        assert_eq!(run("attr(no px)"), None);
        assert_eq!(run("attr(no raw-string)"), None);
        assert_eq!(run("attr(ancho nada)"), None);
        assert_eq!(run("attr(ancho nada, 3)").as_deref(), Some("3"));
    }

    #[test]
    fn ramas() {
        assert_eq!(run("if(style(--uno: 1): a; else: b)").as_deref(), Some("a"));
        assert_eq!(run("if(style(--uno: 2): a; else: b) c").as_deref(), Some("b c"));
        assert_eq!(run("if(style(--no): a; media((width)) and style(--uno): var(--uno))").as_deref(), Some("1"));
        assert_eq!(run("if(not supports(display: nada): sí;)").as_deref(), Some("sí"));
        assert_eq!(run("if(media(height): a)"), None);
        assert_eq!(run("if(else: if(style(--uno): x; else: y))").as_deref(), Some("x"));
    }

    #[test]
    fn mal_escritas() {
        for text in [
            "var()",
            "var(a)",
            "var(--)",
            "var(--a b)",
            "calc(var(1))",
            "env()",
            "var(--a, var())",
            "if()",
            "if(a: b)",
            "if(else b)",
        ] {
            assert_eq!(with_parser(text, |p| has_references(*p)), None, "{text}");
        }
        assert_eq!(with_parser("a(b) [c]", |p| has_references(*p)), Some(false));
    }
}
