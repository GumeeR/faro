//! La rueda: qué mueve en cada sitio, y que sea lo mismo preguntarle a la página que decidirlo fuera de ella y contárselo después.
//!
//! Lo que tiene que salir en los casos sueltos está medido en un Chromium: por dónde queda cada cosa después de cada paso.

mod comun;

use std::rc::Rc;
use std::time::Duration;

use comun::ventana::Window;
use comun::{NONE, Web, check, js, open, quiet, run, spacious};
use faro_base::{Lu, Point, Rng, Size};
use faro_dom::{NodeId, names};
use faro_url::Url;
use faro_web::{Answer, Glide, Offline, Options, Page, Slope, Wheel, Wheeled};

/// Por dónde va cada cosa que tiene `id`, y la ventana.
const LOOK: &str = "(() => {
  const all = [], visit = (root) => { for (const e of root.querySelectorAll('*')) { if (e.id) all.push(e); if (e.shadowRoot) visit(e.shadowRoot); } };
  visit(document);
  const own = (e) => (e.contentWindow ? [e.contentWindow.scrollX, e.contentWindow.scrollY] : [e.scrollLeft, e.scrollTop]).map(Math.round).join();
  return [[scrollX, scrollY].map(Math.round).join(), ...all.map((e) => e.id + ' ' + own(e))].join(' | ');
})()";

fn name(page: &Page, node: NodeId) -> String {
    page.read(|d| d.attr(node, &names::ID).unwrap_or(if node == d.root() { "" } else { "?" }).to_owned())
}

/// Un paso: dónde está el ratón y cuánto gira.
type Step = (f32, f32, f32, f32);

/// Da unos pasos por los dos caminos y compara dónde acaba todo después de cada uno.
fn check_steps(html: &str, steps: &[(Step, &str)]) {
    let web = Rc::new(Web::default());
    for is_asking in [true, false] {
        let (mut page, mut window) = (open(&web, html), Window::new(1000.0));
        for (i, ((x, y, dx, dy), expected)) in steps.iter().enumerate() {
            let (at, delta) = (Point::new(*x, *y), Point::new(*dx, *dy));
            let before = js(&mut page, LOOK);
            if is_asking {
                let is_done = matches!(page.wheel(&Wheel::fine(at, delta, NONE)), Wheeled::Moved(_));
                assert_eq!(is_done, js(&mut page, LOOK) != before, "no ha contado bien lo que ha hecho: {html}");
            } else {
                window.push(&mut page, at, delta);
            }
            run(&mut page, 40);
            let how = if is_asking { "preguntando" } else { "sin preguntar" };
            assert_eq!(js(&mut page, LOOK), *expected, "paso {i} {how}: {html}");
        }
        quiet(&page);
    }
}

/// Un bloque que mide tantas filas de 40 píxeles.
fn rows(count: u32) -> String {
    format!(
        "<div style='height:{}px;background:repeating-linear-gradient(#eee 0 20px,#ccd 20px 40px)'></div>",
        count * 40
    )
}

/// Una página de 80 filas detrás de lo que se le ponga.
fn tall(html: &str) -> String {
    format!("<style>body{{margin:0}}</style>{html}{}", rows(80))
}

#[test]
fn overflow_hidden_en_la_pagina_para_la_rueda() {
    spacious(|| {
        let cases: &[(&str, &[(Step, &str)])] = &[
            ("html{overflow:hidden}", &[((100., 100., 0., 200.), "0,0")]),
            ("body{overflow:hidden}", &[((100., 100., 0., 200.), "0,0")]),
            // El de `<html>` manda, y entonces el de `<body>` es suyo.
            ("html{overflow:auto}body{overflow:hidden}", &[((100., 100., 0., 200.), "0,200")]),
            ("html{overflow:clip}", &[((100., 100., 0., 200.), "0,0")]),
        ];
        for (style, steps) in cases {
            check_steps(&tall(&format!("<style>{style}</style>")), steps);
        }
        // Cada eje va por su cuenta.
        let wide = |style: &str| tall(&format!("<style>{style}</style><div style='width:3000px;height:9px'></div>"));
        let steps = [((100., 100., 0., 200.), "0,0"), ((100., 100., 150., 0.), "150,0")];
        check_steps(&wide("html{overflow-y:hidden}"), &steps);
        let steps = [((100., 100., 60., 60.), "0,60"), ((100., 100., 60., 0.), "0,60")];
        check_steps(&wide("body{overflow-x:hidden}"), &steps);
        // Un `<body>` con su propia barra se mueve él.
        let own = "<style>html{overflow:hidden;height:100%}body{overflow:auto;height:100%}</style>";
        let web = Rc::new(Web::default());
        for is_asking in [true, false] {
            let mut page = open(&web, &tall(own));
            let (at, delta) = (Point::new(100.0, 100.0), Point::new(0.0, 200.0));
            if is_asking {
                assert!(matches!(page.wheel(&Wheel::fine(at, delta, NONE)), Wheeled::Moved(_)));
            } else {
                let slope = page.slope(at);
                assert_eq!((slope.chain.len(), slope.asks), (1, false));
                let by = Point::new(Lu::ZERO, Lu::px(200));
                page.glide(&Glide { wheel: Some(Wheel::fine(at, delta, NONE)), node: slope.chain[0], by });
            }
            check(&mut page, &[("[scrollY, document.body.scrollTop].join()", "0,200")]);
        }
        // Los guiones sí pueden moverla.
        let mut page = open(&web, &tall("<style>html{overflow:hidden}</style>"));
        check(&mut page, &[("scrollTo(0, 120); scrollY", "120")]);
    });
}

#[test]
fn se_mueve_la_caja_que_contiene_y_no_la_que_esta_escrita_fuera() {
    spacious(|| {
        let long = rows(40);
        let red = "width:100px;height:100px;background:red";
        let inside = |style: &str, inner: &str| format!("<div id=a style='height:300px;{style}'>{inner}</div>");
        let cases: Vec<(String, Vec<(Step, &str)>)> = vec![
            // Algo fijo, o absoluto respecto a la página, no se mueve con la caja en la que está escrito.
            (
                inside("overflow:auto", &format!("{long}<div style='position:fixed;left:50px;top:350px;{red}'></div>")),
                vec![((100., 400., 0., 120.), "0,120 | a 0,0")],
            ),
            (
                inside(
                    "overflow:auto",
                    &format!("{long}<div style='position:absolute;left:50px;top:350px;{red}'></div>"),
                ),
                vec![((100., 400., 0., 120.), "0,120 | a 0,0")],
            ),
            // Dentro de algo transformado, sí.
            (
                inside(
                    "overflow:auto",
                    &format!(
                        "<div style='transform:translateX(0)'>{long}<div style='position:fixed;left:50px;top:50px;{red}'></div></div>"
                    ),
                ),
                vec![((100., 100., 0., 100.), "0,0 | a 0,100")],
            ),
            // Lo que solo recorta no cuenta.
            (inside("overflow:hidden", &long), vec![((100., 100., 0., 100.), "0,100 | a 0,0")]),
            (inside("overflow:clip", &long), vec![((100., 100., 0., 100.), "0,100 | a 0,0")]),
            // Dentro puede haber de todo.
            (
                inside("overflow:auto", &format!("<div style='float:left;width:300px'>{long}</div>")),
                vec![((100., 100., 0., 100.), "0,0 | a 0,100")],
            ),
            (
                inside("overflow:auto", "<svg width=300 height=1600><rect width=300 height=1600 fill=red /></svg>"),
                vec![((100., 100., 0., 100.), "0,0 | a 0,100")],
            ),
            (
                format!("<span id=a style='display:inline-block;width:300px;height:300px;overflow:auto'>{long}</span>"),
                vec![((100., 100., 0., 100.), "0,0 | a 0,100")],
            ),
            (
                format!(
                    "<div id=h><div style='height:1600px'>hola</div></div><script>h.attachShadow({{mode: 'open'}}).innerHTML = `{}`</script>",
                    inside("overflow:auto", "<slot></slot>")
                ),
                vec![((100., 100., 0., 100.), "0,0 | h 0,0 | a 0,100")],
            ),
            // En el borde manda la de fuera; en el relleno, ella.
            (inside("overflow:auto;border:40px solid red", &long), vec![((100., 20., 0., 100.), "0,100 | a 0,0")]),
            (
                inside("overflow:auto;border:40px solid red;overscroll-behavior:contain", &long),
                vec![((100., 20., 0., 100.), "0,100 | a 0,0")],
            ),
            (inside("overflow:auto;padding:40px", &long), vec![((100., 20., 0., 100.), "0,0 | a 0,100")]),
            // Una fija con su barra, y cuando se acaba, la página.
            (
                format!(
                    "<div id=a style='position:fixed;left:0;top:0;width:300px;height:300px;overflow:auto'>{}</div>",
                    rows(10)
                ),
                vec![((100., 100., 0., 500.), "0,0 | a 0,100"), ((100., 100., 0., 100.), "0,100 | a 0,100")],
            ),
            (format!("<div style='position:sticky;top:0;{red}'></div>"), vec![((50., 20., 0., 100.), "0,100")]),
        ];
        for (html, steps) in cases {
            check_steps(&tall(&html), &steps);
        }
    });
}

