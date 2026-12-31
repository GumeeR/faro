//! Los controles que no son solo texto: fechas por partes, deslizadores, colores, sugerencias, `<details>` y acentos.
//!
//! Los sucesos y los valores que se esperan se han sacado de Chromium pulsando las mismas teclas. En lo que depende del idioma cambian las partes: Faro
//! habla el español de España, con el reloj de veinticuatro horas.

use std::rc::Rc;
use std::time::Duration;

use faro_base::{Point, Size};
use faro_url::Url;
use faro_web::{Answer, Modifiers, Mouse, Offline, Options, Page, Popup, STACK_SIZE};

/// Abre un documento en un hilo con pila de sobra y hace algo con él.
fn open(html: &'static str, work: impl FnOnce(&mut Page) + Send + 'static) {
    with_size(html, Size::new(800.0, 600.0), work);
}

fn with_size(html: &'static str, size: Size, work: impl FnOnce(&mut Page) + Send + 'static) {
    let thread = std::thread::Builder::new().stack_size(STACK_SIZE).spawn(move || {
        let url = Url::parse("https://faro.test/dir/pagina.html").expect("es una dirección");
        let answer = Answer::local(url, Some("text/html;charset=utf-8"), format!("<!DOCTYPE html>{html}").into_bytes());
        let answer = Answer { mime: Some("text/html".into()), charset: Some("utf-8".into()), ..answer };
        let mut page = Page::open(&answer, Rc::new(Offline), Options::new(size));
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

/// El centro de un elemento.
fn center(page: &mut Page, selector: &str) -> Point {
    let source = format!(
        "(r => `${{r.x + r.width / 2}} ${{r.y + r.height / 2}}`)(document.querySelector('{selector}').getBoundingClientRect())"
    );
    let text = js(page, &source);
    let (x, y) = text.split_once(' ').expect("son dos números");
    Point::new(x.parse().expect("un número"), y.parse().expect("un número"))
}

fn click_at(page: &mut Page, at: Point, clicks: u32, modifiers: Modifiers) {
    page.mouse(at, Mouse::Move, modifiers);
    for n in 1..=clicks {
        page.mouse(at, Mouse::Down { button: 0, clicks: n }, modifiers);
        page.mouse(at, Mouse::Up { button: 0, clicks: n }, modifiers);
    }
}

fn click(page: &mut Page, selector: &str) {
    let at = center(page, selector);
    click_at(page, at, 1, NONE);
}

/// Una tecla con nombre.
fn press(page: &mut Page, key: &str, modifiers: Modifiers) {
    page.key(true, key, key, modifiers, false);
    page.key(false, key, key, modifiers, false);
}

/// Escribe un texto letra a letra, como llega de la ventana.
fn write(page: &mut Page, text: &str) {
    for c in text.chars() {
        let c = c.to_string();
        page.key(true, &c, "", NONE, false);
        page.text(&c);
        page.key(false, &c, "", NONE, false);
    }
}

/// Apunta los sucesos de los campos con nombre, y `take()` los da y los olvida.
const WATCH: &str = "log = []; take = () => log.splice(0).join(' '); \
    for (const e of document.querySelectorAll('input')) for (const k of ['input', 'change']) \
    e.addEventListener(k, () => log.push(k + ':' + e.value)); 0";

#[test]
fn una_fecha_se_escribe_por_partes() {
    open("<input id=a type=date><input id=b>", |page| {
        js(page, WATCH);
        press(page, "Tab", NONE);
        assert_eq!(js(page, "document.activeElement.id"), "a");
        write(page, "3122024");
        assert_eq!(js(page, "take()"), "", "el 31 de febrero no existe");
        assert_eq!(js(page, "[a.value, a.validity.badInput, a.validity.valid].join()"), ",true,false");
        // Del año al día, con las flechas.
        press(page, "ArrowLeft", NONE);
        press(page, "ArrowLeft", NONE);
        press(page, "ArrowLeft", NONE);
        press(page, "ArrowDown", NONE);
        press(page, "ArrowDown", NONE);
        assert_eq!(js(page, "take()"), "input:2024-02-29 change:2024-02-29");
        assert_eq!(js(page, "a.validity.valid"), "true");
        press(page, "Delete", NONE);
        assert_eq!(js(page, "take() + '|' + a.validity.badInput"), "input: change:|true");
        // Cada parte es una parada, y el botón, la última.
        for _ in 0..3 {
            press(page, "Tab", NONE);
            assert_eq!(js(page, "document.activeElement.id"), "a");
        }
        press(page, "Tab", NONE);
        assert_eq!(js(page, "document.activeElement.id"), "b");
        press(page, "Tab", SHIFT);
        assert_eq!(js(page, "document.activeElement.id"), "a");
        press(page, "Enter", NONE);
        assert!(matches!(page.take_popup(), Some(Popup::Date { .. })), "se llega por el botón");
        js(page, "a.value = '2020-01-01'");
        assert_eq!(js(page, "[a.value, a.validity.badInput, take()].join()"), "2020-01-01,false,");
    });
}

#[test]
fn el_raton_elige_la_parte_de_una_fecha() {
    open(
        "<body style='margin:0'><input id=a type=date value=2024-05-06 style='font:20px monospace'><input id=r type=date readonly value=2024-05-06>",
        |page| {
            js(page, WATCH);
            // Hacia el final de lo escrito está el año.
            click_at(page, Point::new(100.0, 14.0), 1, NONE);
            press(page, "ArrowUp", NONE);
            assert_eq!(js(page, "take()"), "input:2025-05-06 change:2025-05-06");
            click_at(page, Point::new(10.0, 14.0), 1, NONE);
            press(page, "ArrowDown", NONE);
            assert_eq!(js(page, "take()"), "input:2025-05-05 change:2025-05-05");
            assert!(page.take_popup().is_none());
            let x: f32 = js(page, "a.getBoundingClientRect().right - 12").parse().expect("un número");
            click_at(page, Point::new(x, 14.0), 1, NONE);
            let Some(Popup::Date { node, calendar, .. }) = page.take_popup() else { panic!("no se ha abierto") };
            assert_eq!((calendar.kind, calendar.value), ("date", Some(1_746_403_200_000.0)));
            // Mientras se busca solo hay `input`; al acabar, `change`.
            page.pick(node, "1746489600000", false);
            page.pick(node, "1746576000000", false);
            page.pick(node, "1746576000000", true);
            assert_eq!(js(page, "take()"), "input:2025-05-06 input:2025-05-07 change:2025-05-07");
            page.pick(node, "", true);
            assert_eq!(js(page, "take()"), "input: change:");
            // En una que no se puede cambiar se pasea, pero nada más.
            click(page, "#r");
            press(page, "ArrowUp", NONE);
            write(page, "7");
            press(page, "Delete", NONE);
            press(page, " ", NONE);
            assert_eq!(js(page, "r.value + take()"), "2024-05-06");
            assert!(page.take_popup().is_none());
        },
    );
}

#[test]
fn las_horas_los_meses_y_las_semanas_tambien() {
    let html = "<input id=t type=time><input id=m type=month><input id=w type=week><input id=d type=datetime-local>";
    open(html, |page| {
        js(page, WATCH);
        js(page, "t.focus()");
        write(page, "945");
        assert_eq!(js(page, "take()"), "input:09:04 change:09:04 input:09:45 change:09:45");
        js(page, "m.focus()");
        write(page, "ag");
        press(page, "ArrowRight", NONE);
        write(page, "2023");
        assert_eq!(
            js(page, "take()"),
            "input:0002-08 change:0002-08 input:0020-08 change:0020-08 input:0202-08 change:0202-08 input:2023-08 change:2023-08"
        );
        js(page, "w.focus()");
        write(page, "72023");
        assert_eq!(js(page, "take().split(' ').pop()"), "change:2023-W07");
        js(page, "d.focus()");
        // El año admite seis cifras, así que con cuatro no se pasa solo a la hora.
        write(page, "05032024");
        press(page, "ArrowRight", NONE);
        write(page, "0930");
        assert_eq!(js(page, "take().split(' ').pop()"), "change:2024-03-05T09:30");
    });
}

#[test]
fn abrir_lo_que_tiene_un_campo_pide_un_gesto() {
    open(
        "<input id=a type=date><input id=d type=date disabled><input id=c type=color><select id=s><option>1</select>",
        |page| {
            js(page, "abre = e => { try { e.showPicker(); return 'abierto'; } catch (x) { return x.name; } }; 0");
            assert_eq!(
                js(page, "[a, d, c, s].map(abre).join()"),
                "NotAllowedError,InvalidStateError,NotAllowedError,NotAllowedError"
            );
            press(page, "Shift", NONE);
            assert_eq!(js(page, "abre(a)"), "abierto");
            assert!(matches!(page.take_popup(), Some(Popup::Date { .. })));
            assert_eq!(js(page, "abre(s)"), "abierto");
            assert!(matches!(page.take_popup(), Some(Popup::Options { .. })));
        },
    );
}

#[test]
fn un_color_cuenta_cada_prueba_y_el_final() {
    open(
        "<input id=c type=color value='#102030' list=l><datalist id=l><option>#ff0000<option>rojo</datalist>",
        |page| {
            js(page, WATCH);
            click(page, "#c");
            let Some(Popup::Color { node, value, suggestions, .. }) = page.take_popup() else {
                panic!("no se ha abierto")
            };
            assert_eq!((value.as_str(), suggestions.len()), ("#102030", 1), "«rojo» no es un color");
            page.pick(node, "#112030", false);
            page.pick(node, "#122030", false);
            page.pick(node, "#122030", true);
            assert_eq!(js(page, "take()"), "input:#112030 input:#122030 change:#122030");
        },
    );
}

#[test]
fn un_deslizador_se_mueve_con_las_teclas_y_el_raton() {
    let html = "<body style='margin:0'><input id=r type=range style='margin:0;width:116px'>\
        <input id=v type=range style='writing-mode:vertical-lr;margin:0;height:116px;position:absolute;left:300px;top:0'>\
        <input id=u type=range style='appearance:slider-vertical;margin:0;height:116px;position:absolute;left:400px;top:0'>\
        <input id=x type=range dir=rtl step=10><input id=y type=range step=any max=1 value=.5>";
    open(html, |page| {
        js(page, WATCH);
        js(page, "r.focus()");
        for (key, value) in
            [("PageUp", 60), ("PageDown", 50), ("ArrowUp", 51), ("ArrowLeft", 50), ("Home", 0), ("End", 100)]
        {
            press(page, key, NONE);
            assert_eq!(js(page, "take()"), format!("input:{value} change:{value}"), "{key}");
        }
        press(page, "ArrowRight", NONE);
        assert_eq!(js(page, "take()"), "", "no hay más");
        js(page, "x.focus()");
        press(page, "ArrowRight", NONE);
        press(page, "ArrowUp", NONE);
        assert_eq!(js(page, "take()"), "input:40 change:40 input:50 change:50");
        js(page, "y.focus()");
        press(page, "ArrowRight", NONE);
        press(page, "PageUp", NONE);
        assert_eq!(js(page, "take()"), "input:0.51 change:0.51 input:0.61 change:0.61");
        js(page, "v.focus()");
        press(page, "ArrowDown", NONE);
        assert_eq!(js(page, "take()"), "input:51 change:51", "crece hacia abajo");
        // De punta a punta hay cien píxeles, uno por paso.
        page.mouse(Point::new(28.0, 8.0), Mouse::Down { button: 0, clicks: 1 }, NONE);
        page.mouse(Point::new(48.0, 50.0), Mouse::Move, NONE);
        page.mouse(Point::new(48.0, 50.0), Mouse::Up { button: 0, clicks: 1 }, NONE);
        assert_eq!(js(page, "take()"), "input:20 input:40 change:40");
        click_at(page, Point::new(308.0, 28.0), 1, NONE);
        assert_eq!(js(page, "take()"), "input:20 change:20");
        click_at(page, Point::new(460.0, 28.0), 1, NONE);
        assert_eq!(js(page, "take()"), "input:80 change:80", "este crece hacia arriba");
    });
}

#[test]
fn un_campo_propone_lo_que_hay_en_su_lista() {
    let html = "<input id=a list=l><datalist id=l><option value=Lima label=Perú><option>Quito<option disabled>Limbo<option value=''><option>Lisboa</datalist>";
    open(html, |page| {
        js(page, WATCH);
        js(page, "teclas = []; a.onkeydown = e => teclas.push(e.key); 0");
        let shown = |page: &mut Page| match page.take_popup() {
            Some(Popup::Suggestions { suggestions, selected, .. }) => {
                let list = suggestions.iter().map(|s| s.value.as_str()).collect::<Vec<_>>().join(",");
                format!("{list}{}", selected.map_or(String::new(), |i| format!("#{i}")))
            }
            other => format!("{other:?}"),
        };
        click(page, "#a");
        assert_eq!(shown(page), "Lima,Quito,Lisboa");
        write(page, "l");
        assert_eq!(shown(page), "Lima,Lisboa");
        write(page, "x");
        assert_eq!(shown(page), "", "ya no hay ninguna");
        press(page, "Backspace", NONE);
        assert_eq!(shown(page), "Lima,Lisboa");
        js(page, "take(); teclas = []");
        press(page, "ArrowDown", NONE);
        press(page, "ArrowDown", NONE);
        assert_eq!(shown(page), "Lima,Lisboa#1");
        press(page, "Enter", NONE);
        assert_eq!(shown(page), "");
        assert_eq!(js(page, "take() + '|' + teclas"), "input:Lisboa change:Lisboa|", "esas teclas no son de la página");
        js(page, "a.value = ''; 0");
        press(page, "ArrowDown", NONE);
        assert_eq!(shown(page), "Lima,Quito,Lisboa");
        press(page, "Escape", NONE);
        assert_eq!(shown(page), "");
        press(page, "ArrowDown", NONE);
        let Some(Popup::Suggestions { node, .. }) = page.take_popup() else { panic!("no se han abierto") };
        page.pick(node, "Quito", true);
        assert_eq!(js(page, "take()"), "input:Quito change:Quito");
        js(page, "a.blur()");
    });
}

#[test]
fn un_acento_espera_a_su_letra() {
    let html = "<input id=a value=xy><div id=d contenteditable>hola</div><input id=n type=number><input id=f type=date><input id=c maxlength=2>";
    open(html, |page| {
        let watch = "log = []; take = () => log.splice(0).join('\\n'); for (const e of [a, d, n, f, c]) \
            for (const k of ['keydown', 'keypress', 'compositionstart', 'compositionupdate', 'compositionend', 'beforeinput', 'input', 'change']) \
            e.addEventListener(k, v => log.push([k, v.data ?? '', v.inputType ?? '', v.isComposing ?? '', v.cancelable, v.keyCode ?? '', e.value ?? e.textContent].join(' '))); 0";
        js(page, watch);
        js(page, "a.focus(); a.setSelectionRange(1, 1)");
        page.key(true, "Dead", "Quote", NONE, false);
        page.compose("´");
        let start = "keydown   false true 229 xy\ncompositionstart    true  xy\ncompositionupdate ´   true  xy\n\
            beforeinput ´ insertCompositionText true false  xy\ninput ´ insertCompositionText true false  x´y";
        assert_eq!(js(page, "take()"), start);
        page.key(true, "á", "KeyA", NONE, false);
        page.text("á");
        let end = "keydown   true true 229 x´y\ncompositionupdate á   true  x´y\n\
            beforeinput á insertCompositionText true false  x´y\ninput á insertCompositionText true false  xáy\ncompositionend á   true  xáy";
        assert_eq!(js(page, "take()"), end);
        write(page, "s");
        assert_eq!(js(page, "a.value"), "xásy", "lo siguiente se escribe como siempre");
        page.edit(faro_web::Edit::Undo, None);
        page.edit(faro_web::Edit::Undo, None);
        assert_eq!(js(page, "a.value"), "xy", "se deshace de una vez");
        // Borrar mientras se compone lo deja.
        js(page, "take()");
        page.compose("~");
        page.key(true, "Backspace", "Backspace", NONE, false);
        page.compose("");
        assert_eq!(js(page, "a.value + ' ' + take().split('\\n').pop()"), "xy compositionend    true  xy");
        // Al irse, se queda lo que hubiera.
        page.compose("¨");
        js(page, "a.blur()");
        assert_eq!(
            js(page, "take().split('\\n').slice(-2).join('|')"),
            "compositionend ¨   true  x¨y|change    false  x¨y"
        );
        js(page, "d.focus(); getSelection().collapse(d.firstChild, 2)");
        page.compose("~");
        assert_eq!(js(page, "d.textContent"), "ho~la");
        page.text("ñ");
        write(page, "o");
        assert_eq!(js(page, "d.textContent"), "hoñola");
        js(page, "n.focus()");
        page.compose("´");
        page.text("5");
        assert_eq!(js(page, "n.value"), "5");
        js(page, "f.focus()");
        assert!(!page.compose("´"), "en una fecha no hay acentos");
        js(page, "c.focus()");
        write(page, "a");
        page.compose("´");
        page.text("é");
        write(page, "o");
        assert_eq!(js(page, "c.value"), "aé");
    });
}

#[test]
fn un_details_cerrado_no_ensena_lo_de_dentro() {
    let html = "<details id=a><summary>Uno</summary>solo<p id=p>dentro</details><details id=b>sin título</details>";
    open(html, |page| {
        js(page, "log = []; for (const d of [a, b]) d.ontoggle = e => log.push(d.id + e.newState); 0");
        let height = |page: &mut Page, id: &str| js(page, &format!("{id}.offsetHeight"));
        let (one, two) = (height(page, "a"), height(page, "b"));
        assert_eq!((one.as_str(), two.as_str()), ("18", "18"));
        click(page, "#a summary");
        assert_eq!((js(page, "a.open").as_str(), height(page, "a").as_str()), ("true", "70"));
        js(page, "a.open = false");
        assert_eq!(height(page, "a"), one);
        click(page, "#b");
        assert_eq!((js(page, "b.open").as_str(), height(page, "b").as_str()), ("true", "36"));
        page.run_until(Duration::from_millis(100));
        assert_eq!(js(page, "log.join()"), "aclosed,bopen");
    });
}

#[test]
fn una_pagina_hostil_no_cuelga_los_controles() {
    open("<body>", |page| {
        let source = "(() => { const odd = ['', '-1', '0', '1e-300', '1e308', 'any', '999999999999999999999999-01-01', '275760-09-13', '0001-01-01', '0000-00-00', '-271821-04-20', '99:99', '2024-W99', '1e9999', '\\u0000']; \
            let n = 0; for (const type of ['date', 'time', 'datetime-local', 'month', 'week', 'number', 'range']) for (const min of odd) for (const step of odd) { \
            const e = document.createElement('input'); e.type = type; e.min = min; e.max = odd[n % odd.length]; e.step = step; e.value = odd[(n * 7) % odd.length]; \
            for (const f of ['stepUp', 'stepDown']) for (const by of [1, 0, -2147483648, 2147483647, NaN]) try { e[f](by); } catch {} \
            for (const v of [NaN, 1e300, -1e300, 8.64e15, -0, 5e-324]) try { e.valueAsNumber = v; } catch {} \
            try { e.valueAsDate = new Date(-8.64e15); } catch {} \
            for (const k in ValidityState.prototype) e.validity[k]; n++; } return n; })()";
        assert_eq!(js(page, source), "1575");
        let list = "document.body.innerHTML = '<input id=a list=l><input id=r type=range list=l><input id=c type=date list=l><datalist id=l>' + '<option>1'.repeat(50000) + '</datalist>'; a.getBoundingClientRect().width > 0";
        assert_eq!(js(page, list), "true");
        js(page, "a.focus()");
        write(page, "1");
        let Some(Popup::Suggestions { suggestions, .. }) = page.take_popup() else { panic!("no hay") };
        assert!(suggestions.len() <= 200);
        page.paint();
    });
}

#[test]
fn las_fechas_y_las_marcas_se_ven_como_en_chromium() {
    let html = include_str!("capturas/fechas.html");
    let golden = faro_image::decode(include_bytes!("capturas/fechas.png")).expect("es un PNG");
    let size = Size::new(420.0, 230.0);
    with_size(html, size, move |page| {
        let list = page.paint();
        let mut surface = faro_gfx::Surface::new(size.width as u32, size.height as u32);
        faro_paint::Rasterizer::new().draw(&list, &mut surface, 1.0);
        let (ours, theirs) = (surface.to_image(), golden.image());
        assert_eq!((ours.width(), ours.height()), (theirs.width(), theirs.height()));
        let is_far = |(a, b): (&[u8; 4], &[u8; 4])| a[..3].iter().zip(&b[..3]).any(|(a, b)| a.abs_diff(*b) > 8);
        let pairs = ours.data().as_chunks().0.iter().zip(theirs.data().as_chunks().0);
        let far = 100.0 * pairs.filter(|pair| is_far(*pair)).count() as f64 / f64::from(ours.width() * ours.height());
        // Las letras y los iconos se suavizan de otra manera, como en las demás capturas a escala 1.
        assert!(far <= 1.8, "se separan {far:.2} píxeles de cada cien");
    });
}
