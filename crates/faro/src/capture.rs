//! Faro sin ventana: capturas, texto, HTML y JavaScript desde la línea de órdenes.

use std::rc::Rc;
use std::sync::Arc;
use std::sync::mpsc::{RecvTimeoutError, channel};
use std::time::{Duration, Instant};

use faro_base::Size;
use faro_dom::names;
use faro_filter::Blocker;
use faro_gfx::Surface;
use faro_http::{Canceller, Client};
use faro_paint::Rasterizer;
use faro_url::Url;
use faro_web::{Answer, Languages, Navigation, Online, Options, Page, STACK_SIZE};

use crate::Arguments;
use crate::pages::download_name;
use crate::tab::may_follow;
use crate::text::address;

/// Lo más que se espera a que una página termine de cargar.
const MAX_WAIT: Duration = Duration::from_secs(30);
/// Cuántas veces seguidas puede irse sola a otra: las mismas que se siguen las redirecciones de un servidor.
const MAX_HOPS: u32 = 20;
/// Lo más alta que puede ser una captura, en píxeles.
const MAX_HEIGHT: f32 = 16_384.0;

/// Hace lo que se haya pedido en un hilo con pila de sobra.
pub(crate) fn run(args: &Arguments) -> Result<(), String> {
    std::thread::scope(|scope| {
        let work = std::thread::Builder::new().stack_size(STACK_SIZE).spawn_scoped(scope, || obey(args));
        let work = work.map_err(|error| format!("no hay memoria para la página: {error}"))?;
        work.join().unwrap_or_else(|_| Err("el motor ha fallado con esta página".to_owned()))
    })
}

fn obey(args: &Arguments) -> Result<(), String> {
    let words: Vec<&str> = args.words.iter().map(String::as_str).collect();
    match words[..] {
        ["captura", place, out] => {
            let (mut page, size, scale) = open(place, args)?;
            capture(&mut page, size, scale, args.is_whole, out)
        }
        ["texto", place] => {
            let (mut page, ..) = open(place, args)?;
            println!("{}", page.evaluate("document.body ? document.body.innerText : ''")?);
            Ok(())
        }
        ["dom", place] => {
            let (page, ..) = open(place, args)?;
            println!("{}", page.read(|d| faro_html::serialize(d, d.root())));
            Ok(())
        }
        ["js", place, code] => {
            let (mut page, ..) = open(place, args)?;
            println!("{}", page.evaluate(code)?);
            Ok(())
        }
        [order, ..] => Err(format!("a «{order}» le faltan o le sobran datos; prueba con --ayuda")),
        [] => Ok(()),
    }
}

/// Abre una página y espera a que esté entera. Si se va sola a otra, también.
fn open(place: &str, args: &Arguments) -> Result<(Page, Size, f32), String> {
    let size = Size::new(args.width.unwrap_or(1280.0), args.height.unwrap_or(800.0));
    let scale = args.scale.unwrap_or(1.0);
    let languages = Languages::of(&faro_window::system_language());
    let client = Client::builder().languages(&languages.header());
    let options = Options { scale, languages, dark: args.is_dark, ..Options::new(size) };
    let extra = Duration::from_millis(args.wait.unwrap_or(500));
    let client = if args.has_ads { client } else { client.gate(Arc::new(Blocker::new())) }.build();
    let page = visit(&client, address(place), &options, extra, &mut |text| eprintln!("{text}"))?;
    Ok((page, size, scale))
}

/// Lo que hace [`open`], con lo que se diga por la consola en `tell`.
fn visit(
    client: &Client,
    url: Url,
    options: &Options,
    extra: Duration,
    tell: &mut dyn FnMut(&str),
) -> Result<Page, String> {
    let show = |answer: &Answer| Page::open(answer, Rc::new(Online::new(client.clone())), options.clone());
    let answer =
        Online::open(client, url.clone(), None, None).map_err(|error| format!("no se puede abrir {url}: {error}"))?;
    let mut page = show(&answer);
    let (start, mut opened) = (Instant::now(), Instant::now());
    let (mut quiet, mut hops) = (None, 0);
    while start.elapsed() < MAX_WAIT {
        page.advance(opened.elapsed());
        // Al dibujarla se descubre lo que falta por pedir.
        page.paint();
        for line in page.take_console() {
            tell(&line.text);
        }
        if let Some(to) = next(&page, tell) {
            hops += 1;
            if hops > MAX_HOPS {
                tell("La página no deja de irse a otra: Faro se queda en esta");
            } else if let Some(answer) = fetch(client, &page.url(), to, MAX_WAIT.saturating_sub(start.elapsed()), tell)
            {
                page = show(&answer);
                (opened, quiet) = (Instant::now(), None);
                continue;
            }
        }
        if page.is_loading() {
            quiet = None;
        } else if quiet.get_or_insert_with(Instant::now).elapsed() >= extra {
            break;
        }
        std::thread::sleep(Duration::from_millis(5));
    }
    for line in page.take_console() {
        tell(&line.text);
    }
    let has_body = page.read(|d| d.descendants(d.root()).any(|n| d.is_html(n, &names::BODY)));
    if has_body { Ok(page) } else { Err(format!("{} no tiene nada que enseñar", page.url())) }
}

