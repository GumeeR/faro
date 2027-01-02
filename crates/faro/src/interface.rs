//! La interfaz del navegador: una página que dibuja el propio Faro, y los mensajes que se cruza con el programa.

use faro_url::Url;
use faro_web::Answer;

use crate::text::{FIELD, RECORD, quote};

const HTML: &str = include_str!("interface/interface.html");
const CSS: &str = include_str!("interface/interface.css");
const JS: &str = concat!(include_str!("interface/interface.js"), include_str!("interface/pickers.js"));

/// La página, entera.
pub(crate) fn page(url: &Url) -> Answer {
    let html = HTML.replace("/*estilos*/", CSS).replace("/*código*/", JS);
    Answer::local(url.clone(), Some("text/html"), html.into_bytes())
}

pub(crate) fn url() -> Url {
    Url::parse("faro:interfaz").expect("es una dirección correcta")
}

/// Un valor que se le pasa a una función de la interfaz.
pub(crate) enum Arg<'a> {
    Text(&'a str),
    Number(f64),
    Flag(bool),
    /// JavaScript ya escrito.
    Code(String),
}

/// La llamada a una función de la interfaz.
pub(crate) fn call(name: &str, args: &[Arg<'_>]) -> String {
    let args: Vec<String> = args
        .iter()
        .map(|arg| match arg {
            Arg::Text(text) => quote(text),
            Arg::Number(n) => n.to_string(),
            Arg::Flag(flag) => flag.to_string(),
            Arg::Code(code) => code.clone(),
        })
        .collect();
    format!("{name}({})", args.join(","))
}

/// Una lista de textos, para [`Arg::Code`].
pub(crate) fn list<'a>(items: impl IntoIterator<Item = &'a str>) -> String {
    format!("[{}]", items.into_iter().map(quote).collect::<Vec<_>>().join(","))
}

/// Lo que ha pedido la interfaz: cada orden con sus datos.
pub(crate) fn orders(text: &str) -> impl Iterator<Item = Vec<&str>> {
    text.split(RECORD).filter(|record| !record.is_empty()).map(|record| record.split(FIELD).collect())
}

#[cfg(test)]
mod tests {
    use std::rc::Rc;
    use std::time::Duration;

    use faro_base::Size;
    use faro_web::{Modifiers, Offline, Options, Page, STACK_SIZE};

    use super::*;

    /// Abre la interfaz sin ventana, en un hilo con pila de sobra.
    fn open(work: impl FnOnce(&mut Page) + Send + 'static) {
        let thread = std::thread::Builder::new().stack_size(STACK_SIZE).spawn(move || {
            let mut shown = Page::open(&page(&url()), Rc::new(Offline), Options::new(Size::new(900.0, 700.0)));
            shown.run_until(Duration::from_millis(20));
            told(&mut shown);
            work(&mut shown);
            let errors: Vec<_> = shown.take_console().into_iter().map(|line| line.text).collect();
            assert!(errors.is_empty(), "{errors:#?}");
        });
        if let Err(panic) = thread.expect("hay memoria").join() {
            std::panic::resume_unwind(panic);
        }
    }

    fn js(page: &mut Page, code: &str) -> String {
        page.evaluate(code).unwrap_or_else(|error| panic!("{code}: {error}"))
    }

    /// Lo que ha pedido la interfaz desde la última vez.
    fn told(page: &mut Page) -> String {
        js(page, "pedidos.splice(0).map((order) => order.replaceAll('\\x1f', ' ')).join(', ')")
    }

    fn press(page: &mut Page, key: &str) {
        page.key(true, key, key, Modifiers::default(), false);
        page.key(false, key, key, Modifiers::default(), false);
    }

    fn calendar(page: &mut Page, what: &str) {
        js(page, &format!("faroUI.calendar({{{what}}}, 20, 90, 120, 20); 0"));
        assert_eq!(told(page), "modal 1");
    }

    /// Pulsa el primer botón del panel que dice eso.
    fn choose(page: &mut Page, text: &str) {
        js(
            page,
            &format!(
                "[...document.querySelectorAll('#picker button')].find((b) => b.textContent === '{text}').click(); 0"
            ),
        );
    }

