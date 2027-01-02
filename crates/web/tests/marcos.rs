//! `<iframe>`: qué se abre, quién puede ver a quién y a quién le llega lo que hace la persona.

mod comun;

use std::rc::Rc;

use comun::*;
use faro_base::{Color, Point};
use faro_gfx::Surface;
use faro_web::{Mouse, Page, Wheel};

/// El color de un punto de la página, como `#rrggbb`.
fn pixel(page: &mut Page, x: u32, y: u32) -> String {
    let list = page.paint();
    let mut surface = Surface::new(800, 600);
    surface.fill(Color::WHITE);
    faro_paint::Rasterizer::new().draw(&list, &mut surface, 1.0);
    let [r, g, b, _] = surface.pixel(x, y).expect("está dentro");
    format!("#{r:02x}{g:02x}{b:02x}")
}

#[test]
fn del_mismo_origen() {
    both_ways(|| {
        let web = Rc::new(Web::default());
        web.put("https://a.test/dir/hijo.html", "", "<!DOCTYPE html><title>hijo</title><body id=b><p>Hola<script>var propio = 5; parent.visto = document.title; window.name += '!'</script>");
        let mut page = open(
            &web,
            "<body><script>addEventListener('load', () => orden.push('página')); var orden = []</script><iframe id=f name=uno src=hijo.html onload='orden.push(contentDocument.title)'></iframe>",
        );
        check(
            &mut page,
            &[
                ("orden.join()", "hijo,página"),
                ("visto", "hijo"),
                ("f.contentDocument.body.id + f.contentWindow.propio", "b5"),
                ("f.contentDocument.location.href", "https://a.test/dir/hijo.html"),
                (
                    "[frames.length, frames[0] === f.contentWindow, window['uno!'] === f.contentWindow, frames.uno].join()",
                    "1,true,true,",
                ),
                (
                    "const w = f.contentWindow; [w.parent === window, w.top === window, w.frameElement === f, w.window === w, w.self === w, w.name].join()",
                    "true,true,true,true,true,uno!",
                ),
                (
                    "[w.document === f.contentDocument, w.document.defaultView === w, w.eval('window') === w, w.eval('this') === w, w.eval('globalThis') === w].join()",
                    "true,true,true,true,true",
                ),
                // Cada documento tiene sus clases.
                (
                    "[w.Array === Array, new w.Array() instanceof Array, f.contentDocument.body instanceof HTMLElement, f.contentDocument.body instanceof w.HTMLElement].join()",
                    "false,false,false,true",
                ),
                ("[parent === window, top === window, frameElement].join()", "true,true,"),
                (
                    "w.nueva = 3; [w.eval('nueva'), 'nueva' in w, delete w.nueva, 'nueva' in w, Object.keys(w).includes('propio')].join()",
                    "3,true,true,false,true",
                ),
                (
                    "try { w.eval('null.x') } catch (e) { [e instanceof w.TypeError, e instanceof TypeError].join() }",
                    "true,false",
                ),
                ("Object.prototype.toString.call(w)", "[object Window]"),
            ],
        );
        quiet(&page);
    });
}

#[test]
fn en_blanco_y_con_srcdoc() {
    both_ways(|| {
        let web = Rc::new(Web::default());
        let mut page = open(
            &web,
            "<base href='https://a.test/otro/'><body><iframe id=s srcdoc='<p id=p>uno&amp;amp;dos<a href=x>'></iframe>",
        );
        check(
            &mut page,
            &[
                ("s.contentDocument.getElementById('p').firstChild.data", "uno&dos"),
                (
                    "[s.contentWindow.location.href, s.contentDocument.compatMode, s.contentWindow.origin].join()",
                    "about:srcdoc,CSS1Compat,https://a.test",
                ),
                ("s.contentDocument.querySelector('a').href", "https://a.test/otro/x"),
                // `load` del que está en blanco llega antes de seguir.
                (
                    "var n = 0; const f = document.createElement('iframe'); f.onload = () => n++; const antes = f.contentWindow; document.body.append(f); [antes, n, f.contentDocument.URL, f.contentDocument.readyState, f.contentDocument.body.childNodes.length].join()",
                    ",1,about:blank,complete,0",
                ),
                ("f.contentDocument.body.innerHTML = '<b>x</b>'; f.contentDocument.body.textContent", "x"),
                (
                    "const d = f.contentDocument; d.open(); d.write('<title>t</title><p>a'); d.write('<script>var y = 1 + 1; document.write(\"<i>\" + y + \"</i>\")</' + 'script>'); d.close(); [f.contentDocument === d, d.title, d.body.textContent.slice(0, 1), d.querySelector('i').textContent, f.contentWindow.y].join()",
                    "true,t,a,2,2",
                ),
                (
                    "const vieja = f.contentWindow; f.remove(); [vieja.closed, f.contentWindow, frames.length].join()",
                    "true,,1",
                ),
                ("document.body.append(f); [f.contentWindow === vieja, frames.length, n].join()", "false,2,2"),
            ],
        );
        // Escribir el documento dentro también cuenta como cargar.
        run(&mut page, 10);
        quiet(&page);
        check(&mut page, &[("s.srcdoc = 'otro'; s.contentDocument.body.textContent.length > 3", "true")]);
        run(&mut page, 10);
        check(&mut page, &[("s.contentDocument.body.textContent", "otro")]);
    });
}

