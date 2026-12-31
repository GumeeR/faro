//! Programas propios comparados con lo que escribe Node. Los `.txt` los genera `herramientas/js-casos.mjs`.
//!
//! La variable de entorno `BANCO` lleva a otra carpeta. La usa `herramientas/js-mutantes.mjs`.

mod comun;

use std::path::{Path, PathBuf};
use std::sync::Mutex;

use comun::Settings;

use faro_js::{Args, Context, Script, Value};

/// Lo que da Node además del lenguaje y usan algunos programas.
fn install_extras(ctx: &mut Context) {
    let global = ctx.global();
    ctx.define(&global)
        .method("gc", 0, |ctx, _, _| {
            ctx.collect_garbage();
            Ok(Value::Undefined)
        })
        .method("setImmediate", 1, |ctx, _, args| {
            comun::later(ctx, args.arg(0));
            Ok(Value::Undefined)
        });
}

/// Un `.js` se ejecuta como un guion y un `.mjs` como un módulo.
fn run(path: &Path, always_collects: bool) -> String {
    let output = comun::record(Settings { reports_errors: true, always_collects }, |ctx, recorder| {
        install_extras(ctx);
        if path.extension().is_some_and(|e| e == "mjs") {
            ctx.import_module(&path.to_string_lossy());
            return;
        }
        let source = std::fs::read_to_string(path).expect("se puede leer");
        recorder.use_zone_of(&source);
        let name = path.file_name().unwrap_or_default().to_string_lossy();
        if let Err(error) = ctx.run_script(&Script { source: &source, name: &name, first_line: 1 }) {
            recorder.report(ctx, &error);
        }
    });
    // Las trazas de los módulos llevan su dirección entera, que en cada equipo es otra.
    output.replace(&format!("{}/", path.with_file_name("").to_string_lossy().trim_end_matches('/')), "")
}

fn bank() -> PathBuf {
    let own = || Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/casos");
    std::env::var_os("BANCO").map_or_else(own, PathBuf::from)
}

/// Las dos pruebas van una detrás de otra: algunos casos gastan mucha memoria a propósito, y a la vez se juntarían.
static TURN: Mutex<()> = Mutex::new(());

fn check(always_collects: bool) {
    // Si la otra ha fallado, esta tiene que decir lo suyo igual.
    let _turn = TURN.lock().unwrap_or_else(|poisoned| poisoned.into_inner());
    if always_collects {
        comun::check_bank(bank(), |path| run(path, true));
    } else {
        comun::check_bank(bank(), |path| run(path, false));
    }
}

#[test]
fn los_programas_escriben_lo_mismo_que_en_node() {
    check(false);
}

/// Un recolector que se equivoca solo se nota si pasa justo cuando no debe.
#[test]
fn y_tambien_recolectando_a_cada_paso() {
    check(true);
}