#[test]
fn de_cada_empujon_se_encarga_una_sola_caja() {
    spacious(|| {
        let inside = |style: &str, count: u32| {
            format!("<div id=a style='height:300px;overflow:auto;{style}'>{}</div>", rows(count))
        };
        let across =
            format!("<div id=a style='height:300px;overflow-x:auto'><div style='width:3000px'>{}</div></div>", rows(7));
        let cases: Vec<(String, Vec<(Step, &str)>)> = vec![
            // Lo que sobra se pierde, y en el siguiente ya le toca a la de fuera.
            (inside("", 8), vec![((100., 100., 0., 500.), "0,0 | a 0,20")]),
            (
                inside("", 10),
                vec![((100., 100., 0., 500.), "0,0 | a 0,100"), ((100., 100., 0., 100.), "0,100 | a 0,100")],
            ),
            // La primera que se pueda mover en alguno de los dos ejes se queda con los dos.
            (
                across,
                vec![
                    ((100., 100., 0., 100.), "0,100 | a 0,0"),
                    ((100., 100., 80., 0.), "0,100 | a 80,0"),
                    ((100., 100., 60., 60.), "0,100 | a 140,0"),
                    ((100., 100., 9e9, 0.), "0,100 | a 2200,0"),
                    ((100., 100., 60., 60.), "0,160 | a 2200,0"),
                ],
            ),
            // Con `overscroll-behavior` no pasa nada a la de fuera, aunque en ella quepa todo o solo la muevan los guiones.
            (
                inside("overscroll-behavior:contain", 10),
                vec![((100., 100., 0., 500.), "0,0 | a 0,100"), ((100., 100., 0., 100.), "0,0 | a 0,100")],
            ),
            (inside("overscroll-behavior:contain", 3), vec![((100., 100., 0., 100.), "0,0 | a 0,0")]),
            (inside("overscroll-behavior:none", 3), vec![((100., 100., 0., 100.), "0,0 | a 0,0")]),
            (inside("overscroll-behavior:contain;overflow:hidden", 3), vec![((100., 100., 0., 100.), "0,0 | a 0,0")]),
            (inside("overscroll-behavior:contain;overflow:hidden", 40), vec![((100., 100., 0., 100.), "0,0 | a 0,0")]),
            (inside("overscroll-behavior:chain", 3), vec![((100., 100., 0., 100.), "0,100 | a 0,0")]),
            // Solo en su eje, pero si se mueven los dos a la vez no se reparten.
            (inside("overscroll-behavior-x:contain", 3), vec![((100., 100., 0., 100.), "0,100 | a 0,0")]),
            (inside("overscroll-behavior-x:contain", 3), vec![((100., 100., 60., 60.), "0,0 | a 0,0")]),
        ];
        for (html, steps) in cases {
            check_steps(&tall(&html), &steps);
        }
    });
}

#[test]
fn campos_dialogos_y_cosas_que_no_se_tocan() {
    spacious(|| {
        let long = rows(40);
        let text = "hola\n".repeat(80);
        let area = |style: &str, text: &str| {
            format!("<textarea id=a style='width:300px;height:200px;{style}'>{text}</textarea>")
        };
        let auto = |more: &str| format!("<div id=a style='height:300px;overflow:auto{more}'>{long}</div>");
        let over = |style: &str| format!("{}<div style='position:fixed;inset:0;{style}'></div>", auto(""));
        let modal = |before: &str, style: &str, inner: &str| {
            format!(
                "{before}<dialog id=d style='width:200px;height:200px;{style}'>{inner}</dialog><script>d.showModal()</script>"
            )
        };
        let cases: Vec<(String, Vec<(Step, &str)>)> = vec![
            (area("", "hola"), vec![((100., 100., 0., 100.), "0,100 | a 0,0")]),
            (area("", &text), vec![((100., 100., 0., 100.), "0,0 | a 0,100")]),
            (area("overflow:hidden", &text), vec![((100., 100., 0., 100.), "0,100 | a 0,0")]),
            // Como un `<select>` abierto: a lo alto la mueve la persona, y a lo ancho no.
            (auto(";overflow:hidden scroll"), vec![((100., 100., 60., 60.), "0,0 | a 0,60")]),
            // Lo que no atrapa el ratón no tapa nada.
            (over("pointer-events:none"), vec![((100., 100., 0., 100.), "0,0 | a 0,100")]),
            (over(""), vec![((100., 100., 0., 100.), "0,100 | a 0,0")]),
            (auto(";pointer-events:none"), vec![((100., 100., 0., 100.), "0,100 | a 0,0")]),
            (
                format!(
                    "<div id=a style='height:300px;overflow:auto;pointer-events:none'><div style='pointer-events:auto'>{long}</div></div>"
                ),
                vec![((100., 100., 0., 100.), "0,0 | a 0,100")],
            ),
            (
                format!("<div id=a inert style='height:300px;overflow:auto'>{long}</div>"),
                vec![((100., 100., 0., 100.), "0,100 | a 0,0")],
            ),
            (
                format!("<div id=a style='height:300px;overflow:auto'><div inert>{long}</div></div>"),
                vec![((100., 100., 0., 100.), "0,0 | a 0,100")],
            ),
            // Fuera de un diálogo se mueve la página, y ninguna otra cosa. Dentro, él, y si le cabe todo, la página.
            (
                modal("", "overflow:auto", &rows(20)),
                vec![((20., 20., 0., 100.), "0,100 | d 0,0"), ((400., 300., 0., 100.), "0,100 | d 0,100")],
            ),
            (modal("", "", "hola"), vec![((400., 300., 0., 100.), "0,100 | d 0,0")]),
            (modal(&auto(""), "", "hola"), vec![((100., 100., 0., 100.), "0,100 | a 0,0 | d 0,0")]),
            (
                modal("", "overscroll-behavior:contain", "hola"),
                vec![((400., 300., 0., 100.), "0,0 | d 0,0"), ((20., 20., 0., 100.), "0,100 | d 0,0")],
            ),
        ];
        for (html, steps) in cases {
            check_steps(&tall(&html), &steps);
        }
    });
}

#[test]
fn los_marcos_se_mueven_ellos_y_luego_la_pagina() {
    spacious(|| {
        let frame = |attribute: &str, inner: &str| {
            format!(
                "<iframe id=f {attribute} style='width:300px;height:200px;border:0' srcdoc=\"<!DOCTYPE html>{inner}\"></iframe>"
            )
        };
        let long = |style: &str| format!("<style>{style}</style><div style='height:900px'>hola</div>");
        let at = |dy: f32| (100., 100., 0., dy);
        let cases: Vec<(String, Vec<(Step, &str)>)> = vec![
            (frame("", "hola"), vec![(at(100.), "0,100 | f 0,0")]),
            (
                frame("", &long("")),
                vec![(at(100.), "0,0 | f 0,100"), (at(2000.), "0,0 | f 0,716"), (at(100.), "0,100 | f 0,716")],
            ),
            // La persona no mueve los que dicen que no.
            (frame("", &long("html{overflow:hidden}")), vec![(at(100.), "0,100 | f 0,0")]),
            (frame("scrolling=no", &long("")), vec![(at(100.), "0,100 | f 0,0")]),
            // Y los que no dejan pasar lo que les sobra, no lo dejan. Lo dice `<html>`: `<body>` no cuenta.
            (frame("", "<style>html{overscroll-behavior:contain}</style>hola"), vec![(at(100.), "0,0 | f 0,0")]),
            (frame("", "<style>body{overscroll-behavior:contain}</style>hola"), vec![(at(100.), "0,100 | f 0,0")]),
            (
                frame("", &long("html{overscroll-behavior:contain}")),
                vec![(at(2000.), "0,0 | f 0,716"), (at(100.), "0,0 | f 0,716")],
            ),
            (frame("", &long("html{overflow:hidden;overscroll-behavior:contain}")), vec![(at(100.), "0,0 | f 0,0")]),
        ];
        for (html, steps) in cases {
            check_steps(&tall(&html), &steps);
        }
    });
}

/// Una página con algo de 200 píxeles de alto en lo que se escucha la rueda.
fn heard(script: &str) -> String {
    tall(&format!("<div id=a style='height:200px'></div><script>globalThis.oido = []; {script}</script>"))
}

/// Lo que han oído las funciones de la página desde la última vez.
fn news(page: &mut Page) -> String {
    js(page, "oido.splice(0).join(' ')")
}

const HEAR: &str = "const oye = (e) => { e.preventDefault(); oido.push(e.type, e.cancelable, e.defaultPrevented) };";

