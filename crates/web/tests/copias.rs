//! Los mundos de los marcos que se copian de uno ya preparado: que no se note de dónde han salido.

mod comun;

use std::rc::Rc;

use comun::*;
use faro_web::Page;

/// El mismo que compara los mundos del motor.
const MIRROR: &str = include_str!("../../js/tests/comun/espejo.js");

/// El primer marco se prepara, con el segundo se guarda el modelo y los demás son copias.
const PAGE: &str = "<body><script>
    const marco = (poner = () => {}) => { const f = document.createElement('iframe'); poner(f); document.body.append(f); f.contentDocument; return f; };
    const ventanas = (n) => Array.from({ length: n }, () => marco().contentWindow);
</script>";

fn with_page(work: impl FnOnce(&mut Page) + Send + 'static) {
    spacious(|| {
        let mut page = open(&Rc::new(Web::default()), PAGE);
        work(&mut page);
        quiet(&page);
    });
}

#[test]
fn una_copia_es_igual_que_uno_preparado() {
    with_page(|page| {
        js(page, &format!("window.espejo = {MIRROR}; window.v = ventanas(4); 0"));
        // Dos preparados, para saber que la comparación vale; y cada uno con una copia.
        for pair in ["v[0], v[1]", "v[0], v[2]", "v[1], v[3]", "v[2], v[3]"] {
            let found = js(page, &format!("(([n, mal]) => (n > 5000 ? '' : n) + mal)(espejo({pair}))"));
            assert_eq!(found, "", "{pair}");
        }
        let names = "(w) => Reflect.ownKeys(w).map(String).join()";
        check(
            page,
            &[(
                &format!("const nombres = {names}; [v[1], v[2], v[3]].every((w) => nombres(w) === nombres(v[0]))"),
                "true",
            )],
        );
    });
}

