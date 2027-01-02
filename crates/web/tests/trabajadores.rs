//! `Worker`: otro hilo, con lo suyo, que solo se entiende con la página a base de mensajes.

mod comun;

use std::rc::Rc;

use comun::servidor::{serve, until};
use comun::*;
use faro_web::{Page, Purpose};

/// Una página con lo necesario para crear Workers a partir de un texto y apuntar lo que dicen.
const SETUP: &str = "<body><script>var log = [], vivos = []; const crea = (texto, o) => { const w = new Worker(URL.createObjectURL(new Blob([texto], { type: 'text/javascript' })), o); vivos.push(w); w.onmessage = (e) => log.push(e.data); w.onerror = (e) => { log.push(e.message === undefined ? 'fallo' : `${e.message}@${e.lineno}:${e.colno}`); e.preventDefault(); }; return w };
const dentro = 'const t = (g) => { try { return String(g()) } catch (e) { return e.name + \": \" + e.message } };'; const texto = () => JSON.stringify(log.splice(0));</script>";

fn page(web: &Rc<Web>) -> Page {
    open(web, SETUP)
}

#[test]
fn por_dentro() {
    spacious(|| {
        let web = Rc::new(Web::default());
        let mut page = page(&web);
        check(
            &mut page,
            &[(
                "crea(dentro + `postMessage([String(self), self.constructor.name, Object.getPrototypeOf(Object.getPrototypeOf(self)).constructor.name, typeof window, typeof document, typeof Element, typeof localStorage, typeof parent, self === this, name, String(location).slice(0, 19), origin, navigator.constructor.name, location.constructor.name, self.onmessage, importScripts(), typeof Worker, self instanceof EventTarget].map(String))`, { name: 'n1' }); 0",
                "0",
            )],
        );
        until(
            &mut page,
            "log.join()",
            "[object DedicatedWorkerGlobalScope],DedicatedWorkerGlobalScope,WorkerGlobalScope,undefined,undefined,undefined,undefined,undefined,true,n1,blob:https://a.test,https://a.test,WorkerNavigator,WorkerLocation,null,undefined,function,true",
        );
        let m = "Failed to execute 'postMessage' on 'DedicatedWorkerGlobalScope': ";
        let i = "Failed to execute 'importScripts' on 'WorkerGlobalScope': ";
        check(
            &mut page,
            &[(
                "log.length = 0; crea(dentro + `postMessage([t(() => postMessage()), t(() => postMessage(() => 1)), t(() => importScripts('http://[')), t(() => importScripts('blob:x')), t(() => new self.constructor())].join('|'))`); 0",
                "0",
            )],
        );
        until(
            &mut page,
            "log.join()",
            &format!(
                "TypeError: {m}1 argument required, but only 0 present.|DataCloneError: {m}() => 1 could not be cloned.|SyntaxError: {i}The URL 'http://[' is invalid.|NetworkError: {i}The script at 'blob:x' failed to load.|TypeError: Failed to construct 'DedicatedWorkerGlobalScope': Illegal constructor"
            ),
        );
        quiet(&page);
    });
}

