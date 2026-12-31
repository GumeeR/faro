//! `WebSocket`, contra un servidor de verdad en este mismo equipo.

mod comun;

use comun::servidor::*;
use comun::*;

/// Elige el primer subprotocolo de los que se ofrecen.
const ONE: &str = "Sec-WebSocket-Protocol: uno\r\n";

/// Un guion que abre un WebSocket y apunta todo lo que le pasa.
fn listen(port: u16, more: &str) -> String {
    format!(
        "<script>var log = []; const ws = new WebSocket('ws://127.0.0.1:{port}/ruta?q', ['uno', 'dos']); ws.binaryType = 'arraybuffer';
        ws.onopen = () => log.push('open ' + ws.protocol + ws.readyState); ws.onmessage = (e) => log.push(e.data instanceof ArrayBuffer ? 'b' + new Uint8Array(e.data).slice(0, 3) + '/' + e.data.byteLength : e.data instanceof Blob ? 'blob' + e.data.size : e.data.length > 50 ? 't' + e.data.length : e.data);
        ws.onerror = (e) => log.push(e.type); ws.onclose = (e) => log.push(['close', e.code, e.reason, e.wasClean, ws.readyState].join(' ')); {more}</script>"
    )
}

#[test]
fn conversacion() {
    spacious(|| {
        let port = serve(|_, peer| {
            assert!(peer.request.starts_with("GET /ruta?q HTTP/1.1\r\n"));
            assert_eq!(
                (peer.header("origin"), peer.header("sec-websocket-protocol")),
                (Some("http://a.test"), Some("uno, dos"))
            );
            peer.accept("Sec-WebSocket-Protocol: dos\r\n");
            assert_eq!(peer.frame(), Some((0x81, "año \u{fffd}".into())));
            assert_eq!(peer.frame(), Some((0x82, vec![1, 2])));
            assert_eq!(peer.frame(), Some((0x82, vec![2])));
            assert_eq!(peer.frame(), Some((0x82, b"blob".to_vec())));
            // Un mensaje en trozos, con un `ping` en medio.
            peer.send([frame(1, "a\u{f1}".as_bytes()), frame(0x89, b"?"), frame(0, b"o"), frame(0x80, b"")].concat());
            assert_eq!(peer.frame(), Some((0x8a, b"?".to_vec())));
            peer.send(frame(0x82, &[7; 70_000]));
            peer.send(frame(0x82, &[]));
            assert_eq!(peer.frame(), Some((0x81, b"blob".to_vec())));
            peer.send(frame(0x82, &[9; 200]));
            assert_eq!(peer.frame(), Some((0x88, b"\x0f\xa0hasta luego".to_vec())));
            peer.send(frame(0x88, b"\x0f\xa0vale"));
        });
        let mut page = online("http://a.test/", &listen(port, ""));
        check(&mut page, &[("[ws.readyState, ws.bufferedAmount, ws.protocol].join()", "0,0,")]);
        until(&mut page, "log.join('|')", "open dos1");
        check(
            &mut page,
            &[(
                "const u = new Uint8Array([1, 2]); ws.send('año \\ud800'); ws.send(u.buffer); ws.send(u.subarray(1)); ws.send(new Blob(['blob'])); [ws.bufferedAmount <= 15, ws.readyState].join()",
                "true,1",
            )],
        );
        until(&mut page, "log.slice(1).join('|')", "año|b7,7,7/70000|b/0");
        until(&mut page, "ws.bufferedAmount", "0");
        check(&mut page, &[("ws.binaryType = 'blob'; ws.send('blob')", "undefined")]);
        until(&mut page, "log.at(-1)", "blob200");
        check(&mut page, &[("ws.close(4000, 'hasta luego'); ws.close(); ws.readyState", "2")]);
        until(&mut page, "log.at(-1)", "close 4000 vale true 3");
        check(&mut page, &[("ws.send('tarde'); [ws.bufferedAmount, log.includes('error')].join()", "5,false")]);
    });
}

