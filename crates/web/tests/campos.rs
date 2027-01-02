//! Los campos de una línea: su texto no se parte nunca, se ve solo por dentro del relleno y sigue al cursor.
//!
//! Lo que se espera se ha sacado de Chromium pulsando las mismas teclas.

use std::rc::Rc;
use std::time::Duration;

use faro_base::{Color, Point, Size};
use faro_gfx::Surface;
use faro_paint::Rasterizer;
use faro_url::Url;
use faro_web::{Answer, Modifiers, Mouse, Offline, Options, Page, STACK_SIZE};

/// Abre un documento en un hilo con pila de sobra y hace algo con él.
fn open(html: &'static str, work: impl FnOnce(&mut Page) + Send + 'static) {
    let thread = std::thread::Builder::new().stack_size(STACK_SIZE).spawn(move || {
        let url = Url::parse("https://faro.test/").expect("es una dirección");
        let style = "<style>body{margin:0}input{display:block;box-sizing:border-box;width:160px;height:30px;\
            border:1px solid gray;padding:0 50px 0 10px;font:14px Arial,sans-serif;outline:none}</style>";
        let body = format!("<!DOCTYPE html><meta charset=utf-8>{style}{html}").into_bytes();
        let mut page = Page::open(
            &Answer::local(url, Some("text/html"), body),
            Rc::new(Offline),
            Options::new(Size::new(400.0, 300.0)),
        );
        page.run_until(Duration::from_millis(50));
        work(&mut page);
        let errors: Vec<_> = page.take_console().into_iter().map(|line| line.text).collect();
        assert!(errors.is_empty(), "{errors:#?}");
    });
    if let Err(panic) = thread.expect("hay memoria").join() {
        std::panic::resume_unwind(panic);
    }
}

const NONE: Modifiers = Modifiers { shift: false, control: false, alt: false, meta: false };
const SHIFT: Modifiers = Modifiers { shift: true, ..NONE };

fn js(page: &mut Page, source: &str) -> String {
    page.evaluate(source).unwrap_or_else(|error| panic!("{source}: {error}"))
}

fn number(page: &mut Page, source: &str) -> f32 {
    js(page, source).parse().unwrap_or_else(|_| panic!("{source} no es un número"))
}

fn press(page: &mut Page, key: &str, modifiers: Modifiers) {
    page.key(true, key, key, modifiers, false);
    page.key(false, key, key, modifiers, false);
}

fn write(page: &mut Page, text: &str) {
    for c in text.chars() {
        let c = c.to_string();
        page.key(true, &c, "", NONE, false);
        page.text(&c);
        page.key(false, &c, "", NONE, false);
    }
}

fn click(page: &mut Page, x: f32, y: f32) {
    let at = Point::new(x, y);
    page.mouse(at, Mouse::Move, NONE);
    page.mouse(at, Mouse::Down { button: 0, clicks: 1 }, NONE);
    page.mouse(at, Mouse::Up { button: 0, clicks: 1 }, NONE);
}

/// Las columnas y las filas entre las que hay algo oscuro, dentro de un trozo de la página.
fn ink(page: &mut Page, x: std::ops::Range<u32>, y: std::ops::Range<u32>) -> Option<[u32; 4]> {
    let list = page.paint();
    let mut surface = Surface::new(400, 300);
    surface.fill(Color::WHITE);
    Rasterizer::new().draw(&list, &mut surface, 1.0);
    let mut out: Option<[u32; 4]> = None;
    for (x, y) in y.flat_map(|y| x.clone().map(move |x| (x, y))) {
        if surface.pixel(x, y).is_some_and(|p| p[0] < 200) {
            let [left, right, top, bottom] = out.unwrap_or([x, x, y, y]);
            out = Some([left.min(x), right.max(x), top.min(y), bottom.max(y)]);
        }
    }
    out
}

