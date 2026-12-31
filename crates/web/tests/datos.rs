//! Lo que las páginas pueden guardar y cifrar, y quién puede hacerlo.

mod comun;

use std::rc::Rc;
use std::sync::Arc;

use comun::servidor::until;
use comun::*;
use faro_base::Size;
use faro_web::{Answer, Options, Page, Vault};

/// Lo que hay en un documento de lo que solo se da a un contexto seguro.
const SECURE: &str = "[isSecureContext, typeof crypto.subtle, typeof CryptoKey, typeof crypto.randomUUID, crypto.getRandomValues(new Uint8Array(4)).length].join()";
const YES: &str = "true,object,function,function,4";
const NO: &str = "false,undefined,undefined,undefined,4";

#[test]
fn solo_en_contextos_seguros() {
    spacious(|| {
        let web = Rc::new(Web::default());
        web.put("https://b.test/dentro.html", "", "<!DOCTYPE html><body>");
        for (url, expected) in [
            ("https://a.test/", YES),
            ("http://a.test/", NO),
            ("http://localhost:8080/", YES),
            ("http://127.0.0.1/", YES),
            ("file:///tmp/a.html", YES),
        ] {
            let mut page = open_at(&web, url, "<body><iframe srcdoc='<p>x'></iframe>");
            check(&mut page, &[(SECURE, expected)]);
            // Lo que se escribe dentro de una página es tan seguro como ella.
            check(&mut page, &[(&format!("frames[0].eval({SECURE:?})"), expected)]);
        }
        // Un marco seguro dentro de una página que no lo es tampoco cuenta: quien ha podido cambiar lo de fuera ve lo de dentro.
        for (outer, expected) in [("http://a.test/", "false"), ("https://a.test/", "true")] {
            let mut page = open_at(
                &web,
                outer,
                "<body><script>var dicho = ''; onmessage = (e) => { dicho = String(e.data); };</script><iframe src='https://b.test/hijo.html'></iframe>",
            );
            web.put(
                "https://b.test/hijo.html",
                "",
                "<!DOCTYPE html><script>parent.postMessage(isSecureContext, '*')</script>",
            );
            let source = "const f = document.querySelector('iframe'); f.src = 'https://b.test/hijo.html?2'; 0";
            web.put(
                "https://b.test/hijo.html?2",
                "",
                "<!DOCTYPE html><script>parent.postMessage(isSecureContext, '*')</script>",
            );
            check(&mut page, &[(source, "0")]);
            until(&mut page, "dicho", expected);
        }
        // Y lo mismo con los Worker, y sin que falte nada de lo que sí hay.
        let mut page = open_at(&web, "http://a.test/", "<body><script>var dicho = '';</script>");
        check(
            &mut page,
            &[(
                &format!(
                    "const w = new Worker(URL.createObjectURL(new Blob([`postMessage({SECURE})`]))); w.onmessage = (e) => {{ dicho = e.data; }}; 0"
                ),
                "0",
            )],
        );
        until(&mut page, "dicho", NO);
    });
}

/// Lo que hace falta para usar una base desde una expresión.
const TOOLS: &str = "<script>
    var dicho = [];
    const abre = (n, v, f) => new Promise((ok, mal) => { const r = indexedDB.open(n, v); r.onupgradeneeded = () => f?.(r.result, r.transaction); r.onsuccess = () => ok(r.result); r.onerror = () => mal(r.error); r.onblocked = () => dicho.push('blocked'); });
    const P = (q) => new Promise((ok, mal) => { q.onsuccess = () => ok(q.result); q.onerror = () => mal(q.error); });
    const di = (p) => { Promise.resolve(p).then((x) => dicho.push(String(x)), (e) => dicho.push(e.name + ': ' + e.message)); return 0; };
</script>";

fn open_with(web: &Rc<Web>, vault: &Arc<Vault>, url: &str, html: &str) -> Page {
    let url = faro_url::Url::parse(url).expect("es una dirección");
    let mut answer = Answer::local(url, Some("text/html"), format!("<!DOCTYPE html>{TOOLS}{html}").into_bytes());
    answer.charset = Some("utf-8".into());
    let options = Options { vault: Some(vault.clone()), ..Options::new(Size::new(300.0, 300.0)) };
    let mut page = Page::open(&answer, Rc::new(Shared(web.clone())), options);
    run(&mut page, 50);
    page
}

/// Hace algo y espera a que digan `expected`.
fn tell(page: &mut Page, work: &str, expected: &str) {
    check(page, &[(&format!("dicho = []; di((async () => {{ {work} }})())"), "0")]);
    run(page, 100);
    check(page, &[("dicho.join(' | ')", expected)]);
}