/// Todo lo que un servidor puede hacer mal acaba en un `error` y un cierre, y nada más.
#[test]
fn servidores_hostiles() {
    spacious(|| {
        let cases: [(&str, fn(&mut Peer), &str); 13] = [
            ("cuelga sin contestar", |_| {}, "error|close 1006  false 3"),
            (
                "contesta otra cosa",
                |p| assert!(p.send("HTTP/1.1 200 OK\r\nContent-Length: 0\r\n\r\n")),
                "error|close 1006  false 3",
            ),
            (
                "miente en la clave",
                |p| {
                    assert!(p.send("HTTP/1.1 101 X\r\nUpgrade: websocket\r\nConnection: Upgrade\r\nSec-WebSocket-Accept: AAAA\r\n\r\n"))
                },
                "error|close 1006  false 3",
            ),
            (
                "un subprotocolo que nadie ha pedido",
                |p| p.accept("Sec-WebSocket-Protocol: tres\r\n"),
                "error|close 1006  false 3",
            ),
            (
                "dice que manda ocho exaoctetos",
                |p| {
                    p.accept(ONE);
                    p.send(b"\x82\x7f\x7f\xff\xff\xff\xff\xff\xff\xffhola");
                    p.wait_close();
                },
                "open uno1|error|close 1006  false 3",
            ),
            (
                "una longitud negativa",
                |p| {
                    p.accept(ONE);
                    p.send(b"\x82\x7f\xff\xff\xff\xff\xff\xff\xff\xff");
                    p.wait_close();
                },
                "open uno1|error|close 1006  false 3",
            ),
            (
                "texto roto",
                |p| {
                    p.accept(ONE);
                    p.send(frame(0x81, b"bien"));
                    p.send(frame(0x81, b"\xff\xc3"));
                    p.wait_close();
                },
                "open uno1|bien|error|close 1006  false 3",
            ),
            (
                "texto partido en medio de una letra",
                |p| {
                    p.accept(ONE);
                    p.send(frame(1, b"\xc3"));
                    p.send(frame(0x80, b"\xb1"));
                    p.send(frame(0x88, b""));
                    p.wait_close();
                },
                "open uno1|ñ|close 1005  true 3",
            ),
            (
                "tramas con máscara",
                |p| {
                    p.accept(ONE);
                    p.send(b"\x81\x81aaaab");
                    p.wait_close();
                },
                "open uno1|error|close 1006  false 3",
            ),
            (
                "bits reservados",
                |p| {
                    p.accept(ONE);
                    p.send(frame(0xc1, b"x"));
                    p.wait_close();
                },
                "open uno1|error|close 1006  false 3",
            ),
            (
                "un control en trozos",
                |p| {
                    p.accept(ONE);
                    p.send(frame(0x09, b"x"));
                    p.wait_close();
                },
                "open uno1|error|close 1006  false 3",
            ),
            (
                "cuelga a media trama",
                |p| {
                    p.accept(ONE);
                    p.send(b"\x82\x05ab");
                },
                "open uno1|close 1006  false 3",
            ),
            (
                "cierra con un código prohibido",
                |p| {
                    p.accept(ONE);
                    p.send(frame(0x88, b"\x03\xee"));
                    p.wait_close();
                },
                "open uno1|error|close 1006  false 3",
            ),
        ];
        for (name, work, expected) in cases {
            let port = serve(move |_, peer| work(peer));
            let mut page = online("http://a.test/", &listen(port, ""));
            until(&mut page, "ws.readyState", "3");
            assert_eq!(js(&mut page, "log.join('|')"), expected, "{name}");
        }
    });
}

/// Si la página no recoge lo que llega, quien espera es el servidor. Y si es ella la que manda sin mirar, se le corta.
#[test]
fn nadie_llena_la_memoria() {
    use std::sync::Arc;
    use std::sync::atomic::{AtomicUsize, Ordering::SeqCst};
    spacious(|| {
        let sent = Arc::new(AtomicUsize::new(0));
        let theirs = sent.clone();
        let port = serve(move |_, peer| {
            peer.accept(ONE);
            let message = frame(0x82, &[1; 1 << 20]);
            while theirs.load(SeqCst) < 60 && peer.send(&message) {
                theirs.fetch_add(1, SeqCst);
            }
        });
        let mut page =
            online("http://a.test/", &listen(port, "log.push = (x) => Array.prototype.push.call(log, x.slice(0, 1));"));
        std::thread::sleep(std::time::Duration::from_millis(600));
        let count = sent.load(SeqCst);
        assert!((1..40).contains(&count), "han entrado {count} megas sin que nadie los recoja");
        until(&mut page, "log.length > 60 && log.slice(0, 61).join('')", &format!("o{}", "b".repeat(60)));
        // El servidor no lee.
        let port = serve(|_, peer| {
            peer.accept(ONE);
            std::thread::sleep(std::time::Duration::from_secs(3));
        });
        let mut page = online("http://a.test/", &listen(port, ""));
        until(&mut page, "ws.readyState", "1");
        check(
            &mut page,
            &[(
                "const mega = 'x'.repeat(1 << 20); let n = 0; while (ws.readyState === 1 && n < 200) { ws.send(mega); n++ } n < 100",
                "true",
            )],
        );
        until(&mut page, "log.at(-1)", "close 1006  false 3");
    });
}