#[test]
fn lo_que_cambia_uno_no_lo_ve_otro() {
    with_page(|page| {
        // Antes de que haya ningún marco, en cada uno de los dos preparados y en una copia.
        js(page, "window.ensucia = (w) => { w.Array.prototype.x = 1; w.Object.prototype.y = 2; w.Node.prototype.z = 3; delete w.Map.prototype.get; w.fetch = null; w.document.marca = 4; w.Element.prototype.append = null; w.Array.prototype[Symbol.iterator] = null; w.navigator.extra = 5; w.faro = 6; };
            window.mira = (w) => w.eval(`[[].x, ({}).y, document.z, typeof Map.prototype.get, typeof fetch, document.marca, typeof document.body.append, [...[7]][0], navigator.extra, typeof faro].join()`); 0");
        js(page, "window.v = []; for (let i = 0; i < 5; i++) { v.push(marco().contentWindow); ensucia(v[i]); } 0");
        check(page, &[("mira(marco().contentWindow)", ",,,function,function,,function,7,,undefined")]);
        js(page, "Array.prototype.x = 1; Node.prototype.z = 3; HTMLIFrameElement.prototype.propio = 1; 0");
        check(page, &[("mira(marco().contentWindow)", ",,,function,function,,function,7,,undefined")]);
        // Lo que guardan por dentro las clases tampoco es de dos: oyentes, temporizadores, almacenes de nodos, medidas.
        js(page, "window.a = marco().contentWindow; window.b = marco().contentWindow; window.visto = [];
            a.addEventListener('message', () => visto.push('a')); a.document.addEventListener('x', () => visto.push('ax')); b.document.addEventListener('x', () => visto.push('bx'));
            a.onresize = () => visto.push('ar'); a.performance.mark('uno'); a.customElements.define('x-a', class extends a.HTMLElement {});
            b.dispatchEvent(new b.Event('resize')); b.document.dispatchEvent(new b.Event('x')); a.document.dispatchEvent(new a.Event('x')); a.dispatchEvent(new a.Event('resize')); 0");
        check(
            page,
            &[
                ("visto.join()", "bx,ax,ar"),
                (
                    "[a, b].map((w) => [w.performance.getEntriesByType('mark').length, !!w.customElements.get('x-a'), w.onresize === null]).join('|')",
                    "1,true,false|0,false,true",
                ),
            ],
        );
    });
}

#[test]
fn cada_uno_sabe_donde_esta() {
    spacious(|| {
        let web = Rc::new(Web::default());
        for name in ["uno", "dos", "tres", "cuatro"] {
            web.put(&format!("https://a.test/{name}.html"), "", &format!("<title>{name}</title><body id={name}><script>onmessage = (e) => parent.postMessage('{name}:' + e.data + ':' + (e.ports.length), '*')</script>"));
        }
        let mut page = open(
            &web,
            "<body><script>var dicho = []; onmessage = (e) => dicho.push(e.data)</script><iframe src=/uno.html></iframe><iframe src=/dos.html></iframe><iframe name=t src=/tres.html></iframe><iframe src=/cuatro.html></iframe>",
        );
        run(&mut page, 50);
        check(
            &mut page,
            &[
                (
                    "const w = [0, 1, 2, 3].map((i) => frames[i]); w.map((w) => [w.location.pathname, w.document.title, w.document.body.id, w.name].join()).join('|')",
                    "/uno.html,uno,uno,|/dos.html,dos,dos,|/tres.html,tres,tres,t|/cuatro.html,cuatro,cuatro,",
                ),
                (
                    "w.every((w) => w.parent === window && w.top === window && w.self === w && w.window === w && w.document.defaultView === w && w.eval('this') === w && !w.closed)",
                    "true",
                ),
                (
                    "w.map((w) => w.performance.getEntriesByType('navigation')[0].name.slice(-8)).join()",
                    "uno.html,dos.html,res.html,tro.html",
                ),
                (
                    "w.every((w) => w.performance.timing.navigationStart === Math.round(w.performance.timeOrigin) && Math.abs(w.performance.timeOrigin - Date.now()) < 60000)",
                    "true",
                ),
                ("w.map((w) => w.document.readyState).join()", "complete,complete,complete,complete"),
                (
                    "w.every((w) => w.document instanceof w.HTMLDocument && !(w.document instanceof HTMLDocument) && w.document.constructor === w.HTMLDocument && w.document.body.ownerDocument === w.document)",
                    "true",
                ),
                (
                    "w[2].history.replaceState({ x: 1 }, '', '/otra'); w.map((w) => w.location.pathname + (w.history.state?.x ?? '')).join()",
                    "/uno.html,/dos.html,/otra1,/cuatro.html",
                ),
                ("w.forEach((w, i) => w.postMessage(i, '*')); 0", "0"),
            ],
        );
        run(&mut page, 20);
        check(&mut page, &[("dicho.join()", "uno:0:0,dos:1:0,tres:2:0,cuatro:3:0")]);
        // Lo que pide uno de dentro es suyo, y va a otro documento sin que cambie su ventana.
        check(&mut page, &[("const antes = frames[3]; frames[3].location = '/uno.html'; 0", "0")]);
        run(&mut page, 50);
        check(
            &mut page,
            &[(
                "[antes === frames[3], frames[3].document.title, frames[3].performance.getEntriesByType('navigation')[0].name.slice(-8)].join()",
                "true,uno,uno.html",
            )],
        );
        quiet(&page);
    });
}

#[test]
fn las_clases_entre_mundos() {
    with_page(|page| {
        js(page, "window.v = ventanas(4); 0");
        check(
            page,
            &[
                (
                    "const [, , a, b] = v; [a.Array === b.Array, new a.Array() instanceof b.Array, new a.Array() instanceof a.Array, new a.Array().constructor === a.Array, Array.isArray(new a.Array())].join()",
                    "false,false,true,true,true",
                ),
                (
                    "[a.document.body instanceof a.HTMLElement, a.document.body instanceof b.HTMLElement, a.document.body.constructor === a.HTMLBodyElement, a.document.createElement('p').constructor === a.HTMLParagraphElement].join()",
                    "true,false,true,true",
                ),
                (
                    "const e = a.document.createElement('p'); b.document.body.append(e); [e.ownerDocument === b.document, e instanceof a.HTMLElement, b.document.body.firstChild === e].join()",
                    "true,true,true",
                ),
                (
                    "try { a.document.querySelector('!') } catch (e) { [e instanceof a.DOMException, e instanceof b.DOMException, e.name].join() }",
                    "true,false,SyntaxError",
                ),
                (
                    "try { a.eval('null.x') } catch (e) { [e instanceof a.TypeError, e instanceof b.TypeError].join() }",
                    "true,false",
                ),
                (
                    "[a.structuredClone(new Map([[1, 2]])) instanceof a.Map, a.getComputedStyle(a.document.body).display, new a.URL('/x', 'https://a.test').href, new a.Event('x') instanceof a.Event].join()",
                    "true,block,https://a.test/x,true",
                ),
            ],
        );
        js(
            page,
            "a.fetch('data:,hola').then((r) => r.text()).then((t) => window.leido = t); a.document.fonts.ready.then((f) => window.listas = f === a.document.fonts); a.setTimeout(() => window.tarde = 1, 5); 0",
        );
        run(page, 50);
        check(page, &[("[leido, listas, tarde].join()", "hola,true,1")]);
    });
}

#[test]
fn de_todas_las_clases() {
    spacious(|| {
        let web = Rc::new(Web::default());
        web.put("https://b.test/", "", "<body><script>const w = []; for (let i = 0; i < 4; i++) { const f = document.createElement('iframe'); f.srcdoc = '<p>' + i; document.body.append(f); w.push(f); }
            onload = () => { let fuera; try { fuera = typeof w[3].contentWindow.eval('top.document'); } catch (e) { fuera = e.name; } parent.postMessage([w[3].contentDocument.body.textContent, w[3].contentWindow.origin, fuera].join(), '*'); }</script>");
        let mut page = open(&web, &format!("{PAGE}<script>var dicho = []; onmessage = (e) => dicho.push(e.data); ventanas(3);
            const d = (html, caja) => marco((f) => {{ if (caja !== undefined) f.sandbox = caja; f.srcdoc = html; }});
            const di = '<script>parent.postMessage([origin, isSecureContext, document.body?.id ?? \"\", [].concat(1).length].join(), \"*\")<\\/script>';
            window.s = d('<p id=x>hola'); window.mudo = d(di + '<p>no', 'allow-same-origin'); d(di, 'allow-scripts'); d(di, 'allow-scripts allow-same-origin');</script><iframe src=https://b.test/></iframe>"));
        run(&mut page, 100);
        check(
            &mut page,
            &[
                ("dicho.sort().join('|')", "3,https://b.test,SecurityError|https://a.test,true,,1|null,true,,1"),
                (
                    "[s.contentWindow.x === s.contentDocument.querySelector('p'), s.contentWindow.location.href].join()",
                    "true,about:srcdoc",
                ),
                (
                    "[mudo.contentDocument.body.textContent, mudo.contentDocument.querySelector('p') instanceof mudo.contentWindow.HTMLParagraphElement].join()",
                    "no,true",
                ),
                // Una que empieza en blanco y a la que se le escribe encima.
                (
                    "const w = marco().contentWindow; w.document.open(); w.document.write('<p id=y>uno<script>var z = y.firstChild.data + [].length</' + 'script>'); w.document.close(); [w.z, w.y.id].join()",
                    "uno0,y",
                ),
            ],
        );
    });
}

/// En una página que no es segura faltan cosas, y un documento XML no es de la misma clase.
#[test]
fn no_todos_los_modelos_valen() {
    spacious(|| {
        let web = Rc::new(Web::default());
        web.put("https://a.test/x.xml", "", "<?xml version='1.0'?><r><x id='e'/></r>");
        let mut page = open_at(&web, "http://c.test/", PAGE);
        check(
            &mut page,
            &[(
                "ventanas(4).map((w) => [w.isSecureContext, typeof w.caches, typeof w.crypto.subtle].join()).join('|')",
                "false,undefined,undefined|false,undefined,undefined|false,undefined,undefined|false,undefined,undefined",
            )],
        );
        let mut page = open(&web, PAGE);
        check(
            &mut page,
            &[(
                "ventanas(4).map((w) => [w.isSecureContext, typeof w.caches, typeof w.crypto.subtle].join()).join('|')",
                "true,object,object|true,object,object|true,object,object|true,object,object",
            )],
        );
        // Uno en medio de los otros, y cuatro seguidos.
        js(&mut page, "window.x = Array.from({ length: 4 }, () => marco((f) => f.src = '/x.xml')); 0");
        run(&mut page, 50);
        let classes = "[marco().contentDocument, ...x.map((f) => f.contentDocument), marco().contentDocument].map((d) => d.constructor.name + d.documentElement.localName + d.defaultView.document.documentElement.tagName).join()";
        check(
            &mut page,
            &[(
                classes,
                "HTMLDocumenthtmlHTML,XMLDocumentrr,XMLDocumentrr,XMLDocumentrr,XMLDocumentrr,HTMLDocumenthtmlHTML",
            )],
        );
    });
}

/// Al quitarlo se va entero; el modelo, con el último documento de su origen.
#[test]
fn se_sueltan() {
    spacious(|| {
        let web = Rc::new(Web::default());
        web.put("https://b.test/", "", "<body><script>for (let i = 0; i < 4; i++) { const f = document.createElement('iframe'); document.body.append(f); f.contentWindow.yo = f; }</script>");
        let mut page = open(&web, PAGE);
        page.clean();
        let empty = page.counts().1;
        let cycle = "{ const f = marco(); f.contentWindow.yo = f; f.contentDocument.body.dueño = f.contentWindow; f.remove(); } 0";
        js(&mut page, &format!("for (let i = 0; i < 3; i++) {cycle}"));
        run(&mut page, 50);
        page.clean();
        let with_model = page.counts().1;
        assert!(with_model > empty + 5000, "el modelo se queda: {empty} → {with_model}");
        js(&mut page, &format!("for (let i = 0; i < 10; i++) {cycle}"));
        run(&mut page, 50);
        page.clean();
        assert!(page.counts().1 < with_model + 100, "{with_model} → {}", page.counts().1);
        // Otro origen tiene el suyo, y se va con su montón.
        js(&mut page, "window.b = marco((f) => f.src = 'https://b.test/'); 0");
        run(&mut page, 100);
        assert!(page.counts().1 > with_model + 30_000);
        js(&mut page, "b.remove(); b = null; 0");
        run(&mut page, 50);
        page.clean();
        assert!(page.counts().1 < with_model + 200, "{with_model} → {}", page.counts().1);
        quiet(&page);
        drop(page);
        assert_eq!(Rc::strong_count(&web), 1);
    });
}

/// Abrir marcos mientras la página crea basura y se limpia a todas horas.
#[test]
fn con_el_recolector_en_medio() {
    with_page(|page| {
        js(
            page,
            "window.v = []; window.basura = () => { for (let i = 0; i < 20000; i++) { const o = {}; o.yo = o; } }; 0",
        );
        for turn in 0..8 {
            js(page, "basura(); v.push(marco().contentWindow); basura(); 0");
            if turn % 2 == 0 {
                page.clean_recent()
            } else {
                page.clean()
            }
            run(page, 20);
        }
        check(
            page,
            &[(
                "v.map((w, i) => { w.document.body.innerHTML = `<b>${i}</b>`; return w.document.querySelector('b').textContent + w.eval('[1, 2].map((x) => x * 2).join(\"\")'); }).join()",
                "024,124,224,324,424,524,624,724",
            )],
        );
        js(page, &format!("window.espejo = {MIRROR}; 0"));
        // Los dos primeros y los demás han pasado por lo mismo.
        check(page, &[("espejo(v[0], v[7])[1]", "")]);
    });
}
