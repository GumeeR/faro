//! Faro dice el mismo nombre en la red y a las páginas.

mod comun;

use std::rc::Rc;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use comun::*;
use faro_base::Size;
use faro_http::{Client, Served};
use faro_url::Url;
use faro_web::{Online, Options, Page};

/// Abre una página con un marco de otro sitio y un `Worker`, y devuelve los nombres distintos que se han visto en la red y los que han dicho las páginas.
fn names(address: &str) -> (Vec<String>, Vec<String>) {
    let seen = Arc::new(Mutex::new(Vec::new()));
    let noted = seen.clone();
    let client = Client::builder()
        .server(move |sighting| {
            let name = sighting.headers.get("user-agent").unwrap_or("nada").to_string();
            noted.lock().unwrap().push((sighting.url.href(), name));
            match &*sighting.url.path() {
                "/" => Served::ok("text/html", "<!doctype html><body><script>var dicho = [navigator.userAgent, 'Mozilla/' + navigator.appVersion]; const di = (e) => dicho.push(e.data); onmessage = di; new Worker('/w.js').onmessage = di;</script><iframe src=https://anuncios.es/marco></iframe><img src=https://otro.es/a.png>"),
                "/marco" => Served::ok("text/html", "<script>parent.postMessage(navigator.userAgent, '*'); fetch('https://anuncios.es/algo')</script>"),
                "/w.js" => Served::ok("text/javascript", "postMessage(navigator.userAgent); postMessage('Mozilla/' + navigator.appVersion); fetch('/desde-dentro')"),
                _ => Served::status(404),
            }
        })
        .build();
    let url = Url::parse(address).unwrap();
    let answer = Online::open(&client, url, None, None).unwrap();
    let mut page = Page::open(&answer, Rc::new(Online::new(client)), Options::new(Size::new(800.0, 600.0)));
    // Lo que se pide desde la página, desde el marco y desde el `Worker`, y lo que dicen los tres.
    let is_done = |page: &mut Page| {
        let asked = seen.lock().unwrap();
        ["/a.png", "/algo", "/desde-dentro"].iter().all(|end| asked.iter().any(|(url, _)| url.ends_with(end)))
            && page.evaluate("dicho.length").unwrap() == "5"
    };
    let start = Instant::now();
    while !is_done(&mut page) {
        assert!(start.elapsed() < Duration::from_secs(20), "{:?}", seen.lock().unwrap());
        page.advance(start.elapsed());
        std::thread::sleep(Duration::from_millis(2));
    }
    let unique = |mut all: Vec<String>| {
        all.sort();
        all.dedup();
        all
    };
    let sent = unique(seen.lock().unwrap().iter().map(|(_, name)| name.clone()).collect());
    let said = page.evaluate("dicho.join('\\n')").unwrap();
    (sent, unique(said.lines().map(str::to_string).collect()))
}

#[test]
fn el_mismo_en_todas_partes() {
    spacious(|| {
        let (sent, said) = names("https://a.test/");
        assert_eq!((sent.len(), &sent), (1, &said));
        assert!(sent[0].contains(" Chrome/"), "{}", sent[0]);
        let (sent, said) = names("https://www.ebay.es/");
        assert_eq!((sent.len(), &sent), (1, &said));
        assert!(!sent[0].contains("Chrome"), "{}", sent[0]);
    });
}
