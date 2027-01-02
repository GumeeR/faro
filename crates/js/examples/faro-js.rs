//! Ejecuta un programa de JavaScript como lo haría `node`.
//!
//! ```text
//! cargo run --release -p faro-js --example faro-js -- programa.js [argumentos…]
//! cargo run --release -p faro-js --example faro-js -- --max-old-space-size=200 programa.js
//! cargo run --release -p faro-js --example faro-js -- --bytecode programa.js
//! ```
//!
//! Lo segundo limita la memoria del programa, en megabytes, con la misma opción que en Node. Lo tercero no ejecuta nada: enseña las
//! instrucciones en las que se convierte el programa.
//!
//! Los archivos `.mjs` se ejecutan como módulos y los demás como CommonJS, con un `require` que sabe encontrar archivos,
//! carpetas y paquetes de `node_modules`. De los módulos de Node solo están los trozos más usados de unos pocos: es para
//! probar el motor con código de verdad, no para sustituir a Node.

use std::cell::{Cell, RefCell};
use std::collections::HashMap;
use std::io::Write;
use std::path::{Component, Path, PathBuf};
use std::process::ExitCode;
use std::rc::Rc;
use std::time::Instant;

use faro_js::{Args, ConsoleLevel, Context, Host, InspectOptions, JsResult, ModuleRequest, Object, Script, Value};

/// La misma memoria que usa el navegador.
#[global_allocator]
static MEMORY: faro_window::Memory = faro_window::Memory;

/// Lo que comparten el anfitrión y las funciones nativas.
#[derive(Default)]
struct State {
    /// Módulos de CommonJS ya cargados, por su ruta. Un ciclo encuentra aquí el objeto a medio llenar.
    modules: RefCell<HashMap<PathBuf, Object>>,
    timers: RefCell<Vec<Timer>>,
    next_timer: Cell<u32>,
    /// Hora simulada de los temporizadores, en milisegundos: nadie espera de verdad.
    now: Cell<f64>,
    failed: Cell<bool>,
}

struct Timer {
    id: u32,
    time: f64,
    repeat: Option<f64>,
    callback: Object,
    args: Vec<Value>,
}

/// La salida se acumula: escribir línea a línea sería lo más lento de muchos programas.
#[derive(Default)]
struct Console {
    out: RefCell<Vec<u8>>,
}

impl Console {
    fn write(&self, text: &str) {
        let mut out = self.out.borrow_mut();
        out.extend_from_slice(text.as_bytes());
        if out.len() > 1 << 16 {
            drop(out);
            self.flush();
        }
    }

    fn flush(&self) {
        let out = self.out.take();
        // Si quien lee la salida se ha ido, no hay a quién contárselo.
        let _ = std::io::stdout().write_all(&out);
    }
}

impl Host for Console {
    fn console(&self, ctx: &mut Context, level: ConsoleLevel, args: &[Value]) -> JsResult<()> {
        let text = ctx.format_log(args)?;
        match level {
            ConsoleLevel::Warn | ConsoleLevel::Error => eprintln!("{text}"),
            _ => self.write(&format!("{text}\n")),
        }
        Ok(())
    }

    fn uncaught_error(&self, ctx: &mut Context, error: &Value) {
        self.flush();
        eprintln!("Uncaught {}", ctx.format_error(error));
        if let Some(state) = ctx.state::<State>() {
            state.failed.set(true);
        }
    }

    fn unhandled_rejection(&self, ctx: &mut Context, _: &Object, reason: &Value) {
        self.uncaught_error(ctx, reason);
    }

    fn should_stop(&self, ctx: &mut Context) -> bool {
        // En Node, un error sin capturar termina el programa.
        ctx.state::<State>().is_some_and(|state| state.failed.get())
    }

    fn resolve_module(&self, ctx: &mut Context, specifier: &str, referrer: Option<&str>) -> JsResult<String> {
        let folder =
            referrer.map(PathBuf::from).and_then(|path| path.parent().map(Path::to_path_buf)).unwrap_or_default();
        match resolve(specifier, &folder) {
            Some(path) => Ok(path.to_string_lossy().into_owned()),
            None => Err(ctx.error(format!("Cannot find module '{specifier}'"))),
        }
    }

    fn load_module(&self, ctx: &mut Context, request: ModuleRequest) {
        let source = std::fs::read_to_string(request.url());
        let source = source.map_err(|_| ctx.error(format!("Cannot find module '{}'", request.url())));
        request.finish(ctx, source);
    }

    fn import_meta(&self, ctx: &mut Context, url: &str, meta: &Object) {
        let _ = meta.set(ctx, "url", format!("file://{url}"));
    }
}