#[test]
fn nodos_que_cambian_de_documento() {
    both_ways(|| {
        let web = Rc::new(Web::default());
        let mut page = open(
            &web,
            "<body><iframe id=f srcdoc='<style>b{color:red}</style><div id=d></div>'></iframe><div id=caja><b id=b data-x=1>hola<i>!</i></b></div>",
        );
        check(
            &mut page,
            &[
                (
                    "var clics = 0; const b = document.getElementById('b'), i = b.firstElementChild, d = f.contentDocument.getElementById('d'); b.mia = 7; i.onclick = () => clics++; d.appendChild(b) === b",
                    "true",
                ),
                (
                    "[b.ownerDocument === f.contentDocument, b.parentNode === d, b.isConnected, caja.childNodes.length, b.mia, b.firstElementChild === i, d.innerHTML].join()",
                    "true,true,true,0,7,true,<b id=\"b\" data-x=\"1\">hola<i>!</i></b>",
                ),
                (
                    "[f.contentWindow.getComputedStyle(b).color, b.dataset.x, b instanceof HTMLElement && !(b instanceof f.contentWindow.HTMLElement)].join()",
                    "rgb(255, 0, 0),1,true",
                ),
                ("i.click(); b.getBoundingClientRect().width > 0 && clics", "1"),
                (
                    "caja.append('a', b, 'z'); [caja.textContent, d.childNodes.length, b.ownerDocument === document].join()",
                    "ahola!z,0,true",
                ),
                (
                    "const copia = document.importNode(d, true); [copia.id, copia.ownerDocument === document, d.isConnected].join()",
                    "d,true,true",
                ),
                (
                    "[document.contains(d), b.contains(d), d.isSameNode(d), b.isEqualNode(d), document.body.compareDocumentPosition(d) & 1].join()",
                    "false,false,true,false,1",
                ),
                ("try { caja.removeChild(d) } catch (e) { e.name }", "NotFoundError"),
                (
                    "Element.prototype.getAttribute.call(d, 'id') + Node.prototype.appendChild.call(d, document.createElement('u')).ownerDocument.URL",
                    "dabout:srcdoc",
                ),
                // Un observador de aquí puede mirar un documento de allí.
                (
                    "var vistos = []; new MutationObserver((l) => vistos.push(l[0].target.id)).observe(d, { childList: true }); d.append('x'); 0",
                    "0",
                ),
                ("vistos.join()", "d"),
                // Y la plantilla y el árbol de sombra van con su dueño.
                (
                    "const t = document.createElement('template'); t.innerHTML = '<s>1</s>'; const h = document.createElement('div'); h.attachShadow({ mode: 'open' }).innerHTML = '<q>2</q>'; const raiz = h.shadowRoot; d.append(t, h); [t.content.firstChild.tagName, h.shadowRoot === raiz, raiz.querySelector('q').textContent, raiz.host === h].join()",
                    "S,true,2,true",
                ),
            ],
        );
        quiet(&page);
    });
}

#[test]
fn de_otro_origen_no_se_ve_nada() {
    both_ways(|| {
        let web = Rc::new(Web::default());
        web.put("https://b.test/x.html", "", "<title>secreto</title><body><iframe name=dentro srcdoc=x></iframe><script>addEventListener('message', (e) => e.source.postMessage({ eco: e.data, de: e.origin, yo: origin, padre: (() => { try { return parent.document } catch (e) { return e.name } })() }, e.origin)); try { frameElement } catch (e) {} parent.postMessage(['listo', frameElement], '*')</script>");
        let mut page = open(
            &web,
            "<body><script>var llegado = []; addEventListener('message', (e) => llegado.push([e.data, e.origin, e.source === frames[0], e.isTrusted]))</script><iframe id=f src=https://b.test/x.html></iframe>",
        );
        let blocked = "Failed to read a named property 'document' from 'Window': Blocked a frame with origin \"https://a.test\" from accessing a cross-origin frame.";
        check(
            &mut page,
            &[
                ("JSON.stringify(llegado)", "[[[\"listo\",null],\"https://b.test\",true,true]]"),
                ("f.contentDocument", "null"),
                (
                    "const w = f.contentWindow; let error; try { w.document } catch (e) { error = e } [error.name, error.message, error.code, error instanceof DOMException].join('|')",
                    &format!("SecurityError|{blocked}|18|true"),
                ),
                (
                    "[w === frames[0], w.closed, w.length, w.window === w, w.self === w, w.frames === w, w.parent === window, w.top === window, w.opener].join()",
                    "true,false,1,true,true,true,true,true,",
                ),
                (
                    "const falla = (g) => { try { return String(g()) } catch (e) { return e.name } }; [falla(() => w.name), falla(() => w.nueva = 1), falla(() => delete w.x), falla(() => 'x' in w), falla(() => w.location.href), falla(() => w.localStorage), falla(() => Object.defineProperty(w, 'x', { value: 1 })), falla(() => w[Symbol.iterator])].join()",
                    ["SecurityError"; 8].join(",").as_str(),
                ),
                (
                    "[Object.getPrototypeOf(w), falla(() => Object.setPrototypeOf(w, {})), falla(() => Object.preventExtensions(w)), w.then, Object.keys(w).length, String(Object.getOwnPropertyDescriptor(w, 'parent').writable)].join()",
                    ",SecurityError,SecurityError,,0,false",
                ),
                (
                    "[typeof w.postMessage, w.postMessage === w.postMessage, w.postMessage instanceof Function, w.location === w.location, Object.getPrototypeOf(w.location)].join()",
                    "function,true,true,true,",
                ),
                // Los de dentro se ven, y también son ajenos.
                (
                    "[w.dentro === w[0], falla(() => w.dentro.document), falla(() => w[1])].join()",
                    "true,SecurityError,SecurityError",
                ),
                // Una función del otro lado no se puede sacar de ninguna parte.
                (
                    "falla(() => w.postMessage(() => {}, '*')) + falla(() => w.postMessage(1, 'esto no'))",
                    "DataCloneErrorSyntaxError",
                ),
                (
                    "llegado.length = 0; w.postMessage({ a: [1, new Date(5)] }, 'https://b.test/lo-que-sea'); w.postMessage('perdido', 'https://c.test'); Promise.resolve(w).then((v) => { llegado.push(v === w) }); 0",
                    "0",
                ),
            ],
        );
        run(&mut page, 10);
        check(
            &mut page,
            &[(
                "llegado.shift() + JSON.stringify(llegado)",
                "true[[{\"eco\":{\"a\":[1,\"1970-01-01T00:00:00.005Z\"]},\"de\":\"https://a.test\",\"yo\":\"https://b.test\",\"padre\":\"SecurityError\"},\"https://b.test\",true,true]]",
            )],
        );
        assert_eq!(
            console(&page),
            "Failed to execute 'postMessage' on 'DOMWindow': The target origin provided ('https://c.test') does not match the recipient window's origin ('https://b.test')."
        );
        // Se puede llevar a otro sitio, y al volver a este origen se vuelve a ver, con la misma ventana.
        web.put("https://a.test/y.html", "", "<title>y</title>");
        check(&mut page, &[("w.location = '/y.html'; 0", "0")]);
        run(&mut page, 10);
        check(&mut page, &[("[w === f.contentWindow, w.document.title, f.contentDocument.title].join()", "true,y,y")]);
        quiet(&page);
    });
}