#[test]
fn mensajes() {
    spacious(|| {
        let web = Rc::new(Web::default());
        let mut page = page(&web);
        check(
            &mut page,
            &[
                // Lo que se manda antes de que arranque no se pierde.
                (
                    "const w = crea('onmessage = (e) => { const { a, b } = e.data; postMessage({ a, m: b.get(\"x\"), es: [e.origin, e.source, e.ports.length, e.target === self, e instanceof MessageEvent, e.isTrusted] }) }'); w.postMessage({ a: [1n, , 'ñ'], b: new Map([['x', new Date(3)]]) }); w.postMessage({ a: 2, b: new Map() }); log.length",
                    "0",
                ),
            ],
        );
        until(&mut page, "log.length", "2");
        check(
            &mut page,
            &[
                (
                    "const [p, s] = log.splice(0); [p.a[0] === 1n, 1 in p.a, p.a[2], p.m instanceof Date, p.m.getTime(), p.es.join(), s.a, s.m].join('|')",
                    "true|false|ñ|true|3|,,0,true,true,true|2|",
                ),
                // Lo que se transfiere se va de un lado y aparece en el otro.
                (
                    "const x = crea('onmessage = ({ data }) => { new Uint8Array(data)[0]++; postMessage(data, [data]); postMessage(data.byteLength) }'), b = new Uint8Array([4, 5]).buffer; x.postMessage(b, [b]); [b.byteLength, b.detached].join()",
                    "0,true",
                ),
            ],
        );
        until(&mut page, "log.length", "2");
        check(&mut page, &[("const [r, n] = log.splice(0); [new Uint8Array(r).join(), n].join('|')", "5,5|0")]);
        // Un puerto se puede mandar dentro, y otro Worker puede quedarse con la otra punta.
        check(
            &mut page,
            &[(
                "const c = new MessageChannel(), eco = 'onmessage = ({ ports: [p], data }) => { p.onmessage = (e) => { postMessage(data + e.data); if (e.data < 3) p.postMessage(e.data + 1) }; if (data === \"a\") p.postMessage(1) }'; crea(eco).postMessage('a', [c.port1]); crea(eco).postMessage('b', { transfer: [c.port2] }); 0",
                "0",
            )],
        );
        until(&mut page, "log.toSorted().join()", "a2,b1,b3");
        check(
            &mut page,
            &[(
                "log.length = 0; const canal = new BroadcastChannel('c'); canal.onmessage = (e) => log.push(e.data + e.origin); const z = crea('const c = new BroadcastChannel(\"c\"); c.onmessage = (e) => c.postMessage(e.data * 2); postMessage(\"listo\")'); 0",
                "0",
            )],
        );
        until(&mut page, "log.join()", "listo");
        check(&mut page, &[("canal.postMessage(21)", "undefined")]);
        until(&mut page, "log.join()", "listo,42https://a.test");
        let what = "Failed to execute 'postMessage' on 'Worker': ";
        check(
            &mut page,
            &[(
                "const f = (g) => { try { g() } catch (e) { return e.name + ': ' + e.message } }; [f(() => z.postMessage()), f(() => z.postMessage(document))].join('|')",
                &format!(
                    "TypeError: {what}1 argument required, but only 0 present.|DataCloneError: {what}HTMLDocument object could not be cloned."
                ),
            )],
        );
        quiet(&page);
    });
}

