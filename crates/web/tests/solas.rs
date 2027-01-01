//! Lo que se mueve solo: animaciones y transiciones que lleva quien enseña la página, sin contar con ella.
//!
//! Con el mismo rollo y otra hora tiene que verse, píxel a píxel, lo que dibujaría la página si hubiera llegado a esa hora. Con `GUARDAR=carpeta` se dejan ahí
//! las imágenes que no salgan bien.

mod comun;

use std::rc::Rc;
use std::time::Duration;

use comun::{Shared, Web, js, quiet, spacious};
use faro_base::{Lu, Point, Size};
use faro_gfx::Surface;
use faro_paint::{DisplayList, Rasterizer, Roll};
use faro_url::Url;
use faro_web::{Answer, Options, Page};

const SIZE: Size = Size { width: 500.0, height: 400.0 };

/// Una página que se mueve sola si se puede, o una a la que hay que pedirle cada postura.
fn open(html: &str, scale: f32, moves_alone: bool) -> Page {
    open_in(html, scale, moves_alone, 6)
}

/// Lo mismo, con los fotogramas que se le dejan hacer.
fn open_in(html: &str, scale: f32, moves_alone: bool, turns: u64) -> Page {
    let url = Url::parse("https://a.test/").expect("es una dirección");
    let html = format!("<!DOCTYPE html><style>body{{margin:0}}</style>{html}");
    let mut answer = Answer::local(url, Some("text/html"), html.into_bytes());
    answer.charset = Some("utf-8".into());
    let options = Options { scale, moves_alone, ..Options::new(SIZE) };
    let mut page = Page::open(&answer, Rc::new(Shared(Rc::new(Web::default()))), options);
    for turn in 0..turns {
        advance(&mut page, turn * 20);
    }
    page
}

fn advance(page: &mut Page, milliseconds: u64) {
    page.advance(Duration::from_millis(milliseconds));
}

fn hour(page: &Page, milliseconds: u64) -> f64 {
    (Duration::from_millis(milliseconds) - page.hour_zero()).as_secs_f64() * 1000.0
}

fn draw(list: &DisplayList, scale: f32) -> Vec<u8> {
    let [width, height] = [SIZE.width, SIZE.height].map(|v| (v * scale).round() as u32);
    let mut surface = Surface::new(width, height);
    Rasterizer::new().draw(list, &mut surface, scale);
    surface.to_image().data().to_vec()
}

/// Cuántos píxeles se apartan, y cuánto el que más.
fn difference(a: &[u8], b: &[u8]) -> Option<String> {
    let far = a.as_chunks::<4>().0.iter().zip(b.as_chunks::<4>().0);
    let far = far.map(|(a, b)| a.iter().zip(b).map(|(a, b)| a.abs_diff(*b)).max().unwrap_or(0));
    let far: Vec<(usize, u8)> = far.enumerate().filter(|(_, far)| *far > 0).collect();
    let (first, _) = far.first()?;
    let most = far.iter().map(|(_, far)| far).max()?;
    Some(format!("{} píxeles hasta {most}, el primero es el {first}", far.len()))
}

/// Cuántas cajas mueve solas un rollo, y cuántas de las que se animan se quedan en la página.
fn moving(roll: &Roll) -> (usize, usize) {
    let free = roll.moving().filter(|(_, is_free)| *is_free).count();
    (free, roll.moving().count() - free)
}

