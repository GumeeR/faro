//! Lo que ve una página de una respuesta que llega poco a poco, con `fetch` y con `XMLHttpRequest`. Lo que se espera es lo que hace Chromium.

mod comun;

use std::cell::RefCell;
use std::rc::Rc;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::mpsc::channel;
use std::sync::{Arc, Mutex};

use comun::servidor::{online, serve, until};
use comun::{js, run, spacious};
use faro_base::Size;
use faro_http::Canceller;
use faro_url::Url;
use faro_web::{Answer, Network, Options, Order, Page, Reply};

/// Una red que contesta cuando se le dice y lo que se le dice.
#[derive(Clone, Default)]
struct Tap(Rc<RefCell<Vec<(Url, Canceller, Option<Reply>)>>>);

impl Network for Tap {
    fn start(&self, order: Order, reply: Reply) {
        self.0.borrow_mut().push((order.url, reply.canceller().clone(), Some(reply)));
    }
}

impl Tap {
    /// Lo que se está pidiendo, por orden.
    fn with<T>(&self, index: usize, work: impl FnOnce(&Url, &mut Option<Reply>) -> T) -> T {
        let (url, _, reply) = &mut self.0.borrow_mut()[index];
        work(url, reply)
    }

    /// Llega la cabecera.
    fn begin(&self, index: usize, length: Option<u64>) {
        self.with(index, |url, reply| {
            let answer = Answer { length, ..Answer::local(url.clone(), Some("text/x-prueba"), Vec::new()) };
            reply.as_mut().expect("sigue").begin(answer);
        });
    }

    fn more(&self, index: usize, bytes: impl AsRef<[u8]>) {
        self.with(index, |_, reply| reply.as_mut().expect("sigue").more(bytes.as_ref().to_vec()));
    }

    fn finish(&self, index: usize) {
        self.with(index, |_, reply| reply.take().expect("sigue").finish(Ok(())));
    }

    /// Se corta la conexión.
    fn fail(&self, index: usize) {
        self.with(index, |_, reply| reply.take().expect("sigue").finish(Err("se ha cortado".to_owned())));
    }

    /// Cuáles ha dejado la página.
    fn left(&self) -> String {
        self.0.borrow().iter().map(|(_, canceller, _)| if canceller.is_cancelled() { 'x' } else { '.' }).collect()
    }
}

/// Lo que usan las pruebas dentro de la página.
const TOOLS: &str = "<script>var log = []; const say = (...x) => log.push(x.join(' ')), name = (e) => (e?.name ? e.name + ': ' + e.message : String(e));
    const told = (n, p) => p.then((v) => say(n, v), (e) => say(n, 'falla', name(e)));
    const pieces = async (n, r) => { const rd = r.body.getReader(); try { for (;;) { const { done, value } = await rd.read(); if (done) break; say(n, String.fromCharCode(...value)); } say(n, 'fin'); } catch (e) { say(n, 'falla', name(e)); } };
    const ask = (set = () => {}, act = () => {}) => { const x = new XMLHttpRequest(); x.onreadystatechange = () => { say('E' + x.readyState); act(x, 'E' + x.readyState); };
      for (const k of ['progress', 'load', 'loadend', 'error', 'abort', 'timeout']) x['on' + k] = (e) => { say(k, e.loaded + '/' + e.total + (e.lengthComputable ? '' : '?'), x.status, JSON.stringify(x.responseType ? x.response : x.responseText)); act(x, k); };
      x.open('GET', '/x'); set(x); x.send(); return x; };</script>";

fn open(tap: &Tap, script: &str) -> Page {
    let url = Url::parse("https://a.test/").expect("es una dirección");
    let html = format!("<!DOCTYPE html>{TOOLS}<script>{script}</script>");
    let mut answer = Answer::local(url, Some("text/html"), html.into_bytes());
    answer.charset = Some("utf-8".into());
    let mut page = Page::open(&answer, Rc::new(tap.clone()), Options::new(Size::new(800.0, 600.0)));
    run(&mut page, 1);
    page
}

/// Lo que ha dicho la página desde la última vez, después de dejarle un milisegundo.
fn said(page: &mut Page) -> String {
    run(page, 1);
    js(page, "log.splice(0).join(' | ')")
}

/// Lo mismo, cuando no importa el orden.
fn said_all(page: &mut Page) -> Vec<String> {
    let mut lines: Vec<String> = said(page).split(" | ").map(str::to_owned).collect();
    lines.sort_unstable();
    lines
}