#[test]
fn se_pregunta_solo_si_alguien_puede_pararla() {
    spacious(|| {
        let web = Rc::new(Web::default());
        let (over, away, down) = (Point::new(100.0, 100.0), Point::new(100.0, 400.0), Point::new(0.0, 50.0));
        // Quién escucha, si hay que preguntar encima de lo que escucha y fuera de ello, y lo que oye al preguntarle.
        let cases = [
            ("a.addEventListener('wheel', oye)", true, false, "wheel true true"),
            ("a.addEventListener('wheel', oye, { passive: true })", false, false, "wheel false false"),
            ("a.addEventListener('wheel', oye, true)", true, false, "wheel true true"),
            ("a.onwheel = oye", true, false, "wheel true true"),
            ("a.onwheel = oye; a.onwheel = null", false, false, ""),
            ("a.setAttribute('onwheel', 'oye(event)')", true, false, "wheel true true"),
            ("a.setAttribute('onwheel', 'oye(event)'); a.removeAttribute('onwheel')", false, false, ""),
            ("a.setAttribute('onwheel', 'oye(event)'); a.onwheel = null", false, false, ""),
            ("a.addEventListener('wheel', oye); a.removeEventListener('wheel', oye)", false, false, ""),
            ("a.addEventListener('wheel', oye); a.replaceWith(document.createElement('p'))", false, false, ""),
            // El nombre antiguo, que solo cuenta para quien no usa el nuevo.
            ("a.addEventListener('mousewheel', oye)", true, false, "mousewheel true true"),
            ("a.onmousewheel = oye", true, false, "mousewheel true true"),
            (
                "a.addEventListener('mousewheel', oye); a.addEventListener('wheel', oye, { passive: true })",
                false,
                false,
                "wheel false false",
            ),
            ("a.addEventListener('mousewheel', oye, true); a.onwheel = oye", true, false, "wheel true true"),
            // En los sitios por los que pasa todo son pasivas si no se dice otra cosa.
            ("addEventListener('wheel', oye)", false, false, "wheel false false"),
            ("onwheel = oye", false, false, "wheel false false"),
            ("document.addEventListener('wheel', oye)", false, false, "wheel false false"),
            ("document.onwheel = oye", false, false, "wheel false false"),
            ("document.documentElement.onwheel = oye", false, false, "wheel false false"),
            ("document.body.onwheel = oye", false, false, "wheel false false"),
            ("document.addEventListener('mousewheel', oye)", false, false, "mousewheel false false"),
            ("addEventListener('wheel', oye, { passive: false })", true, true, "wheel true true"),
            ("document.addEventListener('wheel', oye, { passive: false })", true, true, "wheel true true"),
            ("document.body.addEventListener('wheel', oye, { passive: false })", true, true, "wheel true true"),
            // Otras cosas.
            ("a.addEventListener('click', oye)", false, false, ""),
            ("new EventTarget().addEventListener('wheel', oye)", false, false, ""),
            ("document.createElement('div').addEventListener('wheel', oye)", false, false, ""),
        ];
        for (script, is_over, is_away, told) in cases {
            let mut page = open(&web, &heard(&format!("{HEAR}; {script}")));
            let asks = (page.slope(over).asks, page.slope(away).asks, page.asks_somewhere());
            assert_eq!(asks, (is_over, is_away, is_over || is_away), "{script}");
            // Lo que se mueve no depende de quién escuche.
            assert_eq!(page.slope(over).chain.len(), 1, "{script}");
            let is_taken = page.wheel(&Wheel::fine(over, down, NONE)) == Wheeled::Taken;
            assert_eq!((is_taken, news(&mut page).as_str()), (is_over, told), "{script}");
            check(&mut page, &[("scrollY", if is_taken { "0" } else { "50" })]);
            quiet(&page);
        }
    });
}

#[test]
fn se_enteran_los_que_llegan_despues_y_los_que_se_mudan() {
    spacious(|| {
        let web = Rc::new(Web::default());
        let (over, away) = (Point::new(100.0, 100.0), Point::new(100.0, 400.0));
        // Lo que viene escrito en el documento, y lo que se escribe después de muchas maneras.
        let mut page = open(&web, &tall("<div id=a onwheel='event.preventDefault()' style='height:200px'></div>"));
        assert!(page.slope(over).asks && !page.slope(away).asks && page.asks_somewhere());
        assert_eq!(page.wheel(&Wheel::fine(over, Point::new(0.0, 9.0), NONE)), Wheeled::Taken);
        let ways = [
            "a.innerHTML = '<p onwheel=\"return false\" style=\"margin:0;height:200px\"></p>'",
            "a.insertAdjacentHTML('beforeend', '<p style=\"margin:0;height:200px\" onmousewheel=\"return false\"></p>')",
            "a.attachShadow({ mode: 'open' }).innerHTML = '<p onwheel=\"return false\" style=\"margin:0;height:200px\"></p>'",
            "const t = document.createElement('template'); t.innerHTML = '<p onwheel=\"return false\" style=\"margin:0;height:200px\"></p>'; a.append(t.content.cloneNode(true))",
            "const p = document.createElement('p'); p.style = 'margin:0;height:200px'; p.addEventListener('wheel', (e) => e.preventDefault()); setTimeout(() => a.append(p))",
        ];
        for way in ways {
            let mut page = open(&web, &heard(""));
            assert!(!page.asks_somewhere());
            js(&mut page, &format!("{{ {way} }}; 0"));
            run(&mut page, 20);
            assert!(page.slope(over).asks && !page.slope(away).asks && page.asks_somewhere(), "{way}");
            assert_eq!(page.wheel(&Wheel::fine(over, Point::new(0.0, 9.0), NONE)), Wheeled::Taken, "{way}");
            js(&mut page, "a.remove(); 0");
            assert!(!page.asks_somewhere(), "{way}");
        }
        // Un nodo que se va a otro documento se lleva sus funciones, y aquí ya no cuentan.
        let frame = "<iframe id=f srcdoc='<body style=\"margin:0\">' style='position:absolute;top:300px;width:300px;height:100px;border:0'></iframe>";
        let mut page = open(&web, &tall(&format!("<div id=a style='height:200px'></div>{frame}")));
        js(&mut page, "a.addEventListener('wheel', (e) => e.preventDefault()); 0");
        assert!(page.slope(over).asks && !page.slope(Point::new(100.0, 350.0)).asks);
        js(&mut page, "const e = a; f.contentDocument.body.append(e); e.style.height = '50px'; 0");
        run(&mut page, 20);
        let moved = Point::new(100.0, 320.0);
        assert!(!page.slope(over).asks && page.slope(moved).asks && page.asks_somewhere());
        assert_eq!(page.wheel(&Wheel::fine(moved, Point::new(0.0, 9.0), NONE)), Wheeled::Taken);
        js(&mut page, "f.remove(); 0");
        assert!(!page.asks_somewhere());
    });
}

#[test]
fn los_marcos_que_aprovechan_la_rueda_tambien_preguntan() {
    spacious(|| {
        let web = Rc::new(Web::default());
        let frame = |attributes: &str, inner: &str| {
            let style = "width:300px;height:200px;border:0;display:block";
            tall(&format!("<iframe id=f {attributes} style='{style}' srcdoc=\"<!DOCTYPE html>{inner}\"></iframe>"))
        };
        let (over, away) = (Point::new(100.0, 100.0), Point::new(100.0, 400.0));
        let long = "<div style='height:900px'></div>";
        let hears = "<script>addEventListener('wheel', (e) => e.preventDefault(), { passive: false })</script>";
        // El marco, si hay que preguntar, y cuántas cajas se ofrecen sin preguntar: ninguna si la que se mueve es suya.
        let cases = [
            (frame("", "hola"), false, 1),
            (frame("", long), true, 0),
            (frame("", hears), true, 1),
            (frame("", "<div style='height:90px;overflow:auto'><div style='height:900px'></div></div>"), false, 1),
            (frame("scrolling=no", long), false, 1),
            (frame("", &format!("<style>html{{overflow:hidden}}</style>{long}")), false, 1),
            (frame("", "<style>html{overscroll-behavior:contain}</style>hola"), true, 0),
            (frame("", long).replace("display:block", "display:none"), false, 1),
        ];
        for (i, (html, asks, count)) in cases.iter().enumerate() {
            let mut page = open(&web, html);
            let slope = page.slope(over);
            assert_eq!((slope.asks, slope.chain.len()), (*asks, *count), "caso {i}");
            assert_eq!(page.slope(away), Slope { chain: page.read(|d| vec![d.root()]), asks: false }, "caso {i}");
            // El cuarto tiene una caja con barra, pero no en ese punto.
            assert_eq!(page.asks_somewhere(), *asks || i == 3, "caso {i}");
        }
        let mut page = open(&web, &frame("", hears));
        assert_eq!(page.wheel(&Wheel::fine(over, Point::new(0.0, 50.0), NONE)), Wheeled::Taken);
        check(&mut page, &[("scrollY", "0")]);
        // Los que están lejos no cuentan mientras no se vuelva a dibujar la página más cerca de ellos.
        let mut page = open(&web, &frame("", long).replace("display:block", "display:block;margin-top:2000px"));
        assert!(page.asks_somewhere(), "aún no se sabe dónde está");
        page.roll(4000.0);
        assert!(!page.asks_somewhere());
        page.scroll_to(Point::new(0.0, 1200.0));
        page.roll(4000.0);
        assert!(page.asks_somewhere());
        // Ni los que no se ven porque no miden nada.
        for style in ["width:1px;height:1px", "visibility:visible;width:0", "display:none"] {
            let mut page = open(&web, &frame("", long).replace("display:block", style));
            page.roll(4000.0);
            assert!(!page.asks_somewhere(), "{style}");
        }
    });
}

