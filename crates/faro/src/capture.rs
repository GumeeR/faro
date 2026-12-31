//! Faro sin ventana: capturas, texto, HTML y JavaScript desde la línea de órdenes.

use std::rc::Rc;
use std::time::{Duration, Instant};

use faro_base::Size;
use faro_dom::names;
use faro_gfx::Surface;
use faro_http::Client;
use faro_paint::Rasterizer;
use faro_web::{Online, Options, Page, STACK_SIZE};

use crate::Arguments;
use crate::text::address;

/// Lo más que se espera a que una página termine de cargar.
const MAX_WAIT: Duration = Duration::from_secs(30);
/// Lo más alta que puede ser una captura, en píxeles.
const MAX_HEIGHT: f32 = 16_384.0;

/// Hace lo que se haya pedido en un hilo con pila de sobra.
pub(crate) fn run(args: &Arguments) -> Result<(), String> {
    std::thread::scope(|scope| {
        let work = std::thread::Builder::new().stack_size(STACK_SIZE).spawn_scoped(scope, || obey(args));
        let work = work.map_err(|error| format!("no hay memoria para la página: {error}"))?;
        work.join().unwrap_or_else(|_| Err("el motor ha fallado con esta página".to_owned()))
    })
}

fn obey(args: &Arguments) -> Result<(), String> {
    let words: Vec<&str> = args.words.iter().map(String::as_str).collect();
    match words[..] {
        ["captura", place, out] => {
            let (mut page, size, scale) = open(place, args)?;
            capture(&mut page, size, scale, args.is_whole, out)
        }
        ["texto", place] => {
            let (mut page, ..) = open(place, args)?;
            println!("{}", page.evaluate("document.body ? document.body.innerText : ''")?);
            Ok(())
        }
        ["dom", place] => {
            let (page, ..) = open(place, args)?;
            println!("{}", page.read(|d| faro_html::serialize(d, d.root())));
            Ok(())
        }
        ["js", place, code] => {
            let (mut page, ..) = open(place, args)?;
            println!("{}", page.evaluate(code)?);
            Ok(())
        }
        [order, ..] => Err(format!("a «{order}» le faltan o le sobran datos; prueba con --ayuda")),
        [] => Ok(()),
    }
}

/// Abre una página y espera a que esté entera.
fn open(place: &str, args: &Arguments) -> Result<(Page, Size, f32), String> {
    let size = Size::new(args.width.unwrap_or(1280.0), args.height.unwrap_or(800.0));
    let scale = args.scale.unwrap_or(1.0);
    let client = Client::new();
    let url = address(place);
    let answer =
        Online::open(&client, url.clone(), None, None).map_err(|error| format!("no se puede abrir {url}: {error}"))?;
    let options = Options { scale, dark: args.is_dark, ..Options::new(size) };
    let mut page = Page::open(&answer, Rc::new(Online::new(client)), options);
    let start = Instant::now();
    let extra = Duration::from_millis(args.wait.unwrap_or(500));
    let mut quiet = None;
    while start.elapsed() < MAX_WAIT {
        page.advance(start.elapsed());
        // Al dibujarla se descubre lo que falta por pedir.
        page.paint();
        if page.is_loading() {
            quiet = None;
        } else if quiet.get_or_insert_with(Instant::now).elapsed() >= extra {
            break;
        }
        std::thread::sleep(Duration::from_millis(5));
    }
    for line in page.take_console() {
        eprintln!("{}", line.text);
    }
    let has_body = page.read(|d| d.descendants(d.root()).any(|n| d.is_html(n, &names::BODY)));
    if has_body { Ok((page, size, scale)) } else { Err(format!("{url} no tiene nada que enseñar")) }
}

fn capture(page: &mut Page, size: Size, scale: f32, is_whole: bool, out: &str) -> Result<(), String> {
    let mut size = size;
    if is_whole {
        size.height = page.size().height.max(size.height).min(MAX_HEIGHT / scale);
        page.resize(size, scale);
        // Con la ventana más alta pueden hacer falta más imágenes.
        let start = Instant::now();
        while start.elapsed() < Duration::from_secs(10) {
            page.advance(MAX_WAIT + start.elapsed());
            page.paint();
            if !page.is_loading() && start.elapsed() > Duration::from_millis(100) {
                break;
            }
            std::thread::sleep(Duration::from_millis(5));
        }
    }
    let list = page.paint();
    let pixels = |v: f32| (v * scale).round().max(1.0) as u32;
    let mut surface =
        Surface::try_new(pixels(size.width), pixels(size.height)).ok_or("la imagen es demasiado grande")?;
    Rasterizer::new().draw(&list, &mut surface, scale);
    std::fs::write(out, faro_image::png::encode(&surface.to_image()))
        .map_err(|error| format!("no se puede escribir {out}: {error}"))
}
