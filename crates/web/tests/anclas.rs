//! Lo que va anclado a otra cosa, mientras la ventana desplaza la página por su cuenta: va con su ancla sin que haga falta escribir otro rollo, y cuando la página
//! se entera lo deja donde ya estaba.
//!
//! Lo que ve la página, comparado con Chromium, está en `tests/programas/anclas`. Con `SEMILLA=n` se prueba solo esa página al azar, y con `PAGINAS=n`, más.

mod comun;

use std::rc::Rc;
use std::time::Duration;

use comun::{NONE, js, quiet, run, spacious};
use faro_base::{Lu, Point, Rng, Size};
use faro_paint::{Draw, Roll};
use faro_url::Url;
use faro_web::{Answer, Glide, Offline, Options, Page, Wheel};

const SHEET: &str = "@position-try --x { position-area: bottom right; margin: 3px }
body { margin: 0 } .c { overflow: auto; width: 300px; background: #eee; margin: 10px } .e { height: 30px }
.a { width: 40px; height: 20px; background: #36c } .t { background: #fc6; font: 10px/10px Arial }";

const PLACES: [&str; 12] = [
    "position-area:bottom",
    "position-area:top",
    "position-area:right span-bottom",
    "position-area:left",
    "left:anchor(right);top:anchor(top)",
    "bottom:anchor(top);right:anchor(right)",
    "left:anchor(left);top:calc(anchor(bottom) + 5.3px)",
    "place-self:anchor-center",
    "justify-self:anchor-center;top:anchor(bottom)",
    "left:anchor(right);top:30px",
    "position-area:bottom;position-visibility:always",
    "position-area:bottom;transform:rotate(9deg)",
];

fn open(html: &str, scale: f32) -> Page {
    let url = Url::parse("https://a.test/").expect("es una dirección");
    let text = format!("<!DOCTYPE html><style>{SHEET}</style>{html}");
    let answer = Answer::local(url, Some("text/html"), text.into_bytes());
    let options = Options { scale, ..Options::new(Size::new(800.0, 600.0)) };
    let mut page = Page::open(&answer, Rc::new(Offline), options);
    page.run_until(Duration::from_millis(50));
    page
}

/// Una página con anclas dentro de cajas con barra, unas dentro de otras, y cosas ancladas a ellas por todas partes.
fn grow(rng: &mut Rng) -> String {
    let anchor = |rng: &mut Rng, n: usize| {
        let extra = ["", "", "position:sticky;top:10px", "margin-left:50.5px", "transform:translate(5px,3px)"];
        format!("<div class=a id=a{n} style='anchor-name:--a{n};{}'>{n}</div>", rng.pick(&extra))
    };
    let moored = |rng: &mut Rng| {
        let scheme = rng.pick(&["absolute", "absolute", "fixed"]);
        let (place, size) = (rng.pick(&PLACES), 10 + rng.below(8) * 10);
        let other = rng.pick(&["", "", "position-try-fallbacks:flip-block", "position-try-fallbacks:--x,flip-inline"]);
        let name = rng.below(5);
        // Otra ancla que también se mueve, o algo que se pega dentro según lo de fuera.
        let inside = rng.pick(&[
            "va",
            "va",
            "<p style='anchor-name:--a4;margin:0'>va</p>",
            "<p style='position:sticky;top:0;margin:0'>va</p>",
        ]);
        format!(
            "<div class=t style='position:{scheme};position-anchor:--a{name};{place};{other};width:{size}px'>{inside}</div>"
        )
    };
    let mut html = String::new();
    for _ in 0..rng.below(4) {
        html += "<div class=e></div>";
    }
    let wrap = rng.pick(&[
        "",
        "position:relative",
        "transform:translate(7px,9px)",
        "transform:scale(1.5)",
        "columns:2;position:relative",
    ]);
    html += &format!(
        "<div style='{wrap}'><div class=c id=c0 style='height:{}px'><div class=e></div>",
        90 + rng.below(8) * 20
    );
    html += &anchor(rng, 0);
    let wrap = rng.pick(&["", "position:relative", "margin-left:3.5px"]);
    html += &format!("<div class=c id=c1 style='height:80px;{wrap}'><div class=e></div>{}", anchor(rng, 1));
    html += &if rng.chance(0.5) { moored(rng) } else { String::new() };
    html += &format!("<div style='height:600px;width:900px'></div></div>{}", anchor(rng, 2));
    html += "<div style='height:700px'></div></div>";
    html += &if rng.chance(0.7) { moored(rng) } else { String::new() };
    html += &format!("</div>{}{}{}", anchor(rng, 3), moored(rng), moored(rng));
    html + "<div style='height:3000px;width:1500px'></div>"
}

/// Mueve una caja, o la ventana, sin esperar a la página.
fn glide(page: &mut Page, id: Option<&str>, by: Point) {
    let node = page.read(|d| {
        let is_it = |n: &faro_dom::NodeId| d.element(*n).is_some() && d.attr(*n, &faro_dom::names::ID) == id;
        if id.is_none() { d.root() } else { d.descendants(d.root()).find(is_it).expect("está") }
    });
    let wheel = Some(Wheel::fine(Point::new(790.0, 590.0), by, NONE));
    page.glide(&Glide { wheel, node, by: Point::new(Lu::from_f32(by.x), Lu::from_f32(by.y)) });
}

#[test]
fn va_con_su_ancla_la_mueva_quien_la_mueva() {
    spacious(|| {
        let number = |name: &str| std::env::var(name).ok().and_then(|n| n.parse::<u64>().ok());
        let (only, count) = (number("SEMILLA"), number("PAGINAS").unwrap_or(60));
        let (mut steps, mut carried, mut wrong) = (0, 0, Vec::new());
        for seed in only.map_or(0..count, |seed| seed..seed + 1) {
            let mut rng = Rng::new(seed);
            let html = grow(&mut rng);
            for scale in [1.0, 2.0, 1.25] {
                let mut page = open(&html, scale);
                let mut roll = page.roll(1000.0);
                for step in 0..8 {
                    let by = rng.between(-60, 120) as f32 * *rng.pick(&[1.0, 1.0, 0.25]);
                    match rng.below(4) {
                        0 => glide(&mut page, None, Point::new(0.0, by)),
                        1 => glide(&mut page, None, Point::new(by, 0.0)),
                        2 => glide(&mut page, Some("c0"), Point::new(0.0, by)),
                        _ => glide(&mut page, Some("c1"), Point::new(if rng.chance(0.3) { by } else { 0.0 }, by)),
                    }
                    let is_stiff = page.needs_roll();
                    let shown = roll.through(&page.offsets());
                    run(&mut page, 20);
                    steps += 1;
                    if is_stiff || page.needs_roll() {
                        roll = page.roll(1000.0);
                        continue;
                    }
                    carried += 1;
                    let wanted = page.paint();
                    if let Some(at) = shown.changes_since(&wanted) {
                        wrong.push(format!("SEMILLA={seed} a {scale}, en el paso {step}, cambia {at:?}"));
                        break;
                    }
                }
                quiet(&page);
            }
        }
        assert!(wrong.is_empty(), "{} mal:\n{}", wrong.len(), wrong.join("\n"));
        println!("la ventana sola, {carried} de {steps}");
        assert!(only.is_some() || carried * 2 >= steps, "casi siempre hace falta la página: {carried} de {steps}");
    });
}

/// Dónde enseña la ventana, sin contar con la página, lo que mide 33 por 11.
fn seen(page: &Page, roll: &Roll) -> Option<(f32, f32)> {
    let list = roll.through(&page.offsets());
    let places = list.items().iter().filter(|item| matches!(item.draw, Draw::Fill(..)));
    let mut places = places.map(|item| item.bounds);
    places.find(|r| (r.width, r.height) == (33.0, 11.0)).map(|r| (r.x, r.y))
}

const MENU: &str = "width:33px;height:11px;margin:0;border:0;padding:0;inset:auto;background:#fc6";

#[test]
fn un_menu_sigue_a_su_boton_sin_la_pagina() {
    spacious(|| {
        // En una cabecera que se pega, y el menú en la capa superior.
        let html = format!(
            "<div style='height:50px'></div><header style='position:sticky;top:10px;height:30px'>
            <button id=b popovertarget=m style='position:absolute;left:40px;top:0;width:60px;height:20px'></button></header>
            <div id=m popover style='{MENU};position-area:bottom span-right'></div><div style='height:5000px'></div>"
        );
        let mut page = open(&html, 1.0);
        js(&mut page, "b.click(); 0");
        run(&mut page, 20);
        let roll = page.roll(1000.0);
        assert_eq!(seen(&page, &roll), Some((40.0, 70.0)));
        for (by, y) in [(15.0, 55.0), (15.0, 40.0), (20.0, 30.0), (150.0, 30.0), (-165.0, 35.0), (-35.0, 70.0)] {
            glide(&mut page, None, Point::new(0.0, by));
            assert_eq!((seen(&page, &roll), page.needs_roll()), (Some((40.0, y)), false), "al mover {by}");
            run(&mut page, 20);
            assert!(!page.needs_roll(), "la página lo deja donde estaba");
            assert_eq!(js(&mut page, "m.getBoundingClientRect().y"), y.to_string());
        }
        quiet(&page);
    });
}

#[test]
fn si_se_deja_de_ver_su_ancla_o_cabe_en_otro_lado_lo_dice_la_pagina() {
    spacious(|| {
        let html = |more: &str| {
            format!(
                "<div class=c id=c0 style='margin:0;height:100px'><div style='height:60px'></div><div class=a style='anchor-name:--a'></div>
                <div style='height:900px'></div></div><div style='position:absolute;position-anchor:--a;{MENU};{more}'></div>"
            )
        };
        let mut page = open(&html("position-area:right"), 1.0);
        let roll = page.roll(1000.0);
        assert_eq!(seen(&page, &roll), Some((40.0, 65.0)));
        glide(&mut page, Some("c0"), Point::new(0.0, 70.0));
        run(&mut page, 20);
        assert!(!page.needs_roll());
        glide(&mut page, Some("c0"), Point::new(0.0, 20.0));
        assert!(!page.needs_roll(), "hasta el siguiente fotograma se sigue viendo");
        run(&mut page, 20);
        assert!(page.needs_roll());
        let roll = page.roll(1000.0);
        assert_eq!(seen(&page, &roll), None);

        let mut page = open(&html("position-area:top;position-try-fallbacks:flip-block"), 1.0);
        let roll = page.roll(1000.0);
        assert_eq!(seen(&page, &roll), Some((4.0, 49.0)));
        glide(&mut page, Some("c0"), Point::new(0.0, 55.0));
        assert_eq!(seen(&page, &roll), Some((4.0, -6.0)));
        run(&mut page, 20);
        assert!(page.needs_roll());
        let roll = page.roll(1000.0);
        assert_eq!(seen(&page, &roll), Some((4.0, 25.0)));
    });
}

#[test]
fn lo_que_no_se_mueve_lo_mismo_que_su_ancla_se_queda_en_la_pagina() {
    spacious(|| {
        let html = format!(
            "<div style='transform:scale(2)'><div class=c id=c0 style='height:100px'><div class=a style='anchor-name:--a'></div>
            <div style='height:900px'></div></div></div><div style='position:absolute;position-anchor:--a;{MENU};position-area:bottom'></div>"
        );
        let mut page = open(&html, 1.0);
        let roll = page.roll(1000.0);
        assert_eq!(roll.scrollers().iter().map(|s| s.is_free).collect::<Vec<_>>(), [true, false]);
        glide(&mut page, Some("c0"), Point::new(0.0, 5.0));
        assert!(page.needs_roll());
    });
}