/// Compara las dos maneras de dibujar una página a muchas horas, con la que se mueve sola parada desde el principio. `scroll` dice por dónde va cada caja con
/// barra a cada hora.
fn compare(name: &str, html: &str, count: usize, scroll: impl Fn(u64) -> Vec<(&'static str, f32)>) {
    for scale in [1.0, 1.25, 2.0] {
        let (mut alone, mut asked) = (open(html, scale, true), open(html, scale, false));
        let roll = alone.roll(400.0);
        assert_eq!(moving(&roll), (count, 0), "{name}");
        assert!(!alone.needs_roll(), "{name}: el rollo no vale recién escrito");
        let boxes: Vec<String> = ["scrollingElement", "querySelector('#caja')"].map(str::to_owned).into();
        for (turn, at) in (0..40).map(|turn| (turn, 117 + turn * 83)).chain([(40, 9_987), (41, 12_345)]) {
            let places = scroll(turn);
            for (which, y) in &places {
                js(&mut asked, &format!("document.{which}.scrollTop = {y}"));
            }
            advance(&mut asked, at);
            let offsets: Vec<Point<Lu>> = roll
                .scrollers()
                .iter()
                .enumerate()
                .map(|(i, scroller)| {
                    let y = places.iter().find(|(which, _)| boxes.get(i).is_some_and(|own| own == which));
                    y.map_or(scroller.offset, |(_, y)| Point::new(Lu::ZERO, Lu::from_f32(*y)))
                })
                .collect();
            let now = draw(&roll.at(hour(&alone, at)).through(&offsets), scale);
            let expected = draw(&asked.paint(), scale);
            if let Some(difference) = difference(&now, &expected) {
                if let Ok(folder) = std::env::var("GUARDAR") {
                    let width = (SIZE.width * scale).round() as u32;
                    for (kind, data) in [("sola", &now), ("pedida", &expected)] {
                        let image = faro_base::Image::from_rgba(width, data.len() as u32 / 4 / width, data.clone());
                        let image = image.expect("mide lo que tiene que medir");
                        let _ = std::fs::write(
                            format!("{folder}/{name}-{scale}-{at}-{kind}.png"),
                            faro_image::png::encode(&image),
                        );
                    }
                }
                panic!("{name} a {scale}, a los {at} ms: {difference}");
            }
        }
        quiet(&alone);
        quiet(&asked);
    }
}

/// Una página y nada que desplazar.
fn compare_still(name: &str, html: &str, count: usize) {
    let html = html.to_owned();
    let name = name.to_owned();
    spacious(move || compare(&name, &html, count, |_| Vec::new()));
}

#[test]
fn una_rueda_que_gira() {
    compare_still(
        "rueda",
        "<style>@keyframes gira{to{transform:rotate(360deg)}}
         i{display:block;margin:40px;width:60px;height:60px;border:6px solid #ccc;border-top-color:#06c;border-radius:50%;
           animation:gira .9s linear infinite}</style><i></i><p>Cargando…</p>",
        1,
    );
}

#[test]
fn un_punto_que_late() {
    compare_still(
        "punto",
        "<style>@keyframes late{from{opacity:.95}50%{opacity:.2;transform:scale(.6)}to{opacity:.95}}
         div{margin:30.3px;width:80px;height:50px;background:#c33;animation:late 1.1s ease-in-out infinite}
         div+div{animation-delay:-.37s;color:#fff}</style><div></div><div>hola, letras</div>",
        2,
    );
}

/// Las tarjetas grises de Tailwind, que parten de estar del todo opacas.
const PULSE: &str = "<style>@keyframes pulse{50%{opacity:.5}}
    div{width:200px;height:60px;margin:20px;background:#bbb;color:#fff;animation:pulse 2s cubic-bezier(.4,0,.6,1) infinite}
    div+div{margin:-40px 50px 20px;background:#9ab}</style>";

#[test]
fn unas_tarjetas_que_laten_mientras_carga() {
    compare_still("tarjetas", &format!("{PULSE}<div>una</div><div>otra</div><b>debajo</b>"), 2);
    compare_still(
        "tarjetas-con-espera",
        &format!("{PULSE}<style>div{{animation-delay:.7s}}</style><div>una</div><div>otra</div><b>debajo</b>"),
        2,
    );
}

#[test]
fn lo_que_parte_del_reposo_se_mueve_solo_desde_el_primer_rollo() {
    spacious(|| {
        for (what, more) in [
            ("sin espera", ""),
            ("con espera", "<style>div{animation-delay:3s}</style>"),
            ("con espera y relleno", "<style>div{animation-delay:3s;animation-fill-mode:both}</style>"),
            ("sin moverse", "<style>@keyframes pulse{from,to{transform:none}50%{transform:scale(2)}}</style>"),
        ] {
            // El primer fotograma en el que está en marcha: es lo que da tiempo a hacer antes de que la página se ponga a trabajar.
            let mut page = open_in(&format!("{PULSE}{more}<div>una</div>"), 1.0, true, 2);
            assert_eq!(js(&mut page, "document.getAnimations()[0].currentTime"), "0", "{what}");
            let roll = page.roll(400.0);
            assert_eq!(moving(&roll), (1, 0), "{what}");
            assert!(!page.needs_roll(), "{what}: el rollo no vale recién escrito");
            quiet(&page);
        }
    });
}

#[test]
fn al_acabar_deja_de_ir_por_encima() {
    spacious(|| {
        // La que está debajo en la página va por encima mientras dura la animación, y ni un fotograma más, aunque después quede una espera.
        let html = "<style>@keyframes nada{from,to{opacity:1}}u{display:block;width:90px;height:60px;background:#c00}
            u+u{margin-top:-60px;background:#00c}#a{animation:nada 1s .5s}</style><u id=a></u><u></u>";
        let (mut alone, mut asked) = (open(html, 1.0, true), open(html, 1.0, false));
        let script = "a.style.animation = 'none'; a.animate({ opacity: [1, 1] }, { duration: 700, endDelay: 5000 })";
        let mut seen = Vec::new();
        for at in (120..3600).step_by(20) {
            for page in [&mut alone, &mut asked] {
                if at == 2000 {
                    js(page, script);
                }
                advance(page, at);
            }
            if alone.needs_roll() {
                alone.roll(100.0);
            }
            let (now, expected) = (draw(&alone.paint(), 1.0), draw(&asked.paint(), 1.0));
            assert_eq!(difference(&now, &expected), None, "a los {at} ms");
            let is_above = now[0] > now[2];
            if seen.last().is_none_or(|(_, last)| *last != is_above) {
                seen.push((at, is_above));
            }
        }
        let turns: Vec<bool> = seen.iter().map(|(_, is_above)| *is_above).collect();
        assert_eq!(turns, [true, false, true, false], "{seen:?}");
        let wrong = seen.iter().zip([120, 1520, 2000, 2720]).find(|((at, _), known)| at.abs_diff(*known) > 60);
        assert_eq!(wrong, None, "{seen:?}");
    });
}

#[test]
fn lo_de_dentro_va_detras() {
    // Giros dentro de giros, recortes redondos, sombras, y las propiedades sueltas.
    compare_still(
        "anidadas",
        "<style>@keyframes gira{to{rotate:1turn}}@keyframes va{from{translate:-30px 5px}to{translate:60% 40px}}
         @keyframes crece{0%{scale:.5 1}40%{scale:1.3}100%{scale:.5 1}}
         .a{margin:60px;width:220px;height:160px;background:#eef;border-radius:40px;overflow:hidden;
            animation:gira 3.1s cubic-bezier(.3,1.6,.6,-.4) infinite}
         .b{width:90px;height:60px;background:#fa0;box-shadow:3px 4px 8px #0008;animation:va 1.3s ease alternate infinite}
         .c{width:40px;height:30px;background:#0a5;animation:crece .7s steps(5) infinite}
         .d{transform:rotate(20deg);width:50px;height:9px;background:#906}</style>
         <div class=a><div class=b><div class=c>ab</div><div class=d></div></div>texto de la caja</div>",
        3,
    );
}

#[test]
fn opacidad_dentro_de_opacidad() {
    compare_still(
        "opacidades",
        "<style>@keyframes va{from{opacity:.1}to{opacity:.9}}@keyframes ve{from{opacity:0}30%{opacity:1}to{opacity:0}}
         div{width:200px;height:120px;background:#08f;padding:10px}.a{animation:va 1.7s alternate infinite}
         .b{background:#f40;width:120px;height:60px;animation:ve 1s .1s both infinite}
         .c{opacity:.5;background:#0c0;width:60px;height:90px}
         .m{-webkit-mask-image:linear-gradient(#000,transparent);animation:va .8s infinite}</style>
         <div class=a>uno<div class=b>dos<div class=c>tres</div></div></div><div class=m>cuatro</div>",
        3,
    );
}

#[test]
fn una_rueda_de_carga_de_las_complicadas() {
    // Como las de Material: capas que giran y se turnan, y en cada una dos medios círculos que también giran. Llevan la letra a cero para que no quede hueco
    // entre ellos.
    let layer = "<div><p><i></i></p><p><i></i></p></div>";
    compare_still(
        "material",
        &format!(
            "<style>@keyframes todo{{to{{transform:rotate(360deg)}}}}
             @keyframes capa{{25%{{transform:rotate(270deg)}}50%{{transform:rotate(540deg)}}to{{transform:rotate(1080deg)}}}}
             @keyframes una{{0%,25%{{opacity:1}}26%,89%{{opacity:0}}90%,to{{opacity:1}}}}
             @keyframes otra{{0%,15%{{opacity:0}}25%,89%{{opacity:1}}90%,to{{opacity:0}}}}
             @keyframes izquierda{{0%,to{{transform:rotate(130deg)}}50%{{transform:rotate(-5deg)}}}}
             @keyframes derecha{{0%,to{{transform:rotate(-130deg)}}50%{{transform:rotate(5deg)}}}}
             main{{width:56px;height:56px;margin:40px;position:relative;font-size:0;animation:todo 1568ms linear infinite}}
             div{{position:absolute;inset:0;opacity:0;color:#4285f4;animation:capa 5332ms ease infinite both,una 5332ms ease infinite both}}
             div+div{{color:#db4437;animation-name:capa,otra}}
             p{{display:inline-block;position:relative;width:50%;height:100%;margin:0;overflow:hidden}}
             i{{box-sizing:border-box;position:absolute;top:0;left:0;width:200%;height:100%;border:4px solid;border-radius:50%;
                border-color:currentcolor transparent transparent currentcolor;animation:izquierda 1333ms ease infinite both}}
             p+p i{{left:-100%;border-color:currentcolor currentcolor transparent transparent;animation-name:derecha}}</style>
             <main>{layer}{layer}</main>"
        ),
        7,
    );
}

#[test]
fn con_la_pagina_desplazada_y_recortes() {
    spacious(|| {
        let html = "<style>@keyframes gira{to{transform:rotate(-1turn)}}@keyframes va{to{transform:translateX(200px)}}
            @keyframes late{from{opacity:.3}to{opacity:.8}}
            #caja{height:180px;width:300px;overflow:auto;border:3px solid #444;margin:20px}
            #caja p{height:70px;margin:4px;background:linear-gradient(90deg,#fc8,#8cf)}
            #caja p:nth-child(3){animation:late .9s alternate infinite}
            i{position:sticky;top:10px;display:block;width:50px;height:50px;background:#c0c;animation:gira 1.9s linear infinite}
            b{display:block;width:80px;height:20px;background:#333;animation:va 1.5s ease-in alternate infinite}
            u{position:fixed;right:10px;bottom:10px;width:70px;height:70px;background:#0aa;animation:gira 4s linear infinite}</style>
            <div id=caja><i></i><p>a<p>b<p>c<b></b><p>d<p>e<p>f</div><u></u><b></b><div style='height:2000px'>fin</div>";
        // Dentro de lo que se ha escrito de más, que para eso está.
        compare("desplazada", html, 5, |turn| {
            let at = turn as f32;
            vec![("scrollingElement", (at * 37.0) % 290.0), ("querySelector('#caja')", (at * 23.0) % 200.0)]
        });
    });
}

#[test]
fn las_transiciones_tambien() {
    spacious(|| {
        for scale in [1.0, 1.25, 2.0] {
            let html = "<style>div{width:100px;height:60px;margin:20px;background:#47a;transition:transform 2s,opacity 1.5s .2s;
                opacity:.3}.b{transform:translate(150px,90px) rotate(70deg) scale(1.5);opacity:.9}</style><div>hola</div>";
            let (mut alone, mut asked) = (open(html, scale, true), open(html, scale, false));
            for page in [&mut alone, &mut asked] {
                js(page, "document.querySelector('div').className = 'b'");
                (120..=180).step_by(20).for_each(|at| advance(page, at));
            }
            let roll = alone.roll(100.0);
            assert_eq!(moving(&roll), (1, 0));
            for at in (200..2600).step_by(47) {
                advance(&mut asked, at);
                let now = draw(&roll.at(hour(&alone, at)).through(&[]), scale);
                let difference = difference(&now, &draw(&asked.paint(), scale));
                assert_eq!(difference, None, "a {scale}, a los {at} ms");
            }
        }
    });
}

const TURNS: &str = "<style>@keyframes gira{to{transform:rotate(1turn)}}@keyframes late{to{opacity:.2}}
    i,b{display:block;width:60px;height:60px;background:#06c}i{animation:gira 1s linear infinite}</style>";

/// Una página que se mueve sola y su rollo, a los 120 ms.
fn alone(html: &str) -> (Page, Roll) {
    let mut page = open(&format!("{TURNS}{html}"), 1.0, true);
    advance(&mut page, 120);
    let roll = page.roll(1000.0);
    (page, roll)
}

#[test]
fn la_pagina_no_se_despierta_por_lo_que_lleva_otro() {
    spacious(|| {
        let wait = |page: &Page| page.next_wakeup().map(|at| at.saturating_sub(Duration::from_millis(120)).as_millis());
        let asked = open(&format!("{TURNS}<i></i>"), 1.0, false);
        assert!(wait(&asked).is_some_and(|wait| wait < 20), "{:?}", wait(&asked));
        let (mut page, _) = alone("<i></i>");
        // Hasta la vuelta siguiente, que puede tener quien la escuche.
        assert!(wait(&page).is_none_or(|wait| wait > 800), "{:?}", wait(&page));
        let mut turns = 0;
        while let Some(next) = page.next_wakeup().filter(|next| *next < Duration::from_secs(10)) {
            page.advance(next);
            assert!(!page.needs_roll(), "el mismo rollo vale siempre");
            turns += 1;
        }
        assert!(turns <= 12, "{turns} veces en diez segundos");
    });
}

#[test]
fn lo_que_no_se_puede_separar_sigue_en_la_pagina() {
    spacious(|| {
        for (what, html) in [
            (
                "otra propiedad",
                "<style>@keyframes x{to{transform:scale(2);width:9px}}</style><b style='animation:x 1s infinite'></b>",
            ),
            (
                "otra en otra animación",
                "<style>@keyframes x{to{color:red}}</style><b style='animation:gira 1s infinite,x 1s infinite'></b>",
            ),
            ("un contexto 3D", "<div style='transform-style:preserve-3d;transform:rotateY(9deg)'><i></i></div>"),
            ("un filtro suyo", "<i style='filter:blur(2px)'></i>"),
            ("un filtro por fuera", "<div style='filter:blur(2px)'><i></i></div>"),
            ("un filtro por dentro", "<i><b style='filter:blur(2px)'></b></i>"),
            ("un cristal", "<i><b style='backdrop-filter:blur(2px)'></b></i>"),
            (
                "un marco",
                "<iframe srcdoc='<style>@keyframes gira{to{rotate:1turn}}p{animation:gira 1s infinite}</style><p>hola'></iframe>",
            ),
            ("manda otra regla", "<i style='transform:none!important'></i>"),
            (
                "se mide en letras, y no tiene",
                "<style>@keyframes x{to{transform:translate(2em)}}</style><b style='font-size:0;animation:x 1s infinite'></b>",
            ),
            ("hacia atrás", "<b id=b></b><script>b.animate({opacity:[0,.5]},9e3).playbackRate=-1</script>"),
        ] {
            let (page, roll) = alone(html);
            assert_eq!(moving(&roll).0, 0, "{what}");
            quiet(&page);
        }
        let (_, roll) = alone("<i></i>");
        assert_eq!(moving(&roll), (1, 0));
    });
}

#[test]
fn hay_un_tope_de_lo_que_se_mueve_solo() {
    spacious(|| {
        let (_, roll) = alone(&"<i style='width:9px;height:9px;float:left'></i>".repeat(1100));
        assert_eq!(moving(&roll), (1024, 76));
    });
}

#[test]
fn solo_se_mueve_lo_que_se_ve() {
    spacious(|| {
        let next = |roll: &Roll, at: f64, top: i32| roll.at(at).next_move(&[Point::new(Lu::ZERO, Lu::px(top))]);
        let (_, roll) = alone("<div style='height:700px'></div><i></i><div style='height:2000px'></div>");
        assert_eq!((next(&roll, 500.0, 0), next(&roll, 500.0, 900)), (None, None), "está más abajo, o más arriba");
        assert_eq!(next(&roll, 500.0, 500), Some(500.0));
        // La que espera avisa de cuándo empieza, y la que acaba deja de contar.
        let (page, roll) = alone("<b style='opacity:.9;animation:late 1s 2s'></b>");
        let start = next(&roll, hour(&page, 200), 0).expect("va a empezar");
        assert!((1900.0..2200.0).contains(&start), "{start}");
        assert_eq!(next(&roll, start + 1100.0, 0), None);
    });
}

#[test]
fn entre_fotogramas_la_hora_es_la_del_refresco_siguiente() {
    spacious(|| {
        let html =
            "<i id=i></i><script>const ve = () => [document.timeline.currentTime, i.getAnimations()[0].currentTime,
            getComputedStyle(i).transform, i.getBoundingClientRect().width].join()</script>";
        let (mut page, _) = alone(html);
        advance(&mut page, 440);
        // El primero que pregunta adelanta el reloj, y mientras dure lo que está haciendo no se mueve más.
        assert_eq!(
            js(&mut page, "const a = ve(); let b = a; for (let n = 0; n < 50; n++) b = ve(); a === b && a"),
            js(&mut page, "ve()")
        );
        let time = |page: &mut Page| js(page, "i.getAnimations()[0].currentTime").parse::<f64>().expect("es un número");
        let first = time(&mut page);
        advance(&mut page, 640);
        let second = time(&mut page);
        assert!((180.0..220.0).contains(&(second - first)), "{first} {second}");
        // Lo que se ve y lo que se pregunta es lo mismo.
        let angle =
            js(&mut page, "const m = new DOMMatrix(getComputedStyle(i).transform); Math.atan2(m.b, m.a) / Math.PI / 2");
        let turn = angle.parse::<f64>().expect("es un número").rem_euclid(1.0);
        assert!((turn - second / 1000.0).abs() < 1e-3, "{turn} {second}");
        assert!(!page.needs_roll(), "preguntar no cambia nada");
    });
}

#[test]
fn la_que_da_la_vuelta_a_medias_sale_de_donde_se_ve() {
    spacious(|| {
        let html = "<style>b{transition:translate 1s linear}.v{translate:100px}</style><b id=b></b>";
        let (mut page, _) = alone(html);
        js(&mut page, "b.className = 'v'");
        (140..=180).step_by(20).for_each(|at| advance(&mut page, at));
        assert_eq!(moving(&page.roll(100.0)), (1, 0));
        let at =
            |page: &mut Page| js(page, "parseFloat(getComputedStyle(b).translate)").parse::<f64>().expect("un número");
        // La página no ha hecho nada en medio segundo, y entonces alguien le da la vuelta.
        advance(&mut page, 700);
        let seen = js(&mut page, "const x = parseFloat(getComputedStyle(b).translate); b.className = ''; x");
        let seen = seen.parse::<f64>().expect("un número");
        assert!((50.0..62.0).contains(&seen), "{seen}");
        assert!((at(&mut page) - seen).abs() < 2.0, "{} {seen}", at(&mut page));
        assert!(page.needs_roll());
        // Vuelve en lo que ha tardado en ir.
        for at in (720..1400).step_by(20) {
            advance(&mut page, at);
            page.roll(100.0);
        }
        assert_eq!(js(&mut page, "getComputedStyle(b).translate + b.getAnimations().length"), "none0");
        // Sin preguntar antes, lo mismo.
        let (mut page, _) = alone(html);
        js(&mut page, "b.className = 'v'");
        (140..=180).step_by(20).for_each(|at| advance(&mut page, at));
        page.roll(100.0);
        advance(&mut page, 700);
        js(&mut page, "b.className = ''");
        assert!((at(&mut page) - seen).abs() < 3.0, "{} {seen}", at(&mut page));
    });
}

#[test]
fn lo_que_cambia_un_guion_pide_otro_rollo() {
    spacious(|| {
        for change in [
            "i.getAnimations()[0].pause()",
            "i.getAnimations()[0].currentTime = 300",
            "i.getAnimations()[0].playbackRate = 2",
            "i.style.animationDuration = '3s'",
            "i.style.opacity = .5",
            "i.style.animation = 'none'",
            "i.getAnimations()[0].effect.setKeyframes({ rotate: ['0deg', '9deg'] })",
        ] {
            let (mut page, _) = alone("<i id=i></i>");
            advance(&mut page, 300);
            assert!(!page.needs_roll());
            js(&mut page, change);
            (320..=360).step_by(20).for_each(|at| advance(&mut page, at));
            assert!(page.needs_roll(), "{change}");
        }
    });
}
