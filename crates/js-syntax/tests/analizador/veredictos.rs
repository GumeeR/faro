//! El analizador acepta y rechaza lo mismo que V8, con el mismo mensaje y en el mismo sitio.

use std::fmt::Write;

use crate::datos::{Goal, decode, lines};
use crate::estree;

/// Trozos de programas que V8 acepta y nosotros no, porque la norma los prohíbe.
const STRICTER_THAN_V8: &[(&str, &str)] = &[
    (
        "super()++",
        "`f()++` se tolera por las páginas antiguas, pero `super()` es de 2015 y no hay ninguna que lo use así",
    ),
    ("super() = 1", "lo mismo"),
    ("new import(a).b", "`import(…)` no puede seguir a `new` sin paréntesis, tenga o no algo detrás"),
];

/// Trozos de programas que V8 rechaza y nosotros no, porque la norma los admite.
const LAXER_THAN_V8: &[(&str, &str)] = &[(
    "static a = await",
    "el valor de un campo no reserva `await`; V8 lo confunde con un bloque `static`, salvo que haya antes un campo de instancia",
)];

/// Parejas de mensajes distintos: el de V8, el nuestro y por qué. En casi todas hay dos errores y se comunica el otro: V8
/// sigue analizando después del primero y se queda con el que esté antes en el texto.
const MESSAGES: &[(&str, &str, &str)] = &[
    (
        "In strict mode code, functions can only",
        "Identifier 'a' has already",
        "V8 mira el parámetro de `catch` al cerrarlo",
    ),
    (
        "Missing catch or finally after try",
        "In strict mode code, functions",
        "error dentro de un `try`, que queda sin acabar",
    ),
    ("Private field '#a' must be declared", "Unexpected identifier '#a'", "`#a` suelto y sin declarar"),
    ("Unexpected token '=>'", "Malformed arrow function parameter list", "`extends () => {}`"),
    ("Invalid destructuring assignment target", "Unexpected token '}'", "`{get a}` como patrón"),
    ("Invalid destructuring assignment target", "Yield expression not allowed", "`(yield) => 1` en un generador"),
    ("Invalid destructuring assignment target", "Illegal await-expression in formal", "`(await a, b) => 1`"),
    ("Keyword must not contain escaped", "Unexpected token 'function'", "`asyn\\u0063 function`"),
    ("Malformed arrow function parameter", "Invalid shorthand property initializer", "`f({a = 1}) => 1`"),
    (
        "Unexpected strict mode reserved word",
        "Unexpected identifier 'a'",
        "`static a: 1` en una clase: V8 culpa a `static`",
    ),
    ("await is only valid in async", "Unexpected ", "`await a`, si `await` está escrito con escapes"),
    ("Unexpected eval or arguments in", "'arguments' is not allowed in class", "las dos cosas son verdad a la vez"),
    ("Identifier '.default' has already", "Duplicate export of 'default'", "nombre interno de V8 que se le escapa"),
    ("Identifier '.default' has already", "Lexical declaration cannot", "dos errores"),
    ("Invalid destructuring assignment target", "Unexpected token '='", "dos errores"),
    ("Illegal 'use strict' directive", "Duplicate parameter name not allowed", "dos errores"),
    ("Illegal property in declaration", "Unexpected token '='", "dos errores"),
    ("Invalid left-hand side in for-loop", "Decimals with leading zeros", "dos errores"),
    ("Missing initializer in const", "Identifier 'c' has already", "dos errores"),
    ("String literal module export names", "Unexpected number", "dos errores"),
    ("Unexpected identifier 'undefined'", "Unexpected identifier 'interface'", "a V8 se le pierde el nombre"),
];

/// Mensajes iguales que señalan sitios distintos.
const PLACES: &[(&str, &str)] = &[
    ("Malformed arrow function parameter list", "V8 señala el último operador, que nuestro árbol no guarda"),
    (
        "Identifier 'a' has already been declared",
        "V8 mira el parámetro de `catch` al cerrarlo, y de un `import` señala el principio",
    ),
    ("Octal literals are not allowed in strict mode.", "si hay varios, V8 señala el último"),
    ("'await' is not a valid identifier name in an async function", "en `async ({await}) => 1`, V8 señala la llave"),
    ("Invalid destructuring assignment target", "en `[(eval)] = 1`, V8 señala el paréntesis"),
    ("Invalid or unexpected token", "en `08_1`, V8 señala la raya"),
];