#[test]
fn lo_que_se_mueve_fuera_se_cuenta_pero_no_se_puede_parar() {
    spacious(|| {
        let web = Rc::new(Web::default());
        let html = heard(&format!(
            "{HEAR} a.addEventListener('wheel', oye); a.addEventListener('wheel', (e) => oido.push(e.deltaX, e.deltaY, e.clientX, e.clientY, e.shiftKey));
            addEventListener('scroll', () => oido.push('scroll', scrollY)); new IntersectionObserver((list) => oido.push('se ve', list[0].isIntersecting)).observe(a)"
        ));
        let mut page = open(&web, &html);
        news(&mut page);
        let root = page.read(|d| d.root());
        let shift = faro_web::Modifiers { shift: true, ..NONE };
        let (at, delta) = (Point::new(100.0, 100.0), Point::new(3.0, 70.5));
        let glide = |x: f32, y: f32| Glide {
            wheel: Some(Wheel { gesture: 1, ..Wheel::fine(at, delta, shift) }),
            node: root,
            by: Point::new(Lu::from_f32(x), Lu::from_f32(y)),
        };
        page.glide(&glide(0.0, 70.5));
        // La página va de píxel en píxel, y lo que sobra se suma a lo siguiente.
        assert_eq!(page.scroll_position(), Point::new(0.0, 71.0));
        assert_eq!(news(&mut page), "wheel false false 3 70.5 100 100 true");
        run(&mut page, 40);
        assert_eq!(news(&mut page), "scroll 71");
        // Se mueve lo que se diga y no lo que haya girado la rueda, sin salirse de la página.
        page.glide(&glide(0.0, 200.0));
        run(&mut page, 40);
        assert_eq!(news(&mut page), "wheel false false 3 70.5 100 100 true scroll 271 se ve false");
        page.glide(&glide(0.0, 1e9));
        assert_eq!(page.scroll_position().y, 2800.0);
        page.glide(&glide(0.0, -1e9));
        assert_eq!(page.scroll_position().y, 0.0);
        run(&mut page, 40);
        news(&mut page);
        // Con nada que mover solo se cuenta, y no hay `scroll`.
        page.glide(&glide(0.0, 0.0));
        run(&mut page, 40);
        assert_eq!(news(&mut page), "wheel false false 3 70.5 100 100 true");
        // Una caja que ya no está no es un problema.
        js(
            &mut page,
            "const caja = document.createElement('div'); caja.style = 'height:50px;overflow:auto'; caja.innerHTML = '<p style=\"height:900px\">'; a.append(caja); 0",
        );
        let node = page.slope(Point::new(100.0, 20.0)).chain[0];
        js(&mut page, "caja.remove(); 0");
        page.glide(&Glide { node, ..glide(0.0, 40.0) });
        assert_eq!(page.scroll_position().y, 0.0);
        quiet(&page);
    });
}

#[test]
fn con_unos_dedos_la_pagina_va_de_pixel_en_pixel_de_la_pantalla() {
    // Cada paso de los dedos, cuántas veces, y los `scroll` que oye Chromium con una pantalla normal y con una del doble.
    let steps = [
        (10.3, 3, "10 21 31", "10.5 20.5 31"),
        (0.3, 12, "32 33 34", "31.5 32 32.5 33 33.5 34 34.5"),
        (-5.45, 2, "29 24", "29 23.5"),
    ];
    spacious(move || {
        let web = Rc::new(Web::default());
        let html = tall(
            "<div id=a></div><script>let all = []; addEventListener('scroll', () => all.push(scrollY)); const heard = () => all.splice(0).join(' ');
            const isWhole = () => a.getBoundingClientRect().top === -scrollY;</script>",
        );
        for (is_asking, scale) in [(true, 1.0), (true, 2.0), (false, 1.0), (false, 2.0)] {
            let mut page = open(&web, &html);
            page.resize(Size::new(800.0, 600.0), scale);
            page.roll(1000.0);
            let (root, mut sum) = (page.read(|d| d.root()), Lu::ZERO);
            for (step, count, normal, double) in steps {
                for _ in 0..count {
                    let wheel = Wheel::fine(Point::new(400.0, 300.0), Point::new(0.0, step), NONE);
                    if is_asking {
                        assert_eq!(page.wheel(&wheel), Wheeled::Moved(Some(root)), "aunque aún no se note");
                    } else {
                        let by = Point::new(Lu::ZERO, Lu::from_f32(step));
                        page.glide(&Glide { wheel: Some(wheel), node: root, by });
                    }
                    sum += Lu::from_f32(step);
                    run(&mut page, 20);
                    assert_eq!(js(&mut page, "isWhole()"), "true");
                }
                let expected = if scale == 1.0 { normal } else { double };
                assert_eq!(
                    js(&mut page, "heard()"),
                    expected,
                    "de {step} en {step} a {scale}, preguntando: {is_asking}"
                );
                // A la ventana se le dice sin redondear, para que siga desde ahí.
                assert_eq!(page.offsets(), [Point::new(Lu::ZERO, sum)]);
            }
            // Un guion manda a un sitio, y de lo que llevaran los dedos no queda nada.
            js(&mut page, "scrollTo(0, 100)");
            assert_eq!(page.offsets(), [Point::new(Lu::ZERO, Lu::px(100))]);
            quiet(&page);
        }
    });
}

#[test]
fn moverlo_a_mano_para_un_desplazamiento_suave() {
    spacious(|| {
        let web = Rc::new(Web::default());
        for is_asking in [true, false] {
            let mut page = open(&web, &tall(""));
            js(&mut page, "scrollTo({ top: 2000, behavior: 'smooth' }); 0");
            run(&mut page, 200);
            let before = page.scroll_position().y;
            assert!(before > 0.0 && before < 2000.0, "{before}");
            let (at, delta) = (Point::new(100.0, 100.0), Point::new(0.0, 30.0));
            if is_asking {
                assert!(matches!(page.wheel(&Wheel::fine(at, delta, NONE)), Wheeled::Moved(_)));
            } else {
                assert!(!Window::new(1000.0).push(&mut page, at, delta), "no había que preguntar");
            }
            run(&mut page, 1000);
            assert_eq!(page.scroll_position().y, before + 30.0);
        }
    });
}

/// Una muesca de una rueda de las que van a saltos.
fn notch(at: Point, lines: f32) -> Wheel {
    let (delta, notches) = (Point::new(0.0, lines * Wheel::NOTCH), Point::new(0.0, lines.signum()));
    let pause = Some(Duration::from_millis(500));
    Wheel { gesture: 0, at, delta, notches, is_smooth: true, pause, modifiers: NONE }
}

/// Por dónde va la página en cada fotograma, hasta que se para.
fn path(page: &mut Page) -> Vec<f32> {
    let mut path = Vec::new();
    while path.len() < 3 || path[path.len() - 1] != path[path.len() - 3] {
        run(page, 17);
        path.push(page.scroll_position().y);
    }
    path.dedup();
    path
}

#[test]
fn una_muesca_llega_poco_a_poco() {
    spacious(|| {
        let web = Rc::new(Web::default());
        let html = "<script>oido = []; addEventListener('wheel', (e) => oido.push(e.deltaY, e.wheelDeltaY)); addEventListener('scroll', () => oido.push(scrollY))</script>";
        let mut page = open(&web, &tall(html));
        let (at, root) = (Point::new(100.0, 100.0), page.read(|d| d.root()));
        assert_eq!(page.wheel(&notch(at, 3.0)), Wheeled::Moved(Some(root)));
        assert_eq!(page.scroll_position().y, 0.0, "aún no ha habido ningún fotograma");
        let path = path(&mut page);
        assert!((11..=13).contains(&path.len()) && path[0] > 0.0 && path.is_sorted(), "200 ms: {path:?}");
        assert_eq!(path.last(), Some(&120.0));
        let heard: Vec<f32> = js(&mut page, "oido.join()").split(',').map(|v| v.parse().expect("un número")).collect();
        assert_eq!(heard[..2], [120.0, -120.0], "{heard:?}");
        assert!(
            heard.len() > 12 && heard[2..].is_sorted() && heard.ends_with(&[120.0]),
            "un `scroll` por paso: {heard:?}"
        );
        // Otra a medio camino se suma, y al final no pasa nada más.
        page.wheel(&notch(at, 1.0));
        run(&mut page, 60);
        page.wheel(&notch(at, 2.0));
        run(&mut page, 400);
        assert_eq!(page.scroll_position().y, 240.0);
        page.wheel(&notch(at, -1000.0));
        run(&mut page, 400);
        assert_eq!(page.scroll_position().y, 0.0);
        assert_eq!(page.wheel(&notch(at, -1.0)), Wheeled::Nothing);
        quiet(&page);
        run(&mut page, 200);
        assert_eq!(page.next_wakeup(), None);
    });
}

#[test]
fn una_muesca_mueve_lo_mismo_que_unos_dedos() {
    spacious(|| {
        let web = Rc::new(Web::default());
        let inner =
            "<style>#caja,#otra{width:200px;height:100px;overflow:auto}#otra{overscroll-behavior:contain}</style>";
        let frame = "<iframe id=marco style='width:200px;height:100px;border:0' srcdoc='<body style=margin:0><div style=height:300px>'></iframe>";
        let list = format!("<br><select id=lista multiple size=5>{}</select>", "<option>Una opción".repeat(40));
        let html = tall(&format!("{inner}<div id=caja>{}</div><div id=otra>{}</div>{frame}{list}", rows(4), rows(4)));
        let spots = [(50.0, 50.0), (50.0, 150.0), (50.0, 250.0), (40.0, 340.0), (50.0, 560.0)];
        let (mut fine, mut coarse) = (open(&web, &html), open(&web, &html));
        let mut rng = Rng::new(7);
        for i in 0..60 {
            let (x, y) = *rng.pick(&spots);
            let (at, lines) = (Point::new(x, y), *rng.pick(&[-4.0, -1.0, 1.0, 2.0, 5.0]));
            let wheel = notch(at, lines);
            let own = coarse.wheel(&wheel);
            assert_eq!(own, fine.wheel(&Wheel { is_smooth: false, ..wheel }), "paso {i}");
            for page in [&mut fine, &mut coarse] {
                run(page, 250);
            }
            assert_eq!(js(&mut coarse, LOOK), js(&mut fine, LOOK), "paso {i}: {lines} en {at:?}");
        }
        let moved = "[caja, otra, lista].map((e) => e.scrollTop > 0).join() + ' ' + (marco.contentWindow.scrollY > 0) + ' ' + (scrollY > 0)";
        assert!(js(&mut fine, moved).contains("true"), "no se ha movido nada");
    });
}