#[test]
fn guiones_de_la_red() {
    spacious(|| {
        let web = Rc::new(Web::default());
        web.put("https://a.test/js/w.js", "", "importScripts('uno.js', '/dos.js'); fetch('datos.txt').then((r) => r.text()).then((x) => postMessage([a, b, x, location.pathname].join()))");
        web.put("https://a.test/js/uno.js", "", "var a = 'uno'");
        web.put("https://a.test/dos.js", "", "const b = a + 'dos'");
        web.put("https://a.test/js/datos.txt", "", "datos");
        web.put("https://a.test/js/m.js", "", "import { c } from './c.js'; let e; try { importScripts('x') } catch (x) { e = x.name } onmessage = (m) => postMessage(m.data + c); postMessage([c, e, this === undefined, import.meta.url].join()); await new Promise((r) => setTimeout(r, 5));");
        web.put("https://a.test/js/c.js", "", "export const c = 'ce'");
        web.put("https://a.test/js/malo.js", "", "\n  throw new TypeError('mal')");
        web.put("https://a.test/js/no.html", "", "postMessage('no')");
        web.put("https://a.test/js/roto.js", "", "import './no-esta.js'");
        let mut page = page(&web);
        let run = |page: &mut Page, source: &str, expected: &str| {
            check(page, &[(&format!("log.length = 0; {source}; 0"), "0")]);
            until(page, "log.join('|')", expected);
        };
        check(
            &mut page,
            &[(
                "const abre = (u, o) => { const w = new Worker(u, o); w.onmessage = (e) => log.push(e.data); w.onerror = (e) => { log.push(e.message ?? 'fallo'); e.preventDefault() }; vivos.push(w); return w }",
                "undefined",
            )],
        );
        run(&mut page, "abre('/js/w.js')", "uno,unodos,datos,/js/w.js");
        // Los mensajes esperan a que el módulo termine, aunque se pare a esperar algo.
        run(
            &mut page,
            "abre('/js/m.js', { type: 'module' }).postMessage('hola')",
            "ce,TypeError,true,https://a.test/js/m.js|holace",
        );
        run(&mut page, "abre('/js/malo.js')", "Uncaught TypeError: mal");
        quiet(&page);
        run(&mut page, "abre('/js/no.html')", "fallo");
        run(&mut page, "abre('/js/falta.js')", "fallo");
        run(&mut page, "abre('data:text/javascript,postMessage(origin + self.origin)')", "nullnull");
        assert_eq!(console(&page).lines().count(), 2);
        check(&mut page, &[("log.length = 0; abre('/js/roto.js', { type: 'module' }); 0", "0")]);
        until(&mut page, "log.length === 1 && log[0].includes('no-esta.js')", "true");
        let c = "Failed to construct 'Worker': ";
        check(
            &mut page,
            &[(
                "const f = (...a) => { try { new Worker(...a) } catch (e) { return e.name + ': ' + e.message } }; [f(), f('http://['), f('https://b.test/w.js'), f('x', { type: 'y' }), f('file:///etc/hosts')].join('|')",
                &format!(
                    "TypeError: {c}1 argument required, but only 0 present.|SyntaxError: {c}'http://[' is not a valid URL.|SecurityError: {c}Script at 'https://b.test/w.js' cannot be accessed from origin 'https://a.test'.|TypeError: {c}Failed to read the 'type' property from 'WorkerOptions': The provided value 'y' is not a valid enum value of type WorkerType.|SecurityError: {c}Script at 'file:///etc/hosts' cannot be accessed from origin 'https://a.test'."
                ),
            )],
        );
        // Una dirección `blob:` de la página sirve también dentro.
        run(
            &mut page,
            "const u = URL.createObjectURL(new Blob(['var q = 7'])); crea(`importScripts('${u}'); fetch('${u}').then((r) => r.text()).then((x) => postMessage(q + x))`)",
            "7var q = 7",
        );
        // Lo pide en nombre de la página.
        let orders = web.orders.borrow();
        assert!(orders.iter().all(|o| o.url.scheme() != "file"));
        let first = orders.iter().find(|o| o.url.path() == "/js/datos.txt").expect("se ha pedido");
        assert_eq!((first.page.href().as_str(), first.is_opaque), ("https://a.test/js/w.js", false));
        // El principal se pide sin permiso para acabar en otro origen; los que importa, como cualquier guion.
        let purpose = |path: &str| orders.iter().find(|o| o.url.path() == path).expect("se ha pedido").purpose;
        assert_eq!((purpose("/js/m.js"), purpose("/js/w.js")), (Purpose::Worker, Purpose::Worker));
        assert_eq!(purpose("/js/c.js"), Purpose::Script);
    });
}

#[test]
fn tiempo_errores_y_final() {
    spacious(|| {
        let web = Rc::new(Web::default());
        let mut page = page(&web);
        check(
            &mut page,
            &[(
                "crea('let n = 0; const id = setInterval(() => { postMessage(++n); if (n === 3) clearInterval(id) }, 2); queueMicrotask(() => postMessage(\"micro\"))'); 0",
                "0",
            )],
        );
        until(&mut page, "log.join()", "micro,1,2,3");
        check(&mut page, &[("log.length = 0; crea('\\n  throw new RangeError(\"uy\")'); 0", "0")]);
        until(&mut page, "log.join()", "Uncaught RangeError: uy@2:9");
        // Si dentro lo atiende alguien no sale, y si nadie lo atiende acaba en la consola.
        check(
            &mut page,
            &[(
                "log.length = 0; crea('onerror = (m, f, l) => { postMessage(m + l); return true }; setTimeout(() => { x.y }, 0)'); const mudo = crea('no.existe'); mudo.onerror = null; 0",
                "0",
            )],
        );
        until(&mut page, "log.join()", "Uncaught ReferenceError: x is not defined1");
        for _ in 0..200 {
            run(&mut page, 1);
            std::thread::sleep(std::time::Duration::from_millis(1));
        }
        let said = console(&page);
        assert!(said.starts_with("Uncaught ReferenceError: no is not defined") && said.contains("blob:"), "{said}");
        // `close` acaba lo que esté haciendo; lo siguiente ya no.
        check(
            &mut page,
            &[(
                "log.length = 0; const w = crea('onmessage = (e) => { postMessage(e.data); close(); postMessage(\"tras\") }'); w.postMessage(1); w.postMessage(2); 0",
                "0",
            )],
        );
        until(&mut page, "log.join()", "1,tras");
        // `terminate` corta hasta un bucle sin fin, y lo que dijera después no llega.
        check(
            &mut page,
            &[(
                "log.length = 0; const b = crea('postMessage(\"ya\"); for (;;) postMessage(\"más\")'), quieto = crea('postMessage(\"ya\"); for (;;);'); 0",
                "0",
            )],
        );
        until(&mut page, "log.filter((x) => x === 'ya').length", "2");
        check(&mut page, &[("b.terminate(); quieto.terminate(); log.length = 0; quieto.postMessage(1); 0", "0")]);
        run(&mut page, 50);
        check(&mut page, &[("log.length", "0")]);
        quiet(&page);
        // Y la consola de dentro se ve fuera.
        check(&mut page, &[("crea('console.log(\"hola\", { a: 1 }); postMessage(0)'); 0", "0")]);
        until(&mut page, "log.length", "1");
        assert_eq!(console(&page), "hola { a: 1 }");
    });
}

