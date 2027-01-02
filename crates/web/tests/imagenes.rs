//! De una imagen se guarda lo que llegó. Sus píxeles van y vienen sin que se note, y las que ya no nombra nadie se olvidan.

mod comun;

use std::rc::Rc;
use std::sync::mpsc::{Receiver, channel};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use comun::{Shared, Web, js, open, run, spacious};
use faro_base::{Image, Size};
use faro_gfx::Surface;
use faro_paint::{DisplayList, Rasterizer};
use faro_url::Url;
use faro_web::{Answer, Options, Page};

const SIZE: Size = Size { width: 400.0, height: 300.0 };

/// Un BMP de un color. Con cuatro octetos por píxel, ocupa lo mismo leído que sin leer.
fn bmp(width: u32, height: u32, color: [u8; 3]) -> Vec<u8> {
    let bytes = width * height * 4;
    let mut out = b"BM".to_vec();
    for number in [54 + bytes, 0, 54, 40, width, height, 1 | 32 << 16, 0, 0, 0, 0, 0, 0] {
        out.extend(number.to_le_bytes());
    }
    let [r, g, b] = color;
    out.extend([b, g, r, 255].repeat((width * height) as usize));
    out
}

/// Una web de una página, `https://a.test/`, y las imágenes que se le pongan.
#[derive(Default)]
struct Gallery(Rc<Web>);

impl Gallery {
    fn put(&self, name: &str, body: Vec<u8>) {
        self.0.put_bytes(&format!("https://a.test/{name}"), body);
    }

    fn open(&self, html: &str, options: Options) -> Page {
        let url = Url::parse("https://a.test/").expect("es una dirección");
        let mut answer = Answer::local(url, Some("text/html"), format!("<!DOCTYPE html>{html}").into_bytes());
        answer.charset = Some("utf-8".into());
        let mut page = Page::open(&answer, Rc::new(Shared(self.0.clone())), options);
        run(&mut page, 50);
        page
    }

    /// Una página que lee las imágenes en otro hilo, y por dónde avisa.
    fn open_apart(&self, html: &str) -> (Page, Receiver<()>) {
        let (sender, receiver) = channel();
        let sender = Mutex::new(sender);
        let wake = Arc::new(move || sender.lock().expect("nadie falla con él").send(()).unwrap_or_default());
        (self.open(html, Options { reads_apart: true, wake, ..Options::new(SIZE) }), receiver)
    }
}

fn pixels(list: &DisplayList) -> Image {
    let mut surface = Surface::new(SIZE.width as u32, SIZE.height as u32);
    Rasterizer::new().draw(list, &mut surface, 1.0);
    surface.to_image()
}

/// Lo que enseña una ventana, que escribe otro rollo cada vez que hace falta, cuando ya es lo que se espera. Falla si no llega a serlo.
fn settle(page: &mut Page, wake: &Receiver<()>, is_done: impl Fn(&Image) -> bool) -> Image {
    let mut roll = page.roll(1000.0);
    loop {
        let shown = pixels(&roll.through(&page.offsets()));
        if is_done(&shown) {
            return shown;
        }
        wake.recv_timeout(Duration::from_secs(20)).expect("nunca sale lo que tiene que salir");
        run(page, 1);
        if page.needs_roll() {
            roll = page.roll(1000.0);
        }
    }
}

fn color_at(image: &Image, x: u32, y: u32) -> [u8; 3] {
    let [r, g, b, _] = image.pixel(x, y).expect("está dentro");
    [r, g, b]
}

const WHITE: [u8; 3] = [255; 3];

#[test]
fn sucesos_y_medidas_sin_leerlas() {
    spacious(|| {
        let gallery = Gallery::default();
        // El banco de imágenes de Chromium, con las giradas, las animadas y las dañadas. Y cada una, además, cortada por varios sitios.
        let (mut expected, mut names) = (Vec::new(), Vec::new());
        for (i, case) in casos::cases().iter().enumerate() {
            for cut in [20, 15, 9, 3] {
                let body = &case.file[..case.file.len() * cut / 20];
                let name = format!("{i}-{cut}");
                let size = faro_image::decode(body).map(|image| (image.image().width(), image.image().height()));
                expected.push(size.map_or("error true 0 0".to_owned(), |(w, h)| format!("load true {w} {h}")));
                gallery.put(&name, body.to_vec());
                names.push(name);
            }
        }
        assert!(expected.iter().filter(|line| line.starts_with("error")).count() > 20);
        for reads_apart in [false, true] {
            let mut page =
                gallery.open("<script>const out = {};</script>", Options { reads_apart, ..Options::new(SIZE) });
            let list = names.iter().map(|name| format!("'{name}'")).collect::<Vec<_>>().join(",");
            let code = format!(
                "for (const name of [{list}]) {{ const i = new Image(), say = (e) => {{ out[name] = `${{e.type}} ${{i.complete}} ${{i.naturalWidth}} ${{i.naturalHeight}}`; }};
                i.onload = i.onerror = say; i.src = name; i.decode().then(() => 'load', () => 'error').then((how) => {{ if (!out[name].startsWith(how)) out[name] = 'decode no dice lo mismo'; }}); }} 0"
            );
            js(&mut page, &code);
            run(&mut page, 100);
            for (name, expected) in names.iter().zip(&expected) {
                assert_eq!(js(&mut page, &format!("out['{name}']")), *expected, "{name}, {reads_apart}");
            }
        }
    });
}