/// A dónde se va la página, si se va. Lo mismo que mira una pestaña, pero aquí no se abren otras ni se guarda nada.
fn next(page: &Page, tell: &mut dyn FnMut(&str)) -> Option<Navigation> {
    let mut found = None;
    while let Some(to) = page.take_navigation() {
        let Ok(url) = Url::parse(&to.url) else { continue };
        if !may_follow(&page.url(), &url, to.download.is_some()) {
            tell(&format!("Faro no abre {url} desde esta página"));
        } else if to.download.is_some() {
            tell(&format!("La página quiere guardar {url}"));
        } else if to.in_new_tab {
            tell(&format!("La página quiere abrir otra pestaña con {url}"));
        } else {
            found = Some(to);
        }
    }
    found
}

/// Pide la página siguiente. `None` si no llega en ese tiempo, o si no es para enseñarla: entonces se queda la que hay.
fn fetch(client: &Client, from: &Url, to: Navigation, limit: Duration, tell: &mut dyn FnMut(&str)) -> Option<Answer> {
    let url = Url::parse(&to.url).ok()?;
    let canceller = Canceller::default();
    let outcome = std::thread::scope(|scope| {
        // Mientras no haya contestado, este espera; si se acaba el tiempo, la deja a medias.
        let (done, is_done) = channel::<()>();
        let watch = canceller.clone();
        let guard = std::thread::Builder::new().spawn_scoped(scope, move || {
            if is_done.recv_timeout(limit) == Err(RecvTimeoutError::Timeout) {
                watch.cancel();
            }
        });
        let outcome = match guard {
            Ok(_) => Online::open_unless(&canceller, client, url.clone(), Some(from), to.post, false),
            Err(error) => Err(error.to_string().into()),
        };
        drop(done);
        outcome
    });
    let mut answer = match outcome {
        Ok(answer) => answer,
        Err(error) => {
            tell(&format!("No se puede abrir {url}: {error}"));
            return None;
        }
    };
    if download_name(&answer).is_some() {
        tell(&format!("La página quiere guardar {url}"));
        return None;
    }
    // El fragmento no viaja al servidor, así que hay que volver a ponerlo.
    if let Some(fragment) = url.fragment().filter(|_| answer.url.fragment().is_none()) {
        answer.url.set_hash(fragment);
    }
    Some(answer)
}

fn capture(page: &mut Page, size: Size, scale: f32, is_whole: bool, out: &str) -> Result<(), String> {
    let mut size = size;
    if is_whole {
        size.height = page.size().height.max(size.height).min(MAX_HEIGHT / scale);
        page.resize(size, scale);
        // Con la ventana más alta pueden hacer falta más imágenes.
        let start = Instant::now();
        while start.elapsed() < Duration::from_secs(10) {
            page.advance(MAX_WAIT + start.elapsed());
            page.paint();
            if !page.is_loading() && start.elapsed() > Duration::from_millis(100) {
                break;
            }
            std::thread::sleep(Duration::from_millis(5));
        }
    }
    let list = page.paint();
    let pixels = |v: f32| (v * scale).round().max(1.0) as u32;
    let mut surface =
        Surface::try_new(pixels(size.width), pixels(size.height)).ok_or("la imagen es demasiado grande")?;
    Rasterizer::new().draw(&list, &mut surface, scale);
    std::fs::write(out, faro_image::png::encode(&surface.to_image()))
        .map_err(|error| format!("no se puede escribir {out}: {error}"))
}