#[test]
fn fetch_contesta_en_cuanto_empieza() {
    spacious(|| {
        let tap = Tap::default();
        let mut page = open(
            &tap,
            "fetch('/a').then(async (r) => { say(r.status, r.bodyUsed, r.headers.get('content-type')); await pieces('a', r); say(r.bodyUsed); });",
        );
        assert_eq!(said(&mut page), "");
        tap.begin(0, None);
        assert_eq!(said(&mut page), "200 false text/x-prueba");
        tap.more(0, "uno");
        assert_eq!(said(&mut page), "a uno");
        // Lo que se junta mientras la página hace otra cosa se le da de una vez.
        tap.more(0, "dos");
        tap.more(0, "tres");
        assert_eq!(said(&mut page), "a dostres");
        tap.more(0, "cuatro");
        tap.finish(0);
        assert_eq!(said(&mut page), "a cuatro | a fin | true");
        assert_eq!(tap.left(), ".");
        comun::quiet(&page);
    });
}

#[test]
fn quien_lo_quiere_entero_espera_al_final() {
    spacious(|| {
        for (read, expected) in [
            ("r.text()", "a [1,2]"),
            ("r.json().then((v) => v.length)", "a 2"),
            ("r.arrayBuffer().then((b) => b.byteLength)", "a 5"),
            ("r.bytes().then((b) => b[1])", "a 49"),
            ("r.blob().then((b) => b.size + b.type)", "a 5text/x-prueba"),
            ("new Response(r.body).text()", "a [1,2]"),
            // Mirar el flujo sin leerlo no gasta nada.
            ("(r.body, r.text().then((t) => [t, r.body.locked, r.bodyUsed].join()))", "a [1,2],true,true"),
        ] {
            let tap = Tap::default();
            let mut page = open(&tap, &format!("fetch('/a').then((r) => told('a', {read}))"));
            tap.begin(0, Some(5));
            tap.more(0, "[1,");
            assert_eq!(said(&mut page), "", "{read}");
            tap.more(0, "2]");
            tap.finish(0);
            assert_eq!(said(&mut page), expected, "{read}");
        }
    });
}

#[test]
fn si_se_corta_falla_lo_que_faltaba_por_leer() {
    spacious(|| {
        let tap = Tap::default();
        let mut page = open(
            &tap,
            "fetch('/a').then((r) => { const k = r.clone(); told('a', r.text()); pieces('b', k); }); fetch('/b').then((r) => { window.late = r; }); told('c', fetch('/c'));",
        );
        for index in [0, 1] {
            tap.begin(index, Some(9));
            tap.more(index, "uno");
        }
        assert_eq!(said(&mut page), "b uno");
        (0..3).for_each(|index| tap.fail(index));
        let expected = [
            "a falla TypeError: Failed to fetch",
            "b falla TypeError: network error",
            "c falla TypeError: Failed to fetch",
        ];
        assert_eq!(said_all(&mut page), expected);
        // Lo que ya había llegado se pierde también.
        js(&mut page, "pieces('d', late)");
        assert_eq!(said(&mut page), "d falla TypeError: network error");
        let lines = comun::console(&page);
        assert_eq!(lines.matches("se ha cortado").count(), 3, "{lines}");
    });
}

#[test]
fn clone_reparte_lo_que_llega() {
    spacious(|| {
        let tap = Tap::default();
        let mut page = open(&tap, "fetch('/a').then((r) => { window.r = r; window.k = r.clone(); pieces('k', k); });");
        tap.begin(0, None);
        tap.more(0, "uno");
        assert_eq!(said(&mut page), "k uno");
        // A medias también se puede.
        js(&mut page, "told('m', r.clone().text())");
        tap.more(0, "dos");
        assert_eq!(said(&mut page), "k dos");
        // Mientras quede alguien, dejarlo uno no corta la descarga.
        js(&mut page, "told('c', r.clone().body.cancel().then(() => r.bodyUsed))");
        assert_eq!(said(&mut page), "c false");
        assert_eq!(tap.left(), ".");
        js(&mut page, "told('r', r.text())");
        tap.finish(0);
        assert_eq!(said_all(&mut page), ["k fin", "m unodos", "r unodos"]);
        js(&mut page, "try { r.clone(); } catch (e) { say(name(e)); }");
        assert_eq!(
            said(&mut page),
            "TypeError: Failed to execute 'clone' on 'Response': Response body is already used"
        );
    });
}

