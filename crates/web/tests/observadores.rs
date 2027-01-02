//! Los observadores solo despiertan a la página si algo ha podido moverse, y los fotogramas caen en la rejilla de la pantalla.

mod comun;

use std::rc::Rc;
use std::time::Duration;

use comun::{Web, js, open, run, spacious};
use faro_base::{Point, Size};
use faro_web::{Modifiers, Mouse, Page};

const PAGE: &str = "<style>body{margin:0}#hover:hover{width:150px!important}</style>\
<div id=box style='width:300px;height:100px;overflow:auto'><div style='height:300px'></div><div id=inner style='height:10px'></div></div>\
<div id=hover style='width:100px;height:20px'></div><div id=push></div><div id=sized style='width:100px;height:10px'></div>\
<div id=other style='width:100px;height:10px'></div><div id=slide style='width:50px;height:10px'></div>\
<div style='height:2000px'></div><div id=far style='height:10px'></div><div style='height:2000px'></div>\
<script>
log = [];
const ro = new ResizeObserver((list) => { for (const e of list) { log.push('r ' + e.target.id + ' ' + e.contentRect.width); if (e.target === sized && e.contentRect.width === 200) other.style.width = '120px'; } });
for (const e of [sized, hover, other]) ro.observe(e);
const io = new IntersectionObserver((list) => { for (const e of list) log.push('i ' + e.target.id + ' ' + e.isIntersecting); });
io.observe(far); io.observe(inner);
</script>";

/// Lo que han contado desde la última vez, y que después la página se queda dormida.
fn told(page: &mut Page) -> String {
    run(page, 400);
    let told = js(page, "log.splice(0).join()");
    run(page, 100);
    assert_eq!(page.next_wakeup(), None, "tras {told}");
    told
}

#[test]
fn a_quiet_page_sleeps_and_every_change_still_wakes_it() {
    spacious(|| {
        let mut page = open(&Rc::new(Web::default()), PAGE);
        assert!(told(&mut page).contains("i far false"));

        js(&mut page, "scrollTo(0, 1900)");
        assert_eq!(told(&mut page), "i far true", "al desplazar la página");
        js(&mut page, "scrollTo(0, 0)");
        assert_eq!(told(&mut page), "i far false");

        js(&mut page, "box.scrollTop = 300");
        assert_eq!(told(&mut page), "i inner true", "al desplazar una caja");

        page.resize(Size::new(800.0, 3000.0), 1.0);
        assert_eq!(told(&mut page), "i far true", "al cambiar la ventana");
        page.resize(Size::new(800.0, 600.0), 1.0);
        assert_eq!(told(&mut page), "i far false");

        js(&mut page, "push.style.height = '10px'; sized.style.width = '130px'");
        assert_eq!(told(&mut page), "r sized 130", "al cambiar un estilo");

        js(
            &mut page,
            "document.head.appendChild(document.createElement('style')).textContent = '#other{height:12px}'; other.style.height = ''",
        );
        assert_eq!(told(&mut page), "r other 100", "al cambiar el documento");

        js(&mut page, "sized.style.width = '200px'");
        assert_eq!(told(&mut page), "r sized 200,r other 120", "lo que se cambia dentro de otro observador");

        page.mouse(Point::new(50.0, 110.0), Mouse::Move, Modifiers::default());
        assert_eq!(told(&mut page), "r hover 150", "con el ratón encima");

        js(
            &mut page,
            "slide.animate([{ transform: 'none' }, { transform: 'translateY(-3000px)' }], { duration: 100, fill: 'forwards' })",
        );
        js(&mut page, "io.observe(slide)");
        assert_eq!(told(&mut page), "i slide true,i slide false", "con una animación de transform");

        js(&mut page, "io.observe(push)");
        assert_eq!(told(&mut page), "i push true", "al empezar a mirar algo con todo quieto");
        js(&mut page, "ro.observe(push)");
        assert!(told(&mut page).starts_with("r push "));
        comun::quiet(&page);
    });
}

/// Un número cualquiera, siempre los mismos.
fn random(seed: &mut u64, below: u64) -> u64 {
    *seed = seed.wrapping_mul(6_364_136_223_846_793_005).wrapping_add(1);
    (*seed >> 32) % below
}

