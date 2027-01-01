//! Las listas de opciones siempre a la vista (`<select size>` y `<select multiple>`).
//!
//! Lo que tiene que salir está medido en un Chromium con sucesos de verdad.

mod comun;

use std::rc::Rc;

use comun::{NONE, Web, check, js, open, quiet, run, spacious};
use faro_base::Point;
use faro_web::{Edit, Modifiers, Mouse, Page, Wheel};

const SHIFT: Modifiers = Modifiers { shift: true, control: false, alt: false, meta: false };
const META: Modifiers = Modifiers { shift: false, control: false, alt: false, meta: true };

/// Once filas de 17 píxeles: ocho opciones, la cuarta desactivada, un grupo desactivado con su título y su opción, y otra suelta.
fn list(attributes: &str) -> String {
    let options: String = ["alfa", "beta", "bravo", "charlie", "delta", "echo", "eco dos", "golf"]
        .iter()
        .map(|name| {
            let off = if *name == "charlie" { " disabled" } else { "" };
            format!("<option{off}>{name}</option>")
        })
        .collect();
    format!(
        "<style>body{{margin:10px}}select{{width:100px;vertical-align:top}}</style><select id=a {attributes}>{options}\
         <optgroup label=G disabled><option>kilo</option></optgroup><option>lima</option></select><script>\
         var L = [];\
         const chosen = () => [...a.selectedOptions].map((o) => o.index).join();\
         for (const k of ['mousedown', 'mouseup', 'click', 'input', 'change'])\
             document.addEventListener(k, (e) => L.push(k + (k === 'input' || k === 'change' ? '[' + chosen() + ']' : '')), true);\
         </script>"
    )
}

/// El punto de una fila, contando desde la primera que se ve.
fn row(i: u8) -> Point {
    Point::new(40.0, 19.0 + 17.0 * f32::from(i))
}

fn down(page: &mut Page, at: Point, modifiers: Modifiers) {
    page.mouse(at, Mouse::Move, modifiers);
    page.mouse(at, Mouse::Down { button: 0, clicks: 1 }, modifiers);
}

fn up(page: &mut Page, at: Point, modifiers: Modifiers) {
    page.mouse(at, Mouse::Up { button: 0, clicks: 1 }, modifiers);
    run(page, 1);
}

fn click(page: &mut Page, i: u8, modifiers: Modifiers) {
    down(page, row(i), modifiers);
    up(page, row(i), modifiers);
}

fn key(page: &mut Page, key: &str, modifiers: Modifiers) {
    page.key(true, key, key, modifiers, false);
    if key.len() == 1 {
        page.text(key);
    }
    page.key(false, key, key, modifiers, false);
    run(page, 1);
}

/// Lo que se ha anotado desde la última vez y lo que hay elegido.
fn seen(page: &mut Page) -> String {
    js(page, "L.splice(0).join(' ') + ' | ' + chosen()")
}

#[test]
fn son_cajas_con_su_barra() {
    spacious(|| {
        let web = Rc::new(Web::default());
        let many: String = (0..20).map(|i| format!("<option>hola que tal {i}</option>")).collect();
        let html = format!(
            "<style>body{{margin:10px}}select{{vertical-align:top}}</style><select id=a size=4>{many}</select>\
             <select id=b size=3><optgroup label=Grupo>{many}</optgroup></select><select id=c multiple></select>\
             <select id=d size=2><option hidden>no</option><option label='  otra   cosa '>x</option></select>\
             <select id=e size=' 3x'><option>uno</option></select><select id=f size=0><option>cero</option></select>"
        );
        let mut page = open(&web, &html);
        check(
            &mut page,
            &[
                ("a.offsetHeight + ' ' + a.scrollHeight + ' ' + a.clientHeight", "70 340 68"),
                ("b.offsetHeight + ' ' + b.scrollHeight", "53 357"),
                // Sin opciones, cada fila es un píxel más baja.
                ("c.offsetHeight", "66"),
                ("d.options[1].offsetHeight + ' ' + d.options[0].offsetHeight + ' ' + d.offsetHeight", "17 0 36"),
                ("e.offsetHeight + ' [' + e.value + ']'", "53 []"),
                ("f.offsetHeight + ' ' + f.value", "19 cero"),
                (
                    "const r = a.options[2].getBoundingClientRect(); document.elementFromPoint(r.x + 5, r.y + 5).index",
                    "2",
                ),
                // De desplegable a lista y vuelta.
                ("f.multiple = true; f.offsetHeight", "70"),
                ("f.multiple = false; f.offsetHeight", "19"),
                ("a.size = 2; a.offsetHeight", "36"),
            ],
        );
        quiet(&page);
    });
}

