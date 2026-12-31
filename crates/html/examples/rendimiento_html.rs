//! Cuánto tarda cada parte con una página grande, que se escribe sola.
//!
//! ```text
//! cargo run --release -p faro-html --example rendimiento_html
//! ```

use std::hint::black_box;
use std::time::Instant;

use faro_dom::{Document, names};
use faro_html::encoding::decode_page;
use faro_html::{Options, Parser, Step, parse_document, serialize, serialize_xml};

/// Una página que se parece a un artículo de enciclopedia: párrafos con enlaces, tablas, listas, SVG y algún guion.
fn page(sections: usize) -> String {
    let mut html =
        String::from("<!DOCTYPE html><html lang=es><head><meta charset=utf-8><title>Faros</title></head><body>");
    for i in 0..sections {
        html.push_str(&format!(
            "<h2 id=\"s{i}\" class=\"titulo grande\">Sección {i}</h2>\n<p>La torre mide <b>{i}&nbsp;m</b> y se ve desde \
             <a href=\"/wiki/Mar_{i}?a=1&amp;b=2\" title=\"Mar número {i}\" class=\"enlace interno\">el mar</a>, donde los barcos la usan \
             como guía cuando no hay luna ni estrellas con las que orientarse.<sup>[<a href=\"#n{i}\">{i}</a>]</sup>\n\
             <table class=\"datos\"><tr><th>Año<th>Altura<tr><td>18{i:02}<td>{i},5<tr><td colspan=2>Reconstruido</table>\n\
             <ul><li>Uno<li><i>Dos</i><li>Tres &mdash; «cuatro»</ul>\n\
             <svg viewBox=\"0 0 16 16\"><path d=\"M0 0L16 16M16 0L0 16\" fill=\"none\"/></svg>\n\
             <script>window.datos = [{i}, \"<b>\", 1 < 2];</script>\n"
        ));
    }
    html.push_str("</body></html>");
    html
}

/// La mejor de cinco veces, en segundos.
fn best(mut work: impl FnMut()) -> f64 {
    let run = |_| {
        let start = Instant::now();
        work();
        start.elapsed().as_secs_f64()
    };
    (0..5).map(run).fold(f64::INFINITY, f64::min)
}

fn main() {
    let html = page(5000);
    let megabytes = html.len() as f64 / 1e6;
    let doc = parse_document(&html, Options::default());
    let body = doc.body(doc.root()).expect("todo documento tiene cuerpo");
    println!("página de {megabytes:.1} MB, {} nodos", doc.len());

    let speed =
        |what: &str, seconds: f64| println!("{what:<28} {:7.1} ms {:7.0} MB/s", seconds * 1e3, megabytes / seconds);
    speed("decodificar UTF-8", best(|| drop(black_box(decode_page(html.as_bytes(), None)))));
    speed("analizar", best(|| drop(black_box(parse_document(&html, Options::default())))));
    speed(
        "analizar en trozos de 16 KB",
        best(|| {
            let mut doc = Document::new();
            let mut parser = Parser::new(doc.root(), Options::default());
            let mut rest = html.as_str();
            while !rest.is_empty() {
                let (piece, after) = rest.split_at(rest.floor_char_boundary(16384));
                parser.feed(piece);
                while let Step::Script(_) = parser.step(&mut doc) {}
                rest = after;
            }
            parser.close();
            while parser.step(&mut doc) != Step::Finished {}
            black_box(doc);
        }),
    );
    speed("escribir HTML", best(|| drop(black_box(serialize(&doc, body)))));
    speed("escribir XML", best(|| drop(black_box(serialize_xml(&doc, body)))));

    let nodes = 100_000;
    let seconds = best(|| {
        let mut doc = Document::new();
        let list = doc.create_element(names::UL);
        doc.append_child(doc.root(), list).expect("cabe");
        for _ in 0..nodes / 2 {
            let item = doc.create_element(names::LI);
            doc.append_child(list, item).expect("cabe");
            let text = doc.create_text("elemento");
            doc.append_child(item, text).expect("cabe");
        }
        black_box(doc);
    });
    println!("crear y colocar {nodes} nodos   {:7.1} ms", seconds * 1e3);
}
