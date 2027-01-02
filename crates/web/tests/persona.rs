//! Una persona usa una página: ratón, teclado, portapapeles y formularios.

use std::cell::RefCell;
use std::rc::Rc;
use std::time::Duration;

use faro_base::{Point, Size};
use faro_url::Url;
use faro_web::{
    Answer, Dialog, DialogReply, Edit, Embedder, Modifiers, Mouse, Offline, Options, Page, Popup, STACK_SIZE,
    StorageArea, Wheel,
};

/// Contesta que sí a todo y se acuerda de lo que le den.
#[derive(Default)]
struct Host(RefCell<Vec<(String, String)>>);

impl Embedder for Host {
    fn ask(&self, dialog: Dialog) -> DialogReply {
        DialogReply::Accept(match dialog {
            Dialog::Prompt(_, value) => value + "!",
            Dialog::Alert(text) | Dialog::Confirm(text) => text,
        })
    }

    fn load_storage(&self, _: &str, area: StorageArea) -> Vec<(String, String)> {
        if area == StorageArea::Local { vec![("antes".into(), "sí".into())] } else { self.0.borrow().clone() }
    }

    fn copy(&self, text: &str) {
        COPIED.with_borrow_mut(|copied| copied.push(text.to_owned()));
    }

    fn save_storage(&self, origin: &str, _: StorageArea, items: Vec<(String, String)>) {
        assert_eq!(origin, "https://faro.test");
        *self.0.borrow_mut() = items;
    }
}

thread_local! {
    /// Lo que las páginas han dejado en el portapapeles desde sus guiones.
    static COPIED: RefCell<Vec<String>> = const { RefCell::new(Vec::new()) };
}

