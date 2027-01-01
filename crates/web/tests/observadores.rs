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