#[cfg(test)]
mod tests {
    use std::sync::atomic::{AtomicUsize, Ordering};

    use faro_http::{Served, Sighting};

    use super::*;

    /// Dónde acaba quien abre `https://a.test/`, el texto que se ve y lo que se ha dicho por el camino.
    fn end(server: impl Fn(&Sighting) -> Served + Send + Sync + 'static) -> (String, String, Vec<String>) {
        let client = Client::builder().server(server).build();
        let work = move || {
            let (mut said, options) = (Vec::new(), Options::new(Size::new(400.0, 300.0)));
            let start = Url::parse("https://a.test/").expect("es una dirección");
            let wait = Duration::from_millis(100);
            let page = visit(&client, start, &options, wait, &mut |text| said.push(text.to_owned()));
            let mut page = page.expect("se abre");
            (page.url().href(), page.evaluate("document.body.innerText").expect("hay texto"), said)
        };
        let thread = std::thread::Builder::new().stack_size(STACK_SIZE).spawn(work).expect("hay hilos");
        thread.join().expect("no falla")
    }

    fn html(text: &str) -> Served {
        Served::ok("text/html; charset=utf-8", text)
    }

    #[test]
    fn sigue_a_la_pagina_que_se_va_sola() {
        let first = [
            "<body>uno<script>console.log('me voy'); location = '/fin#x'</script>",
            "<body>uno<script>console.log('me voy'); onload = () => setTimeout(() => location.replace('/fin#x'), 20)</script>",
            "<meta http-equiv=refresh content='0; url=/fin#x'><body>uno<script>console.log('me voy')</script>",
            "<body>uno<a id=a href='/fin#x'>a</a><script>console.log('me voy'); a.click()</script>",
        ];
        for first in first {
            let (url, text, said) = end(move |seen| match &*seen.url.path() {
                "/" => html(first),
                // De dónde viene lo sabe el servidor, como en una pestaña.
                _ => html(&format!("<body>desde {}", seen.headers.get("referer").unwrap_or("nada"))),
            });
            assert_eq!((&*url, &*text), ("https://a.test/fin#x", "desde https://a.test/"), "{first}");
            assert_eq!(said, ["me voy"], "{first}");
        }
    }
    #[test]
    fn el_formulario_que_se_manda_al_cargar() {
        let (url, text, _) = end(|seen| match &*seen.url.path() {
            "/" => {
                html("<body onload='f.submit()'><form id=f method=post action=/alta><input name=a value='ñ 1'></form>")
            }
            _ => html(&format!(
                "<body>{} {} {}",
                seen.method,
                seen.headers.get("content-type").unwrap_or("nada"),
                String::from_utf8_lossy(&seen.body)
            )),
        });
        assert_eq!((&*url, &*text), ("https://a.test/alta", "POST application/x-www-form-urlencoded a=%C3%B1+1"));
    }

    #[test]
    fn la_que_se_vuelve_a_abrir() {
        let times = AtomicUsize::new(0);
        let (_, text, _) = end(move |_| {
            let n = times.fetch_add(1, Ordering::SeqCst);
            html(&format!("<body>{n}<script>if ({n} < 3) location.reload()</script>"))
        });
        assert_eq!(text, "3");
    }

    #[test]
    fn no_sale_de_donde_no_debe_ni_se_va_sin_fin() {
        // Ni a los archivos del equipo, ni a otra pestaña, ni a guardar nada.
        let body = "<body>aquí<a id=a href=/x download>x</a><script>location = 'file:///etc/hosts'; open('/y'); a.click()</script>";
        let (url, text, said) = end(move |_| html(body));
        assert_eq!((&*url, text.contains("aquí")), ("https://a.test/", true));
        assert!(!said.is_empty());
        let (url, ..) = end(|seen| match &*seen.url.path() {
            "/" => html("<body>aquí<script>location = '/zip'</script>"),
            _ => Served::ok("application/zip", "PK"),
        });
        assert_eq!(url, "https://a.test/");
        let seen = std::sync::Arc::new(AtomicUsize::new(0));
        let count = seen.clone();
        let (.., said) = end(move |_| {
            count.fetch_add(1, Ordering::SeqCst);
            html("<body>otra<script>location.reload()</script>")
        });
        assert_eq!(seen.load(Ordering::SeqCst), MAX_HOPS as usize + 1);
        assert!(said.iter().any(|line| line.contains("no deja de irse")));
    }
}