#[test]
fn lo_que_no_se_puede_abrir() {
    spacious(|| {
        let mut page = online(
            "https://a.test/dir/",
            "<iframe id=f srcdoc=x></iframe><script>var falla = (g) => { try { g(); return 'nada' } catch (e) { return e.name + ': ' + e.message } }</script>",
        );
        let c = "Failed to construct 'WebSocket': ";
        check(
            &mut page,
            &[
                ("falla(() => new WebSocket())", &format!("TypeError: {c}1 argument required, but only 0 present.")),
                (
                    "falla(() => new WebSocket('ws://b.test/'))",
                    &format!(
                        "SecurityError: {c}An insecure WebSocket connection may not be initiated from a page loaded over HTTPS."
                    ),
                ),
                (
                    "falla(() => new WebSocket('wss://b.test/#f'))",
                    &format!(
                        "SyntaxError: {c}The URL contains a fragment identifier ('f'). Fragment identifiers are not allowed in WebSocket URLs."
                    ),
                ),
                (
                    "falla(() => new WebSocket('ftp://b.test/'))",
                    &format!(
                        "SyntaxError: {c}The URL's scheme must be either 'http', 'https', 'ws', or 'wss'. 'ftp' is not allowed."
                    ),
                ),
                (
                    "falla(() => new WebSocket('wss://b.test', ['x', 'X']))",
                    &format!("SyntaxError: {c}The subprotocol 'X' is duplicated."),
                ),
                (
                    "falla(() => new WebSocket('wss://b.test', 'a b'))",
                    &format!("SyntaxError: {c}The subprotocol 'a b' is invalid."),
                ),
                // Un puerto de otro servicio, y sin salir de este equipo.
                (
                    "const w = new WebSocket('wss://127.0.0.1:25/x'); var visto = []; w.onerror = () => visto.push('error'); w.onclose = (e) => visto.push(e.code); [w.url, falla(() => w.send('x')), falla(() => w.close(1001)), falla(() => w.close(3000, 'ñ'.repeat(62)))].join('|')",
                    "wss://127.0.0.1:25/x|InvalidStateError: Failed to execute 'send' on 'WebSocket': Still in CONNECTING state.|InvalidAccessError: Failed to execute 'close' on 'WebSocket': The close code must be either 1000, or between 3000 and 4999. 1001 is neither.|SyntaxError: Failed to execute 'close' on 'WebSocket': The close reason must not be greater than 123 UTF-8 bytes.",
                ),
            ],
        );
        until(&mut page, "visto.join()", "error,1006");
        // Un marco sin dirección propia es tan seguro como quien lo puso.
        check(
            &mut page,
            &[(
                "var v2 = []; const x = new f.contentWindow.WebSocket('ws://203.0.113.1/'); x.onclose = (e) => v2.push(e.code); x.url",
                "ws://203.0.113.1/",
            )],
        );
        until(&mut page, "v2.join()", "1006");
        assert!(console(&page).contains("sin cifrar"));
        check(
            &mut page,
            &[(
                "const y = new WebSocket('wss://127.0.0.1:9/'); y.onclose = (e) => visto.push(y.readyState); y.close(); [y.readyState, WebSocket.CLOSED, y.CLOSING, String(y)].join()",
                "2,3,2,[object WebSocket]",
            )],
        );
        until(&mut page, "visto.length", "3");
    });
}

/// Al irse la página se cuelga.
#[test]
fn se_corta_al_irse() {
    spacious(|| {
        let (sender, receiver) = std::sync::mpsc::channel();
        let sender = std::sync::Mutex::new(sender);
        let port = serve(move |_, peer| {
            peer.accept(ONE);
            sender.lock().expect("nadie más").send(peer.wait_close()).expect("alguien espera");
        });
        let patience = std::time::Duration::from_secs(5);
        let mut page = online("http://a.test/", &listen(port, ""));
        until(&mut page, "ws.readyState", "1");
        drop(page);
        assert_eq!(receiver.recv_timeout(patience), Ok(true));
        let html = format!(
            "<iframe id=f></iframe><script>var w = new f.contentWindow.WebSocket('ws://127.0.0.1:{port}/', 'uno'); w.onopen = () => {{ w.onopen = null; f.remove() }}</script>"
        );
        let mut page = online("http://a.test/", &html);
        until(&mut page, "frames.length", "0");
        assert_eq!(receiver.recv_timeout(patience), Ok(true));
    });
}
