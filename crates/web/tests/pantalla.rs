//! La pantalla completa, vista desde la página. No hay ninguna ventana: quien la enseña contesta que sí y dice cuánto mide.
//!
//! Por qué se niega y con qué palabras se compara con Chromium en `programas/interfaces/pantalla-completa`. Aquí está lo que pasa cuando se entra, con el
//! orden de la norma y del código de Chromium.

use std::rc::Rc;
use std::time::Duration;

use faro_base::{Color, Point, Size};
use faro_gfx::Surface;
use faro_url::Url;
use faro_web::{Answer, Modifiers, Mouse, Network, Offline, Options, Order, Page, Reply, STACK_SIZE};

const WINDOW: Size = Size { width: 800.0, height: 600.0 };
const SCREEN: Size = Size { width: 1000.0, height: 700.0 };
const NONE: Modifiers = Modifiers { shift: false, control: false, alt: false, meta: false };

/// Una página y quien la enseña.
struct Bench {
    page: Page,
    now: Duration,
    /// Lo que ha pedido la página.
    wanted: Vec<bool>,
}

fn open(html: &'static str, work: impl FnOnce(&mut Bench) + Send + 'static) {
    open_with(html, &[], work);
}

/// Con lo que contestan otras direcciones.
fn open_with(
    html: &'static str,
    others: &'static [(&'static str, &'static str)],
    work: impl FnOnce(&mut Bench) + Send + 'static,
) {
    let thread = std::thread::Builder::new().stack_size(STACK_SIZE).spawn(move || {
        let url = Url::parse("https://faro.test/").expect("es una dirección");
        let answer = Answer::local(url, Some("text/html"), format!("<!DOCTYPE html>{html}").into_bytes());
        let options = Options { full_screen: true, ..Options::new(WINDOW) };
        let network: Rc<dyn Network> = if others.is_empty() { Rc::new(Offline) } else { Rc::new(Others(others)) };
        let mut bench =
            Bench { page: Page::open(&answer, network, options), now: Duration::ZERO, wanted: Vec::new() };
        bench.pass(50);
        bench.js("log = []; take = () => log.splice(0).join(' '); hear = (o, name) => { for (const k of ['fullscreenchange', \
            'fullscreenerror', 'webkitfullscreenchange']) o.addEventListener(k, e => log.push(name + ':' + k + ':' + \
            (e.target.id || e.target.nodeName))); }; addEventListener('resize', () => log.push('resize')); \
            hear(document, 'd'); called = (e) => e ? e.id || e.nodeName : 'nada'; 0");
        work(&mut bench);
        let errors: Vec<_> = bench.page.take_console().into_iter().map(|line| line.text).collect();
        assert!(errors.is_empty(), "{errors:#?}");
    });
    if let Err(panic) = thread.expect("hay memoria").join() {
        std::panic::resume_unwind(panic);
    }
}

