//! El código de un `eval` directo, según desde dónde se llame, y los textos de `new Function`, contra V8.

use std::fmt::Write;

use faro_js_syntax::{DynamicKind, ScriptOptions, parse_function, parse_script};

use crate::datos::{decode, lines};

/// Mensajes de V8 a los que respondemos con otro, y por qué.
const MESSAGES: &[(&str, &str, &str)] = &[
    ("Private fields can not be deleted", "Private field '#a' must be declared", "las dos cosas son verdad a la vez"),
    ("Unexpected eval or arguments in strict mode", "'arguments' is not allowed in class", "lo mismo"),
    ("Single function literal required", "Unexpected token", "V8 envuelve la función en paréntesis y nosotros no"),
    ("Unexpected token ')'", "Unexpected end of input", "el paréntesis es el que añade V8"),
];

/// Las opciones con las que se analiza el código en cada uno de los sitios de `herramientas/js-syntax-eval.mjs`.
fn options(site: &str) -> ScriptOptions {
    let in_function = ScriptOptions { allow_new_target: true, ..ScriptOptions::default() };
    let in_method = ScriptOptions { allow_super_property: true, ..in_function.clone() };
    let in_class = ScriptOptions { strict: true, ..in_method.clone() };
    let private = |names: &[&str]| names.iter().map(|&name| name.into()).collect::<Vec<_>>();
    match site {
        "guion" | "flecha" => ScriptOptions::default(),
        "estricto" => ScriptOptions { strict: true, ..ScriptOptions::default() },
        "funcion" | "flecha-en-funcion" | "funcion-en-metodo" => in_function,
        "metodo" | "flecha-en-metodo" => in_method,
        "constructor" => in_class,
        "constructor-derivado" | "flecha-en-derivado" => ScriptOptions { allow_super_call: true, ..in_class },
        "campo" | "bloque-estatico" => {
            ScriptOptions { forbid_arguments: true, private_names: private(&["a"]), ..in_class }
        }
        "metodo-con-privado" => ScriptOptions { private_names: private(&["a"]), ..in_class },
        "clase-dentro-de-otra" => ScriptOptions { private_names: private(&["c", "a"]), ..in_class },
        other => panic!("sitio desconocido: {other}"),
    }
}

fn dynamic_kind(site: &str) -> Option<DynamicKind> {
    match site {
        "Function" => Some(DynamicKind::Normal),
        "GeneratorFunction" => Some(DynamicKind::Generator),
        "AsyncFunction" => Some(DynamicKind::Async),
        "AsyncGeneratorFunction" => Some(DynamicKind::AsyncGenerator),
        _ => None,
    }
}

#[test]
fn eval_y_function_como_en_v8() {
    let mut report = String::new();
    let mut total = 0;
    for line in lines(include_str!("../datos/eval.txt")) {
        let mut fields = line.splitn(3, '\t');
        let (Some(site), Some(expected), Some(code)) = (fields.next(), fields.next(), fields.next()) else {
            panic!("línea mal escrita: {line}");
        };
        let code = decode(code);
        let result = match dynamic_kind(site) {
            Some(kind) => {
                let (params, body) = code.split_once(" ¦ ").expect("falta ¦");
                parse_function(kind, "anonymous", params, body).map(drop)
            }
            None => parse_script(&code, &options(site)).map(drop),
        };
        let found = result.err().map_or("ok".to_owned(), |error| error.message);
        total += 1;
        if found != expected && !MESSAGES.iter().any(|(v8, ours, _)| *v8 == expected && found.starts_with(ours)) {
            let _ = writeln!(report, "{site} {code:?}\n    V8:   {expected}\n    Faro: {found}");
        }
    }
    assert!(report.is_empty(), "{report}");
    assert!(total > 1800, "solo hay {total} casos");
}