#[test]
fn el_texto_de_un_campo_no_se_parte() {
    open(
        "<input id=a value='Busca todo en la tienda y algo más'>\
         <input id=b value='Busca todo en la tienda y algo más' style='white-space:normal;overflow-wrap:anywhere'>\
         <input id=c placeholder='Busca todo en la tienda y algo más' style='white-space:pre-wrap'>\
         <input id=d value='a      b' style='white-space:normal'><input id=e value='a b' style='white-space:normal'>\
         <input id=f placeholder='uno&#10;dos'><input id=g placeholder='unodos'>",
        |page| {
            for id in ["a", "b", "c", "d", "f"] {
                assert_eq!(js(page, &format!("[{id}.scrollHeight, {id}.clientHeight].join()")), "28,28", "{id}");
            }
            // Cuenta lo que mide el texto entero, sin el relleno, y el de ejemplo no se desplaza.
            assert_eq!(js(page, "a.clientWidth"), "98");
            assert!(number(page, "a.scrollWidth") > 180.0);
            assert_eq!(js(page, "a.scrollWidth === b.scrollWidth"), "true");
            assert_eq!(js(page, "c.scrollWidth"), "98");
            // En la línea de un campo caben todas sus letras en la misma fila de píxeles que las de otro con menos.
            let rows = |page: &mut Page, n: u32| {
                let [_, _, top, bottom] = ink(page, 2..158, n * 30 + 2..n * 30 + 28).expect("hay letras");
                (top - n * 30, bottom - n * 30)
            };
            assert_eq!(rows(page, 5), rows(page, 6), "el salto de línea no se ve");
            let end = |page: &mut Page, n: u32| ink(page, 2..158, n * 30 + 2..n * 30 + 28).expect("hay letras")[1];
            assert!(end(page, 3) > end(page, 4) + 10, "se ven todos los espacios");
        },
    );
}

#[test]
fn el_cursor_se_queda_a_la_vista() {
    for align in ["left", "right", "center"] {
        let html = match align {
            "left" => "<input id=a value='Busca todo en la tienda de al lado'>",
            "right" => "<input id=a style='text-align:right' value='Busca todo en la tienda de al lado'>",
            _ => "<input id=a style='text-align:center' value='Busca todo en la tienda de al lado'>",
        };
        open(html, move |page| {
            js(page, "a.focus(); a.setSelectionRange(0, 0)");
            assert_eq!(js(page, "a.scrollLeft"), "0", "{align}");
            let left = page.caret().expect("hay cursor").rect.x;
            assert!((10.0..13.0).contains(&left), "{align}: {left}");

            press(page, "End", NONE);
            let max = number(page, "a.scrollWidth - a.clientWidth");
            assert_eq!(number(page, "Math.round(a.scrollLeft)"), max, "{align}");
            let right = page.caret().expect("hay cursor").rect;
            assert!(right.x > 105.0 && right.right() <= 109.0, "{align}: {right:?}");
            // Mientras se vea, lo de dentro no se mueve.
            for _ in 0..3 {
                press(page, "ArrowLeft", NONE);
            }
            assert_eq!(number(page, "Math.round(a.scrollLeft)"), max, "{align}");
            assert!(page.caret().expect("hay cursor").rect.x < right.x);

            // Al salirse, va al centro.
            press(page, "Home", NONE);
            assert_eq!(js(page, "a.scrollLeft"), "0", "{align}");
            while js(page, "a.scrollLeft") == "0" {
                press(page, "ArrowRight", NONE);
            }
            let middle = page.caret().expect("hay cursor").rect.x;
            assert!((57.0..62.0).contains(&middle), "{align}: {middle}");

            press(page, "End", NONE);
            write(page, "xyz");
            assert_eq!(js(page, "a.value.endsWith('xyz')"), "true");
            assert_eq!(js(page, "Math.round(a.scrollLeft) === a.scrollWidth - a.clientWidth"), "true", "{align}");

            // Con el ratón se elige lo que se ve, también desde el relleno.
            let length = number(page, "a.value.length");
            click(page, 12.0, 15.0);
            let first = number(page, "a.selectionStart");
            assert!(first > 5.0 && first < length, "{align}: {first}");
            click(page, 150.0, 15.0);
            assert_eq!(number(page, "a.selectionStart"), length, "{align}");

            press(page, "Home", NONE);
            press(page, "End", SHIFT);
            assert_eq!(number(page, "a.selectionEnd - a.selectionStart"), length, "{align}");

            js(page, "a.blur()");
            assert_eq!(js(page, "a.scrollLeft"), "0", "{align}: al salir vuelve al principio");
            js(page, "a.scrollLeft = 20");
            assert_eq!(js(page, "a.scrollLeft"), "20");
            js(page, "a.scrollLeft = 9999");
            assert_eq!(js(page, "Math.round(a.scrollLeft) === a.scrollWidth - a.clientWidth"), "true");
            js(page, "a.value = 'bu'");
            assert_eq!(js(page, "[a.scrollLeft, a.scrollWidth].join()"), "0,98");
        });
    }
}