#[test]
fn aislados() {
    both_ways(|| {
        let web = Rc::new(Web::default());
        web.put("https://a.test/x.html", "", "<body><script>const f = (g) => { try { return String(g()) } catch (e) { return e.name } }; parent.postMessage([origin, f(() => document.cookie), f(() => localStorage), f(() => parent.document), f(() => { top.location = '/robo'; return 'nada' })], '*')</script>");
        web.put("https://a.test/form.html", "", "<form action=/enviado><input name=a value=1></form><script>document.forms[0].submit(); parent.postMessage('sigo', '*'); open('/ventana')</script>");
        web.put(
            "https://a.test/csp.html",
            "content-security-policy: sandbox allow-scripts",
            "<script>parent.postMessage(origin, '*')</script>",
        );
        let mut page = open(
            &web,
            "<body><script>var llegado = []; addEventListener('message', (e) => llegado.push(e.origin, ...[e.data].flat()))</script><iframe id=f sandbox=allow-scripts src=/x.html></iframe>",
        );
        check(
            &mut page,
            &[
                ("llegado.join()", "null,null,SecurityError,SecurityError,SecurityError,nada"),
                ("[f.contentDocument, f.sandbox.contains('allow-scripts')].join()", ",true"),
            ],
        );
        assert!(page.take_navigation().is_none(), "no puede llevarse la página");
        assert!(console(&page).contains("no puede llevarse la página entera"));
        assert_eq!(
            web.orders.borrow().iter().filter(|o| o.is_opaque).count(),
            0,
            "el propio documento lo pide la página"
        );
        // Sin `allow-scripts` no se ejecuta nada, ni lo que haya en los atributos.
        check(
            &mut page,
            &[(
                "f.sandbox = 'allow-same-origin'; window.tocado = 0; f.srcdoc = '<body onload=\"parent.tocado++\"><script>parent.tocado++</' + 'script><noscript>sin guiones</noscript><a href=\"javascript:parent.tocado++\">'; 0",
                "0",
            )],
        );
        run(&mut page, 10);
        check(
            &mut page,
            &[(
                "f.contentDocument.querySelector('a').click(); [tocado, f.contentDocument.querySelector('noscript').childNodes[0].data].join()",
                "0,sin guiones",
            )],
        );
        check(
            &mut page,
            &[(
                "llegado.length = 0; f.removeAttribute('srcdoc'); f.sandbox = 'allow-scripts'; f.src = '/form.html'; 0",
                "0",
            )],
        );
        run(&mut page, 10);
        check(&mut page, &[("llegado.join()", "null,sigo")]);
        let said = console(&page);
        assert!(said.contains("'allow-forms'") && said.contains("no puede abrir otras ventanas"), "{said}");
        assert!(page.take_navigation().is_none());
        // Un documento también puede aislarse a sí mismo.
        check(&mut page, &[("llegado.length = 0; f.removeAttribute('sandbox'); f.src = '/csp.html'; 0", "0")]);
        run(&mut page, 10);
        check(&mut page, &[("llegado.join() + f.contentDocument", "null,nullnull")]);
    });
}

