//! Abre una página, ejecuta JavaScript en ella y escribe lo que resulta: `consola página 'expresión' [milisegundos
//! [más milisegundos]]`. Los segundos pasan después de ejecutarlo, por si hay que esperar a algo.

use std::rc::Rc;
use std::time::Duration;

use faro_base::Size;
use faro_http::Client;
use faro_url::Url;
use faro_web::{Offline, Online, Options, Page, STACK_SIZE, read_local};

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let [page, source, rest @ ..] = &args[..] else { panic!("uso: consola pagina.html 'expresión' [ms]") };
    let millis = rest.first().and_then(|v| v.parse().ok()).unwrap_or(500);
    let more = rest.get(1).and_then(|v| v.parse().ok()).unwrap_or(0);
    let source = source.clone();
    with_page(page, Size::new(1024.0, 768.0), 1.0, millis, move |page| {
        match page.evaluate(&source) {
            Ok(text) => println!("{text}"),
            Err(error) => println!("lanza {error}"),
        }
        let start = std::time::Instant::now();
        while start.elapsed() < Duration::from_millis(more) {
            page.advance(Duration::from_millis(millis) + start.elapsed());
            std::thread::sleep(Duration::from_millis(5));
        }
    });
}

/// Abre una página en un hilo con la pila que necesita, deja pasar el tiempo y hace algo con ella. Los archivos, sin red; las direcciones, con ella y
/// con el tiempo de verdad.
fn with_page(place: &str, size: Size, scale: f32, millis: u64, work: impl FnOnce(&mut Page) + Send + 'static) {
    let is_remote = place.contains("://");
    let url = if is_remote {
        Url::parse(place).expect("no es una dirección")
    } else {
        let path = std::path::Path::new(place).canonicalize().expect("no existe la página");
        Url::from_file_path(&path.to_string_lossy()).expect("no es una ruta")
    };
    let thread = std::thread::Builder::new().stack_size(STACK_SIZE).spawn(move || {
        let options =
            Options { scale, is_live: is_remote, dark: std::env::var_os("OSCURO").is_some(), ..Options::new(size) };
        let mut start = std::time::Instant::now();
        let mut page = if is_remote {
            let client = Client::new();
            let answer = Online::open(&client, url, None, None).expect("no se puede abrir");
            start = std::time::Instant::now();
            Page::open(&answer, Rc::new(Online::new(client)), options)
        } else {
            Page::open(&read_local(&url).expect("no se puede leer"), Rc::new(Offline), options)
        };
        // Para espiar desde el principio: lo de `ANTES` se ejecuta nada más abrir la página.
        if let Ok(source) = std::env::var("ANTES") {
            let _ = page.evaluate(&source);
        }
        if is_remote {
            while start.elapsed() < Duration::from_secs(20) {
                page.advance(start.elapsed());
                page.paint();
                if !page.is_loading() && start.elapsed() > Duration::from_millis(millis) {
                    break;
                }
                std::thread::sleep(Duration::from_millis(5));
            }
        } else {
            page.run_until(Duration::from_millis(millis));
        }
        work(&mut page);
        for line in page.take_console() {
            eprintln!("[{:?}] {}", line.level, line.text);
        }
    });
    thread.expect("no hay memoria para el hilo").join().expect("la página ha fallado");
}
