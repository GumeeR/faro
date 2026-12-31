//! Soltar una página y volver a abrirla como estaba.

mod comun;

use std::cell::RefCell;
use std::collections::HashMap;
use std::rc::Rc;
use std::time::Duration;

use faro_base::{Point, Size};
use faro_url::Url;
use faro_web::{
    Answer, Awake, Dialog, DialogReply, Edit, Embedder, Modifiers, Mouse, Offline, Options, Page, Rest, StorageArea,
};

/// Lo que guardan las páginas, que sobrevive a cada una.
#[derive(Default)]
struct Drawer(RefCell<HashMap<String, Vec<(String, String)>>>);

impl Embedder for Drawer {
    fn ask(&self, _: Dialog) -> DialogReply {
        DialogReply::Cancel
    }
    fn is_waiting(&self) -> bool {
        false
    }
    fn load_storage(&self, origin: &str, area: StorageArea) -> Vec<(String, String)> {
        self.0.borrow().get(&format!("{area:?} {origin}")).cloned().unwrap_or_default()
    }
    fn save_storage(&self, origin: &str, area: StorageArea, items: Vec<(String, String)>) {
        self.0.borrow_mut().insert(format!("{area:?} {origin}"), items);
    }
    fn may_persist(&self, _: &str) -> bool {
        false
    }
}

fn open(url: &str, html: &str, drawer: &Rc<Drawer>, rest: Option<Rest>) -> Page {
    let url = Url::parse(url).expect("es una dirección");
    let mut answer = Answer::local(url, Some("text/html"), html.as_bytes().to_vec());
    answer.charset = Some("utf-8".into());
    let options = Options { embedder: Some(drawer.clone()), rest, ..Options::new(Size::new(400.0, 300.0)) };
    let mut page = Page::open(&answer, Rc::new(Offline), options);
    page.run_until(Duration::from_millis(200));
    page
}

fn click(page: &mut Page, x: f32, y: f32) {
    let at = Point::new(x, y);
    for what in [Mouse::Move, Mouse::Down { button: 0, clicks: 1 }, Mouse::Up { button: 0, clicks: 1 }] {
        page.mouse(at, what, Modifiers::default());
    }
}

fn js(page: &mut Page, code: &str) -> String {
    page.evaluate(code).expect("no falla")
}

const LONG: &str = "<!DOCTYPE html><body style='margin:0'><input id=a style='position:absolute;left:0;top:0;width:200px;height:30px'><div style='height:3000px'></div>";

#[test]
fn vuelve_al_mismo_sitio_con_su_historial() {
    comun::spacious(|| {
        let drawer = Rc::new(Drawer::default());
        let mut page = open("https://a.es/uno", LONG, &drawer, None);
        js(
            &mut page,
            "history.replaceState({n: 1}, ''); history.pushState({n: 2, cuando: new Map([['a', new Date(5)]])}, '', '/dos'); history.pushState(null, '', '/tres?x=1#y'); history.back(); sessionStorage.setItem('clave', 'valor')",
        );
        page.run_until(Duration::from_millis(400));
        page.scroll_to(Point::new(0.0, 700.0));
        assert_eq!(page.depth(), (1, 1));
        let rest = page.rest().expect("se puede soltar");
        js(&mut page, "addEventListener('pagehide', () => sessionStorage.setItem('despedida', 'sí'))");
        page.leave();
        assert_eq!((page.url().href().as_str(), rest.scroll.y), ("https://a.es/dos", 700.0));
        drop(page);

        let mut page = open("https://a.es/dos", LONG, &drawer, Some(rest));
        assert_eq!(page.depth(), (1, 1));
        assert_eq!(
            js(
                &mut page,
                "[history.length, history.state.n, history.state.cuando.get('a').getTime(), sessionStorage.clave, sessionStorage.despedida].join()"
            ),
            "3,2,5,valor,sí"
        );
        js(
            &mut page,
            "globalThis.pasos = []; addEventListener('popstate', (e) => pasos.push(location.pathname + location.hash + ' ' + JSON.stringify(e.state)))",
        );
        for steps in [1, -2] {
            assert!(page.go(steps));
            let now = Duration::from_millis(if steps > 0 { 400 } else { 600 });
            page.run_until(now);
        }
        assert_eq!(js(&mut page, "pasos.join(' | ')"), "/tres#y null | /dos {\"n\":2,\"cuando\":{}} | /uno {\"n\":1}");
    });
}

#[test]
fn si_el_servidor_lleva_a_otra_parte_el_historial_no_vale() {
    comun::spacious(|| {
        let drawer = Rc::new(Drawer::default());
        let mut page = open("https://a.es/uno", LONG, &drawer, None);
        js(&mut page, "history.pushState({secreto: 1}, '', '/dos')");
        let rest = page.rest().expect("se puede soltar");
        let mut moved = open("https://b.es/", LONG, &drawer, Some(rest.clone()));
        assert_eq!((moved.depth(), js(&mut moved, "String(history.state)").as_str()), ((0, 0), "null"));
        // En otra página del mismo sitio se puede volver atrás, pero lo guardado era de la de antes.
        let mut near = open("https://a.es/entrar", LONG, &drawer, Some(rest));
        assert_eq!((near.depth(), js(&mut near, "String(history.state)").as_str()), ((1, 0), "null"));
    });
}

#[test]
fn no_se_suelta_lo_que_la_persona_ha_escrito() {
    comun::spacious(|| {
        let drawer = Rc::new(Drawer::default());
        let mut page = open("https://a.es/buscar?q=faros", LONG, &drawer, None);
        js(&mut page, "document.getElementById('a').value = 'lo pone la página'");
        assert!(page.rest().is_ok());
        click(&mut page, 20.0, 15.0);
        page.edit(Edit::SelectAll, None);
        page.text("hola");
        assert_eq!(page.rest().err(), Some(Awake::Writing));
        page.edit(Edit::SelectAll, None);
        page.text("faros");
        assert!(page.rest().is_ok(), "está en la dirección");
        page.text("!");
        assert_eq!(page.rest().err(), Some(Awake::Writing));
        js(&mut page, "document.getElementById('a').value = ''");
        assert!(page.rest().is_ok(), "ya se ha mandado");
    });
}

#[test]
fn se_respeta_lo_que_diga_la_pagina() {
    comun::spacious(|| {
        for code in ["e.preventDefault()", "e.returnValue = 'espera'", "return 'espera'"] {
            let drawer = Rc::new(Drawer::default());
            let html = format!("{LONG}<script>onbeforeunload = (e) => {{ {code} }}</script>");
            let mut page = open("https://a.es/", &html, &drawer, None);
            assert!(page.rest().is_ok(), "nadie ha tocado la página");
            click(&mut page, 300.0, 200.0);
            assert_eq!(page.rest().err(), Some(Awake::Asking), "{code}");
        }
    });
}