/// Separa el sitio y el mensaje de un veredicto. V8 no siempre sabe el sitio: entonces es `0:0`.
fn place_and_message(verdict: &str) -> (&str, &str) {
    verdict.split_once(' ').unwrap_or(("", verdict))
}

fn is_known(expected: &str, found: &str, program: &str) -> bool {
    if found == "ok" {
        return LAXER_THAN_V8.iter().any(|(part, _)| program.contains(part));
    }
    if expected == "ok" {
        return STRICTER_THAN_V8.iter().any(|(part, _)| program.contains(part));
    }
    let ((place, expected), (_, found)) = (place_and_message(expected), place_and_message(found));
    if expected == found {
        return place == "0:0" || PLACES.iter().any(|(message, _)| *message == expected);
    }
    MESSAGES.iter().any(|(theirs, ours, _)| expected.starts_with(theirs) && found.starts_with(ours))
}

/// Un programa y lo que dice V8 de él.
struct Case {
    goals: &'static str,
    expected: String,
    /// Si es válido, un resumen por objetivo del árbol que da acorn.
    trees: Vec<&'static str>,
    program: String,
}

fn cases() -> impl Iterator<Item = Case> {
    lines(include_str!("../datos/veredictos.txt")).map(|line| {
        let mut fields = line.splitn(3, '\t');
        let (Some(goals), Some(verdict), Some(program)) = (fields.next(), fields.next(), fields.next()) else {
            panic!("línea mal escrita: {line}");
        };
        let trees = verdict.strip_prefix("ok ").map_or(Vec::new(), |trees| trees.split(' ').collect());
        let expected = if trees.is_empty() { decode(verdict) } else { "ok".to_owned() };
        Case { goals, expected, trees, program: decode(program) }
    })
}

#[test]
fn acepta_y_rechaza_lo_mismo_que_v8() {
    let mut report = String::new();
    let (mut total, mut different) = (0, 0);
    for Case { goals, expected, program, .. } in cases() {
        for goal in goals.chars() {
            total += 1;
            let found = match Goal::from_letter(goal).parse(&program) {
                Ok(_) => "ok".to_owned(),
                Err(error) => format!("{}:{} {}", error.line, error.column, error.message),
            };
            if found == expected {
                continue;
            }
            different += 1;
            if !is_known(&expected, &found, &program) {
                let _ = writeln!(report, "{goal} {program:?}\n    V8:   {expected}\n    Faro: {found}");
            }
        }
    }
    assert!(report.is_empty(), "{report}");
    // Las listas de arriba son generales. Que no sirvan para tapar un fallo nuevo.
    assert!(total > 28_000 && different * 50 < total, "{different} diferencias en {total} veredictos");
}

/// FNV-1a de 32 bits, igual que en el guion que escribe los datos.
fn digest(text: &str) -> String {
    let hash = text.bytes().fold(0x811c_9dc5_u32, |hash, byte| (hash ^ u32::from(byte)).wrapping_mul(0x0100_0193));
    format!("{hash:08x}")
}

/// Cada nodo, cada posición y cada dato de cada función coinciden con los de acorn.
#[test]
fn da_los_mismos_arboles_que_acorn() {
    let mut report = String::new();
    let mut total = 0;
    for Case { goals, trees, program, .. } in cases() {
        for (goal, expected) in goals.chars().zip(trees) {
            // Acorn no acepta algunos programas válidos, y nosotros no aceptamos los de `STRICTER_THAN_V8`.
            let (true, Ok(tree)) = (expected != "-", Goal::from_letter(goal).parse(&program)) else { continue };
            let tree = estree::dump(&tree, &program);
            total += 1;
            if digest(&tree) != expected {
                let _ = writeln!(report, "{goal} {program:?}\n{tree}\n");
            }
        }
    }
    let help = "`node herramientas/js-syntax-comparar.mjs programa OBJETIVO TEXTO` enseña la diferencia";
    assert!(report.is_empty(), "{help}\n{report}");
    assert!(total > 12_000, "solo hay {total} árboles");
}