#[test]
fn lo_que_haga_la_pagina_mientras_llega_una_muesca() {
    spacious(|| {
        let web = Rc::new(Web::default());
        let at = Point::new(100.0, 100.0);
        // (lo que ejecuta a medio camino, dónde acaba)
        let cases = [
            ("0", 120.0),
            // Si solo recoloca lo que hay, como una lista que crece por arriba, sigue desde ahí.
            ("scrollBy(0, 500)", 620.0),
            // Si la lleva ella a otro sitio, manda ella.
            ("scrollTo({ top: 900, behavior: 'smooth' })", 900.0),
        ];
        for (script, end) in cases {
            let mut page = open(&web, &tall(""));
            page.wheel(&notch(at, 3.0));
            run(&mut page, 80);
            let half = page.scroll_position().y;
            assert!(half > 10.0 && half < 110.0, "{half}");
            js(&mut page, &format!("{script}; 0"));
            run(&mut page, 1000);
            assert_eq!(page.scroll_position().y, end, "{script}");
        }
        // Lo que hagan los dedos después va desde donde esté.
        let mut page = open(&web, &tall(""));
        page.wheel(&notch(at, 3.0));
        run(&mut page, 80);
        let half = page.scroll_position().y;
        page.wheel(&Wheel::fine(at, Point::new(0.0, 7.0), NONE));
        run(&mut page, 1000);
        assert_eq!(page.scroll_position().y, half + 7.0);
    });
}

/// Pasos seguidos de un mismo gesto, con el ratón quieto.
fn swipe(page: &mut Page, gesture: u64, at: Point, steps: &[f32]) {
    for dy in steps {
        page.wheel(&Wheel { gesture, ..Wheel::fine(at, Point::new(0.0, *dy), NONE) });
        run(page, 16);
    }
}

#[test]
fn un_gesto_es_entero_para_donde_empieza() {
    spacious(|| {
        let web = Rc::new(Web::default());
        let at = Point::new(300.0, 400.0);
        let script =
            "<script>oido = []; addEventListener('wheel', (e) => oido.push(e.target.id || e.target.tagName))</script>";
        let map = "<div id=mapa style='position:absolute;top:430px;left:0;width:800px;height:900px'></div>";
        // Quien solo escucha es quien queda debajo después del primer paso, y quien puede pararla, quien había antes. Después ya no cambia.
        for (passive, heard) in [("true", "mapa"), ("false", "DIV")] {
            let script = script.replace("))</script>", &format!("), {{ passive: {passive} }})</script>"));
            let mut page = open(&web, &tall(&format!("{map}{script}")));
            swipe(&mut page, 1, at, &[60.0; 20]);
            assert_eq!(page.scroll_position().y, 1200.0);
            assert_eq!(news(&mut page), [heard; 20].join(" "), "passive: {passive}");
            // El siguiente empieza donde esté el ratón.
            swipe(&mut page, 2, at, &[10.0, 10.0]);
            assert_eq!(news(&mut page), "DIV DIV", "passive: {passive}");
            js(&mut page, "scrollTo(0, 300); 0");
            swipe(&mut page, 3, at, &[10.0]);
            js(&mut page, "mapa.remove(); 0");
            swipe(&mut page, 3, at, &[10.0]);
            assert_eq!(news(&mut page), "mapa DIV", "el que había ya no está");
        }
        // Lo mismo si lo mueve la ventana.
        let mut page = open(&web, &tall(&format!("{map}{script}")));
        let (root, delta) = (page.read(|d| d.root()), Point::new(0.0, 60.0));
        for _ in 0..20 {
            let wheel = Some(Wheel { gesture: 1, ..Wheel::fine(at, delta, NONE) });
            page.glide(&Glide { wheel, node: root, by: Point::new(Lu::ZERO, Lu::px(60)) });
            run(&mut page, 16);
        }
        assert_eq!(news(&mut page), ["mapa"; 20].join(" "));
    });
}

#[test]
fn un_gesto_mueve_siempre_la_misma_caja() {
    spacious(|| {
        let web = Rc::new(Web::default());
        let at = Point::new(300.0, 400.0);
        let place = "position:absolute;top:300px;left:0;width:800px;height:200px;border:0";
        let inner = "<body style=margin:0><div style=height:320px></div><script>oido = 0; addEventListener('wheel', () => oido++)</script>";
        let html = tall(&format!(
            "<iframe id=marco style='{place}' srcdoc=\"{inner}\"></iframe><script>oido = []; addEventListener('wheel', () => oido.push(1))</script>"
        ));
        let look = "marco.contentWindow.scrollY + ' ' + scrollY";
        let mut page = open(&web, &html);
        // Lo que sobra al llegar al final del marco no mueve la página, hasta que empieza otro gesto.
        swipe(&mut page, 1, at, &[50.0; 8]);
        assert_eq!(js(&mut page, look), "120 0");
        swipe(&mut page, 2, at, &[50.0; 8]);
        assert_eq!(js(&mut page, look), "120 400", "y aunque el marco ya no esté debajo");
        assert_eq!(js(&mut page, "marco.contentWindow.oido + ' ' + oido.length"), "16 0", "los dos son suyos");
        swipe(&mut page, 2, at, &[-450.0, -50.0]);
        assert_eq!(js(&mut page, look), "120 0");
        // Si se va a otra página a mitad del gesto, lo que queda es para lo que haya.
        swipe(&mut page, 3, at, &[-20.0]);
        assert_eq!(js(&mut page, look), "100 0");
        js(&mut page, "marco.remove(); 0");
        swipe(&mut page, 3, at, &[20.0]);
        assert_eq!(js(&mut page, "scrollY + ' ' + oido.length"), "20 1");
        quiet(&page);
    });
}

#[test]
fn quien_oye_la_rueda_puede_llevar_la_pagina_a_otro_sitio() {
    spacious(|| {
        let web = Rc::new(Web::default());
        let (at, delta) = (Point::new(300.0, 400.0), Point::new(0.0, 60.0));
        // (si la puede parar, lo que hace al oírla, por dónde iba la página entonces, dónde acaba). Lo que dice un Chromium.
        let cases = [
            (false, "0", "60", 60.0),
            (true, "0", "0", 60.0),
            (false, "scrollTo({ top: 900, behavior: 'smooth' })", "60", 900.0),
            (true, "scrollTo({ top: 900, behavior: 'smooth' })", "0", 900.0),
            (false, "scrollTo(0, 900)", "60", 900.0),
            (true, "scrollTo(0, 900)", "0", 960.0),
        ];
        for (can_stop, script, seen, end) in cases {
            let html = format!(
                "<script>addEventListener('wheel', () => {{ globalThis.vio = scrollY; {script} }}, {{ passive: {}, once: true }})</script>",
                !can_stop
            );
            for is_asking in [true, false] {
                let mut page = open(&web, &tall(&html));
                if is_asking {
                    page.wheel(&Wheel::fine(at, delta, NONE));
                } else {
                    assert_eq!(Window::new(1000.0).push(&mut page, at, delta), can_stop);
                }
                run(&mut page, 1000);
                let what = format!("{script}, can_stop: {can_stop}, is_asking: {is_asking}");
                assert_eq!((js(&mut page, "vio").as_str(), page.scroll_position().y), (seen, end), "{what}");
            }
            // Con varias seguidas también se llega.
            if script.contains("smooth") {
                let mut page = open(&web, &tall(&html.replace("once: true", "once: false")));
                let mut window = Window::new(1000.0);
                for _ in 0..6 {
                    window.push(&mut page, at, delta);
                    run(&mut page, 16);
                }
                run(&mut page, 1000);
                assert_eq!(page.scroll_position().y, end, "varias, {can_stop}");
            }
        }
    });
}

#[test]
fn los_pasos_de_una_muesca_que_lleva_la_ventana() {
    spacious(|| {
        let web = Rc::new(Web::default());
        for (script, end) in [("", 40.0), ("scrollTo({ top: 700, behavior: 'smooth' })", 700.0)] {
            let html = format!(
                "<script>oido = []; addEventListener('wheel', (e) => {{ oido.push(e.deltaY); {script} }})</script>"
            );
            let mut page = open(&web, &tall(&html));
            let node = page.read(|d| d.root());
            // Lo que estuviera moviendo la página se para en cuanto se nota la rueda.
            js(&mut page, "scrollTo({ top: 3000, behavior: 'smooth' }); 0");
            run(&mut page, 17);
            js(&mut page, "scrollTo(0, 0); 0");
            page.glide(&Glide { wheel: Some(notch(Point::new(100.0, 100.0), 1.0)), node, by: Point::default() });
            for _ in 0..4 {
                page.glide(&Glide { wheel: None, node, by: Point::new(Lu::ZERO, Lu::px(10)) });
                run(&mut page, 17);
            }
            run(&mut page, 1000);
            assert_eq!((page.scroll_position().y, js(&mut page, "oido.join()").as_str()), (end, "40"), "«{script}»");
        }
    });
}

/// Una página y una caja que apuntan lo que se les cuenta de lo que se desplaza: qué, quién y por dónde iba.
const LISTENER: &str = "<style>#caja{width:200px;height:100px;overflow:auto}</style><div id=caja><div style=height:900px></div></div><script>
    let all = []; const at = (e) => Math.round(e === document ? scrollY : e.scrollTop);
    for (const kind of ['scroll', 'scrollend']) document.addEventListener(kind, (e) => {
        const line = [kind, e.target.id ?? 'página', at(e.target)], last = all.at(-1);
        if (e.bubbles !== (e.target === document)) line.push('burbujea: ' + e.bubbles);
        if (last && last[0] === kind && last[1] === line[1]) all[all.length - 1] = line; else all.push(line);
    }, true);
    const heard = () => { const out = all.map((line) => line.join(' ')).join(', '); all = []; return out; };</script>";

