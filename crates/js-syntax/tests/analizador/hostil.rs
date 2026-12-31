//! Entrada hostil: nada de lo que se le dé puede provocar un pánico, ni un error que señale fuera del texto.

use faro_base::rng::{Rng, check};
use faro_js_syntax::{DynamicKind, ScriptOptions, parse_function, parse_module, parse_script};

use crate::datos::{Goal, decode, lines};

/// Analiza un texto de todas las maneras y comprueba que los errores tienen sentido.
fn exercise(source: &str) {
    let eval = ScriptOptions {
        strict: false,
        allow_new_target: true,
        allow_super_property: true,
        allow_super_call: true,
        forbid_arguments: true,
        private_names: vec!["a".into()],
    };
    for result in [parse_script(source, &ScriptOptions::default()), parse_script(source, &eval), parse_module(source)] {
        let Err(error) = result else { continue };
        let (start, end) = (error.span.start as usize, error.span.end as usize);
        assert!(start <= end && end <= source.len(), "{error} en {start}..{end} de {source:?}");
        assert!(
            source.is_char_boundary(start) && source.is_char_boundary(end),
            "{error} parte un carácter: {source:?}"
        );
        assert!(!error.message.is_empty() && error.line > 0 && error.column > 0, "{error:?}");
        assert!(!error.is_range_error(), "{error}: {source:?}");
    }
}

/// Trozos de programa, enteros y a medias. Juntos al azar llegan mucho más adentro que unos bytes cualesquiera.
const PIECES: &[&str] = &[
    "a",
    "b",
    "let",
    "const",
    "var",
    "async",
    "await",
    "yield",
    "of",
    "in",
    "get",
    "set",
    "static",
    "class",
    "extends",
    "super",
    "new",
    "new.target",
    "import",
    "import.meta",
    "export",
    "default",
    "from",
    "as",
    "function",
    "=>",
    "(",
    ")",
    "[",
    "]",
    "{",
    "}",
    ",",
    ";",
    ":",
    "?",
    "?.",
    "??",
    "...",
    ".",
    "=",
    "+=",
    "??=",
    "+",
    "-",
    "++",
    "--",
    "*",
    "**",
    "/",
    "/=",
    "%",
    "&&",
    "||",
    "!",
    "~",
    "<",
    ">",
    "<!--",
    "-->",
    "#a",
    "#",
    "\\",
    "\\u",
    "\\u0061",
    "\\u{61}",
    "\\u{",
    "1",
    "0",
    "08",
    "017",
    "0x",
    "0xf",
    "1n",
    "1_0",
    "1_",
    ".5",
    "1e",
    "\"",
    "'",
    "\"a\"",
    "'use strict'",
    "\"\\08\"",
    "`",
    "`a`",
    "${",
    "`${",
    "}`",
    "/a/g",
    "/[",
    "//",
    "/*",
    "*/",
    "#!",
    "\n",
    "\r",
    "\u{2028}",
    "\u{feff}",
    " ",
    "ñ",
    "\u{1d4b3}",
    "\u{1f600}",
    "\u{0}",
    "arguments",
    "eval",
    "if",
    "else",
    "for",
    "while",
    "do",
    "switch",
    "case",
    "try",
    "catch",
    "finally",
    "throw",
    "return",
    "break",
    "continue",
    "with",
    "delete",
    "typeof",
    "enum",
    "this",
    "null",
    "interface",
    "=> {",
    "() =>",
    "{}",
    "[]",
    "()",
    "a:",
    "constructor",
    "__proto__",
    "accessor",
];

fn soup(rng: &mut Rng) -> String {
    let separator = *rng.pick(&["", " ", " ", "\n"]);
    let pieces: Vec<&str> = (0..rng.below(30)).map(|_| *rng.pick(PIECES)).collect();
    pieces.join(separator)
}

#[test]
fn trozos_de_programa_al_azar() {
    check("trozos de programa", 60_000, |rng| exercise(&soup(rng)));
}

#[test]
fn bytes_al_azar() {
    check("bytes", 20_000, |rng| {
        let length = rng.below(40);
        exercise(&String::from_utf8_lossy(&rng.bytes(length)));
    });
}

/// Programas correctos cortados en cualquier sitio.
#[test]
fn programas_a_medias() {
    for line in lines(include_str!("../datos/veredictos.txt")).step_by(5) {
        let program = decode(line.rsplit('\t').next().unwrap_or(""));
        let cuts = program.char_indices().map(|(at, _)| at);
        for at in cuts.step_by(3) {
            exercise(&program[..at]);
        }
    }
}

/// Programas correctos a los que se les cambia algo pequeño.
#[test]
fn programas_estropeados() {
    let programs: Vec<String> = lines(include_str!("../datos/veredictos.txt"))
        .map(|line| decode(line.rsplit('\t').next().unwrap_or("")))
        .collect();
    check("programas estropeados", 60_000, |rng| {
        let mut chars: Vec<char> = rng.pick(&programs).chars().collect();
        for _ in 0..=rng.below(3) {
            let at = rng.below(chars.len() + 1);
            match rng.below(3) {
                0 if at < chars.len() => drop(chars.remove(at)),
                1 if at < chars.len() => chars[at] = rng.pick(PIECES).chars().next().unwrap_or('a'),
                _ => drop(chars.splice(at..at, rng.pick(PIECES).chars())),
            }
        }
        exercise(&chars.into_iter().collect::<String>());
    });
}

#[test]
fn textos_al_azar_para_new_function() {
    let kinds = [DynamicKind::Normal, DynamicKind::Generator, DynamicKind::Async, DynamicKind::AsyncGenerator];
    check("new Function", 20_000, |rng| {
        let (params, body) = (soup(rng), soup(rng));
        let result = parse_function(*rng.pick(&kinds), "anonymous", &params, &body);
        // Si juntos forman una función, el cuerpo tiene que valer también sin los parámetros.
        if result.is_ok() && !params.contains("arguments") {
            let alone = parse_function(DynamicKind::Normal, "f", "", &body);
            let depends_on_kind = ["await", "yield", "a", "b"].iter().any(|word| body.contains(word));
            assert!(alone.is_ok() || depends_on_kind, "{params:?} {body:?}");
        }
    });
}

/// Analizar dos veces lo mismo da lo mismo: la semilla de las tablas de dispersión no se nota.
#[test]
fn el_resultado_no_depende_de_nada_mas() {
    check("repetición", 2_000, |rng| {
        let source = soup(rng);
        for goal in [Goal::Script, Goal::StrictScript, Goal::Module] {
            assert_eq!(goal.parse(&source), goal.parse(&source));
        }
    });
}
