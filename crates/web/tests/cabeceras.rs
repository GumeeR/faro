//! Las cabeceras que pone una página llegan al servidor como en los demás navegadores.

mod comun;

use std::rc::Rc;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use comun::servidor::until;
use comun::*;
use faro_base::Size;
use faro_http::{Client, Served};
use faro_url::Url;
use faro_web::{Answer, Online, Options, Page};

/// Con cada cabecera que no puede poner la página hay que hacer como si no la hubiera puesto: ni llega, ni hay que pedirle permiso al otro servidor por ella.
/// Hay webs, como weather.com, que lo hacen en todas sus peticiones.
#[test]
fn las_que_no_puede_poner_no_cuentan() {
    spacious(|| {
        let log: Arc<Mutex<Vec<String>>> = Arc::default();
        let theirs = log.clone();
        let client = Client::builder().server(move |request| {
            let all = request.headers.iter().filter(|(name, _)| !name.to_ascii_lowercase().starts_with("sec-"));
            let mine = all.filter(|(name, value)| value.contains("mía") || name.eq_ignore_ascii_case("content-type"));
            let mine: Vec<String> = mine.map(|(name, value)| format!("{}={value}", name.to_lowercase())).collect();
            theirs.lock().unwrap().push(format!("{} {} {}", request.method, request.url.path(), mine.join(" ")));
            let mut answer = Served::ok("text/plain", "bien");
            answer.headers.set("Access-Control-Allow-Origin", "*");
            answer
        });
        let html = "<!DOCTYPE html><script>
            const r = {}, NO = { 'Accept-Encoding': 'mía', 'User-Agent': 'mía', Cookie: 'mía', Origin: 'mía', 'Sec-Fetch-Mode': 'mía', Connection: 'mía' };
            const say = (n, p) => p.then((a) => a.text(), (e) => String(e)).then((t) => (r[n] = t));
            say('fetch', fetch('https://b.test/fetch', { headers: NO }));
            say('simple', fetch('https://b.test/simple', { mode: 'no-cors', method: 'POST', body: new Blob(['a'], { type: 'application/json' }), headers: { 'X-Mia': 'mía', Accept: 'mía' } }));
            say('con otra', fetch('https://b.test/otra', { headers: { ...NO, 'X-Mia': 'mía' } }));
            const x = new XMLHttpRequest; x.open('GET', 'https://b.test/xhr'); for (const n in NO) x.setRequestHeader(n, NO[n]); x.onloadend = () => (r.xhr = x.responseText); x.send();
            say('propia', fetch('/propia', { headers: { ...NO, 'X-Mia': 'mía', 'x-mia': 'mía también' } }));
            </script>";
        let url = Url::parse("https://a.test/").expect("es una dirección");
        let mut answer = Answer::local(url, Some("text/html"), html.as_bytes().to_vec());
        answer.charset = Some("utf-8".into());
        let online = Rc::new(Online::new(client.build()));
        let mut page = Page::open(&answer, online, Options::new(Size::new(800.0, 600.0)));
        page.advance(Duration::ZERO);
        until(&mut page, "Object.keys(r).length", "5");
        let seen = page.evaluate("JSON.stringify(Object.entries(r).sort())").expect("se ejecuta");
        assert_eq!(
            seen,
            r#"[["con otra","TypeError: Failed to fetch"],["fetch","bien"],["propia","bien"],["simple",""],["xhr","bien"]]"#
        );
        let mut log = log.lock().unwrap().clone();
        log.sort();
        assert_eq!(
            log,
            [
                "GET /fetch ",
                "GET /propia x-mia=mía, mía también",
                "GET /xhr ",
                "OPTIONS /otra ",
                "POST /simple accept=mía",
            ]
        );
    });
}