#[test]
fn unos_dentro_de_otros() {
    spacious(|| {
        let web = Rc::new(Web::default());
        web.put(
            "https://a.test/hijo.js",
            "",
            "onmessage = (e) => { postMessage(e.data + 1); if (e.data > 5) throw new Error('arriba') }",
        );
        web.put("https://a.test/padre.js", "", "const h = new Worker('hijo.js'); h.onmessage = (e) => postMessage(e.data * 10); onmessage = (e) => h.postMessage(e.data)");
        let mut page = page(&web);
        check(
            &mut page,
            &[(
                "const p = new Worker('/padre.js'); p.onmessage = (e) => log.push(e.data); p.onerror = (e) => { log.push(e.message); e.preventDefault() }; p.postMessage(4); 0",
                "0",
            )],
        );
        until(&mut page, "log.join()", "50");
        check(&mut page, &[("p.postMessage(6)", "undefined")]);
        until(&mut page, "log.join()", "50,70,Uncaught Error: arriba");
        // Los de un marco se paran con él.
        check(
            &mut page,
            &[(
                "log.length = 0; const f = document.createElement('iframe'); document.body.append(f); const c = new BroadcastChannel('z'); c.onmessage = (e) => log.push(e.data); const u = URL.createObjectURL(new Blob(['const c = new BroadcastChannel(\"z\"); setInterval(() => c.postMessage(1), 1)'])); new f.contentWindow.Worker(u); 0",
                "0",
            )],
        );
        until(&mut page, "log.length > 3", "true");
        check(&mut page, &[("f.remove()", "undefined")]);
        std::thread::sleep(std::time::Duration::from_millis(100));
        run(&mut page, 5);
        check(&mut page, &[("log.length = 0", "0")]);
        std::thread::sleep(std::time::Duration::from_millis(50));
        run(&mut page, 5);
        check(&mut page, &[("log.length", "0")]);
        quiet(&page);
        drop(page);
        assert_eq!(Rc::strong_count(&web), 1);
    });
}

/// Una página que abusa: demasiados, que comen memoria, que no recogen o que no dejan de hablar.
#[test]
fn hay_topes() {
    spacious(|| {
        let web = Rc::new(Web::default());
        let mut page = page(&web);
        check(&mut page, &[("for (let i = 0; i < 20; i++) crea('postMessage(1)'); 0", "0")]);
        until(&mut page, "log.length", "20");
        check(
            &mut page,
            &[("[log.filter((x) => x === 1).length, log.filter((x) => x === 'fallo').length].join()", "16,4")],
        );
        assert_eq!(console(&page).lines().count(), 4);
        check(&mut page, &[("vivos.splice(0).forEach((w) => w.terminate()); log.length = 0", "0")]);
        // Habla sin parar: se le hace esperar, y la página sigue respondiendo.
        check(
            &mut page,
            &[(
                "const m = crea('const x = new Uint8Array(1 << 20); for (let i = 0; i < 100; i++) postMessage(x); postMessage(\"fin\")'); m.onmessage = (e) => { if (e.data === 'fin') log.push('fin') }; 0",
                "0",
            )],
        );
        until(&mut page, "log.join()", "fin");
        check(&mut page, &[("m.terminate(); log.length = 0", "0")]);
        quiet(&page);
    });
}

