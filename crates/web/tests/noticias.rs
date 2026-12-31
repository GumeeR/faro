//! `EventSource`, contra un servidor de verdad en este mismo equipo.

mod comun;

use std::sync::{Arc, Mutex};
use std::time::Duration;

use comun::servidor::*;
use comun::*;

const OK: &str =
    "HTTP/1.1 200 OK\r\nContent-Type: text/event-stream; charset=utf-8\r\nAccess-Control-Allow-Origin: *\r\n\r\n";

fn listen(port: u16, more: &str) -> String {
    format!(
        "<script>var log = []; const es = new EventSource('http://127.0.0.1:{port}/noticias'{more}); es.onopen = (e) => log.push('open' + es.readyState);
        es.onmessage = (e) => log.push(`${{e.data}}/${{e.lastEventId}}/${{e.origin === new URL(es.url).origin}}`); es.addEventListener('otro', (e) => log.push(e.type + '=' + e.data)); es.onerror = () => log.push('error' + es.readyState);</script>"
    )
}

#[test]
fn noticias_y_reconexion() {
    spacious(|| {
        let seen = Arc::new(Mutex::new(Vec::new()));
        let theirs = seen.clone();
        let port = serve(move |number, peer| {
            let last = peer.header("last-event-id").map(str::to_owned);
            assert_eq!(peer.header("accept"), Some("text/event-stream"));
            assert_eq!(peer.header("cache-control"), Some("no-cache"));
            theirs.lock().expect("nadie más").push(last.unwrap_or_default());
            peer.send(OK);
            if number == 0 {
                // Partido por cualquier sitio, también en medio de una letra.
                for part in [
                    "\u{feff}: hola\nretry: 20\nid: 4ñ".as_bytes(),
                    b"\ndata: a\xc3",
                    b"\xb1o\r",
                    b"\ndata: dos\r\n\r",
                    b"\nevent: otro\ndata\n\ndata: sin acabar\n",
                ] {
                    peer.send(part);
                    std::thread::sleep(Duration::from_millis(3));
                }
            } else {
                peer.send(format!("data: vuelta {number}\n\n"));
                if number == 2 {
                    peer.wait_close();
                }
            }
        });
        // Es de otro origen: hace falta permiso, pero no preguntar antes por `Last-Event-ID`.
        let mut page = online("http://a.test/", &listen(port, ""));
        check(
            &mut page,
            &[(
                "[es.readyState, es.withCredentials, EventSource.CLOSED, String(es)].join()",
                "0,false,2,[object EventSource]",
            )],
        );
        until(
            &mut page,
            "log.join('|')",
            "open1|año\ndos/4ñ/true|otro=|error0|open1|vuelta 1/4ñ/true|error0|open1|vuelta 2/4ñ/true",
        );
        check(&mut page, &[("es.close(); es.readyState", "2")]);
        // La cabecera lleva los octetos de UTF-8, que es como va en la norma.
        assert_eq!(*seen.lock().expect("nadie más"), ["", "4\u{c3}\u{b1}", "4\u{c3}\u{b1}"]);
        run(&mut page, 200);
        check(&mut page, &[("log.length", "9")]);
        quiet(&page);
    });
}

#[test]
fn lo_que_no_tiene_arreglo() {
    spacious(|| {
        let cases = [
            ("un 404", OK.replace("200 OK", "404 No"), "error2"),
            ("un 204", "HTTP/1.1 204 No\r\nAccess-Control-Allow-Origin: *\r\n\r\n".into(), "error2"),
            ("otro tipo", OK.replace("event-stream", "plain"), "error2"),
            ("sin permiso", OK.replace("Allow-Origin", "Otra-Cosa"), "error2"),
            ("comodín con cookies", OK.into(), "error2"),
        ];
        for (name, answer, expected) in cases {
            let port = serve(move |_, peer| {
                peer.send(format!("{answer}data: secreto\n\n"));
                peer.wait_close();
            });
            let more = if name == "comodín con cookies" { ", { withCredentials: true }" } else { "" };
            let mut page = online("http://a.test/", &listen(port, more));
            until(&mut page, "log.join()", expected);
            run(&mut page, 5000);
            assert_eq!(js(&mut page, "log.join()"), expected, "{name}: no se vuelve a intentar");
        }
        // Nada inseguro desde una página segura.
        let mut page = online(
            "https://a.test/",
            "<script>var log = []; const es = new EventSource('http://203.0.113.1/'); es.onerror = () => log.push(es.readyState)</script>",
        );
        until(&mut page, "log.join()", "2");
        check(
            &mut page,
            &[(
                "try { new EventSource('http://[') } catch (e) { e.name + ': ' + e.message }",
                "SyntaxError: Failed to construct 'EventSource': Cannot open an EventSource to 'http://['. The URL is invalid.",
            )],
        );
    });
}

/// Un servidor que no para de hablar tiene que esperar a que se le escuche, y uno que no acaba nunca una línea se corta.
#[test]
fn sin_fin() {
    use std::sync::atomic::{AtomicUsize, Ordering::SeqCst};
    spacious(|| {
        let sent = Arc::new(AtomicUsize::new(0));
        let theirs = sent.clone();
        let port = serve(move |number, peer| {
            peer.send(OK);
            if number > 0 {
                return;
            }
            let chunk = format!("data: {}\n\n", "x".repeat(1 << 20));
            while theirs.load(SeqCst) < 100 && peer.send(&chunk) {
                theirs.fetch_add(1, SeqCst);
            }
        });
        let mut page = online("http://a.test/", &listen(port, ""));
        std::thread::sleep(Duration::from_millis(600));
        assert!(sent.load(SeqCst) < 60, "{sent:?} megas sin que nadie los recoja");
        check(&mut page, &[("es.close()", "undefined")]);
        drop(page);
        let port = serve(|_, peer| {
            peer.send(OK);
            while peer.send([b'x'; 1 << 16]) {}
        });
        let mut page = online("http://a.test/", &listen(port, ""));
        until(&mut page, "log.join()", "open1,error2");
        assert!(console(&page).contains("demasiado grande"));
    });
}