const MAKE: &str =
    "const d = await abre('b', 1, (d) => d.createObjectStore('a')); const x = d.transaction('a', 'readwrite'); ";

#[test]
fn entre_pestanas() {
    spacious(|| {
        let (web, vault) = (Rc::new(Web::default()), Vault::in_memory());
        let mut one = open_with(&web, &vault, "https://a.test/", "");
        let mut two = open_with(&web, &vault, "https://a.test/otra", "");
        tell(&mut one, &format!("{MAKE} globalThis.d = d; return P(x.objectStore('a').put('hola', 1));"), "1");
        tell(&mut two, "globalThis.d = await abre('b'); return P(d.transaction('a').objectStore('a').get(1));", "hola");
        // La que escribe en una hace esperar a la otra.
        check(&mut one, &[("d.transaction('a', 'readwrite').objectStore('a').put('adiós', 1); 0", "0")]);
        check(&mut two, &[("dicho = []; di(P(d.transaction('a').objectStore('a').get(1)))", "0")]);
        run(&mut two, 100);
        check(&mut two, &[("dicho.join()", "")]);
        run(&mut one, 100);
        run(&mut two, 100);
        check(&mut two, &[("dicho.join()", "adiós")]);
        // Cambiar la versión avisa a la otra pestaña y espera a que cierre.
        check(
            &mut two,
            &[("dicho = []; d.onversionchange = (e) => { dicho.push(e.oldVersion + ' ' + e.newVersion); }; 0", "0")],
        );
        tell(
            &mut one,
            "d.close(); globalThis.d = await abre('b', 7, (d) => d.createObjectStore('c')); return d.version;",
            "",
        );
        run(&mut two, 100);
        check(&mut two, &[("dicho.join()", "1 7")]);
        run(&mut one, 100);
        check(&mut one, &[("dicho.join()", "blocked")]);
        // Irse también es cerrar.
        drop(two);
        run(&mut one, 100);
        check(&mut one, &[("dicho.join()", "blocked,7")]);
        quiet(&one);
        // Otro origen no ve nada.
        let mut other = open_with(&web, &vault, "https://b.test/", "");
        tell(&mut other, "return (await indexedDB.databases()).length + ' ' + await caches.has('x');", "0 false");
    });
}

#[test]
fn marcos_y_origenes() {
    spacious(|| {
        let (web, vault) = (Rc::new(Web::default()), Vault::in_memory());
        let inner = format!(
            "<!DOCTYPE html>{TOOLS}<script>(async () => {{ try {{ const l = (await indexedDB.databases()).map((x) => x.name); {MAKE} d.close(); parent.postMessage(origin + ' [' + l + ']', '*'); }} catch (e) {{ parent.postMessage(e.name, '*'); }} }})()</script>"
        );
        web.put("https://b.test/hijo.html", "", &inner);
        web.put("https://a.test/hijo.html", "", &inner);
        let frames = "<script>onmessage = (e) => dicho.push(e.data);</script>";
        let mut page = open_with(&web, &vault, "https://a.test/", frames);
        let add = |page: &mut Page, attributes: &str, expected: &str| {
            let source = format!(
                "dicho = []; document.body.insertAdjacentHTML('beforeend', `<iframe {attributes}></iframe>`); 0"
            );
            check(page, &[(&source, "0")]);
            run(page, 200);
            check(page, &[("dicho.join()", expected)]);
        };
        add(&mut page, "src=https://b.test/hijo.html", "https://b.test []");
        add(&mut page, "src=https://b.test/hijo.html", "https://b.test [b]");
        add(&mut page, "src=https://a.test/hijo.html", "https://a.test []");
        // Aislado no puede guardar nada.
        add(&mut page, "sandbox=allow-scripts src=https://a.test/hijo.html", "SecurityError");
        // Lo que un sitio guarda dentro de otro no es lo que guarda por su cuenta.
        let mut alone = open_with(&web, &vault, "https://b.test/", "");
        tell(&mut alone, "return (await indexedDB.databases()).length;", "0");
        // Quitar un marco cierra lo suyo.
        tell(
            &mut page,
            "const f = document.querySelectorAll('iframe')[2]; f.contentWindow.eval(\"indexedDB.open('b')\"); await new Promise((ok) => setTimeout(ok, 10)); f.remove(); return P(indexedDB.deleteDatabase('b'));",
            "undefined",
        );
    });
}