    #[test]
    fn la_barra_de_carga_avanza_sin_que_nadie_la_empuje() {
        open(|page| {
            let show = |page: &mut Page, is_loading: bool| {
                let state = format!("{{url:'https://a.es/',host:'a.es',isLoading:{is_loading}}}");
                js(page, &format!("faroUI.showState({state}); 0"));
            };
            let part = |page: &mut Page| {
                let width = js(
                    page,
                    "document.getElementById('progress').getBoundingClientRect().width / document.getElementById('progress').offsetWidth",
                );
                width.parse::<f64>().expect("es un número")
            };
            assert_eq!(part(page), 0.0);
            show(page, true);
            let mut parts = Vec::new();
            for at in (40..2000).step_by(20) {
                page.run_until(Duration::from_millis(at));
                parts.push(part(page));
            }
            assert!(parts.windows(2).skip(2).all(|pair| pair[0] < pair[1] && pair[1] - pair[0] < 0.06), "{parts:?}");
            page.run_until(Duration::from_secs(9));
            assert!((part(page) - 0.92).abs() < 1e-3, "no llega al final hasta que acabe");
            show(page, false);
            page.run_until(Duration::from_millis(9100));
            assert_eq!(part(page), 0.0);
        });
    }

    const DAY: f64 = 864e5;

    #[test]
    fn el_calendario_solo_deja_elegir_lo_que_vale() {
        open(|page| {
            // Del 3 al 20 de mayo de 2024, de dos en dos días.
            let first = 19846.0 * DAY;
            let about = |value: &str| {
                let (last, step) = (first + 17.0 * DAY, 2.0 * DAY);
                format!("kind:'date',value:{value},min:{first},max:{last},step:{step},base:{first},offers:[]")
            };
            calendar(page, &about("null"));
            let good = "[...document.querySelectorAll('.days button:enabled')].map((b) => b.textContent).join(' ')";
            choose(page, "›");
            assert_eq!(js(page, good), "", "en junio no hay nada");
            choose(page, "‹");
            assert_eq!(js(page, good), "3 5 7 9 11 13 15 17 19");
            choose(page, "7");
            assert_eq!(told(page), format!("pick {} 1, modal 0", first + 4.0 * DAY));
            assert_eq!(js(page, "picker.hidden"), "true");

            calendar(page, &about(&first.to_string()));
            press(page, "ArrowRight");
            assert_eq!(told(page), format!("pick {} 0", first + 2.0 * DAY), "se salta el que no vale");
            press(page, "ArrowLeft");
            press(page, "ArrowLeft");
            assert_eq!(told(page), format!("pick {first} 0"), "antes del primero no hay nada");
            press(page, "ArrowDown");
            press(page, "Escape");
            assert_eq!(
                told(page),
                format!("pick {} 0, pick {first} 1, modal 0", first + 14.0 * DAY),
                "Escape lo deshace"
            );
            calendar(page, &about(&first.to_string()));
            choose(page, "Borrar");
            assert_eq!(told(page), "pick  1, modal 0");
        });
    }

    #[test]
    fn el_calendario_de_horas_meses_y_semanas() {
        open(|page| {
            calendar(page, "kind:'time',value:36000000,min:32400000,max:39600000,step:900000,base:0,offers:[]");
            let columns = "[...document.querySelectorAll('.times > div')].map((e) => [...e.querySelectorAll('button:enabled')].map((b) => b.textContent).join(' ')).join(' | ')";
            assert_eq!(js(page, columns), "09 10 11 | 00 15 30 45");
            choose(page, "45");
            press(page, "ArrowUp");
            press(page, "Enter");
            assert_eq!(told(page), "pick 38700000 0, pick 35100000 0, pick 35100000 1, modal 0");
            calendar(page, "kind:'month',value:652,min:null,max:654,step:1,base:0,offers:[]");
            assert_eq!(js(page, "document.querySelector('.months .on').textContent"), "may");
            assert_eq!(js(page, "document.querySelectorAll('.months button:enabled').length"), "7");
            choose(page, "jul");
            assert_eq!(told(page), "pick 654 1, modal 0");
            calendar(
                page,
                "kind:'week',value:1714953600000,min:null,max:null,step:604800000,base:-259200000,offers:[]",
            );
            assert_eq!(js(page, "document.querySelector('.number.on').textContent"), "19");
            press(page, "ArrowDown");
            press(page, "Enter");
            assert_eq!(told(page), "pick 1715558400000 0, pick 1715558400000 1, modal 0");
        });
    }

