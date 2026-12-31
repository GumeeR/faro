//! Dibuja páginas en imágenes PNG, sin red ni JavaScript: `captura pagina.html salida.png [ancho alto [escala]]`.
//!
//! Con `LISTA=1` escribe además la lista de dibujo, y con `TIEMPOS=1`, lo que tarda cada paso.

#[path = "../tests/comun/mod.rs"]
mod comun;

use std::path::Path;
use std::time::Instant;

use comun::{Fonts, Loaded};
use faro_base::Size;
use faro_paint::Rasterizer;

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let fonts = Fonts::for_tests();
    let rasterizer = Rasterizer::new();
    // Varias páginas seguidas: `pagina salida ancho alto escala`, con `--` entre una y otra.
    for job in args.split(|arg| arg == "--") {
        let [page, out, rest @ ..] = job else {
            eprintln!("uso: captura pagina.html salida.png [ancho alto [escala]]");
            std::process::exit(2);
        };
        let number = |i: usize, default: f32| rest.get(i).and_then(|v| v.parse().ok()).unwrap_or(default);
        let start = Instant::now();
        let page = Loaded::open(Path::new(page), Size::new(number(0, 800.0), number(1, 600.0)), number(2, 1.0), &fonts);
        let laid_out = start.elapsed();
        let list = page.list(&fonts);
        let listed = start.elapsed();
        if std::env::var_os("LISTA").is_some() {
            for item in list.items() {
                eprintln!("{:?} {:?} {:?} {:?}", item.space, item.clip, item.bounds, item.draw);
            }
        }
        let image = page.draw(&list, &rasterizer);
        let drawn = start.elapsed();
        if std::env::var_os("TIEMPOS").is_some() {
            let items = list.items().len();
            eprintln!("maquetar {laid_out:?}, lista {:?} ({items}), dibujar {:?}", listed - laid_out, drawn - listed);
        }
        std::fs::write(out, faro_image::png::encode(&image)).expect("se puede escribir");
    }
}