#[test]
fn quien_se_deja_enmarcar() {
    both_ways(|| {
        let web = Rc::new(Web::default());
        web.put(
            "https://b.test/no.html",
            "x-frame-options: DENY",
            "<script>parent.postMessage('dentro', '*')</script>",
        );
        web.put(
            "https://b.test/csp.html",
            "content-security-policy: frame-ancestors https://c.test",
            "<script>parent.postMessage('dentro', '*')</script>",
        );
        web.put(
            "https://b.test/si.html",
            "x-frame-options: DENY\ncontent-security-policy: frame-ancestors a.test",
            "<script>parent.postMessage('dentro', '*')</script>",
        );
        let mut page = open(
            &web,
            "<body><script>var llegado = [], cargas = 0; addEventListener('message', (e) => llegado.push(e.data))</script><iframe onload=cargas++ src=https://b.test/no.html></iframe><iframe onload=cargas++ src=https://b.test/csp.html></iframe>",
        );
        check(
            &mut page,
            &[("[llegado.length, cargas, frames[0].length, document.readyState].join()", "0,2,0,complete")],
        );
        let said = console(&page);
        assert!(said.contains("X-Frame-Options: deny") && said.contains("frame-ancestors https://c.test"), "{said}");
        let mut page = open(
            &web,
            "<body><script>var llegado = []; addEventListener('message', (e) => llegado.push(e.data))</script><iframe src=https://b.test/si.html></iframe>",
        );
        check(&mut page, &[("llegado.join()", "dentro")]);
        quiet(&page);
        // Ni archivos ni páginas del navegador, tampoco por el camino de la navegación ni desde dentro.
        web.orders.borrow_mut().clear();
        let mut page = open(
            &web,
            "<body><iframe id=a src=file:///etc/hosts></iframe><iframe id=b src=faro:ajustes></iframe><iframe id=c></iframe><script>c.contentWindow.location = 'file:///etc/hosts'; top.location = 'file:///etc/hosts'; c.contentDocument.write('<iframe src=file:///etc/passwd></iframe>'); c.contentDocument.close()</script>",
        );
        assert_eq!(web.asked(), "");
        assert!(page.take_navigation().is_none());
        assert_eq!(console(&page).lines().count(), 5);
        check(&mut page, &[("[a.contentDocument.body.childNodes.length, document.readyState].join()", "0,complete")]);
    });
}

#[test]
fn ni_sin_fin_ni_demasiados() {
    both_ways(|| {
        let web = Rc::new(Web::default());
        web.put("https://a.test/yo.html", "", "<title>yo</title><iframe src=/yo.html></iframe>");
        web.put("https://b.test/?1", "", "<iframe src=https://c.test/?2></iframe>");
        let mut page = open(&web, "<body><iframe src=/yo.html></iframe>");
        check(
            &mut page,
            &[(
                "let n = 0; for (let w = window; w.length; w = w[0]) n++; [n, document.readyState].join()",
                "3,complete",
            )],
        );
        assert!(console(&page).contains("se incluye a sí misma"));
        // Cada uno con otra dirección: los corta la profundidad.
        for n in 0..20 {
            web.put(&format!("https://a.test/n{n}"), "", &format!("<iframe src=/n{}></iframe>", n + 1));
        }
        let mut page = open(&web, "<body><iframe src=/n0></iframe>");
        run(&mut page, 100);
        check(&mut page, &[("let n = 0; for (let w = window; w.length; w = w[0]) n++; n", "8")]);
        // Muchos a la vez. Los que sobran están, pero vacíos.
        let mut page = open(
            &web,
            "<body><script>for (let i = 0; i < 100; i++) document.body.append(document.createElement('iframe'))</script>",
        );
        check(&mut page, &[("[frames.length, document.querySelectorAll('iframe')[99].contentWindow].join()", "64,")]);
        // Quitarlos deja sitio, y no se acumulan.
        check(
            &mut page,
            &[(
                "document.body.replaceChildren(); let bien = 0; for (let i = 0; i < 40; i++) { const f = document.createElement('iframe'); document.body.append(f); if (f.contentDocument.body) bien++; f.remove(); } [bien, frames.length].join()",
                "40,0",
            )],
        );
        run(&mut page, 10);
    });
}