/// Una lista larga de imágenes grandes, cada una de un color. Leídas ocupan cuatro megas cada una.
fn album(gallery: &Gallery, count: u32) -> String {
    for i in 0..count {
        gallery.put(&format!("{i}"), bmp(1024, 1024, [i as u8 * 5, 90, 200 - i as u8 * 3]));
    }
    let images = (0..count).map(|i| format!("<img src={i}>")).collect::<String>();
    format!("<style>body {{ margin: 0 }} img {{ display: block; width: 300px; height: 300px }}</style>{images}")
}

#[test]
fn pasar_del_tope_y_volver() {
    spacious(|| {
        let gallery = Gallery::default();
        let html = album(&gallery, 40);
        let mut plain = gallery.open(&html, Options::new(SIZE));
        let (mut apart, wake) = gallery.open_apart(&html);
        let first = pixels(&plain.paint());
        assert_eq!(color_at(&first, 9, 9), [0, 90, 200]);
        // Entre todas pasan de largo del tope.
        for place in (0..40).chain([0, 39, 20, 0]) {
            let code = format!("scrollTo(0, {place} * 300 - 20)");
            js(&mut plain, &code);
            js(&mut apart, &code);
            run(&mut apart, 20);
            let expected = pixels(&plain.paint());
            settle(&mut apart, &wake, |shown| *shown == expected);
            let own = [place as u8 * 5, 90, 200 - place as u8 * 3];
            assert_eq!(color_at(&expected, 9, 150), own);
        }
    });
}

#[test]
fn al_volver_de_estar_escondida_se_ve_lo_mismo_a_la_primera() {
    spacious(|| {
        let gallery = Gallery::default();
        let html = album(&gallery, 12);
        let (mut page, wake) = gallery.open_apart(&html);
        for place in 0..12 {
            js(&mut page, &format!("scrollTo(0, {place} * 300)"));
            run(&mut page, 20);
            settle(&mut page, &wake, |shown| color_at(shown, 9, 150) == [place as u8 * 5, 90, 200 - place as u8 * 3]);
        }
        let before = pixels(&page.roll(1000.0).through(&page.offsets()));
        page.set_hidden(true);
        run(&mut page, 3000);
        page.set_hidden(false);
        run(&mut page, 20);
        let after = pixels(&page.roll(1000.0).through(&page.offsets()));
        assert!(after == before, "ha vuelto con huecos");
        // Las que ya no se veían se leen otra vez al hacer falta.
        js(&mut page, "scrollTo(0, 0)");
        run(&mut page, 20);
        settle(&mut page, &wake, |shown| color_at(shown, 9, 150) == [0, 90, 200]);
    });
}

#[test]
fn con_otro_hilo_lo_que_se_va_a_ver_ya_esta() {
    spacious(|| {
        let gallery = Gallery::default();
        let html = album(&gallery, 20);
        let (mut page, wake) = gallery.open_apart(&html);
        settle(&mut page, &wake, |shown| color_at(shown, 9, 150) == [0, 90, 200]);
        let expected = |top: u32| {
            let number = (top + 150) / 300;
            [number as u8 * 5, 90, 200 - number as u8 * 3]
        };
        // Un gesto, a pasos de 40 píxeles. Lo que se pide en uno tiene que estar en el siguiente, tarde lo que tarde el otro hilo.
        for top in (40..5000).step_by(40) {
            while page.is_reading() {
                wake.recv_timeout(Duration::from_secs(20)).expect("el otro hilo no acaba");
                run(&mut page, 1);
            }
            js(&mut page, &format!("scrollTo(0, {top})"));
            run(&mut page, 16);
            let roll = page.roll(1000.0);
            let shown = pixels(&roll.through(&page.offsets()));
            assert_eq!(color_at(&shown, 9, 150), expected(top), "un hueco en {top}");
        }
    });
}

