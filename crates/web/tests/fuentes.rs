//! Qué fuentes de `@font-face` se piden: las que usa algún texto, venga del documento, de CSS o de un campo.

mod comun;

use std::rc::Rc;

use comun::*;

/// Lo que se pide con estas reglas y este cuerpo.
fn asked(rules: &str, body: &str) -> String {
    let web = Rc::new(Web::default());
    let faces = ["uno", "dos"].map(|name| {
        let range = if name == "dos" { "unicode-range: U+F000-F8FF;" } else { "" };
        format!("@font-face {{ font-family: {name}; src: url(/{name}.woff2) format('woff2'); {range} }}")
    });
    let mut page = open(&web, &format!("<style>{} {rules}</style><body>{body}", faces.concat()));
    run(&mut page, 50);
    web.asked()
}

#[test]
fn solo_las_que_se_usan() {
    spacious(|| {
        let (one, two) = ("https://a.test/uno.woff2", "https://a.test/dos.woff2");
        assert_eq!(asked("", "hola"), "");
        assert_eq!(asked("p { font-family: UNO }", "<p>hola"), one);
        // Los iconos de muchas webs: una letra puesta desde CSS, sin ningún texto en el documento.
        assert_eq!(asked("i::before { font-family: dos; content: '\\f101' }", "<i></i>"), two);
        assert_eq!(asked("i::before { font-family: dos; content: 'a' }", "<i></i>"), "", "no es de su rango");
        assert_eq!(asked("i::before { font-family: uno }", "<i></i>"), "", "sin contenido no se dibuja");
        assert_eq!(asked("i::after { font-family: uno; content: counter(x) }", "<i></i>"), one);
        // Y los campos.
        assert_eq!(asked("input { font-family: uno }", "<input value=a>"), one);
        assert_eq!(asked("input::placeholder { font-family: uno }", "<input placeholder=a>"), one);
        assert_eq!(asked("input { font-family: uno }", "<input>"), "");
    });
}

#[test]
fn solo_el_grosor_que_hace_falta() {
    spacious(|| {
        let asked = |body: &str| {
            let web = Rc::new(Web::default());
            let faces = [("400", "normal"), ("700", "normal"), ("400", "italic")].map(|(weight, style)| {
                format!("@font-face {{ font-family: x; font-weight: {weight}; font-style: {style}; src: url(/{weight}{style}) }}")
            });
            let mut page =
                open(&web, &format!("<style>{} body {{ font-family: x }}</style><body>{body}", faces.concat()));
            run(&mut page, 50);
            web.asked().replace("https://a.test/", "")
        };
        assert_eq!(asked("hola"), "400normal");
        assert_eq!(asked("<b>hola</b>"), "700normal");
        assert_eq!(asked("<i>hola</i>"), "400italic");
        assert_eq!(asked("<p style='font-weight: 900'>hola"), "700normal", "la más parecida");
        assert_eq!(asked("<script>document.fonts.load('italic 12px x')</script>"), "400italic", "sin ningún texto");
        assert_eq!(asked("<script>new FontFace('y', 'url(/y)').load()</script>"), "y");
    });
}
