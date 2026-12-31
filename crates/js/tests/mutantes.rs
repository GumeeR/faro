//! Programas estropeados al azar: hagan lo que hagan, ni un pánico ni un cuelgue.
//!
//! Se toma un programa de `tests/casos`, se le quitan, repiten, cambian y mezclan trozos y se ejecuta con poco tiempo y poca memoria. Muchos
//! dejan de ser JavaScript; los demás hacen cosas que nadie escribiría a propósito, y ahí es donde fallan los motores.
//!
//! `MUTANTES=20000` prueba más, y con `SAL=7` son otros. Al que falle se le puede ver con `SEMILLA=… VER=1 … --nocapture`.

use std::cell::{Cell, RefCell};
use std::path::{Path, PathBuf};
use std::rc::Rc;
use std::sync::mpsc::{self, RecvTimeoutError};
use std::time::{Duration, Instant};

use faro_base::Rng;
use faro_js::{ConsoleLevel, Context, Host, JsResult, ModuleRequest, Object, Script, Value, set_native_threshold};

#[path = "comun/carpetas.rs"]
mod carpetas;

/// Lo que se pone donde no va.
const WORDS: &[&str] = &[
    "null",
    "undefined",
    "NaN",
    "this",
    "super",
    "new",
    "new.target",
    "arguments",
    "async",
    "await",
    "yield",
    "let",
    "const",
    "var",
    "static",
    "of",
    "get",
    "set",
    "in",
    "instanceof",
    "typeof",
    "void",
    "delete",
    "class",
    "extends",
    "function",
    "return",
    "throw",
    "break",
    "continue",
    "with",
    "eval",
    "0",
    "1",
    "-1",
    "0.5",
    "(-0)",
    "2147483647",
    "4294967295",
    "(2 ** 53)",
    "1e400",
    "7n",
    "''",
    "'length'",
    "'__proto__'",
    "'constructor'",
    "'\\ud83d'",
    "Symbol.iterator",
    "Symbol.toPrimitive",
    "Symbol.species",
    "Object",
    "Array",
    "Function",
    "Proxy",
    "Reflect",
    "Promise",
    "Map",
    "Set",
    "WeakMap",
    "String",
    "BigInt",
    "Error",
    "JSON",
    "Math",
    "Iterator",
    "globalThis",
    "Object.prototype",
    "Array.prototype",
    "Function.prototype",
    "{}",
    "[]",
    "[1,,2]",
    "{ __proto__: null }",
    "(() => {})",
    "function* () { yield 1; }",
    "class { #p; static x = 1; }",
    "`${1}`",
    "/x/",
    "#p",
    "import('x')",
    "import.meta",
];

const SIGNS: &[&str] = &[
    "=", "==", "===", "!=", "=>", "...", "?.", "??", "??=", "&&", "||", "&&=", "+", "-", "*", "/", "%", "**", "**=",
    "+=", "<<", ">>", ">>>", ">>>=", "&", "|", "^", "<", ">", "<=", ">=", "!", "~", "++", "--", ",", ";", ":", "?",
    ".", "(", ")", "[", "]", "{", "}", "`", "${", "\n",
];

/// Anfitrión que calla y que corta pronto: por cuenta, para que dé lo mismo cada vez, o por tiempo si cada paso cuesta mucho. Mientras,
/// recolecta en los momentos más inoportunos.
struct Impatient {
    checks: Cell<u32>,
    start: Instant,
}

impl Host for Impatient {
    fn console(&self, ctx: &mut Context, _: ConsoleLevel, args: &[Value]) -> JsResult<()> {
        ctx.format_log(args).map(drop)
    }

    fn uncaught_error(&self, ctx: &mut Context, error: &Value) {
        ctx.format_error(error);
    }

    fn unhandled_rejection(&self, ctx: &mut Context, _: &Object, reason: &Value) {
        self.uncaught_error(ctx, reason);
    }

    fn should_stop(&self, ctx: &mut Context) -> bool {
        ctx.collect_recent_garbage();
        self.checks.set(self.checks.get() + 1);
        self.checks.get() > 8000 || self.start.elapsed() > Duration::from_secs(1)
    }

    fn resolve_module(&self, _: &mut Context, specifier: &str, _: Option<&str>) -> JsResult<String> {
        Ok(specifier.to_owned())
    }

    fn load_module(&self, ctx: &mut Context, request: ModuleRequest) {
        request.finish(ctx, Ok("import * as self from 'x'; export { self }; export default 1;".to_owned()));
    }
}