#[test]
fn lo_que_aparece_de_golpe_no_parpadea() {
    spacious(|| {
        let gallery = Gallery::default();
        gallery.put("a", bmp(900, 900, [200, 0, 0]));
        gallery.put("b", bmp(900, 900, [0, 200, 0]));
        gallery.put("c", bmp(900, 900, [0, 0, 200]));
        let (mut page, wake) = gallery.open_apart(
            "<style>body { margin: 0 } #x, #y { width: 300px; height: 100px } #y { background: url(a) }</style>
            <img id=x src=a><div id=y></div><script>const antes = ['b', 'c'].map((n) => Object.assign(new Image(), { src: n }));</script>",
        );
        settle(&mut page, &wake, |shown| [color_at(shown, 9, 50), color_at(shown, 9, 150)] == [[200, 0, 0]; 2]);
        // La página las ha traído antes de enseñarlas: en el dibujo siguiente ya tienen que estar.
        js(&mut page, "x.src = 'b'; y.style.backgroundImage = 'url(c)'");
        run(&mut page, 1);
        let shown = pixels(&page.roll(1000.0).through(&page.offsets()));
        assert_eq!([color_at(&shown, 9, 50), color_at(&shown, 9, 150)], [[0, 200, 0], [0, 0, 200]]);
        // También la que se trae y se pone en cuanto llega.
        gallery.put("d", bmp(900, 900, [7, 7, 7]));
        js(&mut page, "const d = new Image(); d.onload = () => { x.src = 'd'; }; d.src = 'd'");
        for _ in 0..5 {
            run(&mut page, 1);
            let shown = pixels(&page.roll(1000.0).through(&page.offsets()));
            assert_ne!(color_at(&shown, 9, 50), WHITE);
        }
        assert_eq!(js(&mut page, "x.src"), "https://a.test/d");
    });
}

#[test]
fn un_lienzo_no_espera() {
    spacious(|| {
        let gallery = Gallery::default();
        gallery.put("a", bmp(500, 500, [200, 10, 20]));
        let (mut page, _wake) = gallery.open_apart("<canvas id=c width=9 height=9></canvas>");
        js(
            &mut page,
            "const g = c.getContext('2d'), i = new Image(); i.onload = () => g.drawImage(i, 0, 0); i.src = 'a'",
        );
        run(&mut page, 20);
        assert_eq!(js(&mut page, "[...g.getImageData(3, 3, 1, 1).data].join()"), "200,10,20,255");
    });
}

/// Trae imágenes que no va a nombrar nadie hasta que se olvida lo que no se nombra, y deja pasar el repaso.
fn flood(page: &mut Page, gallery: &Gallery, name: &str) {
    for i in 0..8 {
        gallery.put(&format!("{name}{i}"), bmp(1000, 1000, [i, 0, 0]));
        js(page, &format!("globalThis.paja ??= new Image(); paja.src = '{name}{i}'"));
        run(page, 1100);
    }
    js(page, "paja.removeAttribute('src')");
    run(page, 1100);
}

#[test]
fn se_olvidan_las_que_no_nombra_nadie() {
    spacious(|| {
        let gallery = Gallery::default();
        gallery.put("vista", bmp(20, 20, [1, 2, 3]));
        gallery.put("suelta", bmp(20, 20, [1, 2, 3]));
        let mut page = gallery.open(
            "<img src=vista><script>const suelta = new Image(); suelta.src = 'suelta';</script>",
            Options::new(SIZE),
        );
        flood(&mut page, &gallery, "p");
        gallery.0.asked();
        js(
            &mut page,
            "document.body.append(Object.assign(new Image(), { src: 'vista' }), suelta, Object.assign(new Image(), { src: 'suelta' }))",
        );
        run(&mut page, 50);
        page.paint();
        assert_eq!(
            gallery.0.asked(),
            "",
            "un elemento quitado, o que no se ha llegado a poner, sigue nombrando la suya"
        );
        // De la paja solo quedan las últimas.
        js(&mut page, "for (const n of ['p7', 'p0']) new Image().src = n");
        run(&mut page, 50);
        assert_eq!(gallery.0.asked(), "https://a.test/p0");
        // Y las que se han olvidado salen igual si vuelven a hacer falta.
        js(&mut page, "suelta.src = 'p1'; suelta.onload = () => { suelta.alt = suelta.naturalWidth; }");
        run(&mut page, 50);
        assert_eq!(js(&mut page, "suelta.alt"), "1000");
    });
}