/// Se puede dibujar sin documento, y desde un origen que no es de nadie.
#[test]
fn lienzos_y_origenes_opacos() {
    spacious(|| {
        let web = Rc::new(Web::default());
        web.put("https://a.test/marco.html", "", "<script>const w = new Worker(URL.createObjectURL(new Blob(['postMessage(origin)']))); w.onmessage = (e) => parent.postMessage(e.data, '*'); try { new Worker('/w.js') } catch (e) { parent.postMessage(e.name, '*') }</script>");
        let mut page = page(&web);
        check(
            &mut page,
            &[(
                "crea('const c = new OffscreenCanvas(9, 9).getContext(\"2d\"); c.fillStyle = \"#f00\"; c.fillRect(0, 0, 5, 5); postMessage(c.getImageData(0, 0, 9, 9))').onmessage = (e) => log.push(e.data instanceof ImageData, ...e.data.data.slice(0, 4)); 0",
                "0",
            )],
        );
        until(&mut page, "log.join()", "true,255,0,0,255");
        check(
            &mut page,
            &[(
                "log.length = 0; onmessage = (e) => log.push(e.data); document.body.insertAdjacentHTML('beforeend', '<iframe sandbox=allow-scripts src=/marco.html></iframe>')",
                "undefined",
            )],
        );
        until(&mut page, "log.join()", "SecurityError,null");
        quiet(&page);
    });
}

/// Con una red de verdad cada Worker usa la suya, sin pasar por la página.
#[test]
fn red_propia() {
    spacious(|| {
        let port = serve(|_, peer| {
            let (mime, body) = match peer.request.split(' ').nth(1) {
                Some("/w.js") => {
                    assert_eq!(
                        (peer.header("sec-fetch-dest"), peer.header("sec-fetch-mode")),
                        (Some("worker"), Some("same-origin"))
                    );
                    (
                        "text/javascript",
                        "importScripts('/otro.js'); const ws = new WebSocket(`ws://${location.host}/ws`); ws.onopen = () => ws.send(a); ws.onmessage = async (e) => postMessage(e.data + await (await fetch('/dato')).text())",
                    )
                }
                Some("/otro.js") => ("text/javascript", "var a = 'eco'"),
                Some("/ws") => {
                    peer.accept("");
                    let (_, body) = peer.frame().expect("manda algo");
                    peer.send(comun::servidor::frame(0x81, &body));
                    peer.wait_close();
                    return;
                }
                _ => ("text/plain", "dato"),
            };
            peer.send(format!(
                "HTTP/1.1 200 OK\r\nContent-Type: {mime}\r\nConnection: close\r\nContent-Length: {}\r\n\r\n{body}",
                body.len()
            ));
        });
        let html = "<script>var log = []; const w = new Worker('/w.js'); w.onmessage = (e) => log.push(e.data); w.onerror = (e) => log.push(String(e.message))</script>";
        let mut page = comun::servidor::online(&format!("http://127.0.0.1:{port}/"), html);
        until(&mut page, "log.join()", "ecodato");
        quiet(&page);
    });
}

#[test]
fn flujos_dentro() {
    spacious(|| {
        let web = Rc::new(Web::default());
        let mut page = page(&web);
        check(
            &mut page,
            &[(
                "crea(`(async () => { const t = new TextEncoder().encode('hola '.repeat(50)); const s = new Blob([t]).stream().pipeThrough(new CompressionStream('gzip')).pipeThrough(new DecompressionStream('gzip')).pipeThrough(new TextDecoderStream()); let n = ''; for await (const x of s) n += x; postMessage([n.length, typeof ReadableByteStreamController, typeof CountQueuingStrategy, await new Response(new ReadableStream({ start(c) { c.enqueue(t.slice(0, 4)); c.close(); } })).text()].join()) })()`); 0",
                "0",
            )],
        );
        until(&mut page, "log.join()", "250,function,function,hola");
        quiet(&page);
    });
}