#[test]
fn de_derecha_a_izquierda_se_desplaza_al_reves() {
    open("<input id=a dir=rtl value='ابحث عن كل شيء في المتجر القريب من هنا'>", |page| {
        js(page, "a.focus(); a.setSelectionRange(0, 0)");
        assert_eq!(js(page, "a.scrollLeft"), "0");
        press(page, "End", NONE);
        let max = number(page, "a.scrollWidth - a.clientWidth");
        assert!(max > 50.0);
        assert_eq!(number(page, "Math.round(a.scrollLeft)"), -max);
        let caret = page.caret().expect("hay cursor").rect;
        assert!((10.0..14.0).contains(&caret.x), "{caret:?}");
        js(page, "a.blur()");
        assert_eq!(js(page, "a.scrollLeft"), "0");
    });
}

#[test]
fn las_letras_no_llegan_al_relleno() {
    open(
        "<input id=a value='MMMMMMMMMMMMMMMMMMMMMM'><input placeholder='MMMMMMMMMMMMMMMMMMMMMM'>\
         <input id=c style='border-radius:9px' value='MMMMMMMMMMMMMMMMMMMMMM'>\
         <input style='margin-top:20px;height:12px;padding:0 50px 0 10px;border:0;font-size:30px' value='MMMM'>",
        |page| {
            for n in 0..3 {
                let [left, right, ..] = ink(page, 2..158, n * 30 + 10..n * 30 + 20).expect("hay letras");
                assert!((11..14).contains(&left) && (105..109).contains(&right), "{n}: {left} {right}");
            }
            js(page, "a.scrollLeft = 30; c.scrollLeft = 30");
            for n in [0, 2] {
                let [left, right, ..] = ink(page, 2..158, n * 30 + 10..n * 30 + 20).expect("hay letras");
                assert!((11..14).contains(&left) && (105..109).contains(&right), "{n}: {left} {right}");
            }
            // Unas letras más altas que el campo se cortan en su borde.
            let [.., top, bottom] = ink(page, 2..158, 91..160).expect("hay letras");
            assert!(top >= 110 && bottom < 122, "{top} {bottom}");
        },
    );
}

#[test]
fn los_puntos_suspensivos_se_quitan_al_escribir() {
    open(
        "<input id=a style='text-overflow:ellipsis' value='MMMMMMMMMMMMMMMMMMMM'>\
         <input id=b style='text-overflow:ellipsis' placeholder='MMMMMMMMMMMMMMMMMMMM'>",
        |page| {
            // Los puntos no llegan a la altura de las letras: al final de la línea, arriba, no hay nada.
            let has_dots = |page: &mut Page, n: u32| ink(page, 96..108, n * 30 + 8..n * 30 + 15).is_none();
            assert!(has_dots(page, 0) && has_dots(page, 1));
            js(page, "a.focus(); a.setSelectionRange(0, 0)");
            assert!(!has_dots(page, 0));
            js(page, "b.focus()");
            assert!(has_dots(page, 0) && has_dots(page, 1), "el texto de ejemplo no se escribe");
            js(page, "b.blur()");
            assert!(has_dots(page, 0) && has_dots(page, 1));
        },
    );
}

#[test]
fn en_un_campo_vacio_el_cursor_esta_donde_saldra_la_letra() {
    open(
        "<input id=a><input id=b style='text-align:right'>\
         <input id=c style='text-align:center' placeholder=hola><input id=d dir=rtl>",
        |page| {
            for (id, wanted) in [("a", 11.0), ("b", 108.0), ("c", 60.0), ("d", 108.0)] {
                js(page, &format!("{id}.focus()"));
                let caret = page.caret().expect("hay cursor").rect;
                assert!((caret.x - wanted).abs() <= 1.0, "{id}: {caret:?}");
            }
        },
    );
}