#[test]
fn se_avisa_cuando_se_acaba_lo_que_mueve_un_guion() {
    spacious(|| {
        let web = Rc::new(Web::default());
        // Lo que dice un Chromium.
        let cases = [
            ("scrollTo(0, 100)", "scroll página 100, scrollend página 100"),
            ("scrollTo(0, 100); scrollTo(0, 200)", "scroll página 200, scrollend página 200"),
            ("scrollTo(0, 100); scrollTo(0, 0)", "scroll página 0, scrollend página 0"),
            ("scrollTo(0, 0)", ""),
            ("caja.scrollTop = 50", "scroll caja 50, scrollend caja 50"),
            ("scrollTo({ top: 500, behavior: 'smooth' })", "scroll página 500, scrollend página 500"),
            ("scrollTo({ top: 0, behavior: 'smooth' })", ""),
            (
                "scrollTo({ top: 900, behavior: 'smooth' }); setTimeout(() => scrollTo({ top: 20, behavior: 'smooth' }), 150)",
                "scroll página 20, scrollend página 20",
            ),
            ("scrollTo({ top: 900, behavior: 'smooth' }); setTimeout(() => scrollTo(0, scrollY), 150)", "scroll"),
            (
                "scrollTo(0, 10); setTimeout(() => scrollTo(0, 20), 50)",
                "scroll página 10, scrollend página 10, scroll página 20, scrollend página 20",
            ),
            (
                "scrollTo(0, 30); caja.scrollTop = 40",
                "scroll página 30, scrollend página 30, scroll caja 40, scrollend caja 40",
            ),
        ];
        for (script, expected) in cases {
            let mut page = open(&web, &tall(LISTENER));
            js(&mut page, &format!("{script}; 0"));
            run(&mut page, 1500);
            let heard = js(&mut page, "heard()");
            // Lo que se para a medias no dice que haya acabado.
            let is_right = if expected == "scroll" { !heard.contains("scrollend") } else { heard == expected };
            assert!(is_right, "{script}: «{heard}»");
            quiet(&page);
            assert_eq!(page.next_wakeup(), None, "{script}");
        }
    });
}

#[test]
fn se_avisa_cuando_la_persona_deja_de_desplazar() {
    spacious(|| {
        let (web, ms) = (Rc::new(Web::default()), Duration::from_millis);
        let (out, over) = (Point::new(300.0, 400.0), Point::new(100.0, 50.0));
        let mut page = open(&web, &tall(LISTENER));
        let root = page.read(|d| d.root());
        let fine = |at, by| Wheel::fine(at, Point::new(0.0, by), NONE);
        // Los dedos: por mucho que se queden quietos, no se ha acabado hasta que se levantan.
        for is_asking in [true, false] {
            js(&mut page, "scrollTo(0, 0); 0");
            run(&mut page, 50);
            js(&mut page, "heard()");
            for _ in 0..3 {
                if is_asking {
                    page.wheel(&fine(out, 20.0));
                } else {
                    page.glide(&Glide {
                        wheel: Some(fine(out, 20.0)),
                        node: root,
                        by: Point::new(Lu::ZERO, Lu::px(20)),
                    });
                }
                run(&mut page, 900);
            }
            assert_eq!(js(&mut page, "heard()"), "scroll página 60");
            assert_eq!(page.next_wakeup(), None, "nada que hacer mientras");
            // Al levantarlos puede venir la inercia, y entonces sigue.
            page.lift(ms(100));
            run(&mut page, 80);
            page.wheel(&fine(out, 5.0));
            run(&mut page, 900);
            assert_eq!(js(&mut page, "heard()"), "scroll página 65");
            page.lift(Duration::ZERO);
            run(&mut page, 20);
            assert_eq!(js(&mut page, "heard()"), "scrollend página 65");
        }
        js(&mut page, "scrollTo(0, 0); 0");
        run(&mut page, 50);
        js(&mut page, "heard()");
        // Una rueda de muescas no dice que acaba: es medio segundo después de la última.
        page.wheel(&notch(over, 2.0));
        run(&mut page, 400);
        page.wheel(&notch(over, 1.0));
        run(&mut page, 480);
        assert_eq!(js(&mut page, "heard()"), "scroll caja 120");
        run(&mut page, 60);
        assert_eq!(js(&mut page, "heard()"), "scrollend caja 120");
        // La que lleva la ventana, igual: los pasos llegan después.
        page.glide(&Glide { wheel: Some(notch(out, 1.0)), node: root, by: Point::default() });
        for _ in 0..4 {
            run(&mut page, 17);
            page.glide(&Glide { wheel: None, node: root, by: Point::new(Lu::ZERO, Lu::px(10)) });
        }
        run(&mut page, 400);
        assert_eq!(js(&mut page, "heard()"), "scroll página 40");
        run(&mut page, 100);
        assert_eq!(js(&mut page, "heard()"), "scrollend página 40");
        // Si no había a dónde ir, no hay nada que contar.
        page.wheel(&notch(out, -1000.0));
        run(&mut page, 900);
        js(&mut page, "heard()");
        page.wheel(&notch(out, -1.0));
        page.glide(&Glide { wheel: Some(fine(out, -9.0)), node: root, by: Point::default() });
        page.lift(Duration::ZERO);
        run(&mut page, 900);
        assert_eq!(js(&mut page, "heard()"), "");
        assert_eq!(page.next_wakeup(), None);
    });
}

#[test]
fn con_el_teclado_se_acaba_al_soltar_la_tecla_y_haber_llegado() {
    spacious(|| {
        let web = Rc::new(Web::default());
        for is_smooth in [false, true] {
            let mut page = open(&web, &tall(LISTENER));
            page.set_smooth_scroll(is_smooth);
            let key = |page: &mut Page, is_down| page.key(is_down, "ArrowDown", "ArrowDown", NONE, false);
            key(&mut page, true);
            run(&mut page, 700);
            assert_eq!(js(&mut page, "heard()"), "scroll página 40", "aún está pulsada");
            key(&mut page, false);
            run(&mut page, 20);
            assert_eq!(js(&mut page, "heard()"), "scrollend página 40");
            // Si se suelta antes de llegar, al llegar.
            key(&mut page, true);
            run(&mut page, 20);
            key(&mut page, false);
            run(&mut page, 60);
            let end = ", scrollend página 80";
            let heard = js(&mut page, "heard()");
            assert!(heard.starts_with("scroll página ") && heard.ends_with(end) != is_smooth, "{heard}");
            run(&mut page, 200);
            assert_eq!(js(&mut page, "heard()"), if is_smooth { "scroll página 80, scrollend página 80" } else { "" });
        }
    });
}

#[test]
fn con_el_teclado_tambien_se_llega_poco_a_poco() {
    spacious(|| {
        let web = Rc::new(Web::default());
        let mut page = open(&web, &tall(""));
        page.set_smooth_scroll(true);
        let press = |page: &mut Page, key: &str| page.key(true, key, key, NONE, false);
        assert!(press(&mut page, "ArrowDown"));
        assert_eq!(page.scroll_position().y, 0.0);
        let path = path(&mut page);
        assert!((8..=10).contains(&path.len()) && path.is_sorted() && path.last() == Some(&40.0), "150 ms: {path:?}");
        // Con la tecla pulsada no se para entre una y otra.
        let mut last = page.scroll_position().y;
        for i in 0..20 {
            press(&mut page, "ArrowDown");
            run(&mut page, 34);
            let now = page.scroll_position().y;
            assert!(now > last + if i > 3 { 20.0 } else { 0.0 }, "en la {i}: de {last} a {now}");
            last = now;
        }
        press(&mut page, "End");
        run(&mut page, 400);
        assert_eq!(js(&mut page, "scrollY === document.documentElement.scrollHeight - innerHeight"), "true");
        press(&mut page, "Home");
        run(&mut page, 400);
        assert_eq!(page.scroll_position().y, 0.0);
        assert!(!press(&mut page, "ArrowUp"), "ya está arriba");
    });
}