#[test]
fn el_raton_en_una_lista_de_una() {
    spacious(|| {
        let web = Rc::new(Web::default());
        let mut page = open(&web, &list("size=5"));
        down(&mut page, row(1), NONE);
        assert_eq!(seen(&mut page), "mousedown | 1");
        up(&mut page, row(1), NONE);
        assert_eq!(seen(&mut page), "mouseup input[1] change[1] click | 1");
        click(&mut page, 1, NONE);
        assert_eq!(seen(&mut page), "mousedown mouseup click | 1", "la misma no avisa");
        click(&mut page, 3, NONE);
        assert_eq!(seen(&mut page), " | 1", "de una desactivada no se entera nadie");
        click(&mut page, 4, META);
        assert_eq!(seen(&mut page), "mousedown mouseup input[4] change[4] click | 4");
        // Arrastrando se va con ella; por debajo de la lista se sigue de una en una.
        down(&mut page, row(0), NONE);
        page.mouse(row(2), Mouse::Move, NONE);
        page.mouse(Point::new(40.0, 200.0), Mouse::Move, NONE);
        check(&mut page, &[("chosen()", "4")]);
        page.mouse(Point::new(40.0, 200.0), Mouse::Move, NONE);
        check(&mut page, &[("chosen()", "5")]);
        quiet(&page);
    });
}

#[test]
fn el_raton_en_una_lista_de_varias() {
    spacious(|| {
        let web = Rc::new(Web::default());
        let mut page = open(&web, &list("multiple size=8"));
        click(&mut page, 1, NONE);
        click(&mut page, 4, META);
        check(&mut page, &[("chosen() + ' ' + a.value + ' ' + a.selectedIndex", "1,4 beta 1")]);
        click(&mut page, 1, META);
        click(&mut page, 4, META);
        check(&mut page, &[("chosen()", "")]);
        click(&mut page, 5, SHIFT);
        check(&mut page, &[("chosen()", "4,5")]);
        click(&mut page, 0, SHIFT);
        check(&mut page, &[("chosen()", "0,1,2,4")]);
        js(&mut page, "L.length = 0");
        down(&mut page, row(1), NONE);
        page.mouse(row(5), Mouse::Move, NONE);
        check(&mut page, &[("chosen()", "1,2,4,5")]);
        page.mouse(row(3), Mouse::Move, NONE);
        up(&mut page, row(3), NONE);
        assert_eq!(seen(&mut page), "mousedown input[1,2] change[1,2] click | 1,2");
        // Arrastrar con ⌘ desde una elegida las quita, y lo que deja atrás vuelve a como estaba.
        click(&mut page, 4, META);
        down(&mut page, row(2), META);
        page.mouse(row(5), Mouse::Move, META);
        check(&mut page, &[("chosen()", "1")]);
        page.mouse(row(4), Mouse::Move, META);
        up(&mut page, row(4), META);
        check(&mut page, &[("chosen()", "1")]);
        quiet(&page);
    });
}

#[test]
fn el_teclado_en_una_lista_de_una() {
    spacious(|| {
        let web = Rc::new(Web::default());
        let mut page = open(&web, &list("size=5"));
        js(&mut page, "a.focus(); L.length = 0");
        key(&mut page, "ArrowDown", NONE);
        assert_eq!(seen(&mut page), "input[0] change[0] | 0");
        key(&mut page, "ArrowUp", NONE);
        key(&mut page, "ArrowRight", NONE);
        assert_eq!(seen(&mut page), " | 0");
        key(&mut page, "End", NONE);
        check(&mut page, &[("chosen() + ' ' + a.scrollTop", "9 102")]);
        key(&mut page, "Home", NONE);
        check(&mut page, &[("chosen() + ' ' + a.scrollTop", "0 0")]);
        // Una página son las filas que se ven menos una, contando los títulos.
        for expected in ["4", "9", "9"] {
            key(&mut page, "PageDown", NONE);
            check(&mut page, &[("chosen()", expected)]);
        }
        key(&mut page, "PageUp", SHIFT);
        check(&mut page, &[("chosen()", "6")]);
        quiet(&page);
    });
}

#[test]
fn el_teclado_en_una_lista_de_varias() {
    spacious(|| {
        let web = Rc::new(Web::default());
        let mut page = open(&web, &list("multiple size=8"));
        js(&mut page, "a.focus()");
        for (name, modifiers, expected) in [
            ("ArrowDown", NONE, "0"),
            ("ArrowDown", NONE, "1"),
            ("ArrowDown", SHIFT, "1,2"),
            ("ArrowDown", SHIFT, "1,2,4"),
            ("ArrowUp", SHIFT, "1,2"),
            ("ArrowUp", NONE, "1"),
            ("End", SHIFT, "1,2,4,5,6,7,9"),
            ("Home", SHIFT, "0,1"),
        ] {
            key(&mut page, name, modifiers);
            check(&mut page, &[("chosen()", expected)]);
        }
        js(&mut page, "L.length = 0");
        page.edit(Edit::SelectAll, None);
        run(&mut page, 1);
        assert_eq!(seen(&mut page), "input[0,1,2,4,5,6,7,9] change[0,1,2,4,5,6,7,9] | 0,1,2,4,5,6,7,9");
        // Un guion que elige una marca desde dónde se sigue.
        js(&mut page, "a.selectedIndex = 6");
        key(&mut page, "ArrowDown", SHIFT);
        check(&mut page, &[("chosen()", "6,7")]);
        quiet(&page);
    });
}