#[test]
fn en_un_worker() {
    spacious(|| {
        let (web, vault) = (Rc::new(Web::default()), Vault::in_memory());
        let mut page = open_with(&web, &vault, "https://a.test/", "");
        let source = "const w = new Worker(URL.createObjectURL(new Blob([`
            onmessage = () => { const r = indexedDB.open('b', 1); r.onupgradeneeded = () => r.result.createObjectStore('a'); r.onsuccess = () => { const x = r.result.transaction('a', 'readwrite'); x.objectStore('a').put({ de: 'dentro' }, 1); x.oncomplete = async () => { r.result.close(); const c = await caches.open('c'); await c.put('https://a.test/x', new Response('guardada')); postMessage([typeof navigator.storage.persist, (await navigator.storage.estimate()).usage > 0].join()); }; }; };
        `]))); w.onmessage = (e) => dicho.push(e.data); w.postMessage(1); 0";
        check(&mut page, &[(source, "0")]);
        until(&mut page, "dicho.join()", "undefined,true");
        tell(
            &mut page,
            "const d = await abre('b'), v = await P(d.transaction('a').objectStore('a').get(1)); d.close(); return v.de + ' ' + await (await caches.match('/x')).text();",
            "dentro guardada",
        );
        quiet(&page);
    });
}

#[test]
fn no_se_llena() {
    spacious(|| {
        let (web, vault) = (Rc::new(Web::default()), Vault::in_memory());
        let mut page = open_with(&web, &vault, "https://a.test/", "");
        // En memoria caben 64 MB. La transacción que se pasa se deshace entera, y lo de antes sigue.
        tell(
            &mut page,
            &format!(
                "{MAKE} globalThis.d = d; const a = x.objectStore('a'), m = new Uint8Array(10 << 20); a.put(m, 0); await new Promise((ok) => {{ x.oncomplete = ok; }}); const y = d.transaction('a', 'readwrite'), b = y.objectStore('a'), l = []; for (let i = 1; i < 9; i++) b.put(m, i).onerror = (e) => l.push(e.target.error.name); await new Promise((ok) => {{ y.oncomplete = y.onabort = ok; }}); return [y.error?.name, l.length > 0, new Set(l).size, await P(d.transaction('a').objectStore('a').count())].join();"
            ),
            "QuotaExceededError,true,1,1",
        );
        tell(
            &mut page,
            "const e = await navigator.storage.estimate(); return [e.usage >> 20, e.quota >> 20, await navigator.storage.persist(), Object.keys(e.usageDetails)].join();",
            "10,64,false,indexedDB",
        );
        tell(
            &mut page,
            "const c = await caches.open('c'), m = new Uint8Array(20 << 20); try { for (let i = 0; i < 5; i++) await c.put('/' + i, new Response(m)); } catch (e) { return e.name + ' ' + (await c.keys()).length; }",
            "QuotaExceededError 2",
        );
        // Borrar los datos desde fuera cierra lo que esté abierto.
        check(&mut page, &[("dicho = []; d.onclose = () => dicho.push('close'); 0", "0")]);
        vault.clear();
        run(&mut page, 100);
        check(&mut page, &[("dicho.join()", "close")]);
        tell(&mut page, "return (await indexedDB.databases()).length + ' ' + (await caches.keys()).length;", "0 0");
        quiet(&page);
    });
}

#[test]
fn de_un_dia_para_otro() {
    let dir = std::env::temp_dir().join(format!("faro-pagina-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    let own = dir.clone();
    spacious(move || {
        let web = Rc::new(Web::default());
        let save = format!(
            "{MAKE} const k = await crypto.subtle.importKey('raw', new Uint8Array(16), 'AES-GCM', false, ['encrypt']); const y = d.transaction('a', 'readwrite', {{ durability: 'strict' }}); y.objectStore('a').put({{ k, f: new File(['hola'], 'a.txt'), n: 'ñ😀' }}, ['x', new Date(5)]); await new Promise((ok) => {{ y.oncomplete = ok; }}); d.close(); const c = await caches.open('c'); await c.put('/x', new Response('guardada', {{ headers: {{ a: 'b' }} }})); return 'ya';"
        );
        let read = "const d = await abre('b'), a = d.transaction('a').objectStore('a'), [v] = await P(a.getAll()), [k] = await P(a.getAllKeys()), r = await caches.match('/x'); return [d.version, v.k.algorithm.length, v.k.extractable, await v.f.text(), v.n, k[0], +k[1], await r.text(), r.headers.get('a')].join();";
        {
            let vault = Vault::at(&own).expect("se puede usar");
            let mut page = open_with(&web, &vault, "https://a.test/", "");
            tell(&mut page, &save, "ya");
            quiet(&page);
        }
        let vault = Vault::at(&own).expect("ya no la usa nadie");
        let mut page = open_with(&web, &vault, "https://a.test/", "");
        tell(&mut page, read, "1,128,false,hola,ñ😀,x,5,guardada,b");
        quiet(&page);
    });
    std::fs::remove_dir_all(dir).expect("se puede borrar");
}
