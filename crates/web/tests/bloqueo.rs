//! Lo que pasa en una página cuando no se deja pedir algo: qué ve ella, y los huecos que se quitan.

mod comun;

use std::rc::Rc;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use comun::servidor::until;
use comun::*;
use faro_base::Size;
use faro_http::{Client, Gate, Request, Served, Verdict};
use faro_url::Url;
use faro_web::{Answer, Online, Options, Page};

/// Para `anuncios.test`, y a los guiones de `suplente.test` les pone otro.
struct Porter;

impl Gate for Porter {
    fn judge(&self, request: &Request) -> Verdict {
        match request.url.host_str().as_str() {
            STOPPED => Verdict::Stop,
            "suplente.test" => Verdict::Answer("self.suplente = true"),
            _ => Verdict::Pass,
        }
    }

    fn wants_privacy(&self, _: &Request) -> bool {
        true
    }
}

/// Una página con ese portero delante, y lo que le llega al servidor.
fn guarded(html: &str) -> (Page, Arc<Mutex<Vec<String>>>) {
    let log: Arc<Mutex<Vec<String>>> = Arc::default();
    let theirs = log.clone();
    let client = Client::builder().gate(Arc::new(Porter)).server(move |request| {
        theirs.lock().unwrap().push(request.url.href());
        match request.url.path().as_str() {
            "/obrero.js" => Served::ok(
                "text/javascript",
                "fetch('https://anuncios.test/x').catch((e) => postMessage(`${e} ${navigator.globalPrivacyControl}`))",
            ),
            _ => Served::ok("text/html", "<p>hola"),
        }
    });
    let url = Url::parse("https://a.test/").unwrap();
    let mut answer = Answer::local(url, Some("text/html"), format!("<!DOCTYPE html>{html}").into_bytes());
    answer.charset = Some("utf-8".into());
    let options = Options::new(Size::new(800.0, 600.0));
    let mut page = Page::open(&answer, Rc::new(Online::new(client.build())), options);
    page.advance(Duration::ZERO);
    (page, log)
}

/// Lo que contesta Brave en cada caso, con su escudo puesto.
#[test]
fn lo_que_ve_la_pagina() {
    spacious(|| {
        let (mut page, log) = guarded(
            "<div><img id=i src='https://anuncios.test/a.png' width=50 height=40></div>
            <div><iframe id=f src='https://anuncios.test/marco' width=300 height=250></iframe></div>
            <div><video id=v src='https://anuncios.test/a.mp4' width=100 height=50></video></div>
            <link rel=stylesheet id=l href='https://anuncios.test/a.css'>
            <script>
            const r = {}, hear = (e, n) => ['load', 'error'].forEach((t) => e.addEventListener(t, () => (r[n] = (r[n] ?? '') + t)));
            for (const n of 'ifvl') hear(document.getElementById(n), n);
            for (const [n, url] of [['s', 'https://anuncios.test/a.js'], ['t', 'https://suplente.test/a.js']]) { const s = document.createElement('script'); s.src = url; hear(s, n); document.head.append(s); }
            fetch('https://anuncios.test/x').catch((e) => (r.fetch = String(e)));
            fetch('https://anuncios.test/x', { mode: 'no-cors' }).catch((e) => (r.fetchno = String(e)));
            const x = new XMLHttpRequest; x.open('GET', 'https://anuncios.test/x'); x.onerror = () => (r.xhr = 'error ' + x.status); x.send();
            r.baliza = navigator.sendBeacon('https://anuncios.test/x', 'a');
            const w = new WebSocket('wss://anuncios.test/'); w.onerror = () => (r.ws = 'error'); w.onclose = (e) => (r.ws += ` ${e.code} ${e.wasClean}`);
            const es = new EventSource('https://anuncios.test/es'); r.es = 0; es.onerror = () => r.es++;
            const o = new Worker('/obrero.js'); o.onmessage = (e) => (r.obrero = e.data);
            const caja = (e) => { const b = e.getBoundingClientRect(); return `${b.width}x${b.height} ${getComputedStyle(e).display}`; };
            </script>",
        );
        until(&mut page, "String(r.es + !!r.obrero)", "2");
        until(&mut page, "Object.keys(r).length + ''", "13");
        check(
            &mut page,
            &[
                ("[r.i, r.f, r.v, r.l, r.s, r.t] + ''", "error,load,error,error,error,load"),
                ("caja(i)", "0x0 none"),
                ("[i.complete, i.naturalWidth] + ''", "true,0"),
                ("caja(f) + ' ' + f.contentDocument", "0x0 inline null"),
                ("f.parentElement.offsetHeight + ''", "0"),
                ("[v.error.code, v.networkState, caja(v)] + ''", "4,3,100x50 inline"),
                ("r.fetch", "TypeError: Failed to fetch"),
                ("r.fetchno", "TypeError: Failed to fetch"),
                ("r.xhr", "error 0"),
                ("r.baliza + ''", "true"),
                ("r.ws", "error 1006 false"),
                ("r.obrero", "TypeError: Failed to fetch true"),
                ("self.suplente + ''", "true"),
                ("navigator.globalPrivacyControl + ''", "true"),
                // Lo seguirá estando: no se vuelve a pedir.
                ("[es.readyState, r.es] + ''", "2,1"),
            ],
        );
        assert_eq!(*log.lock().unwrap(), ["https://a.test/obrero.js"]);
    });
}