/// Quita los `.` y los `..` de una ruta.
fn normalize(path: &Path) -> PathBuf {
    let mut out = PathBuf::new();
    for part in path.components() {
        match part {
            Component::CurDir => {}
            Component::ParentDir => {
                out.pop();
            }
            _ => out.push(part),
        }
    }
    out
}

/// El archivo al que lleva una ruta: ella misma, con su extensión, o lo que diga la carpeta.
fn find_file(path: &Path) -> Option<PathBuf> {
    if path.is_file() {
        return Some(path.to_path_buf());
    }
    for extension in ["js", "cjs", "mjs", "json"] {
        let mut name = path.as_os_str().to_owned();
        name.push(".");
        name.push(extension);
        if Path::new(&name).is_file() {
            return Some(name.into());
        }
    }
    path.is_dir().then(|| find_file(&path.join(package_main(path).unwrap_or_else(|| "index".to_owned())))).flatten()
}

/// El archivo principal que declara un `package.json`. Basta con leer la cadena: no hace falta analizarlo entero.
fn package_main(folder: &Path) -> Option<String> {
    let text = std::fs::read_to_string(folder.join("package.json")).ok()?;
    let field = |name: &str| {
        let after = &text[text.find(&format!("\"{name}\""))? + name.len() + 2..];
        let value = after.trim_start().strip_prefix(':')?.trim_start().strip_prefix('"')?;
        Some(value[..value.find('"')?].to_owned())
    };
    field("main").or_else(|| field("require")).or_else(|| field("default")).filter(|main| !main.is_empty())
}

fn resolve(specifier: &str, folder: &Path) -> Option<PathBuf> {
    if specifier.starts_with('.') || specifier.starts_with('/') {
        return find_file(&normalize(&folder.join(specifier)));
    }
    folder.ancestors().find_map(|folder| find_file(&normalize(&folder.join("node_modules").join(specifier))))
}

/// `require` tal como lo ve un archivo: su dato es la carpeta en la que está.
fn require(ctx: &mut Context, folder: &Path, specifier: &str) -> JsResult {
    let name = specifier.strip_prefix("node:").unwrap_or(specifier);
    if name == "internal" {
        return internal(ctx).map(Value::from);
    }
    if let Some((_, source)) = BUILT_IN.iter().find(|(own, _)| *own == name) {
        return load(ctx, &PathBuf::from(format!("node:{name}")), Some(source));
    }
    let Some(path) = resolve(specifier, folder) else {
        return Err(ctx.error(format!("Cannot find module '{specifier}'")));
    };
    load(ctx, &path, None)
}

/// Lo que `util` necesita del motor.
fn internal(ctx: &mut Context) -> JsResult<Object> {
    let object = ctx.new_object();
    ctx.define(&object).method("format", 1, |ctx, _, args| ctx.format_log(args).map(Value::from)).method(
        "inspect",
        2,
        |ctx, _, args| {
            let mut options = InspectOptions::default();
            if let Value::Object(given) = args.arg(1) {
                match given.get(ctx, "depth")? {
                    Value::Undefined => {}
                    Value::Null => options.depth = i32::MAX,
                    depth => options.depth = depth.to_number(ctx)?.min(f64::from(i32::MAX)) as i32,
                }
                options.show_hidden = given.get(ctx, "showHidden")?.to_boolean();
            }
            ctx.inspect_with(args.arg(0), options).map(Value::from)
        },
    );
    Ok(object)
}

/// Carga un módulo de CommonJS y devuelve lo que exporta.
fn load(ctx: &mut Context, path: &Path, source: Option<&str>) -> JsResult {
    let state = ctx.state::<State>().expect("se guarda al empezar");
    let loaded = state.modules.borrow().get(path).cloned();
    if let Some(module) = loaded {
        return module.get(ctx, "exports");
    }
    let name = path.to_string_lossy().into_owned();
    let source = match source {
        Some(source) => source.to_owned(),
        None => std::fs::read_to_string(path).map_err(|_| ctx.error(format!("Cannot find module '{name}'")))?,
    };
    let module = ctx.new_object();
    let exports = ctx.new_object();
    module.set(ctx, "exports", exports.clone())?;
    state.modules.borrow_mut().insert(path.to_path_buf(), module.clone());
    if path.extension().is_some_and(|extension| extension == "json") {
        let json = ctx.global().get(ctx, "JSON")?.to_object(ctx)?;
        let value = json.invoke(ctx, "parse", &[Value::from(source)])?;
        module.set(ctx, "exports", value)?;
        return module.get(ctx, "exports");
    }

    // La envoltura va en la misma línea que el código, para que las trazas digan la línea verdadera.
    let body = source.strip_prefix("#!").map_or(source.clone(), |rest| format!("//{rest}"));
    let wrapped = format!("(function (exports, require, module, __filename, __dirname) {{{body}\n}})");
    let function = ctx.run_script(&Script { source: &wrapped, name: &name, first_line: 1 });
    let function = function.inspect_err(|_| drop(state.modules.borrow_mut().remove(path)))?;
    let folder = path.parent().unwrap_or(Path::new("/")).to_path_buf();
    let folder_name = folder.to_string_lossy().into_owned();
    let require = ctx.new_closure("require", 1, move |ctx, _, args| {
        let specifier = args.arg(0).to_std_string(ctx)?;
        require(ctx, &folder, &specifier)
    });
    let args = [exports.clone().into(), require.into(), module.clone().into(), name.into(), folder_name.into()];
    ctx.callable(&function)?.call(ctx, &Value::from(exports), &args)?;
    module.get(ctx, "exports")
}