#[test]
fn navegar_dentro() {
    both_ways(|| {
        let web = Rc::new(Web::default());
        web.put(
            "https://a.test/1",
            "",
            "<title>uno</title><a id=a href=/2>x</a><a id=b href=/3 target=otro>y</a><a id=c href=/4 target=_top>z</a>",
        );
        web.put("https://a.test/2", "", "<title>dos</title><p id=z>");
        web.put("https://a.test/3", "", "<title>tres</title>");
        web.put("https://a.test/buscar?q=a%20b", "", "<title>buscado</title>");
        web.put("https://a.test/buscar?q=a+b", "", "<title>buscado</title>");
        let mut page = open(
            &web,
            "<body><iframe id=f src=/1></iframe><iframe id=g name=otro></iframe><form action=/buscar target=otro><input name=q value='a b'></form><script>const t = () => f.contentDocument.title + ',' + g.contentDocument.title + ',' + history.length</script>",
        );
        check(
            &mut page,
            &[
                ("t()", "uno,,1"),
                (
                    "f.contentDocument.getElementById('b').click(); f.contentDocument.getElementById('a').click(); 0",
                    "0",
                ),
            ],
        );
        run(&mut page, 10);
        check(&mut page, &[("t()", "dos,tres,3")]);
        assert_eq!(page.depth(), (2, 0));
        check(
            &mut page,
            &[(
                "f.contentWindow.location.hash = 'z'; [t(), f.contentWindow.location.href].join()",
                "dos,tres,4,https://a.test/2#z",
            )],
        );
        // Atrás: primero el punto, luego el documento, que ha sido lo último, y luego el del otro marco.
        for expected in ["dos,tres,4,https://a.test/2", "uno,tres,4,https://a.test/1", "uno,,4,https://a.test/1"] {
            assert!(page.go(-1));
            run(&mut page, 10);
            check(&mut page, &[("[t(), f.contentWindow.location.href].join()", expected)]);
        }
        assert!(!page.go(-1), "ya no es de esta página");
        assert!(page.go(2));
        run(&mut page, 10);
        check(&mut page, &[("t()", "dos,tres,4")]);
        check(&mut page, &[("document.forms[0].submit(); 0", "0")]);
        run(&mut page, 10);
        check(&mut page, &[("t()", "dos,buscado,4"), ("f.src = '/1'; 0", "0")]);
        run(&mut page, 10);
        // Lo de dentro puede llevar a otro sitio la página, si es del mismo origen o alguien lo ha tocado.
        check(&mut page, &[("f.contentDocument.getElementById('c').click(); 0", "0")]);
        assert_eq!(page.take_navigation().map(|to| (to.url, to.in_new_tab)), Some(("https://a.test/4".into(), false)));
        // `replace` y volver a cargar no dejan rastro.
        check(&mut page, &[("var antes = history.length; f.contentWindow.location.replace('/3'); 0", "0")]);
        run(&mut page, 10);
        check(&mut page, &[("[t(), history.length === antes].join()", "tres,buscado,5,true")]);
        web.put("https://b.test/", "", "<script>top.location = 'https://b.test/robo'</script>");
        check(&mut page, &[("f.src = 'https://b.test/'; 0", "0")]);
        run(&mut page, 10);
        assert!(page.take_navigation().is_none(), "nadie ha tocado nada");
        quiet_except(&page, "la persona no ha hecho nada");
    });
}

fn quiet_except(page: &Page, wanted: &str) {
    let said = console(page);
    assert!(said.contains(wanted) && said.lines().count() == 1, "{said}");
}

#[test]
fn se_ven_y_se_mueven() {
    both_ways(|| {
        let web = Rc::new(Web::default());
        let mut page = open(
            &web,
            "<style>body{margin:0}iframe{position:absolute;left:100px;top:50px;width:200px;height:100px;border:10px solid blue;padding:5px}</style><iframe id=f srcdoc='<style>body{margin:0;height:300px;background:#0f0}@media(max-width:150px){body{background:red}}div{height:100px}</style><div></div><div style=background:#f0f></div>'></iframe><div style='height:2000px'>",
        );
        assert_eq!(
            [
                pixel(&mut page, 105, 55),
                pixel(&mut page, 112, 62),
                pixel(&mut page, 120, 70),
                pixel(&mut page, 313, 163),
                pixel(&mut page, 400, 70)
            ]
            .concat(),
            "#0000ff#ffffff#00ff00#00ff00#ffffff"
        );
        check(
            &mut page,
            &[(
                "[f.contentWindow.innerWidth, f.contentWindow.innerHeight, f.contentDocument.documentElement.clientHeight, f.contentWindow.scrollY].join()",
                "200,100,100,0",
            )],
        );
        assert!(!page.needs_paint());
        // La rueda mueve lo de dentro hasta el final; luego, la página.
        let at = Point::new(200.0, 100.0);
        assert!(page.wheel(&Wheel::fine(at, Point::new(0.0, 100.0), NONE)).is_done() && page.needs_paint());
        assert_eq!(pixel(&mut page, 200, 100), "#ff00ff");
        check(&mut page, &[("[f.contentWindow.scrollY, scrollY].join()", "100,0")]);
        assert!(page.wheel(&Wheel::fine(at, Point::new(0.0, 100.0), NONE)).is_done());
        assert!(page.wheel(&Wheel::fine(at, Point::new(0.0, 30.0), NONE)).is_done());
        check(&mut page, &[("[f.contentWindow.scrollY, scrollY].join()", "200,30"), ("scrollTo(0, 0); 0", "0")]);
        // Cambiar de tamaño lo sabe el de dentro.
        check(
            &mut page,
            &[(
                "var r = 0; f.contentWindow.onresize = () => r++; f.style.width = '120px'; f.contentWindow.innerWidth",
                "120",
            )],
        );
        run(&mut page, 20);
        assert_eq!(pixel(&mut page, 150, 100), "#ff0000");
        check(
            &mut page,
            &[("r", "1"), ("f.style.display = 'none'; [f.contentWindow.innerWidth, frames.length].join()", "0,1")],
        );
        assert_eq!(pixel(&mut page, 150, 100), "#ffffff");
        quiet(&page);
    });
}