#[test]
fn sin_nadie_que_decida() {
    spacious(|| {
        let web = Rc::new(Web::default());
        let mut page = open(&web, "");
        check(&mut page, &[("navigator.globalPrivacyControl + ''", "false")]);
    });
}

/// Una imagen o un marco que luego enseñan otra cosa vuelven a su sitio.
#[test]
fn vuelven_si_ya_no_es_un_anuncio() {
    spacious(|| {
        let web = Rc::new(Web::default());
        web.put("https://a.test/bien.html", "", "<p>hola");
        let gif = gif();
        let mut page = open(
            &web,
            "<img id=i src='https://anuncios.test/a.png' width=50 height=40><iframe id=f src='https://anuncios.test/m' width=300 height=250 style='display: block'></iframe>",
        );
        let boxes = "[i, f].map((e) => e.offsetHeight + getComputedStyle(e).display) + ''";
        check(&mut page, &[(boxes, "0none,0block")]);
        js(&mut page, &format!("i.src = '{gif}'; f.src = '/bien.html'"));
        run(&mut page, 50);
        check(&mut page, &[(boxes, "40inline,254block")]);
        js(&mut page, "i.src = 'https://anuncios.test/b.png'");
        run(&mut page, 50);
        js(&mut page, "i.removeAttribute('src')");
        run(&mut page, 50);
        check(&mut page, &[("getComputedStyle(i).display", "inline")]);
    });
}

/// Qué huecos hay: los `id` de lo que se ha quitado de la vista, sin contar lo que ya no se veía.
const GONE: &str = "[...document.querySelectorAll('body [id]')].filter((e) => getComputedStyle(e).display === 'none').map((e) => e.id) + ''";
/// Algo que no se deja pedir: sin eso no se buscan huecos.
const AD: &str = "<script src='https://anuncios.test/a.js'></script>";

/// Los de tres periódicos, tal como los reservan, y otros corrientes.
#[test]
fn huecos() {
    spacious(|| {
        let web = Rc::new(Web::default());
        let html = format!(
            "{AD}<style>div {{ min-height: 1px }} .pseudo::before {{ content: 'Publicidad' }}</style>
            <section id=bbc class=empty-ad data-e2e=advertisement style='background: #ddd; padding: 24px'><div class=dotcom-ad style='height: 250px'></div></section>
            <aside id=tiempo class=c-pauta><div class='c-add c-add-1200x250-desktop' style='height: 275px'></div></aside>
            <div id=espn class=ad-300><div class=ad-center><div class=ad-slot style='width: 300px; height: 250px'></div></div></div>
            <div id=sin_pista style='height: 90px'><div id=x class=ads></div></div>
            <div id=rotulo><span>Publicidad</span><div data-ad-slot=1 style='height: 90px'></div></div>
            <div id=pintado class='ad pseudo' style='height: 90px'></div>
            <div id=marco style='height: 90px'><iframe src='https://anuncios.test/m'></iframe></div>
            <div id=pixel class=ad style='height: 90px'><img src='https://anuncios.test/p.gif'><img src='{}'></div>
            <div id=medida class='banner banner-300x250' style='height: 250px'></div>
            <div id=aplastado class=ad-box><span>PUBLICIDAD</span><div class=ad-slot style='min-height: 0'></div></div>
            <div id=enlazado class=ad-wrap><a href=/por-que>Publicidad</a><div class=ad-slot style='height: 90px'></div></div>
            <div id=seguido class=ad style='height: 250px'>Anuncio · Continúa leyendo</div>
            <p id=fin>fin</p>",
            gif()
        );
        let mut page = open(&web, &html);
        run(&mut page, 600);
        check(
            &mut page,
            &[
                // `x` no se quita aparte: está dentro de otro.
                (GONE, "bbc,tiempo,espn,sin_pista,rotulo,pintado,marco,pixel,medida,aplastado,enlazado,seguido"),
                ("fin.getBoundingClientRect().top + ''", "16"),
                ("bbc.outerHTML.includes('none') + ''", "false"),
            ],
        );
    });
}

