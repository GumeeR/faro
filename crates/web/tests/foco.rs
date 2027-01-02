//! Quién se queda con el foco, por dónde pasa el tabulador y cuándo se ve el borde. Las respuestas son las de Chromium.

mod comun;

use std::rc::Rc;

use comun::{Web, click, js, open, quiet, spacious};
use faro_web::{Modifiers, Page};

const PAGE: &str = "<!DOCTYPE html><body>\
<button id=uno>1</button><div id=h1><button id=l1 slot=s>luz</button><button id=l2>luz2</button></div><button id=dos tabindex=2>2</button>\
<div id=h2 tabindex=-1></div><div id=h3 tabindex=0></div><p id=texto>un texto <a id=sin>sin href</a></p><button id=tres tabindex=1>3</button>\
<div id=h4 tabindex=0></div><div id=h5><b tabindex=0 id=nadie>no está</b></div>\
<input type=radio name=r id=r1><input type=radio name=r id=r2 checked><div id=ed contenteditable>e</div><a href='#texto' id=salto>salto</a>\
<summary id=sum>s</summary><button id=fin>fin</button>\
<script>\
const S = {}, haz = (id, o, html) => { S[id] = window[id].attachShadow({ mode: 'open', ...o }); S[id].innerHTML = html; };\
haz('h1', {}, '<button id=a tabindex=3>a</button><slot></slot><button id=b>b</button><slot name=s></slot><button id=c tabindex=1>c</button><slot name=t><button id=d>d</button></slot>');\
haz('h2', {}, '<button id=a>a</button>'); haz('h3', { delegatesFocus: true }, '<button id=a>a</button><button id=b tabindex=-1>b</button>');\
haz('h4', {}, '<button id=a>a</button><div id=n></div>'); haz('h5', {}, '<button id=a>a</button>');\
S.h4.getElementById('n').attachShadow({ mode: 'open' }).innerHTML = '<button id=z>z</button>';\
const donde = () => { let out = [], r = document; while (r?.activeElement && r.activeElement !== document.body) { out.push(r.activeElement.id); r = r.activeElement.shadowRoot; } return out.join('>') || 'nadie'; };\
const borde = () => donde() + ' ' + !!document.querySelector(':focus-visible');\
const estados = (...list) => list.map((e) => [':focus', ':focus-visible', ':focus-within'].map((s) => +e.matches(s)).join('')).join(' ');\
</script>";

/// Hace una cosa detrás de otra: pulsar el tabulador tantas veces, o hacia atrás si es negativo, `clic:` en un elemento, `tecla:`, o lo que diga un guion.
fn go(page: &mut Page, steps: &[(&str, &str)]) {
    for (step, expected) in steps {
        let found = if let Ok(times) = step.parse::<i32>() {
            let modifiers = Modifiers { shift: times < 0, ..Modifiers::default() };
            let mut press = |_| {
                page.key(true, "Tab", "Tab", modifiers, false);
                page.key(false, "Tab", "Tab", modifiers, false);
                js(page, "donde()")
            };
            (0..times.abs()).map(&mut press).collect::<Vec<_>>().join(" ")
        } else if let Some(target) = step.strip_prefix("clic:") {
            let center = format!(
                "(() => {{ const r = {target}.getBoundingClientRect(); return [r.x + r.width / 2, r.y + r.height / 2].join(); }})()"
            );
            let at = js(page, &center);
            let (x, y) = at.split_once(',').expect("son dos números");
            click(page, x.parse().expect("es un número"), y.parse().expect("es un número"));
            js(page, "donde()")
        } else if let Some(key) = step.strip_prefix("tecla:") {
            page.key(true, key, key, Modifiers::default(), false);
            page.key(false, key, key, Modifiers::default(), false);
            js(page, "donde()")
        } else {
            js(page, step)
        };
        assert_eq!(found, *expected, "en {step}");
    }
}

fn with_page(steps: &'static [(&'static str, &'static str)]) {
    spacious(move || {
        let mut page = open(&Rc::new(Web::default()), PAGE);
        go(&mut page, steps);
        quiet(&page);
    });
}

#[test]
fn el_tabulador_pasa_por_los_componentes_en_orden() {
    with_page(&[
        ("18", "tres dos uno h1>c h1>a l2 h1>b l1 h1>d h3>a h4 h4>a h4>n>z h5>a r2 ed salto fin"),
        ("-17", "salto ed r2 h5>a h4>n>z h4>a h4 h3>a h1>d l1 h1>b l2 h1>a h1>c uno dos tres"),
    ]);
}

#[test]
fn el_tabulador_sale_de_donde_se_ha_dejado() {
    with_page(&[
        ("4", "tres dos uno h1>c"),
        ("document.activeElement.blur(); donde()", "nadie"),
        ("1", "h1>a"),
        ("clic:texto", "nadie"),
        ("2", "tres dos"),
        ("clic:sin", "nadie"),
        ("1", "tres"),
        // Un enlace a la propia página se lleva el foco a donde señala.
        ("clic:salto", "nadie"),
        ("1", "tres"),
        ("h2.focus(); donde()", "h2"),
        ("1", "h2>a"),
        ("S.h3.getElementById('b').focus(); donde()", "h3>b"),
        ("1", "h4"),
    ]);
}

#[test]
fn un_componente_solo_pasa_el_foco_si_lo_ha_pedido() {
    with_page(&[
        ("fin.focus(); h1.focus(); donde()", "fin"),
        ("h3.focus(); donde()", "h3>a"),
        ("S.h3.getElementById('b').focus(); h3.focus(); donde()", "h3>b"),
        ("h3.blur(); donde()", "nadie"),
        ("clic:h3", "h3>a"),
        ("h4.focus(); donde()", "h4"),
        ("S.h4.getElementById('a').focus(); estados(h4, S.h4.getElementById('a'))", "101 101"),
        (
            "S.h4.getElementById('n').shadowRoot.getElementById('z').focus(); estados(h4, S.h4.getElementById('n'))",
            "101 101",
        ),
        ("uno.focus(); estados(h4, S.h4.getElementById('n'), uno)", "000 000 101"),
    ]);
}

#[test]
fn el_borde_del_foco_depende_de_si_se_usa_el_raton() {
    with_page(&[
        ("uno.focus(); borde()", "uno true"),
        ("clic:fin", "fin"),
        ("borde()", "fin false"),
        ("uno.focus(); borde()", "uno false"),
        ("tecla:Shift", "uno"),
        ("borde()", "uno true"),
        ("fin.focus(); borde()", "fin true"),
        ("clic:uno", "uno"),
        ("borde()", "uno false"),
        ("uno.blur(); fin.focus(); borde()", "fin false"),
        // En lo que se escribe se ve siempre.
        ("clic:ed", "ed"),
        ("borde()", "ed true"),
        ("uno.focus(); borde()", "uno false"),
        ("tecla:ArrowDown", "uno"),
        ("location.hash = '#uno'; borde()", "uno true"),
    ]);
}