#[test]
fn dejarlo_corta_la_descarga() {
    spacious(|| {
        let tap = Tap::default();
        let mut page = open(
            &tap,
            "const c = new AbortController(), o = { signal: c.signal };
            for (const n of 'abhdefg') fetch('/' + n, o).then((r) => { window[n] = r; }, (e) => say(n, 'falla', name(e)));
            fetch('/libre').then((r) => { window.free = r; }); fetch('/nada').then((r) => { window.nothing = r; });",
        );
        // La última no llega ni a contestar.
        for index in [0, 1, 2, 3, 4, 5, 7, 8] {
            tap.begin(index, None);
            tap.more(index, "uno");
        }
        tap.finish(3);
        tap.finish(4);
        assert_eq!(said(&mut page), "");
        js(
            &mut page,
            "told('a', a.text()); pieces('b', b); told('e', e.text()); const twin = f.clone(); told('f', f.text()); pieces('t', twin);",
        );
        assert_eq!(said_all(&mut page), ["b uno", "e uno", "t uno"]);
        assert_eq!(tap.left(), ".........");
        js(&mut page, "c.abort('ya')");
        assert_eq!(said_all(&mut page), ["a falla ya", "b falla ya", "f falla ya", "g falla ya", "t falla ya"]);
        // Las que ya habían acabado no hay que cortarlas.
        assert_eq!(tap.left(), "xxx..xx..");
        // También se pierde lo que había llegado sin que nadie lo leyera, haya acabado o no.
        js(&mut page, "told('h', h.text()); told('d', d.text());");
        assert_eq!(said_all(&mut page), ["d falla ya", "h falla ya"]);
        // Sin señal, lo que corta la descarga es que nadie quiera más.
        js(&mut page, "told('l', free.body.cancel())");
        assert_eq!(said(&mut page), "l ");
        assert_eq!(tap.left(), "xxx..xxx.");
        js(
            &mut page,
            "const rd = nothing.body.getReader(); rd.read().then(() => rd.cancel()).then(() => rd.read()).then((x) => say(JSON.stringify(x)))",
        );
        assert_eq!(said(&mut page), "{\"done\":true}");
        assert_eq!(tap.left(), "xxx..xxxx");
    });
}

#[test]
fn con_una_vista_propia() {
    spacious(|| {
        let tap = Tap::default();
        let mut page = open(
            &tap,
            "fetch('/a').then(async (r) => { const rd = r.body.getReader({ mode: 'byob' }); for (;;) { const { done, value } = await rd.read(new Uint8Array(5)); say(value.length, done); if (done) break; } });",
        );
        tap.begin(0, None);
        tap.more(0, "uno");
        assert_eq!(said(&mut page), "3 false");
        tap.more(0, "seis y siete");
        assert_eq!(said(&mut page), "5 false | 5 false | 2 false");
        tap.finish(0);
        assert_eq!(said(&mut page), "0 true");
    });
}

#[test]
fn xhr_cuenta_lo_que_llega() {
    spacious(|| {
        let tap = Tap::default();
        let mut page = open(&tap, "ask();");
        assert_eq!(said(&mut page), "E1");
        tap.begin(0, Some(11));
        assert_eq!(said(&mut page), "E2");
        // Un carácter partido no se enseña hasta tenerlo entero.
        tap.more(0, b"a\xc3");
        assert_eq!(said(&mut page), "E3 | progress 2/11 200 \"a\"");
        // No avisa más que de vez en cuando.
        tap.more(0, b"\xa9\xe2");
        tap.more(0, b"\x82\xac");
        assert_eq!(said(&mut page), "");
        run(&mut page, 60);
        assert_eq!(said(&mut page), "E3 | progress 6/11 200 \"aé€\"");
        tap.more(0, "bcde");
        tap.more(0, b"\xff");
        tap.finish(0);
        // Lo que faltaba por contar se cuenta antes de acabar.
        assert_eq!(
            said(&mut page),
            "progress 11/11 200 \"aé€bcde\u{fffd}\" | E4 | load 11/11 200 \"aé€bcde\u{fffd}\" | loadend 11/11 200 \"aé€bcde\u{fffd}\""
        );
    });
}

