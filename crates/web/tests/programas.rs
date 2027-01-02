//! Pasa los programas de `tests/programas` y compara lo que apuntan con lo que apuntó Chromium.
//!
//! Con `PROGRAMAS=sombra` solo los que tienen eso en la ruta. Las respuestas se generan con
//! `node herramientas/oraculo.mjs dorar registro crates/web/tests/programas`. Lo que salga por la consola también cuenta como apuntado, salvo que la página
//! diga `<!-- avisa -->`.

use std::fmt::Write as _;
use std::path::{Path, PathBuf};
use std::rc::Rc;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering::Relaxed};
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

/// Adelanta el reloj como lo haría una ventana que mueve ella lo que se anima solo: escribe otro rollo cada vez que hace falta, y si llega algo no espera.
fn show_until(page: &mut Page, has_news: &AtomicBool, now: &mut Duration, end: Duration) {
    loop {
        let next = if has_news.swap(false, Relaxed) { Some(*now) } else { page.next_wakeup() };
        let Some(next) = next.filter(|next| *next <= end) else { break };
        *now = next.max(*now + Duration::from_micros(50));
        page.advance(*now);
        if page.needs_roll() {
            page.roll(1000.0);
        }
    }
    *now = end.max(*now);
    page.advance(*now);
}

const AVISA: &[u8] = b"<!-- avisa -->";

/// Cómo se pasan los programas.
#[derive(Clone, Copy, PartialEq)]
enum Way {
    Plain,
    /// Mientras los enseña una ventana.
    Shown,
    /// Soltando cada poco todo lo que no usa nadie: lo que se suelte de más se nota en lo que apuntan.
    Cleaned,
    /// Lo mismo mirando solo lo reciente, y todo de vez en cuando: así hay cosas de las dos edades.
    Recent,
}

/// Lo que apunta un programa, y lo que haya salido por la consola.
fn run(path: PathBuf, way: Way) -> String {
    let work = move || {
        let url = Url::from_file_path(&path.to_string_lossy()).expect("es una ruta");
        let answer = read_local(&url).expect("se lee");
        let size = Size::new(800.0, 600.0);
        let has_news = Arc::new(AtomicBool::new(false));
        let bell = has_news.clone();
        let wake = Arc::new(move || bell.store(true, Relaxed));
        let options = Options { moves_alone: way == Way::Shown, full_screen: true, wake, ..Options::new(size) };
        let (mut page, mut now) = (Page::open(&answer, Rc::new(Offline), options), Duration::from_millis(50));
        let mut wait = |page: &mut Page, until| {
            if way == Way::Shown { show_until(page, &has_news, &mut now, until) } else { page.run_until(until) }
        };
        page.run_until(Duration::from_millis(50));
        page.evaluate("registro.terminado().then((text) => { registro.final = text; }); 0").expect("carga el registro");
        for step in 1..=60 {
            wait(&mut page, Duration::from_millis(step * 100));
            match way {
                Way::Cleaned => page.clean(),
                Way::Recent if step % 4 == 0 => page.clean(),
                Way::Recent => page.clean_recent(),
                Way::Plain | Way::Shown => {}
            }
            if page.evaluate("'final' in registro ? 'sí' : ''").as_deref() == Ok("sí") {
                break;
            }
        }
        let mut out = page.evaluate("registro.final ?? registro.texto() + '\\n(no termina)'").unwrap_or_else(|e| e);
        let may_warn = answer.body.windows(AVISA.len()).any(|part| part == AVISA);
        for line in page.take_console().into_iter().filter(|_| !may_warn) {
            let _ = write!(out, "\n[{:?}] {}", line.level, line.text);
        }
        out
    };
    let thread = std::thread::Builder::new().stack_size(STACK_SIZE).spawn(work).expect("hay memoria");
    thread.join().unwrap_or_else(|_| "la página ha fallado".to_owned())
}

#[test]
fn los_programas_apuntan_lo_mismo_que_en_chromium() {
    compare(Way::Plain);
}

#[test]
fn y_tambien_si_las_animaciones_las_mueve_la_ventana() {
    compare(Way::Shown);
}

#[test]
fn y_tambien_si_se_suelta_todo_lo_que_no_usa_nadie() {
    compare(Way::Cleaned);
}

#[test]
fn y_tambien_si_se_suelta_lo_reciente() {
    compare(Way::Recent);
}

fn compare(way: Way) {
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
        let ours = run(path, way);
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
