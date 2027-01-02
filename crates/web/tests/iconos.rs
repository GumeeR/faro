//! Los dibujos que están en otro archivo: `<use href="iconos.svg#lupa">`. Qué se pide y cuándo, qué se rehace al llegar y que se vean como los de la
//! propia página. Los sucesos y lo que mide cada cosa, con las respuestas de Chromium, están en `programas/svg/otro-archivo.html`.

mod comun;

use std::fmt::Write;
use std::rc::Rc;

use comun::{Shared, Web, js, open, open_at, run, spacious};
use faro_base::{Image, Size};
use faro_gfx::Surface;
use faro_paint::Rasterizer;
use faro_url::Url;
use faro_web::{Answer, Options, Page, Purpose};

const ICONS: &str = "https://a.test/iconos.svg";

fn picture(page: &mut Page, size: Size) -> Image {
    let mut surface = Surface::new(size.width as u32, size.height as u32);
    Rasterizer::new().draw(&page.paint(), &mut surface, 1.0);
    surface.to_image()
}

fn shown(page: &mut Page) -> Image {
    picture(page, Size::new(800.0, 600.0))
}

/// Un archivo con esos dibujos.
fn file(inside: &str) -> String {
    format!("<svg xmlns='http://www.w3.org/2000/svg'>{inside}</svg>")
}

fn web(inside: &str) -> Rc<Web> {
    let web = Rc::new(Web::default());
    web.put(ICONS, "", &file(inside));
    web
}

#[test]
fn se_ven_como_en_chromium() {
    spacious(|| {
        let golden = faro_image::decode(include_bytes!("capturas/iconos.png")).expect("es un PNG");
        let html = include_str!("capturas/iconos.html").trim_start_matches("<!DOCTYPE html>");
        let (web, size) = (Rc::new(Web::default()), Size::new(240.0, 260.0));
        let url = Url::parse("https://a.test/").expect("es una dirección");
        let mut answer = Answer::local(url, Some("text/html"), format!("<!DOCTYPE html>{html}").into_bytes());
        answer.charset = Some("utf-8".into());
        let mut page = Page::open(&answer, Rc::new(Shared(web)), Options::new(size));
        run(&mut page, 50);
        let (ours, theirs) = (picture(&mut page, size), golden.image());
        let places = (0..260).flat_map(|y| (0..240).map(move |x| (x, y)));
        let wrong: Vec<_> = places.filter(|(x, y)| ours.pixel(*x, *y) != theirs.pixel(*x, *y)).collect();
        assert!(wrong.is_empty(), "{} puntos distintos, desde {:?}", wrong.len(), &wrong[..wrong.len().min(5)]);
        comun::quiet(&page);
    });
}

#[test]
fn se_pide_una_vez_y_solo_al_mismo_sitio() {
    spacious(|| {
        let web = web("<symbol id='a'><rect width='9' height='9'/></symbol>");
        let many = "<svg width=9 height=9><use href='/iconos.svg#a'></svg>".repeat(100);
        let others = "<svg><use id=p href='#a'/><use href='https://a.test/dir/pagina.html#a'/><use href=''/><use/>\
            <use id=x href='https://b.test/iconos.svg#a'/><use id=d href='data:image/svg+xml,<svg/>#a'/></svg>\
            <template><svg><use href='/plantilla.svg#a'/></svg></template>";
        let hear = "<script>said = []; for (const e of document.querySelectorAll('use'))\
            e.onload = e.onerror = (v) => said.push(v.type + (e.id && ' ' + e.id)); onload = () => said.push('ventana')</script>";
        let mut page = open(&web, &format!("{many}{others}{hear}"));
        let orders: Vec<_> = web.orders.borrow().iter().map(|order| (order.url.href(), order.purpose)).collect();
        assert_eq!(orders, [(ICONS.to_owned(), Purpose::Sprite)]);
        let said = js(&mut page, "said.join()");
        assert_eq!(said.matches("load").count(), 100);
        assert!(said.contains("error x,error d") && said.ends_with("ventana"), "{said}");
    });
}

#[test]
fn el_de_la_ventana_espera_y_va_despues() {
    spacious(|| {
        let web = web("<rect id='a' width='9' height='9'/>");
        web.is_slow.set(true);
        let html = "<script>said = []; onload = () => said.push('ventana')</script>\
            <svg><use href='/iconos.svg#a' onload='said.push(`use`)'/></svg>";
        let mut page = open(&web, html);
        assert_eq!(js(&mut page, "said.join()"), "");
        web.catch_up();
        run(&mut page, 50);
        assert_eq!(js(&mut page, "said.join()"), "use,ventana");
    });
}