struct Others(&'static [(&'static str, &'static str)]);

impl Network for Others {
    fn start(&self, order: Order, reply: Reply) {
        let found = self.0.iter().find(|(url, _)| *url == order.url.href());
        reply.send(
            found
                .map(|(_, html)| Answer::local(order.url.clone(), Some("text/html"), html.as_bytes().to_vec()))
                .ok_or_else(|| "no existe".into()),
        );
    }
}

impl Bench {
    fn js(&mut self, source: &str) -> String {
        self.page.evaluate(source).unwrap_or_else(|error| panic!("{source}: {error}"))
    }

    /// Deja pasar un rato sin contestar a nada.
    fn pass(&mut self, milliseconds: u64) {
        self.now += Duration::from_millis(milliseconds);
        self.page.run_until(self.now);
    }

    /// Contesta a lo que haya pedido la página.
    fn answer(&mut self) {
        self.page.advance(self.now);
        while let Some(is_full) = self.page.take_full_screen() {
            self.wanted.push(is_full);
            self.turn(is_full);
        }
    }

    fn turn(&mut self, is_full: bool) {
        self.page.set_window_full(is_full);
        self.page.resize(if is_full { SCREEN } else { WINDOW }, 1.0);
        self.page.set_full_screen(is_full);
    }

    /// La persona pulsa ahí, y se atiende lo que pida.
    fn click(&mut self, x: f32, y: f32) {
        let at = Point::new(x, y);
        self.page.mouse(at, Mouse::Move, NONE);
        self.page.mouse(at, Mouse::Down { button: 0, clicks: 1 }, NONE);
        self.page.mouse(at, Mouse::Up { button: 0, clicks: 1 }, NONE);
        self.answer();
        self.pass(100);
        self.answer();
        self.pass(100);
    }

    /// Hace algo justo después de que la persona toque la página.
    fn with_gesture(&mut self, source: &str) {
        self.js(&format!("onclick = () => {{ onclick = null; {source} }}; 0"));
        self.click(5.0, 5.0);
    }

    fn shown(&mut self) -> String {
        self.js("called(document.fullscreenElement)")
    }

    fn color(&mut self, x: u32, y: u32) -> String {
        let list = self.page.paint();
        let mut surface = Surface::new(SCREEN.width as u32, SCREEN.height as u32);
        surface.fill(Color::WHITE);
        faro_paint::Rasterizer::new().draw(&list, &mut surface, 1.0);
        let [r, g, b, _] = surface.pixel(x, y).expect("está dentro");
        format!("{r:02x}{g:02x}{b:02x}")
    }
}

const PLAIN: &str = "<style>body { margin: 0; background: #fff } \
        #a { width: 100px; height: 80px; margin: 30px; background: #0a0 } \
        #b { background: #00a; height: 20px }</style>\
    <div style='overflow: hidden; transform: translate(9px)'><div id=a><div id=b></div></div></div><p style='height: 2000px'>";

#[test]
fn se_entra_se_ocupa_todo_y_se_sale() {
    open(PLAIN, |t| {
        t.js("hear(a, 'a'); a.addEventListener('click', () => { \
            a.requestFullscreen({ navigationUI: 'hide' }).then((v) => log.push('sí:' + v)); \
            log.push(called(document.fullscreenElement)); requestAnimationFrame(() => log.push('fotograma')); }); 0");
        t.click(60.0, 60.0);
        assert_eq!(t.wanted, [true]);
        // Primero cambia el tamaño; el suceso llega en el fotograma siguiente, antes de lo que se haga en él.
        assert_eq!(t.js("take()"), "nada fotograma resize sí:undefined a:fullscreenchange:a d:fullscreenchange:a");
        let box_of = "(r => [r.x, r.y, r.width, r.height].join())(a.getBoundingClientRect())";
        assert_eq!(t.js(box_of), "0,0,1000,700");
        assert_eq!(
            t.js("[a.matches(':fullscreen'), b.matches(':fullscreen'), document.fullscreen, \
            document.webkitIsFullScreen, called(document.webkitFullscreenElement)].join()"),
            "true,false,true,true,a"
        );
        assert_eq!(t.js("[matchMedia('(display-mode: fullscreen)').matches, matchMedia('(display-mode: browser)').matches].join()"), "true,false");
        assert_eq!((t.color(500, 10), t.color(500, 600)), ("0000aa".into(), "00aa00".into()));
        assert_eq!(t.js("getComputedStyle(a, '::backdrop').backgroundColor"), "rgb(0, 0, 0)");
        t.js(
            "document.exitFullscreen().then(() => log.push('fuera')); log.push(called(document.fullscreenElement)); 0",
        );
        t.answer();
        t.pass(100);
        assert_eq!(t.wanted, [true, false]);
        assert_eq!(t.js("take()"), "a resize fuera a:fullscreenchange:a d:fullscreenchange:a");
        assert_eq!((t.shown(), t.js(box_of)), ("nada".into(), "39,30,100,80".into()));
        assert_eq!(t.js("matchMedia('(display-mode: fullscreen)').matches"), "false");
    });
}

#[test]
fn hace_falta_un_gesto_y_con_cada_uno_se_hace_una_cosa() {
    open(PLAIN, |t| {
        t.js("go = () => a.requestFullscreen().then(() => log.push('sí'), (e) => log.push(e.message)); go(); 0");
        t.pass(50);
        t.answer();
        assert_eq!(t.js("take()"), "Permissions check failed d:fullscreenerror:a");
        // Con el mismo clic no se abre además otra pestaña haciéndose pasar por la persona.
        t.with_gesture("go(); go(); open('https://otra.test/');");
        assert!(!t.page.take_navigation().expect("se pide igual").is_by_person);
        assert_eq!(t.js("take()"), "Permissions check failed d:fullscreenerror:a resize sí d:fullscreenchange:a");
        t.turn(false);
        t.pass(50);
        t.js("take()");
        t.with_gesture("setTimeout(go, 6000)");
        t.pass(7000);
        t.answer();
        assert_eq!(
            (t.js("take()").as_str(), t.wanted.len()),
            ("Permissions check failed d:fullscreenerror:a", 1),
            "hace demasiado"
        );
        // Con una tecla también.
        t.js("onkeydown = go; 0");
        t.page.key(true, "f", "KeyF", NONE, false);
        t.answer();
        t.pass(50);
        assert_eq!(t.shown(), "a");
        assert_eq!(t.page.take_console().len(), 3, "los tres que no, con su porqué");
    });
}

#[test]
fn uno_dentro_de_otro_hace_pila() {
    open(PLAIN, |t| {
        t.with_gesture("a.requestFullscreen()");
        t.js("take()");
        t.with_gesture("b.requestFullscreen()");
        assert_eq!(
            (t.shown(), t.js("take()"), t.wanted.len()),
            ("b".into(), "d:fullscreenchange:b".into(), 1),
            "la ventana ya lo estaba"
        );
        assert_eq!(t.js("[a, b].map((e) => e.matches(':fullscreen')).join()"), "true,true");
        // Pedir otra vez el que se ve no cambia nada, y se cumple.
        t.with_gesture("b.requestFullscreen().then(() => log.push('ya estaba'))");
        assert_eq!(t.js("take()"), "ya estaba");
        t.js("document.exitFullscreen().then(() => log.push('uno menos')); 0");
        t.answer();
        t.pass(50);
        assert_eq!(
            (t.shown(), t.js("take()"), t.wanted.len()),
            ("a".into(), "uno menos d:fullscreenchange:b".into(), 1)
        );
        // Uno de debajo que se vuelve a pedir pasa a estar encima.
        t.with_gesture("b.requestFullscreen()");
        t.with_gesture("a.requestFullscreen()");
        t.js("take()");
        assert_eq!(t.shown(), "a");
        // La persona sale de todo de una vez.
        t.turn(false);
        t.pass(50);
        assert_eq!((t.shown(), t.js("take()")), ("nada".into(), "resize d:fullscreenchange:a".into()));
        assert_eq!(t.js("[a, b].map((e) => e.matches(':fullscreen')).join()"), "false,false");
    });
}

#[test]
fn quitarlo_de_la_pagina_lo_saca() {
    open(PLAIN, |t| {
        t.with_gesture("a.requestFullscreen()");
        t.js("take(); hear(a, 'a'); A = a; B = b; a.remove(); log.push(called(document.fullscreenElement)); 0");
        t.answer();
        t.pass(50);
        assert_eq!(
            (t.js("take()").as_str(), t.wanted.as_slice()),
            ("nada resize d:fullscreenchange:#document", &[true, false][..])
        );
        t.js("document.body.append(A); 0");
        // Si se quita el de encima se ve el de antes, y después sale también.
        t.with_gesture("a.requestFullscreen()");
        t.with_gesture("b.requestFullscreen()");
        t.js("take(); b.remove(); log.push(called(document.fullscreenElement)); 0");
        t.answer();
        t.pass(50);
        t.answer();
        t.pass(50);
        assert_eq!(
            (t.js("take()").as_str(), t.shown().as_str()),
            ("a resize a:fullscreenchange:a d:fullscreenchange:a", "nada")
        );
        assert_eq!(t.wanted.last(), Some(&false));
        // Mientras la ventana se pone entera puede haber cambiado todo.
        t.js("onclick = () => { onclick = null; a.requestFullscreen().catch((e) => log.push(e.message)); a.remove(); }; 0");
        t.click(5.0, 500.0);
        assert_eq!(t.js("take()"), "resize Element is not connected d:fullscreenerror:#document resize");
        assert_eq!((t.shown().as_str(), t.wanted.last()), ("nada", Some(&false)), "no se queda entera para nada");
    });
}

#[test]
fn la_pagina_entera_tambien_puede() {
    open(PLAIN, |t| {
        t.with_gesture("document.documentElement.requestFullscreen()");
        assert_eq!((t.shown(), t.js("take()")), ("HTML".into(), "resize d:fullscreenchange:HTML".into()));
        assert_eq!((t.color(500, 10), t.color(60, 100)), ("ffffff".into(), "00aa00".into()), "se ve como siempre");
        assert_eq!(t.js("innerWidth + ' ' + document.documentElement.scrollHeight"), "1000 2172");
        t.js("document.documentElement.remove(); 0");
        t.answer();
        assert_eq!(t.wanted, [true, false]);
    });
}

#[test]
fn con_los_nombres_de_antes() {
    open(PLAIN, |t| {
        t.js("document.onwebkitfullscreenchange = () => log.push('on'); 0");
        t.with_gesture("log.push(String(a.webkitRequestFullscreen()))");
        assert_eq!((t.shown(), t.js("take()")), ("a".into(), "undefined resize d:webkitfullscreenchange:a on".into()));
        t.js("document.webkitExitFullscreen(); 0");
        t.answer();
        t.pass(50);
        assert_eq!((t.shown(), t.js("take()")), ("nada".into(), "resize d:webkitfullscreenchange:a on".into()));
    });
}

#[test]
fn si_la_ventana_no_quiere_se_dice() {
    open(PLAIN, |t| {
        t.js("onclick = () => a.requestFullscreen().catch((e) => log.push(e.message)); 0");
        t.page.mouse(Point::new(5.0, 5.0), Mouse::Down { button: 0, clicks: 1 }, NONE);
        t.page.mouse(Point::new(5.0, 5.0), Mouse::Up { button: 0, clicks: 1 }, NONE);
        t.page.advance(t.now);
        assert_eq!(t.page.take_full_screen(), Some(true));
        t.page.set_full_screen(false);
        t.pass(50);
        assert_eq!((t.shown(), t.js("take()")), ("nada".into(), "not granted d:fullscreenerror:a".into()));
    });
}

#[test]
fn desde_un_arbol_de_sombra_se_ve_quien_lo_lleva() {
    open("<div id=host></div>", |t| {
        t.js("root = host.attachShadow({ mode: 'open' }); root.innerHTML = '<div id=inner style=\"background:#a00\"></div>'; hear(root, 's'); 0");
        t.with_gesture("root.getElementById('inner').requestFullscreen()");
        assert_eq!(t.js("called(document.fullscreenElement) + ' ' + called(root.fullscreenElement)"), "host inner");
        assert_eq!(t.js("take()"), "resize s:fullscreenchange:inner d:fullscreenchange:host");
        assert_eq!((t.color(500, 300), t.js("host.matches(':fullscreen')")), ("aa0000".into(), "false".into()));
    });
}

const INNER: &str = "<body style='margin:0;background:#aaa'><div id=v style='background:#a0a;width:50px;height:50px'></div><script>\
    const say = (t) => parent.postMessage(t, '*'); \
    document.addEventListener('fullscreenchange', () => say('dentro:' + (document.fullscreenElement?.id ?? 'nada') + ':' + innerWidth));\
    onclick = () => v.requestFullscreen().then(() => say('vale'), (e) => say(e.message)); onmessage = (e) => eval(e.data);</script>";

#[test]
fn un_marco_de_otro_origen_entra_con_su_iframe() {
    const OTHERS: &[(&str, &str)] = &[("https://video.test/", INNER)];
    let html = "<body style='margin:0'><iframe id=f src='https://video.test/' allow='autoplay; fullscreen' \
        style='width:300px;height:200px'></iframe>\
        <iframe id=g src='https://video.test/' style='position:absolute;left:400px;top:0;width:200px;height:200px'></iframe>";
    open_with(html, OTHERS, |t| {
        t.js("onmessage = (e) => log.push(e.data); 0");
        t.click(420.0, 20.0);
        assert_eq!(t.js("take()"), "Disallowed by permissions policy", "a este no le dejan");
        t.click(20.0, 20.0);
        assert_eq!((t.shown(), t.wanted.as_slice()), ("f".into(), &[true][..]));
        let told = t.js("take()");
        assert!(
            told.starts_with("resize ")
                && told.contains("d:fullscreenchange:f")
                && told.contains("vale")
                && told.contains("dentro:v:1000"),
            "{told}"
        );
        assert_eq!(t.color(900, 600), "aa00aa", "lo de dentro ocupa toda la ventana");
        // Sale el de dentro, y el `<iframe>` con él.
        t.js("f.contentWindow.postMessage('document.exitFullscreen()', '*'); 0");
        t.pass(50);
        t.answer();
        t.pass(50);
        assert_eq!((t.shown(), t.wanted.as_slice()), ("nada".into(), &[true, false][..]));
        let told = t.js("take()");
        assert!(told.contains("d:fullscreenchange:f") && told.contains("dentro:nada:300"), "{told}");
        // Desde fuera se sale igual.
        t.click(20.0, 20.0);
        t.js("take(); document.exitFullscreen(); 0");
        t.answer();
        t.pass(50);
        assert!(t.js("take()").contains("dentro:nada:300"));
        // Y si el marco se va a otro sitio, no se queda la ventana para él.
        t.click(20.0, 20.0);
        assert_eq!(t.shown(), "f");
        t.js("f.src = 'about:blank'; 0");
        t.pass(50);
        t.answer();
        t.pass(50);
        assert_eq!((t.shown(), t.wanted.last()), ("nada".into(), Some(&false)));
    });
}

#[test]
fn el_iframe_que_se_pide_desde_fuera_no_depende_de_lo_de_dentro() {
    const OTHERS: &[(&str, &str)] = &[("https://video.test/", INNER)];
    open_with("<iframe id=f src='https://video.test/' allowfullscreen></iframe>", OTHERS, |t| {
        t.js("onmessage = (e) => log.push(e.data); 0");
        t.with_gesture("f.requestFullscreen()");
        t.click(20.0, 20.0);
        assert!(t.js("take()").contains("dentro:v:1000"));
        t.js("f.contentWindow.postMessage('document.exitFullscreen()', '*'); 0");
        t.pass(50);
        t.answer();
        t.pass(50);
        assert_eq!(
            (t.shown(), t.js("take()"), t.wanted.as_slice()),
            ("f".into(), "dentro:nada:1000".into(), &[true][..])
        );
        t.click(20.0, 20.0);
        t.js("take(); f.remove(); 0");
        t.answer();
        t.pass(50);
        assert_eq!(
            (t.shown(), t.js("take()"), t.wanted.as_slice()),
            ("nada".into(), "resize d:fullscreenchange:#document".into(), &[true, false][..])
        );
    });
}

#[test]
fn el_video_lleva_su_boton() {
    let html = "<body style='margin:0'><video id=v controls style='display:block;width:400px;height:200px'></video>\
        <video id=w controls controlslist=nofullscreen style='display:block;width:400px;height:200px'></video>";
    open(html, |t| {
        t.click(380.0, 380.0);
        assert!(t.wanted.is_empty(), "aquí la página no lo quiere, y está el volumen");
        t.click(380.0, 180.0);
        assert_eq!((t.shown(), t.js("take()")), ("v".into(), "resize d:fullscreenchange:v".into()));
        assert_eq!(t.js("(r => [r.x, r.y, r.width, r.height].join())(v.getBoundingClientRect())"), "0,0,1000,700");
        assert_eq!(t.js("getComputedStyle(v).objectFit"), "contain");
        t.click(980.0, 680.0);
        assert_eq!((t.shown(), t.wanted.as_slice()), ("nada".into(), &[true, false][..]));
    });
}

#[test]
fn quien_no_sabe_ponerla_lo_dice() {
    let thread = std::thread::Builder::new().stack_size(STACK_SIZE).spawn(|| {
        let url = Url::parse("https://faro.test/").expect("es una dirección");
        let answer = Answer::local(url, Some("text/html"), b"<!DOCTYPE html><p id=p>".to_vec());
        let mut page = Page::open(&answer, Rc::new(Offline), Options::new(WINDOW));
        page.run_until(Duration::from_millis(20));
        page.evaluate("p.requestFullscreen().catch((e) => { why = e.message }); 0").expect("no falla");
        page.run_until(Duration::from_millis(50));
        assert_eq!(
            page.evaluate("document.fullscreenEnabled + ' ' + why").as_deref(),
            Ok("false Fullscreen is not supported")
        );
        assert_eq!(page.take_full_screen(), None);
    });
    thread.expect("hay memoria").join().expect("no falla");
}