#[test]
fn frames_fall_on_the_screen_grid_one_per_refresh() {
    spacious(|| {
        for hertz in [60, 120] {
            let every = Duration::from_nanos(1_000_000_000 / hertz);
            let mut page = open(
                &Rc::new(Web::default()),
                "<script>times = []; const tick = (t) => { times.push(t); requestAnimationFrame(tick); };</script>",
            );
            let last = Duration::from_millis(57);
            js(&mut page, "requestAnimationFrame(tick)");
            let mut seed = hertz;
            let mut now = last;
            // Lo que tiembla la hora que da la ventana, hacia los dos lados.
            let shake = every.as_nanos() as u64 / 40;
            for i in 0..2000 {
                // La página se entera de la última vez que refrescó antes de mirar cuánto le queda, y otra vez justo antes de ponerse.
                for is_awake in [false, true] {
                    let seen =
                        last + every * ((now + every / 20).saturating_sub(last).as_nanos() / every.as_nanos()) as u32;
                    page.set_refresh(
                        every,
                        seen + Duration::from_nanos(random(&mut seed, 2 * shake)) - Duration::from_nanos(shake),
                    );
                    if !is_awake {
                        let due = page.next_wakeup().expect("pide fotogramas");
                        // Una de cada tres veces se despierta en punto. Las demás, tarde, pero a tiempo para acabar antes del siguiente.
                        let late = if i % 3 == 0 { 0 } else { random(&mut seed, every.as_nanos() as u64 * 17 / 20) };
                        now = due + Duration::from_nanos(late);
                    }
                }
                page.advance(now);
            }
            let base = last.as_secs_f64() * 1000.0;
            let step = every.as_secs_f64() * 1000.0;
            let times = js(&mut page, "times.join()");
            let refreshes: Vec<i64> = times
                .split(',')
                .map(|t| {
                    // La hora que se da es la del refresco, por tarde que se despierte.
                    let at = (t.parse::<f64>().expect("una hora") - base) / step;
                    assert!((at - at.round()).abs() < 0.06, "a {hertz}: {at}");
                    at.round() as i64
                })
                .collect();
            assert!(refreshes.len() >= 1999, "{hertz}: {}", refreshes.len());
            for pair in refreshes[1..].windows(2) {
                assert_eq!(pair[1] - pair[0], 1, "a {hertz}: {pair:?}");
            }
        }
    });
}

/// Una caja al azar, con otras dentro. Casi todas las que llevan barra tienen a dónde ir.
fn some_box(seed: &mut u64, depth: u32, count: &mut u32) -> String {
    let mut pick = |list: &[&str]| list[random(seed, list.len() as u64) as usize].to_owned();
    let mut style = pick(&[
        "",
        "",
        "overflow:auto;height:90px",
        "overflow:auto;height:120.5px;width:150px",
        "overflow:hidden;height:70px",
        "overflow-x:clip;width:80px",
    ]);
    style += &pick(&[
        "",
        "",
        "",
        ";transform:translate(7px,-12.25px)",
        ";transform:scale(1.5)",
        ";transform:scale(.3)",
        ";transform:rotate(30deg)",
        ";perspective:90px",
        ";transform:rotateX(40deg)",
    ]);
    style += &pick(&[
        "",
        "",
        "",
        "",
        ";position:sticky;top:5px",
        ";position:relative;left:20px",
        ";position:absolute;top:130px",
        ";position:fixed;top:40px",
        ";display:inline-block",
    ]);
    style += &pick(&[
        "",
        "",
        ";border:3px solid",
        ";padding:7.3px",
        ";clip-path:inset(10px 0 5px 0)",
        ";columns:2",
        ";direction:rtl",
        ";margin-top:33px",
    ]);
    let id = *count;
    *count += 1;
    let mut inside = String::new();
    for _ in 0..if depth == 0 { 0 } else { 1 + random(seed, 4) } {
        inside += &some_box(seed, depth - 1, count);
    }
    let fill = 20 + random(seed, 90);
    format!("<div id=c{id} style='{style}'>{inside}<div id=d{id} style='height:{fill}.4px;width:60px'></div></div>")
}

/// Al desplazar no se vuelve a medir nada de lo que se mira. En las pruebas, [`Page`] comprueba cada vez que al medirlo saldría lo mismo.
#[test]
fn desplazar_cualquier_cosa_da_lo_mismo_que_medirlo_todo() {
    spacious(|| {
        for page_seed in 1..=25 {
            let (mut seed, mut count) = ((page_seed * 0x9e37_79b9) | 1, 0);
            let boxes: String = (0..4).map(|_| some_box(&mut seed, 3, &mut count)).collect();
            let html = format!("<style>body{{margin:0}}</style>{boxes}<div style='height:3000px'></div>");
            let mut page = open(&Rc::new(Web::default()), &html);
            js(
                &mut page,
                "log = 0; all = [...document.querySelectorAll('[id]')]; const count = (list) => { log += list.length; };
                for (const o of [{}, { threshold: [0, .2, .5, 1] }, { rootMargin: '-20% 10px 5%', threshold: [.1, .9] }, { root: document }]) { const io = new IntersectionObserver(count, o); all.forEach((e) => io.observe(e)); }
                for (const root of all.filter((e) => e.scrollHeight > e.clientHeight)) { const io = new IntersectionObserver(count, { root, threshold: [0, 1] }); root.querySelectorAll('[id]').forEach((e) => io.observe(e)); }",
            );
            run(&mut page, 50);
            for _ in 0..60 {
                let (who, to) = (random(&mut seed, u64::from(count) + 4), random(&mut seed, 160));
                let order = match random(&mut seed, 12) {
                    0 => format!("c{}.style.transform = 'translateY({to}px)'", who % u64::from(count)),
                    1 => format!("c{}.style.color = 'rgb({to},0,0)'", who % u64::from(count)),
                    2 => format!("d{}.style.height = '{to}px'", who % u64::from(count)),
                    _ if who >= u64::from(count) => format!("scrollTo(0, {})", to * 7),
                    _ => format!("c{who}.scrollTop = {to}; c{who}.scrollLeft = {}", to / 4),
                };
                js(&mut page, &order);
                run(&mut page, 20);
            }
            assert!(js(&mut page, "log").parse::<u32>().is_ok_and(|log| log > 0));
        }
    });
}
