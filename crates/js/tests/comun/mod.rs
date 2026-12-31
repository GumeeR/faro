//! Lo que comparten los bancos de casos: ejecutar un programa, recoger lo que escribe y compararlo con lo esperado.

mod carpetas;

use std::cell::{Cell, RefCell};
use std::collections::{BTreeMap, VecDeque};
use std::path::{Path, PathBuf};
use std::rc::Rc;
use std::sync::Arc;

use carpetas::find_cases;
use faro_js::{ConsoleLevel, Context, Host, JsResult, ModuleRequest, Object, TimeZone, Value};

/// Instrucciones, contadas de mil en mil, que puede ejecutar un caso. Al que las pasa se le corta: un bucle infinito tiene que ser un
/// fallo y no una prueba colgada.
const MAX_CHECKS: u32 = 400_000;

/// Veces que se recolecta en un caso cuando se hace a todas horas.
const MAX_COLLECTIONS: u32 = 2000;

/// Memoria que puede ocupar un caso.
const MAX_MEMORY: usize = 96 << 20;

/// Cómo se ejecuta un caso.
#[derive(Default, Clone, Copy)]
pub struct Settings {
    /// El programa espera que alguien se queje de sus promesas rechazadas.
    pub reports_errors: bool,
    /// Se recolecta a todas horas, no cuando toca.
    pub always_collects: bool,
}

/// Un anfitrión que guarda lo que escriben los programas.
#[derive(Default)]
pub struct Recorder {
    settings: Settings,
    lines: RefCell<String>,
    checks: Cell<u32>,
    zone: RefCell<Option<Arc<TimeZone>>>,
}

impl Recorder {
    /// Cambia de zona horaria, que si no es la de Bogotá, si el programa empieza por `// zona: Europe/Madrid`.
    #[allow(dead_code)]
    pub fn use_zone_of(&self, source: &str) {
        let first = source.lines().next().unwrap_or_default();
        if let Some(name) = first.strip_prefix("// zona: ") {
            *self.zone.borrow_mut() = Some(TimeZone::get(name).expect("está en el sistema"));
        }
    }

    pub fn report(&self, ctx: &mut Context, error: &Value) {
        let text = error.to_std_string(ctx).unwrap_or_else(|_| "?".to_owned());
        self.write(&format!("sin capturar: {text}"));
    }

    pub fn write(&self, line: &str) {
        let mut lines = self.lines.borrow_mut();
        lines.push_str(line);
        lines.push('\n');
    }
}

impl Host for Recorder {
    fn time_zone(&self) -> Arc<TimeZone> {
        let mut zone = self.zone.borrow_mut();
        zone.get_or_insert_with(|| TimeZone::get("America/Bogota").expect("está en el sistema")).clone()
    }

    fn locale(&self) -> &str {
        "es-CO"
    }

    fn console(&self, ctx: &mut Context, _: ConsoleLevel, args: &[Value]) -> JsResult<()> {
        let line = ctx.format_log(args)?;
        self.write(&line);
        Ok(())
    }

    fn uncaught_error(&self, ctx: &mut Context, error: &Value) {
        if self.settings.reports_errors {
            self.report(ctx, error);
        }
    }

    fn unhandled_rejection(&self, ctx: &mut Context, _: &Object, reason: &Value) {
        self.uncaught_error(ctx, reason);
    }

    fn should_stop(&self, ctx: &mut Context) -> bool {
        self.checks.set(self.checks.get() + 1);
        if self.settings.always_collects && self.checks.get() < MAX_COLLECTIONS {
            // En cada salto al principio, y cada vez menos: en los programas largos, lo del final ya habrá pasado antes.
            ctx.set_checkpoint_interval(1 + self.checks.get() / 8);
            match self.checks.get() % 64 {
                0 => ctx.collect_garbage(),
                _ => ctx.collect_recent_garbage(),
            };
        }
        self.checks.get() > MAX_CHECKS
    }

    fn resolve_module(&self, ctx: &mut Context, specifier: &str, referrer: Option<&str>) -> JsResult<String> {
        let folder = referrer.map(Path::new).and_then(Path::parent).unwrap_or(Path::new(""));
        if !specifier.starts_with('.') {
            return Err(ctx.type_error(format!("Failed to resolve module specifier \"{specifier}\"")));
        }
        let path = specifier.split('/').fold(folder.to_path_buf(), |path, part| match part {
            "." => path,
            ".." => path.parent().map(Path::to_path_buf).unwrap_or_default(),
            _ => path.join(part),
        });
        Ok(path.to_string_lossy().into_owned())
    }

    fn load_module(&self, ctx: &mut Context, request: ModuleRequest) {
        let source = std::fs::read_to_string(request.url());
        let source = source.map_err(|_| ctx.error(format!("Cannot find module '{}'", request.url())));
        request.finish(ctx, source);
    }
}