#[test]
fn escribir_busca() {
    spacious(|| {
        let web = Rc::new(Web::default());
        let mut page = open(&web, &list("size=5"));
        js(&mut page, "a.focus()");
        // La misma letra va pasando; varias seguidas buscan por el principio.
        for (letter, expected) in [("b", "1"), ("b", "2"), ("b", "1")] {
            key(&mut page, letter, NONE);
            check(&mut page, &[("chosen()", expected)]);
        }
        for (word, expected) in [("e", "5"), ("eco d", "6"), ("k", "6")] {
            run(&mut page, 1100);
            for letter in word.chars() {
                key(&mut page, &letter.to_string(), NONE);
            }
            check(&mut page, &[("chosen()", expected)]);
        }
        check(&mut page, &[("scrollY", "0")]);
        quiet(&page);
    });
}

#[test]
fn la_elegida_se_ve_la_elija_quien_la_elija() {
    spacious(|| {
        let web = Rc::new(Web::default());
        let options = "<option>a<option>b<option>c<option>d<option>e<option selected>f<option>g";
        let html = format!("<select id=a size=3>{options}</select><div id=d></div>");
        let mut page = open(&web, &html);
        run(&mut page, 1);
        check(
            &mut page,
            &[
                ("a.scrollTop", "51"),
                ("a.selectedIndex = 0; a.scrollTop", "0"),
                ("a.value = 'g'; a.scrollTop", "68"),
                ("a.options[1].selected = true; a.scrollTop", "17"),
                // Volver a marcar la que ya lo estaba no mueve nada.
                ("a.scrollTop = 0; a.options[1].selected = true; a.scrollTop", "0"),
                ("a.scrollTop = 0; a.selectedIndex = 4; a.scrollTop", "34"),
            ],
        );
        js(&mut page, &format!("d.innerHTML = \"<select id=b size=3>{options}</select>\""));
        check(&mut page, &[("b.scrollTop", "51")]);
        quiet(&page);
    });
}

#[test]
fn la_rueda_mueve_la_lista() {
    spacious(|| {
        let web = Rc::new(Web::default());
        let many = "<option>hola que tal</option>".repeat(40);
        let html = format!(
            "<style>body{{margin:0}}</style><select id=a size=4>{many}</select><div style='height:3200px'></div>"
        );
        let mut page = open(&web, &html);
        page.wheel(&Wheel::fine(Point::new(40.0, 30.0), Point::new(0.0, 40.0), NONE));
        run(&mut page, 700);
        check(&mut page, &[("a.scrollTop + ' ' + scrollY", "40 0")]);
        quiet(&page);
    });
}

#[test]
fn lo_desactivado_y_lo_que_impide_la_pagina() {
    spacious(|| {
        let web = Rc::new(Web::default());
        let mut page = open(&web, &list("size=5 disabled"));
        click(&mut page, 1, NONE);
        assert_eq!(seen(&mut page), " | ");
        js(&mut page, "a.disabled = false; a.addEventListener('mousedown', (e) => e.preventDefault()); L.length = 0");
        click(&mut page, 1, NONE);
        assert_eq!(seen(&mut page), "mousedown mouseup click | ");
        quiet(&page);
    });
}

#[test]
fn con_miles_de_opciones_no_se_eterniza() {
    spacious(|| {
        let web = Rc::new(Web::default());
        let many: String = (0..4000).map(|i| format!("<option value={i}>Elemento {i}</option>")).collect();
        let start = std::time::Instant::now();
        let mut page = open(&web, &format!("<select id=a>{many}</select><select id=b size=8>{many}</select>"));
        check(
            &mut page,
            &[
                ("a.selectedIndex + ' ' + b.selectedIndex", "0 -1"),
                ("a.value = '3000'; b.options[3500].selected = true; a.value + ' ' + b.value", "3000 3500"),
                (
                    "a.options[3000].setAttribute('disabled', ''); a.append(new Option('otra', 'otra', true, true)); a.value",
                    "otra",
                ),
                ("[a, b].map((s) => s.querySelectorAll('option:checked').length).join()", "1,1"),
                ("a.style.color = b.style.color = 'red'; b.offsetHeight + ' ' + (b.scrollTop > 50000)", "138 true"),
            ],
        );
        // Si por cada opción se recorrieran todas, serían minutos.
        assert!(start.elapsed().as_secs() < 20, "{:?}", start.elapsed());
    });
}