/// Trocea un programa: palabras, cadenas, comentarios, espacios y signos.
fn tokens(source: &str) -> Vec<&str> {
    let mut found = Vec::new();
    let mut rest = source;
    while let Some(first) = rest.chars().next() {
        let is_word = |c: char| c.is_alphanumeric() || c == '_' || c == '$' || !c.is_ascii();
        let run = |test: &dyn Fn(char) -> bool| rest.find(|c| !test(c)).unwrap_or(rest.len());
        let length = if is_word(first) {
            run(&is_word)
        } else if first.is_whitespace() {
            run(&char::is_whitespace)
        } else if first == '\'' || first == '"' {
            rest[1..].find([first, '\n']).map_or(rest.len(), |at| at + 2)
        } else if rest.starts_with("//") {
            run(&|c| c != '\n')
        } else {
            let sign = SIGNS.iter().filter(|sign| rest.starts_with(**sign)).map(|sign| sign.len()).max();
            sign.unwrap_or(first.len_utf8())
        };
        let (token, tail) = rest.split_at(length);
        found.push(token);
        rest = tail;
    }
    found
}

fn is_sign(token: &str) -> bool {
    token.starts_with(|c: char| c.is_ascii_punctuation() && !"_$'\"".contains(c))
}

/// Estropea un programa con unos cuantos cambios.
fn mutate(source: &str, rng: &mut Rng) -> String {
    let mut parts = tokens(source);
    for _ in 0..1 + rng.below(4) {
        let count = parts.len();
        if count < 2 {
            break;
        }
        let (at, other) = (rng.below(count), rng.below(count));
        let longest = if rng.chance(0.7) { 4 } else { 40 };
        let length = 1 + rng.below(longest);
        let range = at..(at + length).min(count);
        match rng.below(10) {
            0 => drop(parts.drain(range)),
            1 => {
                let copy = parts[range].to_vec();
                parts.splice(other..other, copy);
            }
            2 => parts.swap(at, other),
            3 if rng.chance(0.2) => parts.truncate(at),
            // Cambiar una cosa por otra de su clase suele dar un programa correcto.
            3..=6 => {
                let same: Vec<&str> = parts
                    .iter()
                    .copied()
                    .filter(|t| is_sign(t) == is_sign(parts[at]) && !t.trim().is_empty())
                    .collect();
                if !same.is_empty() && !parts[at].trim().is_empty() {
                    parts[at] = rng.pick(&same);
                }
            }
            _ if is_sign(parts[at]) => parts[at] = rng.pick(SIGNS),
            _ => parts[at] = rng.pick(WORDS),
        }
    }
    parts.concat()
}

fn run(source: &str, is_module: bool) {
    let mut ctx = Context::with_host(Rc::new(Impatient { checks: Cell::new(0), start: Instant::now() }));
    ctx.set_stack_size(16 << 20);
    ctx.set_memory_limit(24 << 20);
    ctx.set_checkpoint_interval(100);
    if is_module {
        ctx.eval_module("mutante", source);
    } else if let Err(error) = ctx.run_script(&Script { source, name: "mutante", first_line: 1 }) {
        ctx.format_error(&error);
    }
    ctx.run_jobs();
    ctx.collect_garbage();
}

fn number(variable: &str, default: u64) -> u64 {
    std::env::var(variable).ok().and_then(|text| text.parse().ok()).unwrap_or(default)
}

#[test]
fn ningun_programa_estropeado_hace_dano() {
    let mut folder = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/casos");
    let mut cases: Vec<PathBuf> = carpetas::find_cases(&folder);
    folder.push("limites");
    // Los que ya lo piden todo sin que nadie los toque tardarían demasiado.
    cases.retain(|path| !path.starts_with(&folder));
    let (count, salt) = (number("MUTANTES", 250), number("SAL", 0));
    let shows = std::env::var_os("VER").is_some();
    let (started, programs) = mpsc::channel();
    let check_all = move || {
        faro_base::rng::check("programas estropeados", count, |rng| {
            let mut rng = Rng::new(rng.u64() ^ salt);
            let path = rng.pick(&cases);
            let source = mutate(&std::fs::read_to_string(path).expect("se puede leer"), &mut rng);
            if shows {
                println!("{}\n{source}", path.display());
            }
            started.send(source.clone()).expect("alguien lo mira");
            run(&source, path.extension().is_some_and(|e| e == "mjs"));
        });
    };
    // El análisis de un programa puede gastar mucha pila.
    let thread = std::thread::Builder::new().stack_size(128 << 20).spawn(check_all).expect("cabe otro hilo");
    let mut current = String::new();
    loop {
        match programs.recv_timeout(Duration::from_secs(10)) {
            Ok(source) => current = source,
            Err(RecvTimeoutError::Timeout) => panic!("este programa no se puede cortar:\n{current}"),
            Err(RecvTimeoutError::Disconnected) => break,
        }
    }
    thread.join().expect("ningún programa puede acabar con el motor");
}

