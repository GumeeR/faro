//! Pasa los programas de `tests/programas` y compara lo que apuntan con lo que apuntó Chromium.
//!
//! Con `PROGRAMAS=sombra` solo los que tienen eso en la ruta. Las respuestas se generan con
//! `node herramientas/oraculo.mjs dorar registro crates/web/tests/programas`.

use std::fmt::Write as _;
use std::path::{Path, PathBuf};
use std::rc::Rc;
use std::time::Duration;

use faro_base::Size;
use faro_url::Url;
use faro_web::{Offline, Options, Page, STACK_SIZE, read_local};

fn programs(dir: &Path, out: &mut Vec<PathBuf>) {
    let mut entries: Vec<PathBuf> = std::fs::read_dir(dir).into_iter().flatten().flatten().map(|e| e.path()).collect();
    entries.sort();
    for path in entries {
        if path.is_dir() {
            programs(&path, out);
        } else if path.extension().is_some_and(|e| e == "html") {
            out.push(path);
        }
    }
}

/// Lo que apunta un programa, y lo que haya salido por la consola.
fn run(path: PathBuf) -> String {
    let work = move || {
        let url = Url::from_file_path(&path.to_string_lossy()).expect("es una ruta");
        let answer = read_local(&url).expect("se lee");
        let mut page = Page::open(&answer, Rc::new(Offline), Options::new(Size::new(800.0, 600.0)));
        page.run_until(Duration::from_millis(50));
        page.evaluate("registro.terminado().then((text) => { registro.final = text; }); 0").expect("carga el registro");
        for step in 1..=60 {
            page.run_until(Duration::from_millis(step * 100));
            if page.evaluate("'final' in registro ? 'sí' : ''").as_deref() == Ok("sí") {
                break;
            }
        }
        let mut out = page.evaluate("registro.final ?? registro.texto() + '\\n(no termina)'").unwrap_or_else(|e| e);
        for line in page.take_console() {
            let _ = write!(out, "\n[{:?}] {}", line.level, line.text);
        }
        out
    };
    let thread = std::thread::Builder::new().stack_size(STACK_SIZE).spawn(work).expect("hay memoria");
    thread.join().unwrap_or_else(|_| "la página ha fallado".to_owned())
}

#[test]
fn los_programas_apuntan_lo_mismo_que_en_chromium() {
    let dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/programas");
    let filter = std::env::var("PROGRAMAS").ok();
    let mut all = Vec::new();
    programs(&dir, &mut all);
    let mut report = String::new();
    for path in all {
        let name = path.strip_prefix(&dir).unwrap_or(&path).display().to_string();
        if filter.as_ref().is_some_and(|f| !name.contains(f.as_str())) {
            continue;
        }
        let golden = std::fs::read_to_string(path.with_extension("txt")).expect("falta su respuesta: hay que dorarlo");
        let ours = run(path);
        let (mut expected, mut found) = (golden.trim_end().lines(), ours.trim_end().lines());
        loop {
            match (expected.next(), found.next()) {
                (None, None) => break,
                (a, b) if a == b => {}
                (a, b) => {
                    let _ =
                        writeln!(report, "{name}:\n  Chromium: {}\n  Faro:     {}", a.unwrap_or("·"), b.unwrap_or("·"));
                }
            }
        }
    }
    assert!(report.is_empty(), "\n{report}");
}
