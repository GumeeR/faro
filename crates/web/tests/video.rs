//! Los vídeos, vistos desde una página, comparados con Chromium: qué sucesos hay y en qué orden, qué falla y cómo.
//!
//! Aquí el tiempo es el de verdad, porque los reproductores van por su cuenta. Las respuestas se generan con
//! `node herramientas/oraculo.mjs dorar registro crates/web/tests/video/`.

use std::path::Path;
use std::rc::Rc;
use std::time::{Duration, Instant};

use faro_base::{Point, Size};
use faro_url::Url;
use faro_web::{Answer, Awake, Modifiers, Mouse, Offline, Options, Page, STACK_SIZE, read_local};

/// Lo que apunta una página, y lo que haya salido por la consola que no sea de aviso.
fn run(name: &'static str) -> String {
    let work = move || {
        let path = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/video").join(name);
        let url = Url::from_file_path(&path.to_string_lossy()).expect("es una ruta");
        let options = Options { is_live: true, ..Options::new(Size::new(800.0, 600.0)) };
        let mut page = Page::open(&read_local(&url).expect("se lee"), Rc::new(Offline), options);
        let start = Instant::now();
        while page.evaluate("typeof registro").as_deref() != Ok("object") && start.elapsed() < Duration::from_secs(2) {
            page.advance(start.elapsed());
        }
        page.evaluate("registro.terminado().then((text) => { registro.final = text; }); 0").expect("carga el registro");
        while start.elapsed() < Duration::from_secs(12)
            && page.evaluate("'final' in registro ? 1 : 0").as_deref() != Ok("1")
        {
            page.advance(start.elapsed());
            std::thread::sleep(Duration::from_millis(2));
        }
        page.evaluate("registro.final ?? registro.texto() + '\\n(no termina)'").unwrap_or_else(|e| e)
    };
    let thread = std::thread::Builder::new().stack_size(STACK_SIZE).spawn(work).expect("hay memoria");
    thread.join().unwrap_or_else(|_| "la página ha fallado".to_owned())
}

fn check(name: &'static str) {
    let own = run(name);
    let path = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/video").join(name).with_extension("txt");
    let expected = std::fs::read_to_string(path).unwrap_or_default();
    let differ =
        own.trim_end().lines().zip(expected.trim_end().lines()).position(|(a, b)| a.trim_end() != b.trim_end());
    let is_same = differ.is_none() && own.trim_end().lines().count() == expected.trim_end().lines().count();
    assert!(is_same, "{name}: cambia desde la línea {differ:?}\n--- Faro\n{own}\n--- Chromium\n{expected}");
}

#[test]
fn los_sucesos_van_en_el_orden_de_chromium() {
    check("sucesos.html");
}

#[test]
fn lo_que_falla_falla_igual() {
    check("fallos.html");
}

#[test]
fn un_video_corto_con_todo_estropeado_tambien_acaba() {
    check("rotos.html");
}

#[test]
fn se_dice_que_se_puede_ver_lo_que_se_puede() {
    check("tipos.html");
}

#[test]
fn la_pagina_puede_traer_el_video_por_trozos() {
    check("trozos.html");
}

#[test]
fn las_medidas_no_cambian_en_medio_de_un_guion() {
    check("medidas.html");
}

#[test]
fn las_pistas_de_texto_se_leen_y_avisan() {
    check("subtitulos.html");
}

/// Una página con el vídeo de prueba, y la hora a la que se abrió.
fn playing(html: &str) -> (Page, Instant) {
    let path = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/video/sonando.html");
    let url = Url::from_file_path(&path.to_string_lossy()).expect("es una ruta");
    let answer = Answer::local(url, Some("text/html"), format!("<!DOCTYPE html>{html}").into());
    let options = Options { is_live: true, ..Options::new(Size::new(800.0, 600.0)) };
    (Page::open(&answer, Rc::new(Offline), options), Instant::now())
}

/// Espera a que algo sea verdad en la página.
fn wait(page: &mut Page, start: Instant, what: &str) {
    while page.evaluate(what).as_deref() != Ok("true") {
        assert!(start.elapsed() < Duration::from_secs(10), "no llega: {what}");
        page.advance(start.elapsed());
        std::thread::sleep(Duration::from_millis(2));
    }
}

#[test]
fn un_video_que_no_se_ve_no_pide_otro_rollo() {
    let work = || {
        let (mut page, start) = playing(
            "<body style='margin:0;height:3000px'><video id=v src=vp9-opus.webm loop muted autoplay style='position:absolute;top:900px'></video>",
        );
        wait(&mut page, start, "document.readyState === 'complete' && v.currentTime > 0.05");
        // Deja pasar un rato y cuenta en cuántas vueltas hacía falta volver a dibujar, y en cuántas otro rollo.
        let watch = |page: &mut Page| {
            let (mut paints, mut rolls, until) = (0, 0, start.elapsed() + Duration::from_millis(400));
            page.roll(1000.0);
            while start.elapsed() < until {
                page.advance(start.elapsed());
                rolls += usize::from(page.needs_roll());
                if page.needs_paint() {
                    paints += 1;
                    page.roll(1000.0);
                }
                std::thread::sleep(Duration::from_millis(2));
            }
            (paints, rolls)
        };
        let (paints, rolls) = watch(&mut page);
        assert!(paints > 2 && rolls == 0, "no se ve, y de {paints} veces pide {rolls}");
        page.scroll_to(Point::new(0.0, 700.0));
        let (paints, rolls) = watch(&mut page);
        assert!(paints > 2 && rolls == paints, "se ve, y de {paints} veces pide {rolls}");
    };
    let thread = std::thread::Builder::new().stack_size(STACK_SIZE).spawn(work).expect("hay memoria");
    thread.join().expect("no falla");
}

#[test]
fn lo_que_suena_no_se_suelta() {
    let work = || {
        let (mut page, start) = playing("<video src=vp9-opus.webm loop preload=auto></video>");
        let wait = |page: &mut Page, what: &str| wait(page, start, what);
        wait(&mut page, "!!document.querySelector('video')");
        page.evaluate("globalThis.v = document.querySelector('video'); 0").expect("no falla");
        wait(&mut page, "v.readyState >= 2");
        assert!(page.rest().is_ok(), "está parado");
        // Sin que nadie toque la página no puede sonar nada.
        let at = Point::new(700.0, 500.0);
        page.mouse(at, Mouse::Down { button: 0, clicks: 1 }, Modifiers::default());
        page.mouse(at, Mouse::Up { button: 0, clicks: 1 }, Modifiers::default());
        page.evaluate("v.play(); 0").expect("no falla");
        wait(&mut page, "v.currentTime > 0.05");
        assert_eq!(page.rest().err(), Some(Awake::Playing));
        page.evaluate("v.muted = true; 0").expect("no falla");
        assert!(page.rest().is_ok(), "no se oye");
        page.evaluate("v.muted = false; v.pause(); 0").expect("no falla");
        assert!(page.rest().is_ok(), "está parado");
    };
    let thread = std::thread::Builder::new().stack_size(STACK_SIZE).spawn(work).expect("hay memoria");
    thread.join().expect("no falla");
}