/// Anfitrión que apunta lo que escribe el programa y lo corta si se alarga.
#[derive(Default)]
struct Attentive {
    lines: RefCell<String>,
    checks: Cell<u32>,
}

impl Attentive {
    fn write(&self, line: &str) {
        let mut lines = self.lines.borrow_mut();
        lines.push_str(line);
        lines.push('\n');
    }
}

impl Host for Attentive {
    fn console(&self, ctx: &mut Context, _: ConsoleLevel, args: &[Value]) -> JsResult<()> {
        let line = ctx.format_log(args)?;
        self.write(&line);
        Ok(())
    }

    fn uncaught_error(&self, ctx: &mut Context, error: &Value) {
        let text = ctx.format_error(error);
        self.write(&text);
    }

    fn unhandled_rejection(&self, ctx: &mut Context, _: &Object, reason: &Value) {
        self.uncaught_error(ctx, reason);
    }

    fn should_stop(&self, _: &mut Context) -> bool {
        self.checks.set(self.checks.get() + 1);
        self.checks.get() > 3000
    }
}

/// Lo que escribe un programa y los objetos que deja, o nada si ha habido que cortarlo: dónde se le corta depende de cómo se ejecute.
fn outcome(source: &str, uses: u32) -> Option<String> {
    set_native_threshold(uses);
    let host = Rc::new(Attentive::default());
    let mut ctx = Context::with_host(host.clone());
    ctx.set_stack_size(16 << 20);
    ctx.set_memory_limit(24 << 20);
    ctx.set_checkpoint_interval(100);
    let mut was_stopped = false;
    if let Err(error) = ctx.run_script(&Script { source, name: "mutante", first_line: 1 }) {
        was_stopped = ctx.was_stopped();
        host.uncaught_error(&mut ctx, &error);
    }
    ctx.run_jobs();
    was_stopped |= ctx.was_stopped() || host.checks.get() > 3000;
    ctx.collect_garbage();
    host.write(&format!("vivos: {}", ctx.live_objects()));
    (!was_stopped).then(|| host.lines.take())
}

#[test]
fn los_programas_estropeados_dan_lo_mismo_en_codigo_maquina() {
    let folder = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/casos");
    let mut cases: Vec<PathBuf> = carpetas::find_cases(&folder);
    cases.retain(|path| !path.starts_with(folder.join("limites")) && path.extension().is_none_or(|e| e != "mjs"));
    let (count, salt) = (number("MUTANTES", 100), number("SAL", 0));
    let check_all = move || {
        let compared = Cell::new(0);
        faro_base::rng::check("programas estropeados y traducidos", count, |rng| {
            let mut rng = Rng::new(rng.u64() ^ salt);
            let path = rng.pick(&cases);
            let source = std::fs::read_to_string(path).expect("se puede leer");
            // Lo que depende del reloj o del azar no se puede comparar.
            if ["Date", "Math.random", "WeakRef", "Finalization"].iter().any(|word| source.contains(word)) {
                return;
            }
            let source = if rng.chance(0.1) { source } else { mutate(&source, &mut rng) };
            if std::env::var_os("VER").is_some() {
                println!("{}\n{source}", path.display());
            }
            let Some(expected) = outcome(&source, u32::MAX) else { return };
            for uses in [0, 3] {
                let Some(actual) = outcome(&source, uses) else { continue };
                let pair = expected.lines().zip(actual.lines()).find(|(a, b)| a != b);
                assert!(actual == expected, "{} con {uses} usos: {pair:?}", path.display());
                compared.set(compared.get() + 1);
            }
        });
        println!("{} comparaciones con {count} programas", compared.get());
    };
    let thread = std::thread::Builder::new().stack_size(128 << 20).spawn(check_all).expect("cabe otro hilo");
    thread.join().expect("ningún programa da otra cosa");
}