#[test]
fn criptografia_en_otro_hilo() {
    spacious(|| {
        let web = Rc::new(Web::default());
        let mut page = page(&web);
        // Lo que tarda se hace aparte, y mientras tanto la página sigue.
        const WORK: &str = "(async () => { const s = crypto.subtle, k = await s.generateKey({ name: 'RSA-PSS', modulusLength: 2048, publicExponent: new Uint8Array([1, 0, 1]), hash: 'SHA-256' }, true, ['sign']); const p = await s.importKey('raw', new Uint8Array(3), 'PBKDF2', false, ['deriveBits']); const b = await s.deriveBits({ name: 'PBKDF2', salt: new Uint8Array(4), iterations: 60000, hash: 'SHA-256' }, p, 64); return [k.privateKey.algorithm.modulusLength, [...new Uint8Array(b)].join('.')].join() })()";
        const DONE: &str = "2048,159.212.182.133.180.245.145.173";
        check(
            &mut page,
            &[(&format!("var pasos = 0; setInterval(() => pasos++, 5); {WORK}.then((x) => log.push(x)); 0"), "0")],
        );
        until(&mut page, "log.join()", DONE);
        check(&mut page, &[("[pasos > 0, log.length = 0].join()", "true,0")]);
        // En un Worker, igual. Las claves van y vienen con los mensajes.
        check(
            &mut page,
            &[(
                &format!(
                    "const w = crea(`onmessage = async (e) => postMessage([await {WORK}, e.data, typeof CryptoKey, isSecureContext])`); crypto.subtle.importKey('raw', new Uint8Array(16), 'AES-GCM', false, ['encrypt']).then((k) => w.postMessage(k)); 0"
                ),
                "0",
            )],
        );
        until(&mut page, "log.length", "1");
        let expected = format!("{DONE},[object CryptoKey],function,true");
        check(
            &mut page,
            &[("log.join()", &expected), ("log[0][1].algorithm.length + ' ' + log[0][1].usages", "128 encrypt")],
        );
        quiet(&page);
        // Cerrar la página deja a medias lo que no haya terminado.
        check(
            &mut page,
            &[(
                "crypto.subtle.importKey('raw', new Uint8Array(3), 'PBKDF2', false, ['deriveBits']).then((p) => crypto.subtle.deriveBits({ name: 'PBKDF2', salt: new Uint8Array(4), iterations: 4e9, hash: 'SHA-256' }, p, 64)); 0",
                "0",
            )],
        );
        page.run_until(std::time::Duration::from_secs(1));
    });
}

#[test]
fn modulos_hechos_por_la_pagina() {
    spacious(|| {
        let web = Rc::new(Web::default());
        let mut page = page(&web);
        js(
            &mut page,
            "window.hace = (texto) => URL.createObjectURL(new Blob([texto], { type: 'text/javascript' })); 0",
        );
        let cases = [
            // Uno suyo, que libera en cuanto lo ha pedido.
            (
                "crea(`const u = URL.createObjectURL(new Blob(['export const a = 11'], { type: 'text/javascript' })); import(u).then((m) => postMessage(m.a), (e) => postMessage(e.message)); URL.revokeObjectURL(u)`)",
                "11",
            ),
            ("crea(`import { a } from '${hace('export const a = 12')}'; postMessage(a)`, { type: 'module' })", "12"),
            // La página libera la de su propio guion al crearlo.
            (
                "{ const u = hace('postMessage(13)'), w = new Worker(u, { type: 'module' }); URL.revokeObjectURL(u); vivos.push(w); w.onmessage = (e) => log.push(e.data); }",
                "13",
            ),
            (
                "crea(`onmessage = (e) => import(e.data).then((m) => postMessage(m.a), (e) => postMessage(e.name))`).postMessage(hace('export const a = 14'))",
                "14",
            ),
        ];
        for (source, expected) in cases {
            js(&mut page, &format!("log.length = 0; {source}; 0"));
            until(&mut page, "log.join()", expected);
        }
        quiet(&page);
    });
}

