//! Páginas con filtros, recortes y máscaras que piden demasiado: se tienen que dibujar, bien o mal, sin agotar la memoria ni el tiempo.

use std::path::Path;
use std::time::{Duration, Instant};

use faro_base::Size;
use faro_paint::Rasterizer;

#[allow(dead_code)]
mod comun;

/// Lo que se admite por página, con la máquina ocupada y sin optimizar del todo.
const LIMIT: Duration = Duration::from_secs(8);

fn draw(name: &str, html: &str) {
    let path = Path::new(env!("CARGO_TARGET_TMPDIR")).join(format!("{name}.html"));
    std::fs::write(&path, html).expect("se puede escribir la página");
    let fonts = comun::Fonts(faro_font::FontContext::empty());
    let start = Instant::now();
    let page = comun::Loaded::open(&path, Size::new(300.0, 200.0), 1.0, &fonts);
    page.draw(&page.list(&fonts), &Rasterizer::default());
    assert!(start.elapsed() < LIMIT, "{name} tarda {:?}", start.elapsed());
}

/// Un cuadrado con un filtro.
fn filtered(filter: &str) -> String {
    format!("<svg width=300 height=200><filter id=f {filter}</filter><rect width=90 height=90 filter=url(#f) /></svg>")
}

#[test]
fn numeros_disparatados() {
    for (i, filter) in [
        "x=-1e9 y=-1e9 width=1e30 height=1e30><feFlood/><feTile/>",
        "x=-1e6 y=-1e6 width=1e7 height=1e7><feTurbulence baseFrequency=1e30 numOctaves=99999999 seed=1e30 stitchTiles=stitch />",
        "><feOffset dx=1e38 dy=-1e38 /><feGaussianBlur stdDeviation=1e38 /><feMorphology operator=dilate radius=1e38 />",
        "><feConvolveMatrix order=\"1000000000 4000000000\" kernelMatrix=1 /><feConvolveMatrix order=1e30 kernelMatrix=1 />",
        "><feDisplacementMap scale=1e38 in2=SourceGraphic /><feDisplacementMap scale=-1e38 in=nada in2=nada />",
        "><feDiffuseLighting surfaceScale=1e38><fePointLight x=1e38 y=1e38 z=-1e38 /></feDiffuseLighting>",
        "primitiveUnits=objectBoundingBox x=1e30 width=-5><feFlood x=1e38 width=1e38 height=0 /><feMerge/>",
        "filterUnits=nada><feComponentTransfer><feFuncR type=table tableValues=\"1e38 -1e38\"/><feFuncG type=gamma exponent=-1e9 /></feComponentTransfer>",
    ]
    .iter()
    .enumerate()
    {
        draw(&format!("disparate-{i}"), &filtered(filter));
    }
}

#[test]
fn cadenas_larguisimas() {
    let blurs = "<feGaussianBlur stdDeviation=9 />".repeat(3000);
    draw("muchos-desenfoques", &filtered(&format!("x=-5 y=-5 width=20 height=20>{blurs}")));
    // Cada uno junta dos veces el anterior.
    let doubled = "<feMerge result=a><feMergeNode in=a /><feMergeNode in=a /></feMerge>".repeat(200);
    draw("doblar", &filtered(&format!(">{doubled}")));
}

/// Cada elemento dibuja dos veces el siguiente: sin límites serían más de un billón.
#[test]
fn filtros_y_mascaras_que_se_llaman_unos_a_otros() {
    let mut page = String::from("<svg width=300 height=200>");
    for i in 0..40 {
        let next = i + 1;
        page += &format!(
            "<filter id=f{i}><feImage href=#g{next} /><feImage href=#g{next} /></filter>\
             <mask id=m{i}><use href=#g{next} /><use href=#g{next} /></mask>\
             <clipPath id=c{i} clip-path=url(#c{next})><rect width=80 height=80 clip-path=url(#c{next}) /></clipPath>\
             <rect id=g{i} width=90 height=90 filter=url(#f{i}) mask=url(#m{i}) clip-path=url(#c{i}) />"
        );
    }
    draw("cadena", &(page + "</svg>"));
    draw(
        "circulo",
        "<svg width=300 height=200><filter id=f><feImage href=#g /></filter><mask id=m mask=url(#m)><use href=#g /></mask>\
         <g id=g filter=url(#f) mask=url(#m)><rect width=90 height=90 /></g></svg>\
         <div style='filter:url(#f);mask:url(#m);width:90px;height:90px'></div>",
    );
}

/// Cada cristal esmerilado desenfoca otra vez todo lo que tiene detrás.
#[test]
fn cristales_uno_encima_de_otro() {
    let glass = "<div style='position:absolute;inset:0;backdrop-filter:blur(40px)'></div>";
    draw("cristales", &glass.repeat(3000));
    draw("cristales-anidados", &glass.trim_end_matches("</div>").repeat(200));
}

/// Una letra estirada cien veces en un solo sentido no puede guardarse como una mancha de ese tamaño.
#[test]
fn letras_muy_estiradas() {
    for (i, transform) in
        ["scale(2, 100)", "scale(1000, 1)", "skewX(89.9deg)", "matrix(1, 1e6, 1e6, 1, 0, 0)", "scale(1e30)"]
            .iter()
            .enumerate()
    {
        let text = "<p>Texto estirado</p>".repeat(20);
        draw(&format!("letras-{i}"), &format!("<div style='font-size:40px;transform:{transform}'>{text}</div>"));
    }
}

#[test]
fn contornos_y_columnas_a_miles() {
    draw(
        "contornos",
        &format!("<div style='outline:1px solid'>{}</div>", "<b style='outline:1px solid'>a</b> ".repeat(5000)),
    );
    draw("columnas", &format!("<div style='columns:40;height:100px'>{}</div>", "<p>a <b>b</b> c".repeat(4000)));
    draw("columnas-anidadas", &"<div style='columns:2;height:90px'>".repeat(60));
}

/// Con cada nivel se dobla lo que hay que dibujar: veinticinco serían treinta millones de rectángulos.
#[test]
fn copias_de_copias_en_un_svg() {
    let mut uses = String::from("<svg width=300 height=200><rect id=u0 width=90 height=90 />");
    let mut masks = String::from("<svg width=300 height=200><mask id=m0><rect width=90 height=90 fill=white /></mask>");
    for i in 0..25 {
        let next = i + 1;
        uses += &format!("<g id=u{next}><use href=#u{i} /><use href=#u{i} x=1 /></g>");
        masks += &format!(
            "<mask id=m{next}><rect width=90 height=90 fill=white mask=url(#m{i}) /><rect width=80 height=80 fill=white mask=url(#m{i}) /></mask>"
        );
    }
    draw("copias", &(uses + "</svg>"));
    draw("mascaras", &(masks + "<rect width=90 height=90 mask=url(#m25) /></svg>"));
}