#[test]
fn lo_que_no_es_un_hueco() {
    spacious(|| {
        let web = Rc::new(Web::default());
        web.put("https://a.test/propio.html", "", "<p>Suscríbete");
        let html = format!(
            "{AD}<style>.propio {{ background: url(\"{gif}\") }} .ad {{ height: 90px }}</style>
            <header id=cabecera class='page-header loading' style='height: 90px'></header>
            <div id=sombra class=shadow-box style='height: 90px'></div>
            <div id=tarjeta class='card card-300x250' style='height: 250px'></div>
            <div id=texto class=ad>Suscríbete al periódico</div>
            <div id=imagen class=ad><img src='{gif}' width=300 height=90 alt=''></div>
            <div id=perezosa class=ad><img data-src='/propio.png' width=300 height=90></div>
            <div id=fondo class='ad propio'></div>
            <div id=marco class=ad><iframe src='/propio.html'></iframe></div>
            <div id=boton class=ad><button>×</button></div>
            <div id=cebo class='ad ads adsbox' style='height: 1px'></div>
            <div id=fuera class=ad style='position: absolute; left: -9999px; width: 300px'></div>
            <span id=aviso class=ad-badge><i class=ad-icon></i>Patrocinado</span>
            <ul><li id=enlace class=footer-ads><a href=/publicidad>Publicidad</a></li></ul>
            <h1 id=titulo class=ads-title>Anuncios</h1>
            <div id=portada class=ads-hero style='height: 300px'><h1>Anuncios</h1></div>
            <div id=pestana class=ads-tab style='height: 64px'>Anuncios</div>
            <div id=crear class=ads-new style='height: 200px'>Crear anuncio</div>{gaps}",
            // Si no hubiera más huecos que cosas que ver, no se quitaría nada, y la prueba no diría nada.
            gaps = "<div class=ad-slot style='height: 90px'></div>".repeat(20),
            gif = "data:image/svg+xml,<svg xmlns='http://www.w3.org/2000/svg' width='9' height='9'></svg>"
                .replace('\'', "%22")
        );
        let mut page = open(&web, &html);
        run(&mut page, 600);
        let left = "[...document.querySelectorAll('.ad-slot')].filter((e) => e.offsetHeight).length + ''";
        check(&mut page, &[(GONE, ""), (left, "0")]);
    });
}

/// Un hueco se quita entero, pero sin llevarse lo principal de la página ni el sitio de algo que puede que llegue.
#[test]
fn hasta_donde_llega_un_hueco() {
    spacious(|| {
        let web = Rc::new(Web::default());
        let html = format!(
            "{AD}<style>.ad {{ height: 90px }}</style><p>hola</p>
            <div id=centinela_y_hueco style='padding: 1px'><div id=uno class=ad></div><div id=mas style='height: 90px'></div></div>
            <main id=principal><div id=dos class=ad></div></main>"
        );
        let mut page = open(&web, &html);
        run(&mut page, 600);
        check(&mut page, &[(GONE, "uno,dos"), ("mas.offsetHeight + ''", "90")]);
    });
}

/// Un hueco que se llena vuelve, y si se vacía, se vuelve a quitar. La página no se entera por sus observadores.
#[test]
fn un_hueco_que_se_llena_tarde() {
    spacious(|| {
        let web = Rc::new(Web::default());
        let mut page = open(
            &web,
            &format!(
                "{AD}<p>hola</p><div id=fuera class=ad style='padding: 20px'><div id=dentro style='height: 50px'></div></div>
                <script>var seen = 0; new MutationObserver((l) => (seen += l.length)).observe(document, {{ attributes: true, subtree: true }})</script>"
            ),
        );
        check(&mut page, &[(GONE, "fuera"), ("fuera.offsetHeight + '/' + seen", "0/0")]);
        js(&mut page, "dentro.textContent = 'Una oferta de la casa que llega tarde'");
        run(&mut page, 600);
        check(&mut page, &[(GONE, ""), ("fuera.offsetHeight + ''", "90")]);
        js(&mut page, "dentro.textContent = ''");
        run(&mut page, 600);
        check(&mut page, &[(GONE, "fuera")]);
        // Uno que llega después.
        js(
            &mut page,
            "document.body.insertAdjacentHTML('beforeend', '<div id=nuevo class=\"topAdSlot\" style=\"height: 90px\"></div>')",
        );
        run(&mut page, 600);
        check(&mut page, &[(GONE, "fuera,nuevo"), ("seen + ''", "0")]);
    });
}