/// Lo mínimo de unos cuantos módulos de Node, en JavaScript.
const BUILT_IN: &[(&str, &str)] = &[
    ("util", include_str!("node/util.js")),
    ("path", include_str!("node/path.js")),
    ("events", include_str!("node/events.js")),
    ("assert", include_str!("node/assert.js")),
    (
        "os",
        "exports.platform = () => 'linux'; exports.release = () => '0.0.0'; exports.EOL = '\\n'; exports.homedir = () => '/';",
    ),
    ("tty", "exports.isatty = () => false;"),
    ("fs", "exports.existsSync = () => false;"),
    ("url", "exports.fileURLToPath = url => url.replace('file://', '');"),
];

/// Programa un temporizador. Devuelve su número.
fn add_timer(ctx: &mut Context, args: &[Value], repeats: bool) -> JsResult {
    let state = ctx.state::<State>().expect("se guarda al empezar");
    let callback = ctx.callable(args.arg(0))?;
    let delay = args.arg(1).to_number(ctx)?;
    let delay = if delay >= 1.0 { delay.trunc() } else { 1.0 };
    let id = state.next_timer.get() + 1;
    state.next_timer.set(id);
    let rest = args.get(2..).unwrap_or_default().to_vec();
    let timer = Timer { id, time: state.now.get() + delay, repeat: repeats.then_some(delay), callback, args: rest };
    state.timers.borrow_mut().push(timer);
    Ok(Value::from(id))
}

fn clear_timer(ctx: &mut Context, _: &Value, args: &[Value]) -> JsResult {
    if let (Some(state), Some(id)) = (ctx.state::<State>(), args.arg(0).as_number()) {
        let old: Vec<Timer> = state.timers.borrow_mut().extract_if(.., |timer| f64::from(timer.id) == id).collect();
        drop(old);
    }
    Ok(Value::Undefined)
}

/// Ejecuta los temporizadores, por orden de hora, hasta que no queden.
fn run_timers(ctx: &mut Context, host: &Console) {
    let state = ctx.state::<State>().expect("se guarda al empezar");
    while !state.failed.get() {
        let next = {
            let mut timers = state.timers.borrow_mut();
            let first = timers
                .iter()
                .enumerate()
                .min_by(|a, b| (a.1.time, a.1.id).partial_cmp(&(b.1.time, b.1.id)).expect("no hay NaN"));
            match first.map(|(at, _)| at) {
                None => return,
                Some(at) => timers.remove(at),
            }
        };
        state.now.set(next.time);
        let (callback, args) = (next.callback.clone(), next.args.clone());
        if let Some(delay) = next.repeat {
            state.timers.borrow_mut().push(Timer { time: next.time + delay, ..next });
        }
        if let Err(error) = callback.call(ctx, &Value::Undefined, &args) {
            host.uncaught_error(ctx, &error);
        }
        ctx.run_jobs();
    }
}