#[test]
fn la_persona_toca_dentro() {
    both_ways(|| {
        let web = Rc::new(Web::default());
        web.put("https://b.test/", "", "<style>body{margin:0}input{position:absolute;left:0;top:0;width:100px;height:20px}button{position:absolute;left:0;top:40px;width:50px;height:20px}</style><input id=i><button>x</button><script>const m = []; for (const n of ['mousedown', 'click', 'mouseover', 'mouseleave', 'keydown', 'focus', 'blur']) addEventListener(n, (e) => { m.push(n + (e.clientX ?? e.key ?? '') + (e.target === window ? 'w' : '')); parent.postMessage([m.join(), i.value, document.activeElement.tagName, document.hasFocus()], '*') }, n === 'mouseleave')</script>");
        let mut page = open(
            &web,
            "<style>body{margin:0}iframe{position:absolute;left:100px;top:100px;border:0}#k{position:absolute;left:0;top:0}</style><input id=k><iframe id=f src=https://b.test/></iframe><script>var dentro, m = []; onmessage = (e) => { dentro = e.data }; for (const n of ['mousedown', 'click', 'mouseover', 'mousemove', 'keydown']) addEventListener(n, (e) => m.push(n + e.target.id))</script>",
        );
        click(&mut page, 5.0, 5.0);
        check(
            &mut page,
            &[(
                "[document.activeElement.id, m.splice(0).join()].join('|')",
                "k|mouseoverk,mousemovek,mousedownk,clickk",
            )],
        );
        click(&mut page, 110.0, 110.0);
        for key in ["h", "i"] {
            page.key(true, key, "", NONE, false);
            page.text(key);
            page.key(false, key, "", NONE, false);
        }
        run(&mut page, 5);
        check(
            &mut page,
            &[
                (
                    "[document.activeElement.id, document.hasFocus(), k.value, m.splice(0).join()].join('|')",
                    "f|true||mouseoverf",
                ),
                ("dentro.join('|')", "mouseover10,mousedown10,focusw,click10,keydownh,keydowni|h|INPUT|true"),
            ],
        );
        let caret = page.caret().expect("se está escribiendo").rect;
        assert!(caret.x > 105.0 && caret.x < 130.0 && caret.y >= 100.0 && caret.y < 120.0, "{caret:?}");
        js(&mut page, "document.body.style.height = '5000px'; scrollTo(0, 400); 0");
        assert_eq!(page.caret(), None, "el marco ha quedado por encima de la ventana");
        js(&mut page, "document.body.style.height = ''; scrollTo(0, 0); 0");
        assert_eq!(page.cursor(), "text");
        // Arrastrar fuera sigue siendo cosa del marco en el que se pulsó.
        page.mouse(Point::new(110.0, 110.0), Mouse::Down { button: 0, clicks: 1 }, NONE);
        page.mouse(Point::new(5.0, 5.0), Mouse::Move, NONE);
        check(&mut page, &[("m.join()", "")]);
        page.mouse(Point::new(5.0, 5.0), Mouse::Up { button: 0, clicks: 1 }, NONE);
        // Volver a la página: el de dentro pierde el teclado y el ratón.
        click(&mut page, 5.0, 5.0);
        page.text("z");
        run(&mut page, 5);
        check(
            &mut page,
            &[(
                "[document.activeElement.id, k.value, dentro[0].includes('mouseleave'), dentro[0].endsWith('blurw'), dentro[3]].join('|')",
                "k|z|true|true|false",
            )],
        );
        // El tabulador entra, recorre lo de dentro y sale.
        check(&mut page, &[("k.focus(); 0", "0")]);
        let tab = |page: &mut Page| {
            page.key(true, "Tab", "Tab", NONE, false);
            run(page, 5);
        };
        tab(&mut page);
        page.text("q");
        run(&mut page, 5);
        check(&mut page, &[("[document.activeElement.id, dentro[2]].join()", "f,INPUT")]);
        tab(&mut page);
        page.key(true, "a", "KeyA", NONE, false);
        run(&mut page, 5);
        check(&mut page, &[("[dentro[1], dentro[2]].join()", "qhi,BUTTON".replace("qhi", "q").as_str())]);
        tab(&mut page);
        check(&mut page, &[("document.activeElement.tagName", "BODY")]);
        quiet(&page);
    });
}

#[test]
fn para_luego() {
    both_ways(|| {
        let web = Rc::new(Web::default());
        web.put("https://a.test/x", "", "<title>x</title>");
        web.put("https://a.test/y", "", "<title>y</title>");
        let mut page = open(
            &web,
            "<body><iframe id=c loading=lazy src=/x></iframe><div style=height:5000px></div><iframe id=l loading=lazy src=/y onload='window.listo = 1'></iframe>",
        );
        assert_eq!(web.asked(), "https://a.test/x");
        check(
            &mut page,
            &[
                (
                    "[document.readyState, c.contentDocument.title, l.contentDocument.URL, typeof listo].join()",
                    "complete,x,about:blank,undefined",
                ),
                ("scrollTo(0, 4000); 0", "0"),
            ],
        );
        run(&mut page, 20);
        assert_eq!(web.asked(), "https://a.test/y");
        check(&mut page, &[("[l.contentDocument.title, listo].join()", "y,1")]);
        // Un marco lento retrasa el `load` de la página, y se puede cancelar yéndose a otro sitio.
        web.is_slow.set(true);
        let mut page = open(
            &web,
            "<body><iframe id=f src=/x></iframe><script>onload = () => window.fin = f.contentDocument.title</script>",
        );
        check(
            &mut page,
            &[("[document.readyState, typeof fin].join()", "interactive,undefined"), ("f.src = '/y'; 0", "0")],
        );
        assert!(page.is_loading());
        web.catch_up();
        run(&mut page, 10);
        check(&mut page, &[("[document.readyState, fin].join()", "complete,y")]);
        quiet(&page);
    });
}