#[test]
fn lo_que_hace_un_worker_lo_usa_la_pagina() {
    spacious(|| {
        let web = Rc::new(Web::default());
        let mut page = page(&web);
        js(
            &mut page,
            "window.pide = (w, ...x) => new Promise((r) => { w.onmessage = (e) => r(e.data); w.postMessage(x); });
            window.obrero = () => crea(`onmessage = async ({ data: [que, x, type] }) => {
                if (que === 'hace') postMessage(URL.createObjectURL(new Blob([x], { type })));
                if (que === 'libera') { URL.revokeObjectURL(x); postMessage(0); }
                if (que === 'lee') postMessage(await fetch(x).then((r) => r.text(), (e) => e.name));
            }`);
            window.lee = (u) => fetch(u).then(async (r) => r.headers.get('content-type') + ' ' + await r.text(), (e) => e.name);
            window.a = obrero(); window.b = obrero(); 0",
        );
        let cases = [
            ("await lee(await pide(a, 'hace', 'hola', 'text/plain') + '#x')", "text/plain hola"),
            ("await pide(b, 'lee', await pide(a, 'hace', 'hola'))", "hola"),
            ("(await import(await pide(a, 'hace', 'export default 7', 'text/javascript'))).default", "7"),
            (
                "await new Promise(async (r) => { const i = new Image(); i.onload = () => r(i.width); i.onerror = () => r('mal'); i.src = await pide(a, 'hace', '<svg xmlns=\"http://www.w3.org/2000/svg\" width=\"9\" height=\"9\"/>', 'image/svg+xml'); })",
                "9",
            ),
            (
                "await new Promise(async (r) => { const w = new Worker(await pide(a, 'hace', 'postMessage(8)', 'text/javascript')); vivos.push(w); w.onmessage = (e) => r(e.data); })",
                "8",
            ),
            // La libera cualquiera de los dos, y se va con quien la ha hecho.
            (
                "await (async (u) => { await pide(a, 'libera', u); return lee(u); })(await pide(a, 'hace', 'x'))",
                "TypeError",
            ),
            (
                "await (async (u) => { URL.revokeObjectURL(u); return pide(a, 'lee', u); })(await pide(a, 'hace', 'x'))",
                "TypeError",
            ),
            (
                "await (async (u) => { b.terminate(); await new Promise((r) => setTimeout(r, 100)); return lee(u); })(await pide(b, 'hace', 'x'))",
                "TypeError",
            ),
        ];
        for (source, expected) in cases {
            js(&mut page, &format!("log.length = 0; (async () => log.push({source}))(); 0"));
            until(&mut page, "log.join()", expected);
        }
    });
}