#[test]
fn cada_sitio_que_nombra_una_imagen() {
    spacious(|| {
        let gallery = Gallery::default();
        // Cualquier dirección que se pida es una imagen: así se sabe cuáles se piden.
        let image = bmp(4, 4, [1, 2, 3]);
        for i in 0..2000 {
            gallery.put(&format!("i{i}"), image.clone());
        }
        // Que se dibuje todo.
        let tall = Size::new(400.0, 3000.0);
        let mut page = gallery.open(
            "<body background=fondo><style id=s></style><div id=sitio></div>
            <input type=image src=i1999><video poster=i1998></video><embed src=i1997>
            <svg width=20 height=20><image href=i1996 width=9 height=9 /><image xlink:href=i1995 width=9 height=9 />
            <filter id=f><feImage href=i1994 /></filter><rect width=9 height=9 filter=url(#f) /></svg>
            <picture><source srcset='i1993 1x, i1992 2x'><img src=i1991></picture><img srcset='i1990 1x'>",
            Options::new(tall),
        );
        // Todas las propiedades que entienden una dirección, en un elemento y en sus pseudoelementos. Con alternativas y con mezclas, las que puedan.
        let count = js(
            &mut page,
            "(() => {
                let n = 0, css = ''; const all = Array.from(getComputedStyle(document.body));
                const values = ['url(#)', 'image-set(url(#) 1x, url(#) 2x)', '-webkit-cross-fade(url(#), url(#), 0.5)'];
                for (const name of all) for (let value of values) {
                    if (name == 'cursor') value += ', auto';
                    if (!CSS.supports(name, value)) continue;
                    const own = () => value.replace(/#/g, () => `i${n++}`);
                    const e = document.createElement('div'), id = e.className = 'c' + n; e.textContent = 'x'; sitio.append(e);
                    css += `.${id} { display: list-item; width: 50px; height: 20px; float: left; ${name}: ${own()} }`;
                    for (const pseudo of ['before', 'after', 'marker']) css += `.${id}::${pseudo} { content: 'x'; border: 1px solid; ${name}: ${own()} }`;
                }
                s.textContent = css; return n;
            })()",
        );
        assert!(count.parse::<u32>().expect("es un número") < 1990, "faltan imágenes: {count}");
        gallery.0.asked();
        run(&mut page, 50);
        page.paint();
        run(&mut page, 50);
        let asked = gallery.0.asked();
        assert!(asked.split_whitespace().count() > 40, "se piden pocas, de {count}: {asked}");
        flood(&mut page, &gallery, "paja");
        gallery.0.asked();
        js(&mut page, "sitio.style.width = '390px'");
        page.resize(Size::new(390.0, tall.height), 1.0);
        run(&mut page, 50);
        page.paint();
        run(&mut page, 50);
        assert_eq!(gallery.0.asked(), "", "se han olvidado, y siguen haciendo falta");
        // El repaso ha pasado de verdad.
        js(&mut page, "new Image().src = 'paja0'");
        assert_eq!(gallery.0.asked(), "https://a.test/paja0");
    });
}

#[test]
fn las_que_hace_la_pagina_se_ven_como_en_chromium() {
    spacious(|| {
        let golden = faro_image::decode(include_bytes!("capturas/blob.png")).expect("es un PNG");
        let html = include_str!("capturas/blob.html").trim_start_matches("<!DOCTYPE html>");
        let size = Size::new(220.0, 420.0);
        for reads_apart in [false, true] {
            let gallery = Gallery::default();
            let mut page = gallery.open(html, Options { reads_apart, ..Options::new(size) });
            // Las que salen al dibujar llegan después.
            for _ in 0..3 {
                page.paint();
                run(&mut page, 20);
            }
            let mut surface = Surface::new(size.width as u32, size.height as u32);
            Rasterizer::new().draw(&page.paint(), &mut surface, 1.0);
            let (ours, theirs) = (surface.to_image(), golden.image());
            let far = |y: u32| (0..220).filter(|x| ours.pixel(*x, y) != theirs.pixel(*x, y)).count();
            let wrong: Vec<u32> = (0..420).filter(|y| far(*y) > 0).collect();
            assert!(wrong.is_empty(), "filas distintas: {wrong:?}");
            comun::quiet(&page);
        }
    });
}

#[test]
fn una_blob_de_fondo_que_se_libera_despues_de_verse() {
    spacious(|| {
        let web = Rc::new(Web::default());
        let mut page = open(&web, "<div id=x style='width: 90px; height: 90px'></div>");
        js(
            &mut page,
            "const c = document.createElement('canvas'), g = c.getContext('2d'); g.fillRect(0, 0, 999, 999);
            c.toBlob((b) => { globalThis.u = URL.createObjectURL(b); x.style.backgroundImage = `url(${u})`; }); 0",
        );
        run(&mut page, 50);
        // Ya está en la página, pero nadie la ha dibujado.
        js(&mut page, "URL.revokeObjectURL(u)");
        run(&mut page, 50);
        let mut surface = Surface::new(90, 90);
        Rasterizer::new().draw(&page.paint(), &mut surface, 1.0);
        assert_eq!(surface.to_image().pixel(40, 40), Some([0, 0, 0, 255]));
    });
}

#[path = "../../image/tests/comun/mod.rs"]
mod casos;