    #[test]
    fn un_calendario_absurdo_no_cuelga_la_interfaz() {
        open(|page| {
            for kind in ["date", "time", "datetime-local", "month", "week"] {
                for limits in [
                    "value:8.64e15,min:null,max:null,step:1,base:0",
                    "value:-62135596800000,min:8e15,max:-6e13,step:1e300,base:7",
                    "value:null,min:5,max:5,step:1e-300,base:0",
                    "value:null,min:9,max:3,step:86400000,base:1",
                    "value:12.5,min:null,max:null,step:null,base:-8.64e15",
                ] {
                    calendar(page, &format!("kind:'{kind}',{limits},offers:[]"));
                    for key in ["ArrowRight", "ArrowDown", "ArrowUp", "PageDown", "PageUp", "ArrowLeft"] {
                        press(page, key);
                    }
                    js(page, "document.querySelectorAll('#picker nav button').forEach((b) => b.click()); 0");
                    press(page, "Escape");
                    assert!(told(page).ends_with("1, modal 0"));
                }
            }
        });
    }

    #[test]
    fn un_color_se_elige_con_el_teclado_escrito_o_entre_los_propuestos() {
        open(|page| {
            let color = "faroUI.color('#3366cc', [['Red', ''], ['#00ff00', '']], 20, 90, 40, 20); 0";
            js(page, color);
            press(page, "ArrowDown");
            press(page, "Enter");
            assert_eq!(told(page), "modal 1, pick #3263c7 0, pick #3263c7 1, modal 0");
            js(page, color);
            js(page, "document.querySelector('#picker .swatches button').click(); 0");
            assert_eq!(told(page), "modal 1, pick red 1, modal 0");
            js(page, color);
            js(
                page,
                "(i => { i.value = 'ABCDEF'; i.dispatchEvent(new Event('input')); })(document.querySelector('#picker input')); 0",
            );
            press(page, "Escape");
            assert_eq!(told(page), "modal 1, pick #abcdef 0, pick #3366cc 1, modal 0");
        });
    }

    #[test]
    fn las_sugerencias_no_son_codigo_ni_quitan_el_teclado() {
        open(|page| {
            js(page, "faroUI.showOffers([['<b>uno</b>', 'el primero'], ['dos', '']], 1, 20, 90, 150, 20); 0");
            assert_eq!(told(page), "", "el teclado sigue siendo de la página");
            assert_eq!(
                js(page, "offers.querySelectorAll('b').length + offers.querySelector('.on').textContent"),
                "0dos"
            );
            js(
                page,
                "offers.firstChild.dispatchEvent(new MouseEvent('mousedown', { bubbles: true, cancelable: true })); 0",
            );
            assert_eq!(told(page), "pick <b>uno</b> 1, page");
            assert_eq!(js(page, "offers.hidden"), "true");
            js(page, "faroUI.showOffers([['x', '']], -1, 20, 90, 150, 20); faroUI.showOffers([], -1, 0, 0, 0, 0); 0");
            assert_eq!(js(page, "offers.hidden"), "true");
        });
    }

    #[test]
    fn lo_que_dice_una_pagina_no_da_ordenes_a_faro() {
        open(|page| {
            let bad = r"x\x1eforget\x1e";
            js(page, &format!("faroUI.showOffers([['{bad}', '']], 0, 20, 90, 150, 20); 0"));
            js(
                page,
                "offers.firstChild.dispatchEvent(new MouseEvent('mousedown', { bubbles: true, cancelable: true })); 0",
            );
            js(page, &format!("faroUI.openDialog('prompt', 'a.es dice', '¿Qué?', '{bad}\\x1f1', false); 0"));
            press(page, "Enter");
            js(page, "$('accept').click(); 0");
            let sent = js(page, "pedidos.splice(0).join('\\x1e')");
            assert!(orders(&sent).all(|order| order[0] != "forget"), "{sent:?}");
        });
    }