/// Funciones que se ejecutan de una en una cuando no quedan microtareas, como las de `setImmediate`.
#[derive(Default)]
struct Tasks(RefCell<VecDeque<Object>>);

/// Deja una función para cuando no queden microtareas.
#[allow(dead_code)]
pub fn later(ctx: &mut Context, function: &Value) {
    if ctx.state::<Tasks>().is_none() {
        ctx.set_state(Tasks::default());
    }
    if let (Some(tasks), Some(function)) = (ctx.state::<Tasks>(), function.as_callable()) {
        tasks.0.borrow_mut().push_back(function.clone());
    }
}

/// Ejecuta un caso y devuelve lo que ha escrito.
pub fn record(settings: Settings, run: impl FnOnce(&mut Context, &Recorder)) -> String {
    let recorder = Rc::new(Recorder { settings, ..Recorder::default() });
    let mut ctx = Context::with_host(recorder.clone());
    ctx.set_frugal(settings.always_collects);
    if settings.always_collects {
        ctx.set_checkpoint_interval(1);
    }
    ctx.set_stack_size(24 << 20);
    ctx.set_memory_limit(MAX_MEMORY);
    run(&mut ctx, &recorder);
    ctx.run_jobs();
    while let Some(task) = ctx.state::<Tasks>().and_then(|tasks| tasks.0.borrow_mut().pop_front()) {
        if let Err(error) = task.call(&mut ctx, &Value::Undefined, &[]) {
            recorder.report(&mut ctx, &error);
        }
        ctx.run_jobs();
    }
    if recorder.checks.get() > MAX_CHECKS {
        recorder.write("¡cortado! No termina");
    }
    drop(ctx);
    recorder.lines.take()
}

/// Ejecuta todos los casos de una carpeta y falla si alguno no da lo esperado, salvo los que dice `diferencias.txt`.
///
/// Con la variable de entorno `CASO` solo se ejecutan los que la llevan en su ruta. Con `TIEMPOS`, además, se escribe lo que tarda cada
/// uno (hace falta `--nocapture`): entre todos tienen que caber en unos segundos.
pub fn check_bank(folder: PathBuf, run: impl Fn(&Path) -> String + Send + 'static) {
    // Los hilos de las pruebas tienen poca pila, y hay casos que la gastan a propósito: analizar miles de paréntesis unos dentro de
    // otros se lleva setenta megas.
    let thread = std::thread::Builder::new().stack_size(128 << 20).spawn(move || compare_all(&folder, &run));
    let failures = thread.expect("cabe otro hilo").join().expect("ningún caso puede abortar el motor");
    assert!(failures.is_empty(), "\n{}\n{} casos fallan", failures.join("\n"), failures.len());
}

fn compare_all(folder: &Path, run: &impl Fn(&Path) -> String) -> Vec<String> {
    let filter = std::env::var("CASO").unwrap_or_default();
    let show_times = std::env::var_os("TIEMPOS").is_some();
    let known = known_differences(folder);
    let mut failures = Vec::new();
    let memory_before = Context::new().memory_used();
    for path in find_cases(folder) {
        let name = path.strip_prefix(folder).expect("está dentro").to_string_lossy().into_owned();
        if !name.contains(&filter) {
            continue;
        }
        let expected = std::fs::read_to_string(path.with_extension("txt")).unwrap_or_default();
        let start = std::time::Instant::now();
        let actual = run(&path);
        if show_times {
            println!("{:6} ms {name}", start.elapsed().as_millis());
        }
        match (actual == expected, known.get(&name)) {
            (true, None) | (false, Some(_)) => {}
            (true, Some(_)) => failures.push(format!("{name}: ya se cumple; quítalo de diferencias.txt")),
            (false, None) => failures.push(format!("{name}\n{}", first_difference(&expected, &actual))),
        }
        // Las cadenas de un solo carácter se guardan para siempre: es lo único que puede quedar de un caso.
        if Context::new().memory_used() > memory_before + (32 << 10) {
            failures.push(format!("{name}: al cerrar su contexto ha quedado memoria sin soltar"));
            break;
        }
    }
    failures
}

fn known_differences(folder: &Path) -> BTreeMap<String, String> {
    let text = std::fs::read_to_string(folder.join("diferencias.txt")).unwrap_or_default();
    let lines = text.lines().filter(|line| !line.is_empty() && !line.starts_with('#'));
    lines.filter_map(|line| line.split_once(' ')).map(|(name, why)| (name.to_owned(), why.trim().to_owned())).collect()
}

fn first_difference(expected: &str, actual: &str) -> String {
    let (expected, actual): (Vec<&str>, Vec<&str>) = (expected.lines().collect(), actual.lines().collect());
    let at = expected.iter().zip(&actual).take_while(|(a, b)| a == b).count();
    let show = |lines: &[&str]| lines.get(at).map_or("(nada)".to_owned(), |line| line.chars().take(300).collect());
    format!("  línea {}\n    esperado {}\n    obtenido {}", at + 1, show(&expected), show(&actual))
}