#[test]
fn cambiar_solo_el_trozo_no_pide_ni_avisa() {
    spacious(|| {
        let web = web("<rect id='a' width='9' height='9'/><rect id='b' width='5' height='5'/>");
        let html = "<script>said = 0</script><svg><use id=u href='/iconos.svg#a' onload='said++'/></svg>";
        let mut page = open(&web, html);
        web.asked();
        assert_eq!(js(&mut page, "u.setAttribute('href', '/iconos.svg#b'); u.getBBox().width"), "5");
        run(&mut page, 50);
        assert_eq!(js(&mut page, "said"), "1");
        // Una base puesta después no cambia adónde apuntaba.
        js(&mut page, "document.head.append(Object.assign(document.createElement('base'), { href: '/otra/' }))");
        run(&mut page, 50);
        assert_eq!(js(&mut page, "u.getBBox().width"), "5");
        shown(&mut page);
        assert_eq!(web.asked(), "");
    });
}

#[test]
fn lo_que_falla_se_vuelve_a_intentar_cuando_lo_pide_otro() {
    spacious(|| {
        let web = Rc::new(Web::default());
        web.put(ICONS, "status: 404", &file("<rect id='a' width='9' height='9'/>"));
        let add = "said = []; add = () => { const s = document.createElement('div'); document.body.append(s);\
            s.innerHTML = `<svg width=9 height=9><use href='/iconos.svg#a' onload='said.push(1)' onerror='said.push(0)'/></svg>`; }";
        let mut page = open(&web, &format!("<body><script>{add}; add(); add()</script>"));
        assert_eq!((web.asked().as_str(), js(&mut page, "said.join()").as_str()), (ICONS, "0,0"));
        web.put(ICONS, "", &file("<rect id='a' width='9' height='9'/>"));
        js(&mut page, "add()");
        run(&mut page, 50);
        assert_eq!((web.asked().as_str(), js(&mut page, "said.join()").as_str()), (ICONS, "0,0,1"));
        // Y el que había fallado se ve también, con lo que ha llegado para el otro.
        let image = shown(&mut page);
        let is_drawn = |y: u32| image.pixel(12, y) != Some([255; 4]);
        assert!((8..60).filter(|y| is_drawn(*y)).count() >= 27, "no se ven los tres");
    });
}

/// Lo que se dibuja antes de que llegue el archivo se rehace al llegar, también lo que lo usa a través de otra cosa, y sale lo mismo que si ya hubiera estado.
#[test]
fn al_llegar_sale_lo_mismo_que_si_ya_estuviera() {
    spacious(|| {
        let html = "<style>body { margin: 0 } div { width: 60px; height: 60px; background: teal }</style>\
            <svg width=40 height=40><use href='/iconos.svg#a' fill=red /></svg>\
            <svg width=40 height=40><symbol id=mio><use href='/iconos.svg#a'/></symbol><rect width=5 height=5 /></svg>\
            <svg width=40 height=40><use href='#mio' fill=green /></svg>\
            <svg width=0 height=0><mask id=m><use href='/iconos.svg#a' fill=white /></mask>\
            <clipPath id=c><use href='/iconos.svg#b'/></clipPath></svg>\
            <div style='mask: url(#m)'></div><div style='clip-path: url(#c)'></div>";
        let inside = "<symbol id='a' viewBox='0 0 10 10'><rect x='2' width='5' height='9'/></symbol><rect id='b' width='30' height='20'/>";
        let mut ready = open(&web(inside), html);
        let expected = shown(&mut ready);
        let web = web(inside);
        web.is_slow.set(true);
        let mut page = open(&web, html);
        assert!(shown(&mut page) != expected);
        web.catch_up();
        run(&mut page, 50);
        assert!(page.needs_paint());
        assert!(shown(&mut page) == expected, "sale otra cosa");
    });
}

/// Mil iconos de un archivo salen igual que copiados de la propia página.
#[test]
fn salen_igual_que_los_de_la_pagina() {
    spacious(|| {
        let (mut symbols, mut page_uses, mut file_uses) = (String::new(), String::new(), String::new());
        for i in 0..40 {
            let (x, y) = (i % 7, i % 5);
            let _ = write!(
                symbols,
                "<symbol id='i{i}' viewBox='0 0 24 24'><path d='M{x} {y}C9 1 {y} 20 20 {x}L12 22Z' fill='currentColor'/>\
                 <circle cx='{x}' cy='18' r='4' stroke='red' fill='none'/></symbol>"
            );
        }
        for i in 0..1000 {
            let of = |file: &str| {
                format!(
                    "<svg width=16 height=16 style='color: hsl({}, 80%, 40%)'><use href='{file}#i{}'/></svg>",
                    i % 360,
                    i % 40
                )
            };
            page_uses += &of("");
            file_uses += &of("/iconos.svg");
        }
        let body = "<style>body { margin: 0; line-height: 0 }</style>";
        let own = format!("{body}{page_uses}<svg width=0 height=0 style='position: absolute'>{symbols}</svg>");
        let expected = shown(&mut open(&Rc::new(Web::default()), &own));
        let web = web(&symbols);
        assert!(shown(&mut open(&web, &format!("{body}{file_uses}"))) == expected);
        assert_eq!(web.asked(), ICONS);
    });
}