#[test]
fn lo_que_se_lleva_a_un_worker() {
    spacious(|| {
        let web = Rc::new(Web::default());
        let mut page = page(&web);
        js(
            &mut page,
            "window.punto = (x) => [...x.getImageData(0, 0, 1, 1).data].join('/'); window.lienzo = (c) => { const a = new OffscreenCanvas(4, 4), b = a.getContext('2d'); b.fillStyle = c; b.fillRect(0, 0, 4, 4); return a; }; 0",
        );
        let cases = [
            // El lienzo de una página, dibujado desde dentro: se ve lo último que haya pintado cada vez.
            (
                "const c = document.createElement('canvas'); c.width = c.height = 4; document.body.append(c); const o = c.transferControlToOffscreen(); const ve = () => { const d = new OffscreenCanvas(4, 4).getContext('2d'); d.drawImage(c, 0, 0); return punto(d); }; const w = crea(`let x; onmessage = (e) => { if (e.data.getContext) { x = e.data.getContext('2d'); postMessage(e.data.constructor.name); return; } x.fillStyle = e.data; x.fillRect(0, 0, 4, 4); setTimeout(() => postMessage('hecho'), 20); }`); w.onmessage = (e) => { log.push(e.data, ve()); if (log.length === 2) w.postMessage('lime'); if (log.length === 4) w.postMessage('blue'); }; w.postMessage(o, [o])",
                "OffscreenCanvas,0/0/0/0,hecho,0/255/0/255,hecho,0/0/255/255",
            ),
            // Un lienzo sin dibujar va, y vuelve hecho una imagen.
            (
                "const o = new OffscreenCanvas(5, 6); const w = crea(`onmessage = (e) => { const x = e.data.getContext('2d'); x.fillStyle = 'red'; x.fillRect(0, 0, 5, 6); const b = e.data.transferToImageBitmap(); postMessage(b, [b]); }`); w.onmessage = ({ data: b }) => { const d = new OffscreenCanvas(4, 4).getContext('2d'); d.drawImage(b, 0, 0); log.push(b.width, b.height, punto(d)); }; w.postMessage(o, [o]); log.push(o.width)",
                "0,5,6,255/0/0/255",
            ),
            (
                "createImageBitmap(lienzo('lime')).then((b) => { crea(`onmessage = (e) => { const x = new OffscreenCanvas(4, 4).getContext('2d'); x.drawImage(e.data, 0, 0); postMessage([e.data.width, ...x.getImageData(0, 0, 1, 1).data].join('/')); }`).postMessage(b, [b]); log.push(b.width); })",
                "0,4/0/255/0/255",
            ),
            // Flujos, en los dos sentidos.
            (
                "const s = new ReadableStream({ start(c) { c.enqueue('a'); c.enqueue('b'); c.close(); } }); crea(`onmessage = async (e) => { let t = ''; for await (const x of e.data) t += x; postMessage(t); }`).postMessage(s, [s]); log.push(s.locked)",
                "true,ab",
            ),
            (
                "const w = crea(`const s = new ReadableStream({ start(c) { c.enqueue(new Uint8Array([1, 2])); c.close(); } }); postMessage(s, [s])`); w.onmessage = async (e) => { const r = e.data.getReader(), a = await r.read(), b = await r.read(); log.push(a.value.join('/'), b.done); }",
                "1/2,true",
            ),
            (
                "const t = new TransformStream({ transform(x, c) { c.enqueue(x + '!'); } }); crea(`onmessage = async (e) => { const w = e.data.writable.getWriter(); w.write('hola'); postMessage((await e.data.readable.getReader().read()).value); }`).postMessage(t, [t])",
                "hola!",
            ),
        ];
        for (source, expected) in cases {
            js(&mut page, &format!("log.length = 0; {{ {source}; }} 0"));
            until(&mut page, "log.join()", expected);
        }
        quiet(&page);
    });
}

#[test]
fn cerrojos_de_la_pagina_y_sus_workers() {
    spacious(|| {
        let web = Rc::new(Web::default());
        let mut page = page(&web);
        // El de dentro lo tiene hasta que se lo diga la página.
        let holds = "crea(`let suelta; onmessage = () => { postMessage('suelto'); suelta(); }; navigator.locks.request('k', () => { postMessage('mío'); return new Promise((r) => suelta = r); }).catch((e) => postMessage(e.name));`)";
        let cases = [
            (
                "const w = HOLDS; w.onmessage = (e) => { log.push(e.data); if (log.length === 1) { navigator.locks.request('k', { ifAvailable: true }, (l) => log.push(String(l))); navigator.locks.request('k', () => { log.push('página'); }); setTimeout(() => w.postMessage(0), 20); } }",
                "mío,null,suelto,página",
            ),
            // Al parar el Worker se sueltan los suyos.
            (
                "const w = HOLDS; w.onmessage = () => { navigator.locks.request('k', (l) => { log.push(l.name); }); w.terminate(); }",
                "k",
            ),
            (
                "const w = HOLDS; w.onmessage = (e) => { log.push(e.data); if (log.length === 1) navigator.locks.request('k', { steal: true }, () => { log.push('robado'); }); }",
                "mío,robado,AbortError",
            ),
            (
                "crea(`postMessage([typeof Lock, typeof LockManager, navigator.locks.constructor.name, typeof navigator.mediaCapabilities, typeof navigator.getBattery].join('/'))`)",
                "function/function/LockManager/object/undefined",
            ),
        ];
        for (source, expected) in cases {
            js(&mut page, &format!("log.length = 0; {{ {}; }} 0", source.replace("HOLDS", holds)));
            until(&mut page, "log.join()", expected);
        }
        quiet(&page);
    });
}