fn install(ctx: &mut Context, host: &Rc<Console>, args: &[String]) -> JsResult<()> {
    let global = ctx.global();
    ctx.define(&global)
        .method("setTimeout", 2, |ctx, _, args| add_timer(ctx, args, false))
        .method("setInterval", 2, |ctx, _, args| add_timer(ctx, args, true))
        .method("setImmediate", 1, |ctx, _, args| {
            let mut all = vec![args.arg(0).clone(), Value::from(0)];
            all.extend_from_slice(args.get(1..).unwrap_or_default());
            add_timer(ctx, &all, false)
        })
        .method("clearTimeout", 1, clear_timer)
        .method("clearInterval", 1, clear_timer)
        .method("clearImmediate", 1, clear_timer)
        .value("global", global.clone())
        .tag("global");

    let process = ctx.new_object();
    let argv: Vec<Value> = args.iter().map(|arg| Value::from(arg.as_str())).collect();
    let argv = ctx.new_array(argv);
    process.set(ctx, "argv", argv)?;
    let (env, versions) = (ctx.new_object(), ctx.new_object());
    versions.set(ctx, "node", "26.0.0")?;
    process.set(ctx, "env", env)?;
    process.set(ctx, "versions", versions)?;
    process.set(ctx, "version", "v26.0.0")?;
    process.set(ctx, "platform", "linux")?;
    let stdout = ctx.new_object();
    let output = host.clone();
    let write = ctx.new_closure("write", 1, move |ctx, _, args| {
        output.write(&args.arg(0).to_std_string(ctx)?);
        Ok(Value::from(true))
    });
    stdout.set(ctx, "write", write)?;
    process.set(ctx, "stdout", stdout.clone())?;
    process.set(ctx, "stderr", stdout)?;
    ctx.define(&process).method("cwd", 0, |_, _, _| Ok(Value::from("/"))).method("nextTick", 1, |ctx, _, args| {
        let callback = ctx.callable(args.arg(0))?;
        let rest = args.get(1..).unwrap_or_default().to_vec();
        ctx.queue_job(move |ctx| callback.call(ctx, &Value::Undefined, &rest).map(drop));
        Ok(Value::Undefined)
    });
    global.set(ctx, "process", process.clone())?;
    let events = require(ctx, Path::new("/"), "events")?.to_object(ctx)?;
    let emitter = events.get(ctx, "prototype")?.to_object(ctx)?;
    process.set_prototype(ctx, Some(emitter))?;

    let performance = ctx.new_object();
    let start = Instant::now();
    let now = ctx.new_closure("now", 0, move |_, _, _| Ok(Value::from(start.elapsed().as_secs_f64() * 1000.0)));
    performance.set(ctx, "now", now)?;
    global.set(ctx, "performance", performance)?;
    Ok(())
}

/// Ejecuta un programa, si hace falta con un límite de memoria. Verdadero si ha terminado sin errores.
fn run(path: &str, args: &[String], memory: Option<usize>) -> bool {
    let host = Rc::new(Console::default());
    let mut ctx = Context::with_host(host.clone());
    // El hilo tiene 256 MB: se deja un margen para lo que no comprueba la pila.
    ctx.set_stack_size(200 << 20);
    if let Some(memory) = memory {
        ctx.set_memory_limit(memory);
    }
    ctx.set_state(State::default());
    let path = std::env::current_dir().map(|folder| normalize(&folder.join(path))).unwrap_or_else(|_| path.into());
    let result = install(&mut ctx, &host, args).and_then(|()| {
        if path.extension().is_some_and(|extension| extension == "mjs") {
            // Si falla, lo que devuelve es una promesa rechazada, y ya se avisa de ella.
            ctx.import_module(&path.to_string_lossy());
            return Ok(());
        }
        load(&mut ctx, &path, None).map(drop)
    });
    if let Err(error) = result {
        host.uncaught_error(&mut ctx, &error);
    }
    ctx.run_jobs();
    run_timers(&mut ctx, &host);
    host.flush();
    !ctx.state::<State>().is_some_and(|state| state.failed.get())
}

/// Enseña el bytecode de un guion. Verdadero si se ha podido compilar.
fn list(path: &str) -> bool {
    let mut ctx = Context::new();
    let source = match std::fs::read_to_string(path) {
        Ok(source) => source,
        Err(error) => {
            eprintln!("{path}: {error}");
            return false;
        }
    };
    let listing = ctx.disassemble(&Script { source: &source, name: path, first_line: 1 });
    match listing {
        Ok(listing) => print!("{listing}"),
        Err(error) => {
            eprintln!("{}", ctx.format_error(&error));
            return false;
        }
    }
    true
}

fn main() -> ExitCode {
    faro_base::lifespan::connect(faro_window::mark_short_lived);
    let mut args: Vec<String> = std::env::args().collect();
    let (mut lists, mut memory) = (false, None);
    while let Some(option) = args.get(1).filter(|arg| arg.starts_with("--")) {
        lists |= option == "--bytecode";
        let megabytes = option.strip_prefix("--max-old-space-size=").and_then(|size| size.parse::<usize>().ok());
        memory = megabytes.map(|size| size << 20).or(memory);
        args.remove(1);
    }
    let Some(path) = args.get(1).cloned() else {
        eprintln!("uso: faro-js [--bytecode] [--max-old-space-size=MB] programa.js [argumentos…]");
        return ExitCode::FAILURE;
    };
    let work = move || if lists { list(&path) } else { run(&path, &args, memory) };
    let run = std::thread::Builder::new().stack_size(256 << 20).spawn(|| faro_window::with_own_memory(work));
    match run.map(std::thread::JoinHandle::join) {
        Ok(Ok(true)) => ExitCode::SUCCESS,
        _ => ExitCode::FAILURE,
    }
}