/// Abre un documento en un hilo con pila de sobra y hace algo con él.
fn open(html: &'static str, work: impl FnOnce(&mut Page) + Send + 'static) {
    let thread = std::thread::Builder::new().stack_size(STACK_SIZE).spawn(move || {
        let url = Url::parse("https://faro.test/dir/pagina.html").expect("es una dirección");
        let answer = Answer::local(url, Some("text/html;charset=utf-8"), format!("<!DOCTYPE html>{html}").into_bytes());
        let answer = Answer { mime: Some("text/html".into()), charset: Some("utf-8".into()), ..answer };
        let options = Options { embedder: Some(Rc::new(Host::default())), ..Options::new(Size::new(800.0, 600.0)) };
        let mut page = Page::open(&answer, Rc::new(Offline), options);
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
const META: Modifiers = Modifiers { meta: true, ..NONE };
const ALT: Modifiers = Modifiers { alt: true, ..NONE };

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

#[test]
fn escribir_moverse_y_borrar_en_un_campo() {
    open("<input id=a>", |page| {
        js(
            page,
            "log = []; a.oninput = e => log.push(e.inputType + ':' + e.data); a.onchange = () => log.push('change'); 0",
        );
        click(page, "#a");
        write(page, "hola qué tal");
        assert_eq!(js(page, "a.value"), "hola qué tal");
        press(page, "ArrowLeft", ALT);
        write(page, "👩‍🚀");
        assert_eq!(js(page, "a.value"), "hola qué 👩‍🚀tal");
        press(page, "Backspace", NONE);
        assert_eq!(js(page, "a.value"), "hola qué tal", "un emoji compuesto se borra de una vez");
        press(page, "Backspace", ALT);
        assert_eq!(js(page, "a.value"), "hola tal");
        press(page, "ArrowLeft", META);
        press(page, "Delete", NONE);
        press(page, "ArrowRight", SHIFT);
        press(page, "ArrowRight", SHIFT);
        assert_eq!(js(page, "a.value.slice(a.selectionStart, a.selectionEnd)"), "ol");
        write(page, "X");
        assert_eq!(js(page, "a.value"), "Xa tal");
        page.edit(Edit::Undo, None);
        assert_eq!(js(page, "a.value"), "ola tal");
        page.edit(Edit::Redo, None);
        assert_eq!(js(page, "a.value"), "Xa tal");
        assert_eq!(js(page, "log[0] + ' ' + log.includes('change')"), "insertText:h false");
        js(page, "a.blur(); 0");
        assert_eq!(js(page, "log.at(-1)"), "change");
    });
}

#[test]
fn copiar_cortar_y_pegar() {
    open(
        "<input id=a value='uno dos'><textarea id=b></textarea><p id=p>Un <b>párrafo</b> corto</p><p>y otro</p>",
        |page| {
            let at = center(page, "#a");
            click_at(page, Point::new(at.x - 70.0, at.y), 2, NONE);
            assert_eq!(page.edit(Edit::Copy, None).as_deref(), Some("uno"));
            page.edit(Edit::SelectAll, None);
            assert_eq!(page.edit(Edit::Cut, None).as_deref(), Some("uno dos"));
            assert_eq!(js(page, "a.value"), "");
            click(page, "#b");
            page.edit(Edit::Paste, Some("línea 1\r\nlínea 2"));
            assert_eq!(js(page, "JSON.stringify(b.value)"), r#""línea 1\nlínea 2""#);
            let at = center(page, "#p");
            click_at(page, Point::new(20.0, at.y), 3, NONE);
            assert_eq!(page.edit(Edit::Copy, None).as_deref(), Some("Un párrafo corto"));
            click_at(page, Point::new(790.0, 590.0), 1, NONE);
            page.edit(Edit::SelectAll, None);
            let all = page.edit(Edit::Copy, None).unwrap_or_default();
            assert_eq!(all, "línea 1\nlínea 2\nUn párrafo corto\n\ny otro");
        },
    );
}

#[test]
fn copiar_desde_un_guion_solo_tras_un_gesto() {
    open(
        "<button id=a>Copiar</button><button id=b>Otro</button><p id=p>Elegido</p><script>
         a.onclick = () => { getSelection().selectAllChildren(p); log = [document.queryCommandEnabled('copy'), document.execCommand('copy')]; };
         b.onclick = () => navigator.clipboard.writeText('escrito');
         p.oncopy = (e) => { e.clipboardData.setData('text/plain', 'otra cosa'); e.preventDefault(); };
         </script>",
        |page| {
            js(page, "navigator.clipboard.writeText('sin gesto').catch((e) => { why = e.name; }); 0");
            assert_eq!(js(page, "String([document.execCommand('copy'), why])"), "false,NotAllowedError");
            assert!(COPIED.with_borrow(Vec::is_empty));
            click(page, "#a");
            assert_eq!(js(page, "String(log)"), "true,true");
            js(page, "p.oncopy = null; 0");
            click(page, "#a");
            click(page, "#b");
            assert_eq!(COPIED.take(), ["otra cosa", "Elegido", "escrito"]);
        },
    );
}

#[test]
fn los_sucesos_del_raton_llegan_en_orden() {
    open("<div id=a style='padding:20px'><button id=b>B</button></div>", |page| {
        js(
            page,
            "log = []; for (const t of ['pointerover','pointerenter','mouseover','mouseenter','pointerdown','mousedown','focus','pointerup','mouseup','click','dblclick']) for (const e of [a, b]) e.addEventListener(t, v => { if (v.target === e || t.endsWith('enter')) log.push(t + '@' + e.id); }); 0",
        );
        let at = center(page, "#b");
        click_at(page, at, 2, NONE);
        assert_eq!(
            js(page, "log.join(' ')"),
            "pointerover@b pointerenter@a pointerenter@b mouseover@b mouseenter@a mouseenter@b pointerdown@b mousedown@b focus@b pointerup@b mouseup@b click@b pointerdown@b mousedown@b pointerup@b mouseup@b click@b dblclick@b"
        );
        assert_eq!(
            js(page, "b.matches(':hover') + ' ' + a.matches(':hover') + ' ' + b.matches(':active')"),
            "true true false"
        );
    });
}

#[test]
fn casillas_etiquetas_y_botones_de_radio() {
    open(
        "<form id=f><label id=l><input type=checkbox id=c name=c> Sí</label><input type=radio name=r value=1 id=r1><input type=radio name=r value=2 id=r2></form>",
        |page| {
            js(
                page,
                "log = []; f.addEventListener('change', e => log.push(e.target.id + (e.target.checked ? '+' : '-'))); 0",
            );
            click(page, "#l");
            click(page, "#c");
            click(page, "#r1");
            press(page, "ArrowDown", NONE);
            assert_eq!(js(page, "log.join(' ')"), "c+ c- r1+ r2+");
            js(page, "c.onclick = e => e.preventDefault(); 0");
            click(page, "#c");
            assert_eq!(js(page, "c.checked + ' ' + new URLSearchParams(new FormData(f))"), "false r=2");
            press(page, "Tab", NONE);
            assert_eq!(js(page, "document.activeElement.id"), "r2", "de un grupo solo se para en el marcado");
        },
    );
}

#[test]
fn enviar_un_formulario_con_la_tecla_intro() {
    open(
        "<form action=buscar><input name=q required id=q><input name=n type=number id=n><button name=b value=1>Ir</button></form>",
        |page| {
            click(page, "#q");
            press(page, "Enter", NONE);
            assert!(page.take_navigation().is_none(), "falta un campo obligatorio");
            write(page, "café & té");
            press(page, "Tab", NONE);
            write(page, "-1x.5");
            assert_eq!(js(page, "n.value"), "-1.5");
            press(page, "ArrowUp", NONE);
            press(page, "Enter", NONE);
            let to = page.take_navigation().map(|n| n.url);
            assert_eq!(to.as_deref(), Some("https://faro.test/dir/buscar?q=caf%C3%A9+%26+t%C3%A9&n=-1&b=1"));
        },
    );
}

#[test]
fn los_enlaces_llevan_a_otra_pagina_o_a_otro_punto_de_esta() {
    open(
        "<a id=a href=../otra>otra</a> <a id=b href='#z'>z</a><div style='height:3000px'></div><p id=z>Z</p>",
        |page| {
            click(page, "#b");
            assert!(page.take_navigation().is_none());
            assert_eq!(js(page, "location.hash + ' ' + (scrollY > 2000) + ' ' + z.matches(':target')"), "#z true true");
            page.scroll_to(Point::new(0.0, 0.0));
            let at = center(page, "#a");
            page.mouse(at, Mouse::Move, NONE);
            assert_eq!(
                (page.cursor().as_str(), page.hovered_link().as_deref()),
                ("pointer", Some("https://faro.test/otra"))
            );
            click_at(page, at, 1, META);
            let to = page.take_navigation().expect("va a otra página");
            assert_eq!((to.url.as_str(), to.in_new_tab), ("https://faro.test/otra", true));
        },
    );
}

#[test]
fn listas_dialogos_y_desplazamiento() {
    open(
        "<select id=s><option>uno<option disabled>dos<optgroup label=G><option value=3>tres</select><dialog id=d><button id=k>Cerrar</button></dialog><div id=v style='height:50px;overflow:auto'><div style='height:200px'></div></div><p style='height:2000px'>",
        |page| {
            click(page, "#s");
            let Some(Popup::Options { node, options, selected, .. }) = page.take_popup() else {
                panic!("no se abre la lista")
            };
            let labels: Vec<_> =
                options.iter().map(|o| (o.label.as_str(), o.is_disabled, o.group.as_deref())).collect();
            assert_eq!(labels, [("uno", false, None), ("dos", true, None), ("tres", false, Some("G"))]);
            assert_eq!(selected, Some(0));
            page.choose(node, 2);
            assert_eq!(js(page, "s.value"), "3");
            let at = center(page, "#v");
            for _ in 0..4 {
                page.wheel(&Wheel::fine(at, Point::new(0.0, 60.0), NONE));
            }
            assert_eq!(js(page, "v.scrollTop + ' ' + scrollY"), "150 60", "al llegar al final sigue la página");
            js(page, "d.showModal(); 0");
            assert_eq!(js(page, "document.activeElement.id"), "k");
            press(page, "Escape", NONE);
            assert_eq!(js(page, "d.open + ''"), "false");
        },
    );
}

#[test]
fn el_cursor_esta_donde_se_escribe() {
    open(
        "<style>*{margin:0;font:16px Arial}</style><input id=a style='width:100px;border:0;padding:0'><textarea id=b rows=5 style='border:0;padding:0'></textarea>",
        |page| {
            assert_eq!(page.caret(), None);
            click(page, "#a");
            let empty = page.caret().expect("hay cursor").rect;
            write(page, "mm");
            let after = page.caret().expect("hay cursor").rect;
            assert_eq!((empty.x, after.x.round()), (0.0, 27.0));
            assert!((empty.y - after.y).abs() <= 1.0, "{empty:?} {after:?}");
            write(page, &"m".repeat(30));
            let end = page.caret().expect("se ve aunque el texto no quepa").rect;
            assert!(end.x > 90.0 && end.x <= 100.0, "{end:?}");
            click(page, "#b");
            write(page, "a");
            let first = page.caret().expect("hay cursor").rect;
            press(page, "Enter", NONE);
            let second = page.caret().expect("hay cursor").rect;
            assert!(second.y > first.y + 10.0 && second.x < first.x, "{first:?} {second:?}");
            press(page, "Enter", NONE);
            write(page, "bc");
            press(page, "ArrowUp", NONE);
            press(page, "ArrowUp", NONE);
            assert_eq!(js(page, "b.selectionStart + ''"), "1");
        },
    );
}

#[test]
fn lo_que_esta_en_una_caja_con_barra_se_mide_donde_se_ve() {
    open(
        "<div id=v style='height:50px;overflow:auto;position:relative'>uno<br><span id=s style='background:red'>dos</span><p style='height:300px'></div>",
        |page| {
            let before: f32 = js(page, "s.getBoundingClientRect().top").parse().expect("un número");
            js(page, "r = document.createRange(); r.selectNodeContents(s); v.scrollTop = 15; 0");
            let after =
                js(page, "s.getBoundingClientRect().top + ' ' + r.getBoundingClientRect().top + ' ' + s.offsetTop");
            let top = before - 15.0;
            assert!(after.starts_with(&format!("{top} {top} ")), "{before} {after}");
        },
    );
}

#[test]
fn buscar_en_la_pagina() {
    open(
        "<p>Un FARO y <b>fa</b>ro.</p><script>'faro'</script><p hidden>faro</p><p style='margin-top:2000px'>Farola</p>",
        |page| {
            assert_eq!(page.find("faro", false), (1, 3));
            assert_eq!(js(page, "getSelection() + ''"), "FARO");
            assert_eq!(page.find("faro", false), (2, 3));
            assert_eq!(js(page, "getSelection() + ''"), "faro");
            assert_eq!(page.find("faro", false), (3, 3));
            assert_eq!(js(page, "scrollY > 1000"), "true");
            assert_eq!(page.find("faro", true), (2, 3));
            assert_eq!(page.find("farol", false), (1, 1));
            assert_eq!(page.find("nada", false), (0, 0));
        },
    );
}

#[test]
fn avisos_almacenes_e_historial() {
    open("<p>hola", |page| {
        assert_eq!(js(page, "[alert('a'), confirm('b'), prompt('c', 'd')].join()"), ",true,d!");
        assert_eq!(js(page, "localStorage.antes"), "sí");
        assert_eq!(js(page, "sessionStorage.x = 1; sessionStorage.length + ''"), "1");
        assert_eq!(page.depth(), (0, 0));
        js(page, "history.pushState({ n: 1 }, '', 'uno'); history.pushState(null, '', '#dos'); 0");
        assert_eq!(page.depth(), (2, 0));
        assert!(page.go(-1));
        page.advance(Duration::from_millis(100));
        assert_eq!((page.url().href(), page.depth()), ("https://faro.test/dir/uno".to_owned(), (1, 1)));
        assert_eq!(js(page, "history.state.n + ''"), "1");
        assert!(!page.go(5), "eso ya es de otra página");
    });
}

#[test]
fn los_componentes_saben_cuando_entran_y_salen() {
    let html = "<script>
        const log = [];
        const define = (name) => customElements.define(name, class extends HTMLElement {
            constructor() { super(); log.push('nace'); }
            connectedCallback() { log.push('entra'); }
            disconnectedCallback() { log.push('sale'); }
        });
        const take = () => log.splice(0).join(' ');
        define('x-a');
        const a = () => kept; let kept;
        </script><div><section><x-a></x-a></section></div><x-b></x-b><p id=p></p>";
    open(html, |page| {
        assert_eq!(js(page, "take()"), "nace entra", "una vez, aunque entre a la vez que sus antepasados");
        assert_eq!(js(page, "define('x-b'); take()"), "nace entra");
        assert_eq!(
            js(page, "kept = document.querySelector('x-a'); p.append(a()); take()"),
            "sale entra",
            "cambiar de sitio es salir y entrar"
        );
        assert_eq!(js(page, "a().remove(); take()"), "sale");
        assert_eq!(js(page, "document.createElement('div').append(a()); take()"), "");
        assert_eq!(js(page, "p.innerHTML = '<b><x-a></x-a></b>'; take()"), "nace entra");
        assert_eq!(js(page, "p.firstChild.remove(); take()"), "sale");
    });
}

#[test]
fn los_campos_de_un_formulario_son_propiedades_suyas() {
    open("<form id=f><input name=ciudad value=Cali><input name=action></form>", |page| {
        assert_eq!(js(page, "f.ciudad.value + f[0].name"), "Caliciudad");
        assert_eq!(js(page, "f.nada + ''"), "undefined");
        assert_eq!(js(page, "HTMLFormElement.prototype.forEach + ''"), "undefined", "el prototipo no es un formulario");
    });
}

#[test]
fn los_enlaces_y_los_estilos_avisan_cuando_estan() {
    let html = "<script>const log = []; const note = (name) => log.push(name);</script>
        <link rel=stylesheet href='data:text/css,p{color:red}' onload=\"note('fija')\" onerror=\"note('mal')\">
        <link rel=preload as=style href='data:text/css,p{margin:7px}' onload=\"this.onload=null; this.rel='stylesheet'; note('adelantada')\">
        <style onload=\"note('estilo')\">b { color: red }</style><p id=p>x";
    open(html, |page| {
        page.run_until(Duration::from_millis(300));
        let seen = js(page, "log.sort().join()");
        // La red de las pruebas no da nada, tampoco las direcciones `data:`; lo que importa es que todas avisan una vez.
        assert!(["adelantada,estilo,fija", "adelantada,estilo,mal"].contains(&seen.as_str()), "{seen}");
    });
}

#[test]
fn css_text_y_propiedades_de_estilo() {
    open("<b id=b style='top:1px'></b>", |page| {
        assert_eq!(
            js(page, "b.style.cssText = 'left:3px;float:left'; b.getAttribute('style')"),
            "left: 3px; float: left;"
        );
        assert_eq!(js(page, "b.style.cssFloat = 'right'; b.style.float"), "right");
        assert_eq!(js(page, "b.style.nada = 5; b.style.nada + 1 + ''"), "6", "lo que no es de CSS se queda como está");
        assert_eq!(js(page, "b.style.cssText"), "left: 3px; float: right;");
        assert_eq!(js(page, "'ontouchstart' in window || 'ontouchstart' in b"), "false");
    });
}

#[test]
fn con_la_hora_de_verdad_un_guion_ve_pasar_el_tiempo() {
    const WAIT: &str = "(() => { const from = performance.now(); let n = 0; while (performance.now() - from < 3 && n < 1e6) n++; return n < 1e6; })()";
    let work = || {
        for is_live in [true, false] {
            let options = Options { is_live, ..Options::new(Size::new(800.0, 600.0)) };
            let url = Url::parse("https://a.test/").expect("es una dirección");
            let html = format!("<body><script>window.seen = {WAIT}</script>");
            let answer = Answer::local(url, Some("text/html"), html.into_bytes());
            let mut page = Page::open(&answer, Rc::new(Offline), options);
            page.advance(Duration::from_millis(1));
            assert_eq!(page.evaluate("seen").expect("sin errores"), is_live.to_string(), "al cargar");
            page.advance(Duration::from_millis(50));
            assert_eq!(page.evaluate(WAIT).expect("sin errores"), is_live.to_string(), "después");
        }
    };
    std::thread::Builder::new().stack_size(STACK_SIZE).spawn(work).expect("hay memoria").join().expect("sin fallos");
}

#[test]
fn elegir_un_archivo_lo_tiene_que_pedir_la_persona() {
    open("<input type=file id=f style='position:absolute;left:0;top:0;width:200px;height:30px'>", |page| {
        js(page, "f.click()");
        assert!(page.take_popup().is_none(), "nadie ha tocado nada");
        click(page, "#f");
        assert!(matches!(page.take_popup(), Some(Popup::Files { .. })));
    });
}

#[test]
fn un_guion_puede_pedir_varias_cosas_de_una_vez() {
    let html = "<button id=b onclick=\"window.open('/1'); location = '/a'; window.open('/2'); location.replace('/b')\">x</button>";
    open(html, |page| {
        js(page, "b.click()");
        let all = |page: &mut Page| -> Vec<(String, bool, bool, bool)> {
            std::iter::from_fn(|| page.take_navigation())
                .map(|to| (to.url.replace("https://faro.test", ""), to.in_new_tab, to.replaces, to.is_by_person))
                .collect()
        };
        let tab = |url: &str, by| (url.to_owned(), true, false, by);
        assert_eq!(all(page), [tab("/1", false), tab("/2", false), ("/b".to_owned(), false, true, false)]);
        click(page, "#b");
        assert_eq!(all(page), [tab("/1", true), tab("/2", true), ("/b".to_owned(), false, true, true)]);
        js(page, "for (let i = 0; i < 1000; i++) open('/' + i)");
        assert!(all(page).len() <= 16, "los demás se olvidan");
    });
}

/// Tarda en contestar, y a partir de entonces tiene prisa.
#[derive(Default)]
struct Slow(std::cell::Cell<bool>);

impl Embedder for Slow {
    fn ask(&self, _: Dialog) -> DialogReply {
        std::thread::sleep(Duration::from_millis(900));
        self.0.set(true);
        DialogReply::Accept(String::new())
    }

    fn load_storage(&self, _: &str, _: StorageArea) -> Vec<(String, String)> {
        Vec::new()
    }

    fn save_storage(&self, _: &str, _: StorageArea, _: Vec<(String, String)>) {}

    fn is_waiting(&self) -> bool {
        self.0.get()
    }
}

#[test]
fn lo_que_tarda_la_persona_no_le_cuenta_al_guion() {
    let work = || {
        let url = Url::parse("https://faro.test/").expect("es una dirección");
        let answer = Answer::local(url, Some("text/html"), b"<!DOCTYPE html>".to_vec());
        let options = Options { embedder: Some(Rc::new(Slow::default())), ..Options::new(Size::new(80.0, 60.0)) };
        let mut page = Page::open(&answer, Rc::new(Offline), options);
        // Lo bastante largo para que se pregunte si hay que pararlo.
        let done = page.evaluate("alert('x'); let n = 0; while (n < 50000) n++; n");
        assert_eq!(done.as_deref(), Ok("50000"));
        let start = std::time::Instant::now();
        drop(page.evaluate("while (true);"));
        assert!(start.elapsed() < Duration::from_secs(5), "con prisa se corta enseguida");
    };
    let thread = std::thread::Builder::new().stack_size(STACK_SIZE).spawn(work);
    if let Err(panic) = thread.expect("hay memoria").join() {
        std::panic::resume_unwind(panic);
    }
}

#[test]
fn el_cursor_no_se_sale_de_lo_que_se_ve() {
    let html = "<style>*{margin:0;font:16px Arial}div{height:100px;overflow:auto}</style><input id=a>\
                <div id=d><input id=b><p style=height:900px></div><p style=height:3000px>";
    open(html, |page| {
        click(page, "#a");
        assert!(page.caret().is_some());
        js(page, "scrollTo(0, 10); 0");
        let cut = page.caret().expect("se ve la mitad").rect;
        assert!(cut.y == 0.0 && cut.height > 2.0 && cut.height < 16.0, "la parte de arriba queda fuera: {cut:?}");
        js(page, "scrollTo(0, 200); 0");
        assert_eq!(page.caret(), None, "ha quedado por encima de la ventana");
        js(page, "scrollTo(0, 0); 0");
        click(page, "#b");
        assert!(page.caret().is_some());
        js(page, "d.scrollTop = 200; 0");
        assert_eq!(page.caret(), None, "lo tapa la caja en la que está");
    });
}