#[test]
fn xhr_de_una_vez_y_vacia() {
    spacious(|| {
        let tap = Tap::default();
        let mut page = open(
            &tap,
            "ask(); ask(); ask((x) => { x.responseType = 'arraybuffer'; }, (x, k) => { if (k === 'load') say(x.response.byteLength, x.response === x.response); });",
        );
        said(&mut page);
        tap.begin(0, None);
        tap.more(0, "ab");
        tap.finish(0);
        assert_eq!(
            said(&mut page),
            "E2 | E3 | progress 2/0? 200 \"ab\" | E4 | load 2/0? 200 \"ab\" | loadend 2/0? 200 \"ab\""
        );
        tap.begin(1, Some(0));
        tap.finish(1);
        assert_eq!(said(&mut page), "E2 | E4 | load 0/0? 200 \"\" | loadend 0/0? 200 \"\"");
        tap.begin(2, Some(2));
        tap.more(2, "ab");
        assert_eq!(said(&mut page), "E2 | E3 | progress 2/2 200 null");
        tap.finish(2);
        assert_eq!(said(&mut page), "E4 | load 2/2 200 {} | 2 true | loadend 2/2 200 {}");
    });
}

#[test]
fn xhr_a_medias() {
    spacious(|| {
        let tap = Tap::default();
        let start = |tap: &Tap, index: usize| {
            tap.begin(index, Some(9));
            tap.more(index, "uno");
        };
        // Se corta.
        let mut page = open(&tap, "ask();");
        start(&tap, 0);
        assert_eq!(said(&mut page), "E1 | E2 | E3 | progress 3/9 200 \"uno\"");
        tap.fail(0);
        assert_eq!(said(&mut page), "E4 | error 0/0? 0 \"\" | loadend 0/0? 0 \"\"");
        // La deja la página, desde fuera o desde un aviso.
        js(&mut page, "window.x = ask();");
        start(&tap, 1);
        said(&mut page);
        js(&mut page, "x.abort(); say(x.readyState)");
        assert_eq!(said(&mut page), "E4 | abort 0/0? 0 \"\" | loadend 0/0? 0 \"\" | 0");
        js(&mut page, "ask(undefined, (x, k) => { if (k === 'E3') x.abort(); })");
        start(&tap, 2);
        assert_eq!(said(&mut page), "E1 | E2 | E3 | E4 | abort 0/0? 0 \"\" | loadend 0/0? 0 \"\"");
        // Se acaba el plazo.
        js(&mut page, "ask((x) => { x.timeout = 40; })");
        start(&tap, 3);
        assert_eq!(said(&mut page), "E1 | E2 | E3 | progress 3/9 200 \"uno\"");
        run(&mut page, 60);
        assert_eq!(said(&mut page), "E4 | timeout 0/0? 0 \"\" | loadend 0/0? 0 \"\"");
        assert_eq!(tap.left(), ".xxx");
        // Se vuelve a usar sin esperar: de la primera no se dice nada más.
        js(&mut page, "window.y = ask();");
        start(&tap, 4);
        said(&mut page);
        js(&mut page, "y.open('GET', '/y'); y.send();");
        assert_eq!(tap.left(), ".xxxx.");
        start(&tap, 5);
        tap.finish(5);
        assert_eq!(
            said(&mut page),
            "E1 | E2 | E3 | progress 3/9 200 \"uno\" | E4 | load 3/9 200 \"uno\" | loadend 3/9 200 \"uno\""
        );
    });
}

const SLOW: &str = "HTTP/1.1 200 OK\r\nContent-Type: text/plain\r\nContent-Length: 7\r\n\r\n";

/// La página no sigue hasta que recibe el primer trozo, y el servidor no manda el segundo hasta que la página sigue.
#[test]
fn llega_por_la_red_antes_de_acabar() {
    spacious(|| {
        for worker in [false, true] {
            let (go, wait) = channel();
            let (go, wait) = (Mutex::new(go), Mutex::new(wait));
            let port = serve(move |_, peer| {
                if peer.request.starts_with("GET /sigue") {
                    go.lock().expect("nadie más").send(()).expect("espera");
                    peer.send("HTTP/1.1 204 No\r\n\r\n");
                    return;
                }
                peer.send(SLOW);
                peer.send("uno");
                wait.lock().expect("nadie más").recv().expect("ha seguido");
                peer.send("dos!");
            });
            let base = format!("http://127.0.0.1:{port}");
            let work = "const r = await fetch(base + '/a'), rd = r.body.getReader(), one = await rd.read(); await fetch(base + '/sigue');
                const two = await rd.read(), end = await rd.read(); return [one.value.length, two.value.length, end.done].join();";
            let script = if worker {
                format!(
                    "const code = `const base = '{base}'; (async () => {{ {work} }})().then(postMessage)`; new Worker(URL.createObjectURL(new Blob([code]))).onmessage = (e) => {{ out = e.data; }};"
                )
            } else {
                format!("const base = '{base}'; (async () => {{ {work} }})().then((v) => {{ out = v; }});")
            };
            let mut page = online(&format!("{base}/pagina"), &format!("<script>var out = ''; {script}</script>"));
            until(&mut page, "out", "3,4,true");
        }
    });
}