    #[test]
    fn la_barra_dice_de_quien_es_la_pagina() {
        open(|page| {
            let mut shown = |url: &str, is_failed: bool| {
                let host = crate::text::shown_host(url);
                let state = format!("{{url:{},host:{},isFailed:{is_failed}}}", quote(url), quote(&host));
                js(page, &format!("faroUI.showState({state}); 0"));
                js(page, "$('shown').textContent + ($('lock').style.visibility === 'hidden' ? '' : ' 🔒')")
            };
            assert_eq!(shown("https://www.a.es/b%C3%B1/?q=1#z", false), "a.es/bñ/?q=1#z 🔒");
            assert_eq!(shown("https://a.es/", true), "a.es", "un fallo no es una página segura");
            // Ninguna de estas es de Google.
            assert!(shown("data:text/html,://x/www.google.com", false).starts_with("data:text/html"));
            assert_eq!(shown("about://www.google.com/", false), "about://www.google.com/");
            assert_eq!(shown("view-source:https://a.es/", false), "view-source:https://a.es/");
            // Lo que no se ve, o cambia el orden de las letras, se queda como venía.
            assert_eq!(shown("https://a.es/%E2%80%AEmoc%20%0Ax", false), "a.es/%E2%80%AEmoc%20%0Ax 🔒");
            // De un nombre que no cabe se ve el final, que es lo que dice de quién es.
            let long = format!("https://www.banco.es.{}malo.com/", "mwmwm.".repeat(35));
            let seen = shown(&long, false);
            assert!(seen.starts_with('…') && seen.ends_with(".malo.com 🔒"), "{seen}");
        });
    }

    #[test]
    fn a_pantalla_completa_solo_queda_el_aviso_y_luego_nada() {
        open(|page| {
            let seen = "[...document.body.children].filter((e) => e.checkVisibility({ visibilityProperty: true }) \
                && e.getBoundingClientRect().height).map((e) => e.id || e.localName).join(' ')";
            let before = js(page, seen);
            assert!(before.contains("header"), "{before}");
            js(page, "faroUI.showNotice('otra cosa'); faroUI.fill('www.banco.es'); 0");
            assert_eq!(js(page, seen), "owner");
            let text = "$('owner').textContent";
            assert_eq!(js(page, text), "www.banco.es está en pantalla completa · Esc para salir");
            // Mientras la ventana cambia no se puede leer: no cuenta.
            page.run_until(Duration::from_secs(5));
            assert_eq!(js(page, seen), "owner");
            js(page, "faroUI.settle(); 0");
            page.run_until(Duration::from_millis(7900));
            assert_eq!(js(page, seen), "owner");
            page.run_until(Duration::from_millis(8100));
            assert_eq!(js(page, seen), "", "encima del vídeo no puede quedar nada");
            js(page, "faroUI.unfill(); 0");
            assert_eq!(js(page, seen), before);
            // Lo que dice una página no es código, y el aviso se va si se sale antes.
            js(page, "faroUI.fill('<b>x</b>'); faroUI.unfill(); 0");
            assert_eq!(js(page, text), "<b>x</b> está en pantalla completa · Esc para salir");
            assert_eq!(js(page, seen), before);
        });
    }

    #[test]
    fn el_escudo_cuenta_lo_que_se_ha_parado_y_deja_elegir() {
        open(|page| {
            let show = |page: &mut Page, shield: &str| {
                let long = "a".repeat(300);
                js(
                    page,
                    &format!("faroUI.showState({{url:'https://web.es/{long}',host:'web.es',shield:{shield}}}); 0"),
                );
                js(
                    page,
                    "$('shield').hidden ? 'no está' : ($('shield').className + ' ' + $('stopped').textContent + ' ' + $('shield').title).trim()",
                )
            };
            let on = |count: u32| format!("{{site:'web.es',isTrusted:false,isOff:false,count:{count}}}");
            let fits = "$('shown').getBoundingClientRect().right <= ($('shield').hidden ? $('star') : $('shield')).getBoundingClientRect().left";
            for (shield, expected) in [
                ("null", "no está"),
                (&*on(0), "No se ha parado ningún anuncio"),
                (&on(1), "on 1 Se ha parado un anuncio o rastreador"),
                (&on(250), "on 99+ Se han parado 250 anuncios y rastreadores"),
                ("{site:'web.es',isTrusted:true,isOff:false,count:0}", "off  Aquí no se bloquean los anuncios"),
                ("{site:'',isTrusted:false,isOff:true,count:3}", "off  Aquí no se bloquean los anuncios"),
            ] {
                assert_eq!(show(page, shield), expected);
                assert_eq!(js(page, fits), "true", "la dirección no se mete debajo: {shield}");
            }
            // Lo que se ofrece en cada caso, y lo que se pide al elegir lo primero. El menú no hace caso a lo que se pulse nada más abrir Faro.
            page.run_until(Duration::from_secs(1));
            for (shield, expected, asked) in [
                (&*on(2), "No bloquear en web.es|No bloquear en ninguna web", "site"),
                (
                    "{site:'web.es',isTrusted:true,isOff:false,count:0}",
                    "Volver a bloquear en web.es|No bloquear en ninguna web",
                    "site",
                ),
                ("{site:'web.es',isTrusted:true,isOff:true,count:0}", "Volver a bloquear en todas las webs", "all"),
                ("{site:'',isTrusted:false,isOff:false,count:0}", "No bloquear en ninguna web", "all"),
            ] {
                show(page, shield);
                js(page, "$('shield').click(); 0");
                assert_eq!(
                    js(page, "[...menu.querySelectorAll('.item')].map((e) => e.textContent).join('|')"),
                    expected
                );
                press(page, "ArrowDown");
                press(page, "Enter");
                assert_eq!(told(page), format!("modal 1, modal 0, shield {asked}"));
            }
        });
    }