#[test]
fn mensajes_copiados() {
    both_ways(|| {
        let web = Rc::new(Web::default());
        web.put("https://b.test/", "", "<script>onmessage = ({ data, ports, source }) => { if (ports[0]) { ports[0].onmessage = (e) => { e.target.postMessage(e.data * 2) }; ports[0].postMessage('hola'); return } parent.postMessage([Object.prototype.toString.call(data.m), data.m.get('k') === data.o, data.o.yo === data.o, data.b instanceof ArrayBuffer, data.v[1], data.v.buffer === data.b, data.e instanceof RangeError, data.e.message, data.big, data.d.getTime(), data.r.flags, data.s.has(3), 1 in data.h, data.h.length, data.h.x, data.t], '*') }</script>");
        let mut page = open(
            &web,
            "<body><iframe id=f src=https://b.test/></iframe><script>var llegado = []; onmessage = (e) => llegado.push(e.data)</script>",
        );
        check(
            &mut page,
            &[(
                "const b = new Uint8Array([1, 200, 3]).buffer, o = { ñ: 'año' }; o.yo = o; const h = [1, , 3]; h.x = 'y'; f.contentWindow.postMessage({ o, m: new Map([['k', o]]), b, v: new Uint8Array(b), e: new RangeError('mal'), big: 12345678901234567890n, d: new Date(7), r: /a/gi, s: new Set([3]), h, t: '\\ud800€' }, '*', [b]); [b.byteLength, b.detached].join()",
                "0,true",
            )],
        );
        run(&mut page, 10);
        check(
            &mut page,
            &[
                (
                    "llegado.pop().map(String).join('|')",
                    "[object Map]|true|true|true|200|true|true|mal|12345678901234567890|7|gi|true|false|3|y|\u{fffd}€",
                ),
                (
                    "const c = new MessageChannel(); c.port1.onmessage = (e) => { llegado.push(e.data); if (e.data === 'hola') c.port1.postMessage(21) }; f.contentWindow.postMessage(0, '*', [c.port2]); let e1; try { c.port2.postMessage(1); f.contentWindow.postMessage(0, '*', [c.port2]) } catch (e) { e1 = e.name } e1",
                    "DataCloneError",
                ),
            ],
        );
        run(&mut page, 10);
        check(&mut page, &[("llegado.join()", "hola,42")]);
        // Lo que no se puede copiar no se lleva nada por delante.
        check(
            &mut page,
            &[
                (
                    "const x = new ArrayBuffer(4); let e2; try { f.contentWindow.postMessage({ f() {} }, '*', [x]) } catch (e) { e2 = e.name + e.message } [e2, x.byteLength].join('|')",
                    "DataCloneErrorFailed to execute 'postMessage' on 'Window': f() {} could not be cloned.|4",
                ),
                (
                    "[document.body, window, new WeakMap(), Promise.resolve(), new Event('x'), Symbol('s')].map((v) => { try { structuredClone(v); return 'sí' } catch (e) { return e.name } }).join()",
                    ["DataCloneError"; 6].join(",").as_str(),
                ),
            ],
        );
        quiet(&page);
    });
}

#[test]
fn lo_que_queda_al_irse() {
    both_ways(|| {
        let web = Rc::new(Web::default());
        web.put("https://a.test/x", "", "<body><script>onunload = () => parent.adiós = (parent.adiós ?? 0) + 1; setInterval(() => parent.pasos++, 5); class Mía { constructor() { this.a = document.body } } var mía = new Mía()</script>");
        let mut page = open(&web, "<body><script>var pasos = 0</script><iframe id=f src=/x></iframe>");
        run(&mut page, 30);
        check(
            &mut page,
            &[
                ("pasos > 3", "true"),
                ("const { mía } = f.contentWindow, w = f.contentWindow; f.remove(); pasos = 0", "0"),
            ],
        );
        run(&mut page, 30);
        // Lo que se había sacado de él sigue valiendo, pero ya no hace nada.
        check(
            &mut page,
            &[(
                "[adiós, pasos, mía.a.tagName, w.closed, w.document === mía.a.ownerDocument, w.parent].join()",
                "1,0,BODY,true,true,",
            )],
        );
        // Un documento que se quita a sí mismo del medio mientras se ejecuta.
        web.put("https://a.test/s", "", "<script>const p = parent; frameElement.remove(); p.sigue = [typeof document.body, window.closed].join()</script><p>nada");
        check(
            &mut page,
            &[("const g = document.createElement('iframe'); g.src = '/s'; document.body.append(g); 0", "0")],
        );
        run(&mut page, 10);
        quiet(&page);
        check(&mut page, &[("[sigue, frames.length].join()", "object,true,0")]);
        quiet(&page);
    });
}

#[test]
fn guardado_y_cookies() {
    both_ways(|| {
        let web = Rc::new(Web::default());
        web.put("https://b.test/", "", "<script>parent.postMessage(document.cookie, '*')</script><img src=/foto.png>");
        let mut page = open(
            &web,
            "<body><script>var llegado = []; onmessage = (e) => llegado.push(e.data)</script><iframe src=https://b.test/></iframe>",
        );
        check(&mut page, &[("llegado.join() + document.cookie", "de=b.testde=a.test")]);
        let orders = web.orders.borrow();
        let photo = orders.iter().find(|o| o.url.href().ends_with("foto.png")).expect("se ha pedido");
        assert_eq!(
            (photo.page.href(), photo.top.as_ref().map(faro_url::Url::href)),
            ("https://b.test/".into(), Some("https://a.test/dir/pagina.html".into()))
        );
    });
}

