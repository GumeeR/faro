//! El banco de conformidad: programas escritos por otras manos. Véase `docs/PRUEBAS.md`.

mod comun;

use std::path::Path;

use faro_js::{Args, ConsoleLevel, Script, Value};

fn run(path: &Path) -> String {
    run_with(path, comun::Settings::default())
}

fn run_with(path: &Path, settings: comun::Settings) -> String {
    comun::record(settings, |ctx, _| {
        let global = ctx.global();
        ctx.define(&global).method("print", 1, |ctx, _, args| {
            let line = args.arg(0).to_std_string(ctx)?;
            ctx.host().console(ctx, ConsoleLevel::Log, &[Value::from(line)])?;
            Ok(Value::Undefined)
        });
        let folder = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/conformidad");
        let helpers = std::fs::read_to_string(folder.join("ayuda.js")).expect("está en el banco");
        ctx.eval(&helpers).expect("es JavaScript corriente");
        if path.extension().is_some_and(|e| e == "mjs") {
            ctx.import_module(&path.to_string_lossy());
            return;
        }
        let source = std::fs::read_to_string(path).expect("se puede leer");
        let name = path.file_name().unwrap_or_default().to_string_lossy();
        if let Err(error) = ctx.run_script(&Script { source: &source, name: &name, first_line: 1 }) {
            let log = ctx.global().get(ctx, "log").expect("lo define ayuda.js");
            let args = [Value::from("sin capturar"), error];
            if let Some(log) = log.as_callable() {
                let _ = log.call(ctx, &Value::Undefined, &args);
            }
        }
    })
}

#[test]
fn el_banco_de_conformidad_se_cumple() {
    comun::check_bank(Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/conformidad"), run);
}

/// Lo mismo sin guardar el árbol de ninguna función, y recolectando sin parar.
#[test]
fn el_banco_se_cumple_analizando_cada_funcion_dos_veces() {
    let settings = comun::Settings { always_collects: true, ..comun::Settings::default() };
    let run = move |path: &Path| run_with(path, settings);
    comun::check_bank(Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/conformidad"), run);
}