/// Qué tendría que mover la rueda, contado otra vez en JavaScript y sin mirar cajas: solo el documento y los estilos. Da el nombre de lo que se mueve,
/// `nada`, o `quieto` si además no deja que se mueva lo de fuera.
const ORACLE: &str = "globalThis.quien = (x, y, dx, dy, isLocked) => {
  const css = (e) => getComputedStyle(e), html = document.documentElement, body = document.body;
  const up = (e) => { const to = e.assignedSlot ?? e.parentElement ?? e.getRootNode().host ?? null; return to && css(to).display === 'contents' ? up(to) : to; };
  const outer = (e) => e.assignedSlot ?? e.parentElement ?? e.getRootNode().host ?? null;
  const modal = [...document.querySelectorAll('dialog')].find((d) => d.matches(':modal'));
  const isInert = (e) => { for (let n = e; n; n = outer(n)) { if (n.hasAttribute('inert')) return true; if (n === modal) return false; } return !!modal; };
  const visible = (e) => css(e).overflowX === 'visible' && css(e).overflowY === 'visible', source = visible(html) && body ? body : html;
  const holdsFixed = (e) => css(e).transform !== 'none' || css(e).contain !== 'none' || css(e).filter !== 'none';
  const block = (e) => {
    const how = css(e).position;
    if (how !== 'fixed' && how !== 'absolute') return up(e);
    for (let n = up(e); n; n = up(n)) if (holdsFixed(n) || (how === 'absolute' && css(n).position !== 'static')) return n;
    return null;
  };
  const free = (how) => how === 'auto' || how === 'scroll', keeps = (how) => how === 'contain' || how === 'none';
  const at = (root) => root.elementsFromPoint(x, y).flatMap((e) => (e.shadowRoot ? [...at(e.shadowRoot), e] : [e]));
  let e = at(document).find((e) => !isInert(e)) ?? null, isFirst = true;
  if (e?.tagName === 'IFRAME') {
    const r = e.getBoundingClientRect(), [left, top] = [r.left + e.clientLeft, r.top + e.clientTop];
    if (x >= left && y >= top && x < left + e.clientWidth && y < top + e.clientHeight) {
      const found = e.contentWindow.quien(x - left, y - top, dx, dy, e.getAttribute('scrolling') === 'no');
      if (found !== 'nada') return found === 'quieto' ? found : e.id + '/' + found;
    }
  }
  const push = (e, name, how, now, room) => {
    const own = css(e), isBack = own.direction === 'rtl', [low, high] = isBack ? [-room[0], 0] : [0, room[0]];
    const to = [how[0] ? Math.min(Math.max(now[0] + dx, low), high) : now[0], how[1] ? Math.min(Math.max(now[1] + dy, 0), room[1]) : now[1]];
    if (to[0] !== now[0] || to[1] !== now[1]) return name;
    return (dx && keeps(own.overscrollBehaviorX)) || (dy && keeps(own.overscrollBehaviorY)) ? 'quieto' : null;
  };
  for (; e; e = block(e), isFirst = false) {
    const own = css(e), how = [own.overflowX, own.overflowY];
    if (e === source || own.display === 'inline' || e.tagName === 'IFRAME' || !how.some((o) => free(o) || o === 'hidden')) continue;
    const r = e.getBoundingClientRect(), [left, top] = [r.left + e.clientLeft, r.top + e.clientTop];
    if (isFirst && !(x >= left && y >= top && x < left + e.clientWidth && y < top + e.clientHeight)) continue;
    const done = push(e, e.id, how.map(free), [e.scrollLeft, e.scrollTop], [e.scrollWidth - e.clientWidth, e.scrollHeight - e.clientHeight]);
    if (done) return done;
  }
  const how = [css(source).overflowX, css(source).overflowY].map((o) => !isLocked && (free(o) || o === 'visible'));
  return push(html, 'ventana', how, [scrollX, scrollY], [html.scrollWidth - innerWidth, html.scrollHeight - innerHeight]) ?? 'nada';
};";

/// Un punto de la ventana que caiga en alguna de las cosas con nombre que se ven, o el mismo si no se ve ninguna.
const SOMETHING: &str = "globalThis.algo = (n, x, y) => {
  const seen = [...document.querySelectorAll('[id]')].map((e) => e.getBoundingClientRect()).filter((r) => r.width > 20 && r.height > 20 && r.bottom > 9 && r.top < 590 && r.right > 9 && r.left < 790);
  if (!seen.length) return [x, y].join();
  const r = seen[n % seen.length], within = (at, from, to, most) => { const [low, high] = [Math.max(from, 0), Math.min(to, most)]; return Math.floor(low + (at / most) * (high - low - 1)); };
  return [within(x, r.left, r.right, 800), within(y, r.top, r.bottom, 600)].join();
};";

/// Por dónde va cada cosa de todos los documentos, una por línea.
const PLACES: &str = "((places) => places(window, ''))(function places(win, path) {
  const out = [path + 'ventana ' + win.scrollX + ',' + win.scrollY], visit = (root) => {
    for (const e of root.querySelectorAll('[id]')) {
      out.push(path + e.id + ' ' + e.scrollLeft + ',' + e.scrollTop);
      if (e.shadowRoot) visit(e.shadowRoot);
      if (e.contentWindow) out.push(...places(e.contentWindow, path + e.id + '/').split('\\n'));
    }
  };
  visit(win.document);
  return out.join('\\n');
})";

/// Cajas dentro de cajas, cada una con lo que le toque.
struct Boxes {
    rng: Rng,
    count: usize,
    /// Lo que hay que hacer cuando ya esté el documento: abrir diálogos y poner árboles de sombra.
    script: String,
}

impl Boxes {
    fn maybe(&mut self, times: usize, of: usize) -> bool {
        self.rng.below(of) < times
    }

    fn style(&mut self) -> String {
        let mut out = String::new();
        let mut add = |rng: &mut Rng, times: usize, of: usize, list: &[&str]| {
            if rng.below(of) < times {
                out += rng.pick(list);
                out.push(';');
            }
        };
        let rng = &mut self.rng;
        add(
            rng,
            2,
            3,
            &["overflow:auto;height:160px", "overflow:auto;height:240px;width:400px", "overflow:scroll;height:300px"],
        );
        let overflows =
            ["overflow:auto", "overflow:scroll", "overflow:hidden", "overflow:clip", "overflow:auto hidden"];
        add(rng, 1, 3, &overflows);
        add(rng, 1, 6, &["overflow:hidden auto", "overflow-x:auto", "overflow-y:scroll"]);
        add(rng, 1, 4, &["height:120px", "height:200px", "height:320px", "max-height:150px"]);
        add(rng, 2, 6, &["width:200px", "width:350px", "width:900px"]);
        add(
            rng,
            2,
            7,
            &[
                "position:relative",
                "position:absolute;left:40px;top:30px",
                "position:absolute",
                "position:fixed;left:200px;top:90px",
            ],
        );
        add(rng, 1, 7, &["position:fixed", "position:sticky;top:10px"]);
        add(rng, 1, 8, &["transform:translate(12px,8px)", "contain:paint", "filter:opacity(.9)"]);
        add(
            rng,
            1,
            5,
            &[
                "overscroll-behavior:contain",
                "overscroll-behavior-x:none",
                "overscroll-behavior-y:contain",
                "overscroll-behavior:chain",
            ],
        );
        add(rng, 1, 7, &["pointer-events:none", "pointer-events:auto"]);
        add(rng, 1, 5, &["border:15px solid green", "padding:20px"]);
        add(rng, 1, 12, &["direction:rtl", "display:inline-block", "display:contents", "display:flex", "float:left"]);
        out
    }

    fn rows(&mut self) -> String {
        let (height, width) = (20 * (1 + self.rng.below(30)), self.rng.below(4));
        let width = if width == 0 { "width:1200px" } else { "" };
        format!("<div style='height:{height}px;{width}'>hola</div>")
    }

    /// Una caja con otras dentro. `path` son las comillas con las que se puede escribir, que dentro de un marco son otras.
    fn some(&mut self, depth: u32, quote: char) -> String {
        self.count += 1;
        let (id, style) = (self.count, self.style());
        let inert = if self.maybe(1, 14) { "inert" } else { "" };
        let open = format!("id=c{id} {inert} style={quote}{style}{quote}");
        if self.maybe(1, 12) {
            let text = "hola\n".repeat(1 + self.rng.below(40));
            return format!("<textarea {open}>{text}</textarea>");
        }
        if self.maybe(1, 6) && quote == '\'' {
            let locked = if self.maybe(1, 3) { "scrolling=no" } else { "" };
            let page = self.page(depth + 1, '`');
            let page = page.replace('`', "&#39;");
            return format!(
                "<iframe id=f{id} {locked} style='width:300px;height:150px;border:5px solid' srcdoc=\"{page}\"></iframe>"
            );
        }
        let inside: String = if depth >= 4 {
            self.rows()
        } else {
            (0..1 + self.rng.below(3))
                .map(|_| if self.maybe(1, 2) { self.some(depth + 1, quote) } else { self.rows() })
                .collect()
        };
        if self.maybe(1, 12) && quote == '\'' {
            self.count += 1;
            let (inner, style) = (self.count, self.style());
            self.script += &format!(
                "{{ const e = document.getElementById('c{id}'); e.attachShadow({{ mode: 'open' }}).innerHTML = `<div id=c{inner} style='{style}'><slot></slot></div>` }}"
            );
        }
        format!("<div {open}>{inside}</div>")
    }

    fn page(&mut self, depth: u32, quote: char) -> String {
        let root = [
            "",
            "",
            "",
            "",
            "overflow:hidden",
            "overflow:auto",
            "overflow-y:hidden",
            "overflow:hidden;height:100%",
            "overscroll-behavior:contain",
        ];
        let own = [
            "",
            "",
            "",
            "",
            "overflow:hidden",
            "overflow-x:hidden",
            "overflow:auto;height:100%",
            "overscroll-behavior:contain",
            "direction:rtl",
        ];
        let (root, own) = (*self.rng.pick(&root), *self.rng.pick(&own));
        let inside: String = (0..2 + self.rng.below(3)).map(|_| self.some(depth, quote) + &self.rows()).collect();
        format!(
            "<!DOCTYPE html><style>body {{ margin: 0; font: 16px/20px Arial }} textarea {{ font: inherit; display: block }}</style>
            <style>html {{ {root} }} body {{ {own} }}</style><body id=b>{inside}<script>{}</script>",
            ORACLE
        )
    }
}

fn random_boxes(seed: u64) -> String {
    let mut boxes = Boxes { rng: Rng::new(seed), count: 0, script: String::new() };
    let mut page = boxes.page(0, '\'');
    if boxes.maybe(1, 6) {
        let style = boxes.style();
        page += &format!("<dialog id=d style='{style}'>{}</dialog><script>d.showModal()</script>", boxes.rows());
    }
    page + &format!("<script>{}</script>", boxes.script)
}

