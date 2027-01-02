//! Qué texto se lleva al copiar. Las respuestas son las de Chromium: las da el texto que lleva consigo lo elegido al arrastrarlo, que es el mismo.

mod comun;

use std::rc::Rc;

use comun::{Web, js, open, quiet, spacious};
use faro_web::Edit;

const PAGE: &str = "<!DOCTYPE html><style>.no { user-select: none } .may { text-transform: uppercase }</style><div id=z></div><script>\
const sombras = () => { const pon = (e, html) => e && (e.attachShadow({ mode: 'open' }).innerHTML = html);\
pon(z.querySelector('#h1'), '<p>dentro</p><slot></slot> medio <slot name=b></slot><p>final</p>'); pon(z.querySelector('#h2'), '<p>sombra</p>'); };</script>";

/// (qué es, lo que se elige entero, lo que se copia)
const CASES: &[(&str, &str, &str)] = &[
    ("párrafos", "<p>uno</p><p>dos</p><p>tres</p>", "uno\n\ndos\n\ntres"),
    ("saltos", "Calle 1<br>Piso 2<br><br>Ciudad", "Calle 1\nPiso 2\n\nCiudad"),
    ("una lista", "<ul><li>uno</li><li>dos <b>tres</b></li></ul><p>fin</p>", "uno\ndos tres\nfin"),
    ("una tabla", "<table><tr><th>a</th><th>b</th></tr><tr><td>c</td><td>d</td></tr></table>tras", "a\tb\nc\td\ntras"),
    ("espacios duros", "a&nbsp;b&nbsp;&nbsp;c &nbsp; d", "a b  c   d"),
    (
        "imágenes",
        "uno<img alt=foto width=5 height=5>dos<img width=5 height=5>tres<img alt=\"\" width=5 height=5>cuatro<br><img alt=\"dos palabras\" width=5 height=5><br>fin",
        "unofotodostrescuatro\ndos palabras\nfin",
    ),
    ("lo que no se deja elegir", "uno<span class=no>dos</span>tres<p class=no>cuatro</p>cinco", "unotres\n\ncinco"),
    (
        "controles",
        "a<button>pulsa</button>b<input value=campo>c<textarea>área\ndos</textarea>d<select><option>op</option><option>op2</option></select>e<input type=password value=clave>f<input type=checkbox checked>g<input placeholder=pista>h<input type=submit value=enviar>i",
        "apulsab\ncampo\nc\nárea\ndos\nd\nop\ne\n•••••\nfg\npista\nhi",
    ),
    ("mayúsculas de los estilos", "<p class=may>hola</p>", "hola"),
    ("sitios donde se parte", "largo<wbr>corto&shy;guion&#8203;cero", "largocorto\u{ad}guion\u{200b}cero"),
    (
        "un componente con huecos",
        "antes<div id=h1><u slot=b>luz b</u><u>luz</u></div>después",
        "antes\ndentro\n\nluz medio luz b\nfinal\n\ndespués",
    ),
    ("un componente entre párrafos", "<p>uno</p><div id=h2></div><p>dos</p>", "uno\n\nsombra\n\ndos"),
    ("lo que no se ve", "a<span style=\"display:none\">b</span>c<span style=\"visibility:hidden\">d</span>e", "ace"),
    ("un dibujo", "a<svg width=50 height=20><text y=15>dibujo</text></svg>b", "a\ndibujo\nb"),
    ("una imagen sola", "x<p><img alt=sola width=5 height=5></p>y", "x\nsola\n\ny"),
    (
        "enlaces",
        "<a href=\"https://ejemplo.test/\">enlace</a> y <a href=#><img alt=icono width=5 height=5></a>",
        "enlace y icono",
    ),
    ("un salto al final", "uno<br>", "uno"),
    ("un párrafo vacío al final", "<p>uno</p><p>dos</p><p></p>", "uno\n\ndos"),
    (
        "campos delante de párrafos",
        "<input value=''><textarea>línea 1\nlínea 2</textarea><p>Un <b>párrafo</b> corto</p><p>y otro</p>",
        "línea 1\nlínea 2\nUn párrafo corto\n\ny otro",
    ),
    ("un campo y un párrafo", "<input value=uno><p>dos</p>", "uno\ndos"),
    ("un campo vacío y un párrafo", "<input><p>dos</p>", "dos"),
    ("texto, un campo vacío y un párrafo", "a<input><p>dos</p>", "a\ndos"),
    ("un campo de varias líneas", "<textarea>uno</textarea>dos", "uno\ndos"),
    ("uno de varias líneas vacío", "<textarea></textarea>dos", "\ndos"),
    ("dos campos vacíos", "<input><input><p>dos</p>", "dos"),
    ("uno vacío y otro no", "<input><input value=uno>dos", "uno\ndos"),
    ("un campo con pista", "<input placeholder=pista><p>dos</p>", "pista\ndos"),
    ("un campo vacío al final", "<p>uno</p><input>", "uno\n\n"),
    ("un campo al final", "<p>uno</p><input value=dos>", "uno\n\ndos"),
];

#[test]
fn se_copia_lo_mismo_que_en_chromium() {
    spacious(|| {
        let mut page = open(&Rc::new(Web::default()), PAGE);
        let mut wrong = Vec::new();
        for (name, html, expected) in CASES {
            let html = html.replace('\\', "\\\\").replace('`', "\\`");
            js(&mut page, &format!("z.innerHTML = `{html}`; sombras(); getSelection().selectAllChildren(z); 0"));
            let copied = page.edit(Edit::Copy, None).unwrap_or_default();
            if copied != *expected {
                wrong.push(format!("{name}:\n  Chromium: {expected:?}\n  Faro:     {copied:?}"));
            }
        }
        assert!(wrong.is_empty(), "\n{}", wrong.join("\n"));
        quiet(&page);
    });
}