#[test]
fn dejarlo_cuelga_la_conexion() {
    spacious(|| {
        let (hung, theirs) = (Arc::new(AtomicUsize::new(0)), Arc::new(AtomicUsize::new(0)));
        let (count, starts) = (hung.clone(), theirs.clone());
        let port = serve(move |_, peer| {
            // Una contesta y se queda a medias; la otra ni contesta.
            if peer.request.starts_with("GET /media") {
                peer.send(SLOW);
                peer.send("uno");
            }
            starts.fetch_add(1, Ordering::SeqCst);
            count.fetch_add(usize::from(peer.wait_close()), Ordering::SeqCst);
        });
        let base = format!("http://127.0.0.1:{port}");
        let mut page = online(
            &format!("{base}/pagina"),
            "<script>var log = [], c = new AbortController(), x = new XMLHttpRequest(); x.open('GET', '/calla'); x.send(); x.onabort = () => log.push('x');
            fetch('/media', { signal: c.signal }).then((r) => r.text()).catch((e) => log.push(e.name)); fetch('/calla', { signal: c.signal }).catch((e) => log.push(e.name));
            fetch('/media').then((r) => { window.r = r; });</script>",
        );
        let start = std::time::Instant::now();
        while theirs.load(Ordering::SeqCst) < 4 || js(&mut page, "typeof r") != "object" {
            assert!(start.elapsed().as_secs() < 8, "no llegan las peticiones");
            until(&mut page, "1", "1");
            std::thread::sleep(std::time::Duration::from_millis(5));
        }
        assert_eq!(hung.load(Ordering::SeqCst), 0);
        js(&mut page, "c.abort(); x.abort(); r.body.cancel(); 0");
        while hung.load(Ordering::SeqCst) < 4 {
            assert!(start.elapsed().as_secs() < 16, "solo ha colgado {}", hung.load(Ordering::SeqCst));
            std::thread::sleep(std::time::Duration::from_millis(5));
        }
        until(&mut page, "log.sort().join()", "AbortError,AbortError,x");
    });
}

/// Una descarga que no acaba nunca se corta cuando se va el documento que la pidió, la pueda leer él o no.
#[test]
fn irse_corta_lo_que_se_estaba_pidiendo() {
    spacious(|| {
        let (started, hung) = (Arc::new(AtomicUsize::new(0)), Arc::new(AtomicUsize::new(0)));
        let (starts, ends) = (started.clone(), hung.clone());
        let pause = || std::thread::sleep(std::time::Duration::from_millis(5));
        let port = serve(move |_, peer| {
            peer.send("HTTP/1.1 200 OK\r\nContent-Type: text/plain\r\n\r\n");
            starts.fetch_add(1, Ordering::SeqCst);
            while peer.send("más") {
                pause();
            }
            ends.fetch_add(1, Ordering::SeqCst);
        });
        let inside = format!("fetch('/a'); fetch('http://localhost:{port}/b', {{ mode: 'no-cors' }})");
        let html = format!("<iframe srcdoc=\"<script>{inside}</script>\"></iframe>");
        let mut page = online(&format!("http://127.0.0.1:{port}/pagina"), &html);
        let start = std::time::Instant::now();
        let wait_for = |page: &mut Page, what: &str, count: &AtomicUsize| {
            while count.load(Ordering::SeqCst) < 2 {
                assert!(start.elapsed().as_secs() < 8, "{what}: solo {}", count.load(Ordering::SeqCst));
                until(page, "1", "1");
                pause();
            }
        };
        wait_for(&mut page, "empiezan", &started);
        assert_eq!(hung.load(Ordering::SeqCst), 0);
        js(&mut page, "document.querySelector('iframe').remove()");
        wait_for(&mut page, "se cortan", &hung);
    });
}