#[test]
fn con_paginas_al_azar_los_dos_caminos_mueven_lo_mismo() {
    let from: u64 = std::env::var("SEMILLA").ok().and_then(|n| n.parse().ok()).unwrap_or(1);
    let count: u64 = std::env::var("PAGINAS").ok().and_then(|n| n.parse().ok()).unwrap_or(40);
    spacious(move || {
        let web = Rc::new(Web::default());
        let (mut moved, mut inner, mut held, mut asked, mut wasted) = (0, 0, 0, 0, 0);
        for seed in from..from + count {
            let html = random_boxes(seed);
            let (mut one, mut two, mut window) = (open(&web, &html), open(&web, &html), Window::new(1000.0));
            js(&mut one, SOMETHING);
            let mut rng = Rng::new(seed ^ 0xfa50);
            for step in 0..30 {
                let mut at = Point::new(rng.below(800) as f32, rng.below(600) as f32);
                if step % 4 != 0 {
                    // Casi siempre encima de algo que tenga nombre, que es donde puede haber barras.
                    let place = js(&mut one, &format!("algo({}, {}, {})", rng.below(9999), at.x, at.y));
                    let (x, y) = place.split_once(',').expect("dos números");
                    at = Point::new(x.parse().expect("un número"), y.parse().expect("un número"));
                }
                let deltas = [(0, 40), (0, -40), (0, 300), (0, -300), (60, 0), (-60, 0), (60, 60), (-30, 90), (0, 7)];
                let (dx, dy) = *rng.pick(&deltas);
                let delta = Point::new(dx as f32, dy as f32);
                let what = format!("semilla {seed}, paso {step}, en {at:?} con {delta:?}");
                let expected = js(&mut one, &format!("quien({}, {}, {dx}, {dy})", at.x, at.y));
                let before = js(&mut one, PLACES);
                let wheeled = one.wheel(&Wheel::fine(at, delta, NONE));
                let after = js(&mut one, PLACES);
                let changed: Vec<_> = before.lines().zip(after.lines()).filter(|(a, b)| a != b).collect();
                let name = changed.first().and_then(|(_, now)| now.rsplit_once(' ')).map_or("nada", |(name, _)| name);
                assert!(changed.len() < 2, "{what}: se han movido varias: {changed:?}");
                assert_eq!(name, if expected == "quieto" { "nada" } else { &expected }, "{what}");
                assert_eq!(matches!(wheeled, Wheeled::Moved(_)), !changed.is_empty(), "{what}");
                let has_asked = window.push(&mut two, at, delta);
                assert_eq!(js(&mut two, PLACES), after, "{what}: sin preguntar sale otra cosa");
                // Solo hay que preguntar por lo que se mueve o se retiene dentro de un marco.
                assert!(!expected.contains('/') || has_asked, "{what}: había que preguntar por {expected}");
                moved += usize::from(!changed.is_empty());
                inner += usize::from(!matches!(name, "nada" | "ventana"));
                held += usize::from(expected == "quieto");
                asked += usize::from(has_asked);
                let is_in_frame =
                    format!("!!document.elementsFromPoint({}, {}).find((e) => e.contentWindow)", at.x, at.y);
                wasted += usize::from(has_asked && js(&mut one, &is_in_frame) == "false");
                if step % 3 == 0 {
                    run(&mut one, 20);
                    run(&mut two, 20);
                }
            }
            quiet(&one);
            quiet(&two);
        }
        let steps = count * 30;
        eprintln!(
            "de {steps} pasos, {moved} mueven algo, {inner} una caja de dentro, {held} se retienen y {asked} se preguntan, {wasted} sin un marco debajo"
        );
        assert!(moved as u64 * 3 > steps && inner as u64 * 8 > steps && held > 0 && asked > 0 && asked < moved);
        assert!(wasted as u64 * 20 < steps, "se pregunta demasiado");
    });
}

#[test]
fn el_body_con_barra_se_mueve_tambien_en_el_modo_antiguo() {
    spacious(|| {
        let style = "html{overflow:hidden;height:100%}body{margin:0;overflow:auto;height:100%}";
        let html = format!("<style>{style}</style><p id=a style='margin:0'>hola</p>{}", rows(80));
        let answer = Answer::local(
            Url::parse("https://a.test/").expect("es una dirección"),
            Some("text/html"),
            html.into_bytes(),
        );
        let mut page = Page::open(&answer, Rc::new(Offline), Options::new(Size::new(800.0, 600.0)));
        run(&mut page, 50);
        let (at, delta) = (Point::new(100.0, 100.0), Point::new(0.0, 200.0));
        check(&mut page, &[("[document.compatMode, a.getBoundingClientRect().top].join()", "BackCompat,0")]);
        assert!(matches!(page.wheel(&Wheel::fine(at, delta, NONE)), Wheeled::Moved(_)));
        check(&mut page, &[("[scrollY, a.getBoundingClientRect().top].join()", "0,-200")]);
        let slope = page.slope(at);
        assert_eq!((slope.chain.len(), slope.asks), (1, false));
        let by = Point::new(Lu::ZERO, Lu::px(50));
        page.glide(&Glide { wheel: Some(Wheel::fine(at, delta, NONE)), node: slope.chain[0], by });
        check(&mut page, &[("[scrollY, a.getBoundingClientRect().top].join()", "0,-250")]);
    });
}

#[test]
fn el_teclado_sigue_el_mismo_camino_que_la_rueda() {
    spacious(|| {
        let web = Rc::new(Web::default());
        let press = |page: &mut Page, keys: &[&str]| {
            for key in keys {
                page.key(true, key, key, NONE, false);
                page.key(false, key, key, NONE, false);
            }
            js(page, LOOK)
        };
        // Desde lo que tiene el foco hacia fuera: la caja, y cuando se acaba, la página.
        let inside = format!("<div id=a tabindex=0 style='height:300px;overflow:auto'>{}</div>", rows(8));
        let mut page = open(&web, &tall(&inside));
        js(&mut page, "a.focus()");
        assert_eq!(press(&mut page, &["ArrowDown"]), "0,0 | a 0,20");
        assert_eq!(press(&mut page, &["ArrowDown"]), "0,40 | a 0,20");
        assert_eq!(press(&mut page, &["Home"]), "0,40 | a 0,0");
        assert_eq!(press(&mut page, &["End"]), "0,40 | a 0,20");
        assert_eq!(press(&mut page, &["End"]), "0,2900 | a 0,20");
        // Con `overflow: hidden` la página no se mueve con ninguna tecla.
        let mut page = open(&web, &tall("<style>html{overflow:hidden}</style>"));
        assert_eq!(press(&mut page, &["ArrowDown", " ", "PageDown", "End"]), "0,0");
        assert!(page.key(true, "ArrowDown", "ArrowDown", faro_web::Modifiers { meta: true, ..NONE }, false));
        assert_eq!(js(&mut page, LOOK), "0,0");
    });
}

#[test]
fn se_sabe_con_que_se_mueve_el_cursor() {
    spacious(|| {
        let web = Rc::new(Web::default());
        let carrier = |html: &str, focus: &str| {
            let mut page = open(&web, &tall(html));
            js(&mut page, &format!("{focus}; 0"));
            run(&mut page, 20);
            let caret = page.caret().unwrap_or_else(|| panic!("no hay cursor: {html}"));
            caret
                .scroller
                .map(|node| if node == page.read(|d| d.root()) { "ventana".into() } else { name(&page, node) })
        };
        let field = "<input id=i value=hola>";
        let boxed = |style: &str, inner: &str| {
            format!("<div id=a style='{style}'>{inner}<div style='height:900px'></div></div>")
        };
        let auto = "height:200px;overflow:auto";
        let editable = "<p id=e contenteditable>hola</p>";
        let write = "e.focus(); getSelection().collapse(e.firstChild, 2)";
        let long = "hola\n".repeat(80);
        let cases = [
            (field.to_owned(), "i.focus()", Some("ventana")),
            (boxed(auto, field), "i.focus()", Some("a")),
            (boxed(auto, editable), write, Some("a")),
            (boxed("height:200px;overflow:auto;position:fixed", field), "i.focus()", Some("a")),
            (boxed("height:200px;overflow:hidden", field), "i.focus()", Some("a")),
            (format!("<textarea id=t>{long}</textarea>"), "t.focus()", Some("t")),
            ("<textarea id=t>hola</textarea>".to_owned(), "t.focus()", Some("ventana")),
            // Lo fijo se queda donde está, y lo pegajoso se mueve a ratos.
            (boxed("position:fixed", field), "i.focus()", None),
            (boxed(auto, &format!("<div style='position:fixed;top:0'>{field}</div>")), "i.focus()", None),
            (boxed(auto, &format!("<div style='position:sticky;top:0'>{field}</div>")), "i.focus()", None),
            (boxed(auto, &format!("<b style='position:sticky;top:0'>{field}</b>")), "i.focus()", None),
            // En algo que se escapa de la caja, la de fuera.
            (boxed(auto, &format!("<div style='position:absolute;top:0'>{field}</div>")), "i.focus()", Some("ventana")),
            (
                boxed(
                    &format!("{auto};position:relative"),
                    &format!("<div style='position:absolute;top:0'>{field}</div>"),
                ),
                "i.focus()",
                Some("a"),
            ),
        ];
        for (html, focus, expected) in cases {
            assert_eq!(carrier(&html, focus).as_deref(), expected, "{html}");
        }
        // El de un marco va con su `<iframe>`.
        let frame = "<iframe id=f srcdoc='<input id=i>' style='width:200px;height:90px'></iframe>";
        let focus = "f.contentWindow.focus(); f.contentDocument.getElementById('i').focus()";
        assert_eq!(carrier(frame, focus).as_deref(), Some("ventana"));
        assert_eq!(carrier(&boxed(auto, frame), focus).as_deref(), Some("a"));
        assert_eq!(carrier(&format!("<div style='position:fixed;top:0'>{frame}</div>"), focus), None);
    });
}