/// `cookieStore` avisa de lo que cambia la página, y solo si cambia algo.
#[test]
fn avisos_de_las_cookies() {
    both_ways(|| {
        let web = Rc::new(Web::default());
        let mut page = open(
            &web,
            "<script>var avisos = []; const dice = (l) => l.map((c) => c.name + '=' + c.value).join();
            cookieStore.onchange = (e) => avisos.push(dice(e.changed) + '/' + dice(e.deleted));</script>",
        );
        let steps = [
            ("document.cookie = 'x=1'; avisos.length", "0", "x=1/"),
            ("document.cookie = 'x=1'; 0", "0", ""),
            ("document.cookie = 'x=2; path=/'; 0", "0", "x=2/"),
            ("document.cookie = 'x=; max-age=0'; 0", "0", "/x=undefined"),
        ];
        for (code, now, told) in steps {
            check(&mut page, &[(code, now)]);
            run(&mut page, 10);
            check(&mut page, &[("avisos.splice(0).join()", told)]);
        }
    });
}

/// Al cerrar la página no queda nada: ni ella, ni sus marcos, ni la red.
#[test]
fn se_suelta_todo() {
    both_ways(|| {
        let web = Rc::new(Web::default());
        web.put("https://b.test/", "", "<iframe srcdoc=x></iframe><script>var yo = parent</script>");
        let mut page = open(
            &web,
            "<iframe src=https://b.test/></iframe><iframe id=f srcdoc='<script>parent.suyo = document.body</script>'></iframe><script>var c = new MessageChannel(); setInterval(() => f, 1)</script>",
        );
        check(&mut page, &[("f.contentWindow.mío = window; frames.length", "2")]);
        drop(page);
        assert_eq!(Rc::strong_count(&web), 1);
    });
}

/// Muchos marcos enormes, unos encima de otros: se dibujan con menos detalle o no se dibujan, pero no se come la memoria.
#[test]
fn enormes() {
    both_ways(|| {
        let web = Rc::new(Web::default());
        let mut page = open(
            &web,
            "<style>iframe{position:absolute;left:0;top:0;width:9000px;height:9000px;border:0}</style><body><script>for (let i = 0; i < 6; i++) { const f = document.createElement('iframe'); f.srcdoc = '<body style=background:#00f>'; document.body.append(f) }</script>",
        );
        assert_eq!(pixel(&mut page, 300, 300), "#0000ff");
        check(&mut page, &[("frames[0].innerWidth", "9000")]);
        quiet(&page);
    });
}

/// Una web entrometida prueba todo lo que se le ocurre para llegar al documento de quien la enmarca.
#[test]
fn escalar_desde_otro_origen() {
    both_ways(|| {
        let web = Rc::new(Web::default());
        web.put("https://b.test/", "", "<iframe id=n></iframe><script>const casos = {
            documento: () => parent.document, eval: () => parent.eval('1'), constructor: () => parent.constructor, prototipo: () => Object.getPrototypeOf(parent).constructor,
            valor: () => Object.getOwnPropertyDescriptor(parent, 'document').value, claves: () => Reflect.ownKeys(parent).includes('secreto') || nada,
            asignar: () => Object.assign({}, parent).document ?? nada, mensaje: () => parent.postMessage.constructor('return secreto')(), ubicacion: () => parent.location.constructor('return 1')(),
            nieto: () => n.contentWindow.parent.parent.document, entre: () => n.contentWindow.eval('parent.parent.secreto'), con: () => { with (parent) { return document === window.document ? nada : document } },
            espia: () => Reflect.get(parent, 'secreto', {}), poner: () => { Object.prototype.secreto = 'mío'; const v = {}.secreto === 'mío' && parent.secreto; return v }, reflejo: () => Node.prototype.getRootNode.call(parent),
            oyente: () => EventTarget.prototype.addEventListener.call(parent, 'click', () => {}), medida: () => getComputedStyle.call(parent, document.body).color === 'x' || nada, marco: () => frameElement ?? nada, ref: () => window.parent.frames.frames.top.secreto };
            const out = []; for (const k in casos) { try { const v = casos[k](); out.push(k + ':' + typeof v) } catch (e) { if (![window, n.contentWindow].some((w) => e instanceof w.Error || e instanceof w.DOMException)) out.push(k + ' lanza algo ajeno') } }
            parent.postMessage(out.join(), '*')</script>".replace('\n', " ").as_str());
        let mut page = open(
            &web,
            "<body><script>var secreto = 'x', llegado; onmessage = (e) => llegado = e.data</script><iframe src=https://b.test/></iframe>",
        );
        run(&mut page, 20);
        check(&mut page, &[("llegado", ""), ("[{}.secreto, document.onclick].join()", ",")]);
    });
}

/// Cuánto cuesta un documento más: lo que se tarda en abrirlo. Sirve para darse cuenta si se dispara.
#[test]
fn abrir_no_es_caro() {
    both_ways(|| {
        let web = Rc::new(Web::default());
        let mut page = open(&web, "<body>");
        let start = std::time::Instant::now();
        check(
            &mut page,
            &[(
                "for (let i = 0; i < 60; i++) { const f = document.createElement('iframe'); document.body.append(f); f.contentDocument.body.append(i); } frames.length",
                "60",
            )],
        );
        let each = start.elapsed() / 60;
        println!("cada marco: {each:?}");
        assert!(each.as_millis() < 100, "{each:?}");
        quiet(&page);
    });
}
