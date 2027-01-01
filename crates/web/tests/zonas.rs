//! Las zonas donde la rueda pregunta a la página: van en el rollo, y pueden sobrar pero nunca faltar.

mod comun;

use std::rc::Rc;

use comun::{Web, js, open, run, spacious};
use faro_base::Point;
use faro_web::Page;

fn random(seed: &mut u64, below: u64) -> u64 {
    *seed = seed.wrapping_mul(6_364_136_223_846_793_005).wrapping_add(1);
    (*seed >> 32) % below
}

fn pick<'a>(seed: &mut u64, of: &[&'a str]) -> &'a str {
    of[random(seed, of.len() as u64) as usize]
}

fn boxes(seed: &mut u64, depth: u32) -> String {
    let mut html = String::new();
    for _ in 0..1 + random(seed, 3) {
        let style = format!(
            "{};{};{};width:{}px;height:{}px;margin:{}px",
            pick(
                seed,
                &[
                    "",
                    "",
                    "position:relative;left:40px",
                    "position:absolute;left:150px;top:90px",
                    "position:fixed;right:0;top:50px",
                    "position:sticky;top:5px",
                    "float:left"
                ]
            ),
            pick(seed, &["", "", "overflow:auto", "overflow:hidden", "columns:2", "display:flex"]),
            pick(
                seed,
                &[
                    "",
                    "",
                    "",
                    "transform:translate(60px,30px)",
                    "transform:rotate(30deg)",
                    "opacity:0",
                    "visibility:hidden",
                    "display:contents"
                ]
            ),
            40 + random(seed, 300),
            30 + random(seed, 250),
            random(seed, 12),
        );
        let inside = if depth < 3 && random(seed, 3) != 0 {
            boxes(seed, depth + 1)
        } else {
            pick(
                seed,
                &[
                    "texto que ocupa varias líneas si la caja es estrecha, y se sale",
                    "<span>uno <b>dos</b> tres cuatro cinco</span>",
                    "<span>antes<div style='height:20px;margin:15px 0'></div>después</span>",
                    "<div style='height:600px'></div>",
                ],
            )
            .to_owned()
        };
        let tag = pick(seed, &["div", "div", "div", "span"]);
        html += &format!("<{tag} style='{style}'>{inside}</{tag}>");
    }
    html
}

/// Comprueba unos cuantos puntos con todo donde está. Devuelve cuántos preguntan y cuántos no.
fn compare(page: &mut Page, roll: &faro_paint::Roll, seed: &mut u64, what: &str) -> (usize, usize) {
    let (mut yes, mut no) = (0, 0);
    for _ in 0..150 {
        let at = Point::new(random(seed, 800) as f32 + 0.5, random(seed, 600) as f32 + 0.5);
        let asks = roll.asks(&page.offsets(), at);
        // La página también pregunta por lo que el rollo no sabe mover, escuche alguien o no: aquí solo cuentan las escuchas.
        // Queda fuera lo que hay dentro de algo girado en unas columnas: `elementFromPoint` lo busca también en la columna de al lado, donde no se ve.
        let is_heard = format!(
            "(() => {{ let heard = false; for (let n = document.elementFromPoint({x}, {y}); n && n.style; n = n.parentNode) {{ \
             if (getComputedStyle(n).transform !== 'none' && n.parentNode.closest?.('[style*=columns]')) return false; \
             heard ||= !!n.heard; }} return heard; }})()",
            x = at.x,
            y = at.y
        );
        if page.slope(at).asks && js(page, &is_heard) == "true" {
            assert!(asks, "falta en {at:?}, {what}");
        }
        if asks { yes += 1 } else { no += 1 }
    }
    (yes, no)
}

#[test]
fn en_paginas_al_azar_no_falta_ninguna_zona() {
    spacious(|| {
        let (mut yes, mut no) = (0, 0);
        for n in 0..300 {
            let mut seed = n;
            let html = format!(
                "<body style='margin:0'>{}<div style='height:900px'></div>\
                 <script>const all = [...document.querySelectorAll('body div, body span')]; for (let i = {}; i < all.length; i += {}) {{ all[i].addEventListener('wheel', () => {{}}, {{ passive: false }}); all[i].heard = true; }}</script>",
                boxes(&mut seed, 0),
                random(&mut seed, 5),
                3 + random(&mut seed, 9),
            );
            let mut page = open(&Rc::new(Web::default()), &html);
            assert!(!page.asks_everywhere());
            let roll = page.roll(4000.0);
            let found = compare(&mut page, &roll, &mut seed, &format!("página {n}: {html}"));
            (yes, no) = (yes + found.0, no + found.1);
            js(&mut page, "scrollTo(0, 250); for (const e of document.querySelectorAll('div')) e.scrollTop = 70");
            run(&mut page, 50);
            // El mismo rollo, con cada caja por donde va ahora, salvo que ya no valga.
            let roll = if page.needs_roll() { page.roll(4000.0) } else { roll };
            compare(&mut page, &roll, &mut seed, &format!("página {n} desplazada: {html}"));
        }
        assert!(yes > 500 && no > 500, "preguntan {yes} y no {no}");
    });
}

#[test]
fn el_rollo_deja_de_valer_al_cambiar_donde_se_pregunta() {
    spacious(|| {
        let web = Rc::new(Web::default());
        let html = "<body style='margin:0'><div id=a style='height:100px'></div><div id=b style='height:100px'></div>\
                    <svg style=display:block width=100 height=100><path id=p d='M0 0h50v50z'/></svg><iframe style=display:block id=m srcdoc='<div style=\"overflow:auto;height:50px\"><div style=\"height:500px\"></div></div>'></iframe>";
        let mut page = open(&web, html);
        run(&mut page, 100);
        let asks = |page: &mut Page, y: f32| {
            let roll = page.roll(100.0);
            assert!(!page.needs_roll());
            roll.asks(&page.offsets(), Point::new(10.5, y))
        };
        assert!(!asks(&mut page, 150.0) && !asks(&mut page, 250.0));
        assert!(asks(&mut page, 320.0), "el marco que se mueve");
        js(&mut page, "f = () => {}; b.addEventListener('wheel', f, { passive: false })");
        assert!(page.needs_roll() && !page.asks_everywhere());
        assert!(asks(&mut page, 150.0) && !asks(&mut page, 50.0));
        js(&mut page, "b.removeEventListener('wheel', f); p.onwheel = f");
        assert!(page.needs_roll());
        assert!(!asks(&mut page, 150.0) && asks(&mut page, 250.0), "vale la caja del dibujo");
        for target in ["window", "document", "document.documentElement", "document.body"] {
            js(&mut page, &format!("{target}.addEventListener('wheel', f, {{ passive: false }})"));
            assert!(page.needs_roll() && page.asks_everywhere(), "{target}");
            page.roll(100.0);
            js(&mut page, &format!("{target}.removeEventListener('wheel', f)"));
            assert!(page.needs_roll() && !page.asks_everywhere(), "{target}");
            page.roll(100.0);
        }
    });
}
