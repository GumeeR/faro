//! Abre una página y la guarda en un PNG: `foto página salida.png [ancho alto [escala [milisegundos]]]`.
//!
//! Con la variable `GRABACION` puesta a una carpeta que no existe, guarda en ella todo lo que recibe la página. Si ya existe, no usa la red: da lo grabado y
//! simula el tiempo. Así se puede medir muchas veces exactamente la misma página.

#[path = "comun/grabacion.rs"]
mod grabacion;

use std::rc::Rc;
use std::time::{Duration, Instant};

use faro_base::Size;
use faro_gfx::Surface;
use faro_http::Client;
use faro_paint::Rasterizer;
use faro_url::Url;
use faro_web::{Offline, Online, Options, Page, STACK_SIZE, read_local};

#[global_allocator]
static MEMORY: faro_window::Memory = faro_window::Memory;

fn main() {
    faro_base::lifespan::connect(faro_window::mark_short_lived);
    let args: Vec<String> = std::env::args().skip(1).collect();
    let [page, out, rest @ ..] = &args[..] else {
        panic!("uso: foto pagina.html salida.png [ancho alto [escala [ms]]]")
    };
    let number = |i: usize, default: f32| rest.get(i).and_then(|v| v.parse().ok()).unwrap_or(default);
    let (size, scale) = (Size::new(number(0, 1024.0), number(1, 768.0)), number(2, 1.0));
    let (out, start) = (out.clone(), Instant::now());
    with_page(page, size, scale, number(3, 500.0) as u64, move |page| {
        let loaded = start.elapsed();
        let list = page.paint();
        let mut surface = Surface::new((size.width * scale) as u32, (size.height * scale) as u32);
        Rasterizer::new().draw(&list, &mut surface, scale);
        std::fs::write(&out, faro_image::png::encode(&surface.to_image())).expect("no se puede escribir");
        println!("«{}», {:?}: {loaded:?}, {:?} en total", page.title(), page.size(), start.elapsed());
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
    let body = move || {
        let options =
            Options { scale, is_live: is_remote, dark: std::env::var_os("OSCURO").is_some(), ..Options::new(size) };
        let mut start = std::time::Instant::now();
        let recording = std::env::var_os("GRABACION").map(std::path::PathBuf::from);
        let replays = is_remote && recording.as_ref().is_some_and(|folder| folder.exists());
        let mut page = if let Some(folder) = recording.as_ref().filter(|_| replays) {
            let network = grabacion::Replay::open(folder);
            let answer = network.answer("GET", &url, None).expect("la página no está grabada");
            Page::open(&answer, Rc::new(network), Options { is_live: false, ..options })
        } else if let Some(folder) = recording.filter(|_| is_remote) {
            let client = Client::new();
            let answer = Online::open(&client, url.clone(), None, None).expect("no se puede abrir");
            let network = grabacion::Record::new(folder, Online::new(client));
            network.save("GET", &url, None, &answer);
            Page::open(&answer, Rc::new(network), options)
        } else if is_remote {
            let client = Client::new();
            let answer = Online::open(&client, url, None, None).expect("no se puede abrir");
            start = std::time::Instant::now();
            Page::open(&answer, Rc::new(Online::new(client)), options)
        } else {
            Page::open(&read_local(&url).expect("no se puede leer"), Rc::new(Offline), options)
        };
        if is_remote && !replays {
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
    };
    let thread = std::thread::Builder::new().stack_size(STACK_SIZE).spawn(|| faro_window::with_own_memory(body));
    thread.expect("no hay memoria para el hilo").join().expect("la página ha fallado");
}