#[test]
fn nada_suyo_se_ejecuta_ni_se_pide() {
    spacious(|| {
        let inside = "<style>@import url(mas.css); @font-face { font-family: F; src: url(f.woff) } rect { fill: url(otro.svg#p) }</style>\
            <script>top.done = 1</script><script href='guion.js'/>\
            <symbol id='a'><image width='9' height='9' href='foto.png'/><use href='otros.svg#a'/><use href='#a'/>\
            <rect width='5' height='5' onload='top.done = 1'/><text font-family='F'>a</text></symbol>";
        let web = web(inside);
        let mut page = open(&web, "<svg width=99 height=99><use id=u href='/iconos.svg#a'/></svg>");
        shown(&mut page);
        run(&mut page, 100);
        assert_eq!(web.asked(), ICONS);
        assert_eq!(js(&mut page, "typeof done + (u.getBBox().width > 0)"), "undefinedtrue");
    });
}

/// Archivos que se copian a sí mismos, que copian muchas veces o que están unos dentro de otros, con reglas y sin ellas.
#[test]
fn archivos_hostiles() {
    spacious(|| {
        let mut bomb = String::from("<g id='b0'><rect width='9' height='9'/></g>");
        let mut nested = String::new();
        for i in 1..30 {
            let _ = write!(bomb, "<g id='b{i}'>{}</g>", format!("<use href='#b{}'/>", i - 1).repeat(10));
        }
        for i in 0..400 {
            let _ = write!(nested, "<g id='n{i}'>");
        }
        nested += &"<rect width='9' height='9'/>".repeat(1000);
        nested += &"</g>".repeat(400);
        let loops = "<symbol id='x'><use href='#y'/></symbol><symbol id='y'><use href='iconos.svg#x'/><use href='#y'/></symbol>";
        let uses: String =
            (0..400).map(|i| format!("<svg width=9 height=9><use href='/iconos.svg#n{i}'/></svg>")).collect();
        // Un patrón de la página que copia del archivo y se hereda hacia él, también al pintarse a sí mismo.
        let html = format!(
            "<svg><pattern id=p width=9 height=9 patternUnits=userSpaceOnUse><use href='/iconos.svg#z' fill='url(#p)' stroke='url(#q)'/></pattern>\
             <pattern id=q width=5 height=5 patternUnits=userSpaceOnUse><use href='/iconos.svg#w' fill='url(#p)'/></pattern>\
             <use href='/iconos.svg#x'/><use href='/iconos.svg#b29'/><use href='/iconos.svg#w' fill='url(#p)'/><use href='/iconos.svg'/></svg>{uses}"
        );
        for rules in ["", "<style>rect { stroke: red }</style>"] {
            let more = "<rect id='z' width='9' height='9'/><rect id='w' width='30' height='30'/>";
            let web = web(&format!("{rules}{bomb}{loops}{more}{nested}"));
            let mut page = open(&web, &html);
            shown(&mut page);
        }
        for text in ["", "<", "no es nada", "<svg", "<svg xmlns='http://www.w3.org/2000/svg'", "<html id='a'/>"] {
            let web = Rc::new(Web::default());
            web.put(ICONS, "", text);
            let mut page = open(&web, "<svg><use id=u href='/iconos.svg#a'/><use href='/iconos.svg'/></svg>");
            shown(&mut page);
            assert_eq!(js(&mut page, "u.getBBox().width"), "0", "{text}");
        }
    });
}

#[test]
fn una_pagina_aislada_no_copia_de_nadie() {
    spacious(|| {
        let web = web("<rect id='a' width='9' height='9'/>");
        let html = "<iframe sandbox='allow-scripts' srcdoc=\"<base href='https://a.test/'><svg><use href='/iconos.svg#a' \
            onload='parent.postMessage(1, `*`)' onerror='parent.postMessage(0, `*`)'/></svg>\"></iframe><script>onmessage = (e) => said = e.data</script>";
        let mut page = open_at(&web, "https://a.test/", html);
        run(&mut page, 100);
        assert_eq!((js(&mut page, "said").as_str(), web.asked().as_str()), ("0", ""));
    });
}
