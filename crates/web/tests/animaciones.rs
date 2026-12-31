//! Lo que se mueve, con el reloj en la mano: valores a cada hora, cuándo pide la página otro fotograma y cuándo deja de pedirlo.
//!
//! Lo que no depende de la hora está en `programas/animaciones`, comparado con Chromium.

use std::rc::Rc;
use std::time::Duration;

use faro_base::{Point, Size};
use faro_url::Url;
use faro_web::{Answer, Offline, Options, Page, STACK_SIZE};

fn ms(time: u64) -> Duration {
    Duration::from_millis(time)
}

fn js(page: &mut Page, source: &str) -> String {
    page.evaluate(source).unwrap_or_else(|error| panic!("{source}: {error}"))
}

fn number(page: &mut Page, source: &str) -> f64 {
    let text = js(page, source);
    text.trim_end_matches("px").parse().unwrap_or_else(|_| panic!("{source}: «{text}» no es un número"))
}

fn open_with(html: &'static str, reduced_motion: bool, work: impl FnOnce(&mut Page) + Send + 'static) {
    let thread = std::thread::Builder::new().stack_size(STACK_SIZE).spawn(move || {
        let url = Url::parse("https://faro.test/").expect("es una dirección");
        let answer = Answer::local(url, None, format!("<!DOCTYPE html><style>{html}").into_bytes());
        let answer = Answer { mime: Some("text/html".into()), charset: Some("utf-8".into()), ..answer };
        let options = Options { reduced_motion, ..Options::new(Size::new(800.0, 600.0)) };
        let mut page = Page::open(&answer, Rc::new(Offline), options);
        page.run_until(ms(100));
        work(&mut page);
        let errors: Vec<_> = page.take_console().into_iter().map(|line| line.text).collect();
        assert!(errors.is_empty(), "{errors:#?}");
    });
    if let Err(panic) = thread.expect("hay memoria").join() {
        std::panic::resume_unwind(panic);
    }
}

fn open(html: &'static str, work: impl FnOnce(&mut Page) + Send + 'static) {
    open_with(html, false, work);
}

/// Cuántos fotogramas pide la página de una hora a otra.
fn frames(page: &mut Page, start: u64, end: u64) -> u32 {
    let end = ms(end);
    page.advance(ms(start));
    let mut count = 0;
    while let Some(next) = page.next_wakeup().filter(|next| *next <= end) {
        page.advance(next);
        count += 1;
        assert!(count < 10_000, "la página no para de pedir fotogramas");
    }
    count
}

#[test]
fn una_animacion_avanza_con_el_reloj_y_al_acabar_la_pagina_descansa() {
    open("@keyframes k { to { opacity: 0 } } #a { animation: k 1s linear }</style><p id=a>x", |page| {
        let opacity = "getComputedStyle(a).opacity";
        page.run_until(ms(500));
        let half = number(page, opacity);
        assert!((0.45..=0.56).contains(&half), "{half}");
        page.run_until(ms(750));
        let later = number(page, opacity);
        assert!((half - later - 0.25).abs() < 0.04, "{half} {later}");
        page.run_until(ms(1500));
        assert_eq!(js(page, opacity), "1");
        assert_eq!(page.next_wakeup(), None);
    });
}

#[test]
fn el_reloj_no_corre_dentro_de_un_fotograma() {
    open("@keyframes k { to { opacity: 0 } } #a { animation: k 1s linear }</style><p id=a>x", |page| {
        page.run_until(ms(290));
        let source =
            "[document.timeline.currentTime, a.getAnimations()[0].currentTime, getComputedStyle(a).opacity].join()";
        let before = js(page, source);
        assert_eq!(js(page, source), before);
        page.advance(ms(295));
        assert_eq!(js(page, source), before, "aún no toca otro fotograma");
        page.advance(ms(330));
        assert_ne!(js(page, source), before);
    });
}

#[test]
fn se_piden_los_fotogramas_justos() {
    open("@keyframes k { to { opacity: 0 } }</style><p id=a>x", |page| {
        assert_eq!(page.next_wakeup(), None);
        js(page, "a.style.animation = 'k 500ms linear'; 0");
        let count = frames(page, 200, 5000);
        assert!((28..=36).contains(&count), "{count}");
        // Mientras espera a empezar no hay nada que dibujar.
        js(page, "a.style.animation = 'k 100ms linear 10s'; 0");
        let count = frames(page, 5000, 9000);
        assert!(count < 5, "{count}");
        assert!(page.next_wakeup().is_some_and(|at| at >= ms(9000)), "{:?}", page.next_wakeup());
        // Parada no gasta nada.
        js(page, "a.style.animation = 'k 1s linear infinite paused'; 0");
        frames(page, 9000, 10_000);
        assert_eq!(page.next_wakeup(), None);
    });
}