#[test]
fn sin_nada_parado_no_se_busca() {
    spacious(|| {
        let web = Rc::new(Web::default());
        let html =
            "<p>hola</p><div id=hueco class=ad style='height: 90px'></div><iframe id=marco srcdoc='<p>hola' ></iframe>";
        let mut page = open(&web, html);
        run(&mut page, 600);
        check(&mut page, &[(GONE, "")]);
        // Basta con que sea en uno de sus marcos.
        js(&mut page, "marco.srcdoc = \"<script src='https://anuncios.test/a.js'></scr\" + \"ipt>\"");
        run(&mut page, 1200);
        check(&mut page, &[(GONE, "hueco")]);
    });
}

/// Lo que se está leyendo no se mueve cuando se quita un hueco de más arriba.
#[test]
fn un_hueco_de_mas_arriba() {
    spacious(|| {
        let web = Rc::new(Web::default());
        let html = format!(
            "{AD}<p>hola</p><div id=arriba></div><div style='height: 1500px'></div><p id=aqui>aquí</p><div style='height: 3000px'></div>"
        );
        let mut page = open(&web, &html);
        js(&mut page, "scrollTo(0, 1400)");
        run(&mut page, 600);
        let top = "aqui.getBoundingClientRect().top + ' ' + arriba.offsetHeight";
        let before = js(&mut page, top);
        js(&mut page, "arriba.innerHTML = '<div id=hueco class=ad-slot style=\"height: 250px\"></div>'");
        run(&mut page, 1200);
        check(&mut page, &[(GONE, "arriba"), (top, &before)]);
    });
}

/// Donde los anuncios son lo que se viene a ver, lo que está vacío es que aún no ha llegado: escondido, no llegaría nunca.
#[test]
fn una_web_de_segunda_mano() {
    spacious(|| {
        let web = Rc::new(Web::default());
        let html = format!(
            "{AD}<style>.ad-photo {{ height: 200px }}</style><p>Segunda mano</p>
            <div id=uno class=ad-card><div id=foto class=ad-photo></div></div><div id=dos class=ad-card><div id=otra class=ad-photo></div></div>"
        );
        let mut page = open(&web, &html);
        run(&mut page, 600);
        check(&mut page, &[(GONE, "uno,dos")]);
        // Llegan los textos, y las fotos esperan a que se las vea.
        let fill = "for (const card of [uno, dos]) card.insertAdjacentHTML('beforeend', '<b class=ad-title>Bicicleta</b><i class=ad-price>300 €</i>')";
        js(&mut page, fill);
        run(&mut page, 1200);
        check(&mut page, &[(GONE, ""), ("foto.offsetHeight + ''", "200")]);
    });
}

/// Lo que dice que tiene un anuncio al lado, o que no lo tiene, no es uno: no cuenta para saber si los anuncios son lo que se viene a ver.
#[test]
fn lo_que_tiene_un_anuncio_al_lado() {
    spacious(|| {
        let web = Rc::new(Web::default());
        let html = format!(
            "{AD}<div id=arriba class=top-ads-container><top-ad style='display: block; height: 250px'></top-ad></div>
            <a class='wiki with-ad'>Uno</a><a class='wiki with-ad'>Dos</a><a class='wiki no-ads'>Tres</a><p id=fin>fin</p>"
        );
        let mut page = open(&web, &html);
        run(&mut page, 600);
        check(&mut page, &[(GONE, "arriba")]);
    });
}

/// Mientras no ha llegado nada no hay huecos, hay una página en blanco.
#[test]
fn una_pagina_en_blanco() {
    spacious(|| {
        let web = Rc::new(Web::default());
        let html = format!("{AD}<body class=ads-on><div id=todo class=ads-app style='height: 500px'></div>");
        let mut page = open(&web, &html);
        run(&mut page, 600);
        check(&mut page, &[(GONE, ""), ("getComputedStyle(document.body).display", "block")]);
        js(&mut page, "document.body.append('hola')");
        run(&mut page, 600);
        check(&mut page, &[(GONE, "todo"), ("getComputedStyle(document.body).display", "block")]);
    });
}