    #[test]
    fn al_cambiar_de_pestana_no_queda_nada_de_la_otra() {
        open(|page| {
            js(page, "faroUI.openDialog('alert', 'a.es dice', 'hola', '', true); 0");
            assert_eq!(js(page, "$('veil').hidden + ' ' + $('hush').hidden"), "false false");
            js(page, "faroUI.clear(); faroUI.options([{ id: 0, text: 'x' }], 10, 100, 50, 20); faroUI.clear(); 0");
            assert_eq!(js(page, "$('veil').hidden && menu.hidden"), "true");
            assert_eq!(told(page), "modal 1, modal 0, modal 1, modal 0", "y nadie ha contestado");
            js(page, "faroUI.openDialog('alert', 'a.es dice', 'hola', '', true); $('hush').click(); 0");
            assert_eq!(told(page), "modal 1, modal 0, answer 0  1, page");
            js(
                page,
                "faroUI.showNotice('a.es quería abrir otra pestaña', 'https://b.es/'); document.querySelector('#notice button').click(); 0",
            );
            assert_eq!(told(page), "opennew https://b.es/");
        });
    }

    #[test]
    fn con_cientos_de_pestanas_se_ve_la_que_esta_delante() {
        open(|page| {
            let list: Vec<String> = (1..=300).map(|i| format!("[{i},'Pestaña {i}','',false]")).collect();
            js(page, &format!("faroUI.showTabs([{}], 290); 0", list.join(",")));
            let place = "(r => r.left >= $('tabs').getBoundingClientRect().left && r.right <= $('add').getBoundingClientRect().left + 1)(document.querySelector('.tab.on').getBoundingClientRect())";
            assert_eq!(js(page, place), "true");
            assert_eq!(js(page, "$('add').getBoundingClientRect().right <= innerWidth"), "true");
            // Con la ventana tan pequeña como puede ser también cabe todo.
            page.resize(Size::new(520.0, 360.0), 1.0);
            page.run_until(Duration::from_millis(60));
            js(
                page,
                "faroUI.showTabs([[1, 'Una', '', false]], 1); faroUI.openDialog('prompt', 'a.es dice', 'x'.repeat(4000), '', true); 0",
            );
            let out = "[...document.querySelectorAll('header button, #address, #dialog button, #dialog input')].filter((e) => { const r = e.getBoundingClientRect(); return r.left < 0 || r.right > innerWidth || r.bottom > innerHeight; }).map((e) => e.id).join()";
            assert_eq!(js(page, out), "", "se sale de la ventana");
            js(page, "$('more').click(); 0");
            assert_eq!(
                js(page, "menu.getBoundingClientRect().bottom <= innerHeight && menu.getBoundingClientRect().top >= 0"),
                "true"
            );
        });
    }

    #[test]
    fn borrar_el_historial_se_pregunta() {
        open(|page| {
            js(
                page,
                "$('more').click(); [...menu.querySelectorAll('.item')].find((e) => e.textContent.startsWith('Borrar')).onmousemove(); 0",
            );
            press(page, "Enter");
            assert!(!told(page).contains("forget"));
            js(page, "$('cancel').click(); 0");
            assert!(!told(page).contains("forget"));
            js(page, "forget(); $('accept').click(); 0");
            assert!(told(page).contains("forget"));
        });
    }

    #[test]
    fn los_mensajes_van_y_vuelven() {
        let code = call("poner", &[Arg::Text("a\"b"), Arg::Number(2.0), Arg::Flag(true), Arg::Code(list(["x", "y"]))]);
        assert_eq!(code, r#"poner("a\"b",2,true,["x","y"])"#);
        let all: Vec<_> = orders("ir\u{1f}a.es\u{1e}\u{1e}cerrar").collect();
        assert_eq!(all, [vec!["ir", "a.es"], vec!["cerrar"]]);
    }
}