#[test]
fn una_pestana_que_no_se_ve_no_se_mueve() {
    let html = "@keyframes k { to { opacity: 0 } } #a { animation: k 10s linear infinite }</style><p id=a>x<script>
        var seen = []; document.onvisibilitychange = () => seen.push(document.visibilityState, document.hidden);</script>";
    open(html, |page| {
        assert!(page.next_wakeup().is_some());
        page.set_hidden(true);
        page.run_until(ms(200));
        assert_eq!(js(page, "seen.join()"), "hidden,true");
        assert_eq!(page.next_wakeup(), None);
        let before = js(page, "getComputedStyle(a).opacity");
        page.run_until(ms(5000));
        assert_eq!(js(page, "getComputedStyle(a).opacity"), before);
        page.set_hidden(false);
        page.run_until(ms(5100));
        assert_eq!(js(page, "seen.join()"), "hidden,true,visible,false");
        // El tiempo ha pasado igual.
        let now = number(page, "getComputedStyle(a).opacity");
        assert!((0.48..=0.52).contains(&now), "{now}");
        assert!(page.next_wakeup().is_some());
    });
}

#[test]
fn quien_prefiere_menos_movimiento_lo_dice() {
    let html = "@keyframes k { to { opacity: 0 } } #a { animation: k 10s linear infinite }
        @media (prefers-reduced-motion: reduce) { #a { animation: none } }</style><p id=a>x<script>
        var heard = [], query = matchMedia('(prefers-reduced-motion: reduce)'); query.onchange = (e) => heard.push(e.matches);</script>";
    open_with(html, true, |page| {
        assert_eq!(
            js(page, "a.getAnimations().length + ' ' + matchMedia('(prefers-reduced-motion)').matches"),
            "0 true"
        );
        assert_eq!(page.next_wakeup(), None);
        page.set_reduced_motion(false);
        page.run_until(ms(200));
        assert_eq!(js(page, "a.getAnimations().length + ' ' + heard"), "1 false");
        assert!(page.next_wakeup().is_some());
        page.set_reduced_motion(true);
        page.run_until(ms(300));
        assert_eq!(js(page, "a.getAnimations().length + ' ' + heard"), "0 false,true");
        assert_eq!(page.next_wakeup(), None);
    });
}

#[test]
fn una_transicion_va_y_vuelve_por_el_mismo_camino() {
    let html = "#a { width: 100px; transition: width 1s linear } #a.on { width: 200px }</style><div id=a></div><script>
        var seen = []; for (const n of ['run', 'start', 'end', 'cancel']) document.addEventListener('transition' + n, (e) => seen.push(n));</script>";
    open(html, |page| {
        js(page, "a.className = 'on'; 0");
        page.run_until(ms(500));
        let width = "getComputedStyle(a).width";
        let there = number(page, width);
        assert!((135.0..=141.0).contains(&there), "{there}");
        js(page, "a.className = ''; 0");
        // Ha recorrido cuatro décimas partes: vuelve en ese mismo tiempo, y no en un segundo.
        page.run_until(ms(700));
        let back = number(page, width);
        assert!((there - back - 20.0).abs() < 4.0, "{there} {back}");
        page.run_until(ms(1000));
        assert_eq!(js(page, width), "100px");
        assert_eq!(js(page, "seen.join()"), "run,start,cancel,run,start,end");
        assert_eq!(page.next_wakeup(), None);
    });
}

#[test]
fn un_guion_espera_a_que_acabe() {
    let html = "</style><p id=a>x<script>var log = [];
        (async () => {
          const x = a.animate([{ transform: 'none' }, { transform: 'translateX(100px)' }], { duration: 400, fill: 'forwards' });
          x.onfinish = (e) => log.push('suceso ' + e.currentTime);
          await x.ready; log.push('lista'); await x.finished; log.push('acabada ' + getComputedStyle(a).transform);
        })();</script>";
    open(html, |page| {
        assert_eq!(js(page, "log.join()"), "lista");
        page.run_until(ms(300));
        let left = number(page, "new DOMMatrix(getComputedStyle(a).transform).e");
        assert!((60.0..=76.0).contains(&left), "{left}");
        page.run_until(ms(600));
        assert_eq!(js(page, "log.join('; ')"), "lista; acabada matrix(1, 0, 0, 1, 100, 0); suceso 400");
        assert_eq!(page.next_wakeup(), None);
    });
}

#[test]
fn lo_que_se_mueve_se_encuentra_donde_esta() {
    let html = "@keyframes k { to { transform: translateX(400px) } } body { margin: 0 }
        #a { width: 50px; height: 50px; animation: k 1s linear both paused }</style><div id=a></div>";
    open(html, |page| {
        js(page, "a.getAnimations()[0].currentTime = 500; 0");
        assert_eq!(
            js(page, "a.getBoundingClientRect().x + ' ' + (document.elementFromPoint(210, 10) === a)"),
            "200 true"
        );
        js(page, "a.getAnimations()[0].currentTime = 1000; 0");
        assert_eq!(
            js(page, "a.getBoundingClientRect().x + ' ' + (document.elementFromPoint(210, 10) === a)"),
            "400 false"
        );
    });
}

#[test]
fn quitar_del_documento_corta_lo_que_se_movia() {
    let html = "@keyframes k { to { opacity: 0 } } p { animation: k 10s linear infinite }</style><p id=a>x<p id=b>y";
    open(html, |page| {
        js(page, "var one = a.getAnimations()[0], gone = a; a.remove(); 0");
        page.run_until(ms(200));
        assert_eq!(
            js(page, "one.playState + ' ' + gone.getAnimations().length + ' ' + document.getAnimations().length"),
            "idle 0 1"
        );
        js(page, "document.body.innerHTML = ''; 0");
        page.run_until(ms(300));
        assert_eq!(page.next_wakeup(), None);
    });
}

#[test]
fn el_desplazamiento_suave_llega_poco_a_poco() {
    let html = "body { margin: 0; height: 5000px } #s { height: 100px; overflow: auto; scroll-behavior: smooth } #s i { display: block; height: 900px }
        </style><div id=s><i></i></div><script>var log = []; onscroll = () => log.at(-1) === 's' || log.push('s'); document.onscrollend = () => log.push('fin');</script>";
    open(html, |page| {
        js(page, "scrollTo({ top: 1000, behavior: 'smooth' }); 0");
        assert_eq!(js(page, "scrollY"), "0");
        page.run_until(ms(350));
        let half = number(page, "scrollY");
        assert!((200.0..=800.0).contains(&half), "{half}");
        page.run_until(ms(1000));
        assert_eq!(js(page, "scrollY + ' ' + log.join()"), "1000 s,fin");
        assert_eq!(page.next_wakeup(), None);
        // Lo dice el estilo, y `instant` puede más.
        js(page, "s.scrollTop = 500; 0");
        assert_eq!(js(page, "s.scrollTop"), "0");
        page.run_until(ms(2000));
        assert_eq!(js(page, "s.scrollTop"), "500");
        assert_eq!(js(page, "s.scrollTo({ top: 10, behavior: 'instant' }); s.scrollTop"), "10");
        // Si la persona mueve la página a mitad de camino, manda ella.
        js(page, "scrollTo({ top: 3000, behavior: 'smooth' }); 0");
        page.run_until(ms(2200));
        page.scroll_to(Point::new(0.0, 50.0));
        page.run_until(ms(4000));
        assert_eq!(js(page, "scrollY"), "50");
        // Y si prefiere que nada se mueva, se llega de una vez.
        page.set_reduced_motion(true);
        assert_eq!(js(page, "scrollTo({ top: 700, behavior: 'smooth' }); scrollY"), "700");
    });
}

#[test]
fn cifras_disparatadas_no_paran_la_pagina() {
    open("@keyframes k { to { opacity: 0 } }</style><p id=a>x", |page| {
        for css in [
            "k 1e30s linear",
            "k 1s linear 1e30s",
            "k 1s linear -1e30s infinite",
            "k 1e-30s linear infinite",
            "k 1s 1e30",
            "k 0s infinite alternate",
        ] {
            page.evaluate(&format!("a.style.animation = 'none'; a.offsetWidth; a.style.animation = '{css}'; 0"))
                .expect(css);
            let now = page.next_wakeup().unwrap_or(ms(100));
            for step in 1..=5 {
                page.advance(now + ms(20 * step));
            }
            let opacity = number(page, "getComputedStyle(a).opacity");
            assert!((0.0..=1.0).contains(&opacity), "{css}: {opacity}");
        }
        js(
            page,
            "a.style.animation = ''; var x = a.animate({ opacity: 0 }, { duration: 1e300, iterations: 1e300 }); x.currentTime = 1e308; x.playbackRate = 1e300; 0",
        );
        page.run_until(ms(2000));
        js(page, "x.cancel(); 0");
        page.run_until(ms(2100));
        assert_eq!(page.next_wakeup(), None);
    });
}

#[test]
fn lo_que_nadie_guarda_tambien_acaba_bien() {
    let html = "#b { width: 10px; transition: width 100ms }</style><p id=a>x<div id=b></div><script>
        var ended = 0; b.ontransitionend = () => ended++;
        a.animate({ opacity: 0 }, 100).onfinish = () => ended++;</script>";
    open(html, |page| {
        js(page, "b.style.width = '90px'; 0");
        page.run_until(ms(600));
        assert_eq!(js(page, "ended + ' ' + getComputedStyle(a).opacity + ' ' + getComputedStyle(b).width"), "2 1 90px");
        assert_eq!(js(page, "document.getAnimations().length"), "0");
        assert_eq!(page.next_wakeup(), None);
    });
}

#[test]
fn se_mueve_tambien_lo_de_dentro_de_un_arbol_de_sombra() {
    let html = "@keyframes k { to { width: 100px } }</style><div id=host></div><script>
        const root = host.attachShadow({ mode: 'open' });
        root.innerHTML = '<style>@keyframes k { to { width: 300px } } p { width: 0; animation: k 1s linear paused } :host { display: block; animation: k 1s linear paused }</style><p>x</p>';
        var inner = root.querySelector('p');</script>";
    open(html, |page| {
        js(page, "document.getAnimations().concat(inner.getAnimations()).forEach((x) => { x.currentTime = 500; }); 0");
        assert_eq!(js(page, "getComputedStyle(inner).width"), "150px");
    });
}
