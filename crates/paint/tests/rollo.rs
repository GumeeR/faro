//! Un rollo escrito con la página en un sitio y visto desde otro tiene que dar, píxel a píxel, lo mismo que dibujarla allí. Se admite una unidad de las
//! 255 de cada color: un degradado o un desenfoque redondean distinto según desde dónde se calculen. Y donde el rollo dice que no es exacto, que algo esté a
//! un píxel de su sitio.
//!
//! Con `SEMILLA=n` se prueba solo esa página al azar, y con `GUARDAR=carpeta` se dejan ahí las que no salgan bien.

mod comun;

use std::path::{Path, PathBuf};

use comun::{Fonts, Loaded, azar};
use faro_base::{Image, Lu, Point, Rng, Size};
use faro_dom::NodeId;
use faro_paint::{DisplayList, Draw, Rasterizer, Roll, Scroller};

const LEVEL: u8 = 1;

/// Lo mismo con algo en perspectiva, comparando cada píxel con los de al lado: por dónde se corta lo que se inclina depende de hasta dónde llega lo que
/// lleva dentro, también lo que no se ve, y el borde sale algo más nítido o menos.
const TILTED_LEVEL: u8 = 3;

/// Cuántos píxeles se apartan más de lo que se admite, cuánto el que más, y dónde está el primero.
fn difference(a: &Image, b: &Image) -> Option<String> {
    let far = |(a, b): (&[u8; 4], &[u8; 4])| a.iter().zip(b).map(|(a, b)| a.abs_diff(*b)).max().unwrap_or(0);
    let far: Vec<u8> = a.data().as_chunks().0.iter().zip(b.data().as_chunks().0).map(far).collect();
    let first = far.iter().position(|v| *v > LEVEL)?;
    let (count, most) = (far.iter().filter(|v| **v > LEVEL).count(), far.iter().max().unwrap_or(&0));
    let width = a.width() as usize;
    Some(format!("{count} píxeles hasta {most}, el primero {},{}", first % width, first / width))
}

/// Lo mismo, dejando que cada píxel sea como alguno de los que tiene a menos de `reach` en la otra imagen, y que unos pocos no lo sean, una parte de cada
/// `rest`: por donde se cortan las letras o se juntan dos cosas aparecen colores que no están en la otra.
fn difference_nearby(a: &Image, b: &Image, level: u8, rest: usize, reach: usize) -> Option<String> {
    let (width, height) = (a.width() as usize, a.height() as usize);
    let far = |a: &Image, b: &Image| {
        let (a, b) = (a.data().as_chunks::<4>().0, b.data().as_chunks::<4>().0);
        let is_far = |at: &usize| {
            let (x, y) = (at % width, at / width);
            let near = |at: usize, most: usize| at.saturating_sub(reach)..(at + reach + 1).min(most);
            let (columns, rows) = (near(x, width), near(y, height));
            let around = rows.flat_map(|y| columns.clone().map(move |x| b[y * width + x]));
            let (low, high) = around.fold(([255; 4], [0; 4]), |(low, high): ([u8; 4], [u8; 4]), p| {
                (std::array::from_fn(|i| low[i].min(p[i])), std::array::from_fn(|i| high[i].max(p[i])))
            });
            (0..4).any(|i| a[*at][i] < low[i].saturating_sub(level) || a[*at][i] > high[i].saturating_add(level))
        };
        (0..width * height).filter(is_far).collect::<Vec<_>>()
    };
    let far = [far(a, b), far(b, a)].concat();
    let first = far.first().filter(|_| far.len() * rest > width * height)?;
    let count = far.len();
    Some(format!("{count} píxeles que no se parecen a los de al lado, el primero {},{}", first % width, first / width))
}

/// Las páginas que tienen algo que se puede desplazar, de las que se comparan con Chromium.
fn pages(dir: &Path, out: &mut Vec<PathBuf>) {
    let mut entries: Vec<PathBuf> = std::fs::read_dir(dir).expect("existe").flatten().map(|e| e.path()).collect();
    entries.sort();
    for path in entries {
        if path.is_dir() {
            pages(&path, out);
        } else if path.extension().is_some_and(|e| e == "html") {
            out.push(path);
        }
    }
}

/// Un punto al azar entre dos, y a menos de `margin` de `from`.
fn somewhere(rng: &mut Rng, (min, max): (Point<Lu>, Point<Lu>), from: Point<Lu>, margin: Size) -> Point<Lu> {
    let mut one = |min: Lu, max: Lu, from: Lu, margin: f32| {
        let margin = Lu::from_f32_round(margin);
        let (low, high) = (min.max(from - margin), max.min(from + margin));
        match rng.below(5) {
            0 => low,
            1 => high,
            _ => Lu::from_raw(rng.between(i64::from(low.raw()), i64::from(high.raw())) as i32),
        }
    };
    Point::new(one(min.x, max.x, from.x, margin.width), one(min.y, max.y, from.y, margin.height))
}

/// Lleva cada caja a un sitio al azar.
fn wander(page: &mut Loaded, rng: &mut Rng) {
    for (node, min, max) in page.movable() {
        let far = Size::new(1e6, 1e6);
        page.scroll(node, somewhere(rng, (min, max), min, far));
    }
}

/// Lleva las cajas que se pueden mover sin la página a otro sitio, no más lejos de lo que hay escrito. Devuelve dónde ha quedado cada una.
fn travel(page: &mut Loaded, roll: &Roll, margin: Size, rng: &mut Rng) -> Vec<Point<Lu>> {
    let to = |s: &Scroller, page: &mut Loaded, rng: &mut Rng| {
        // Al redondear a píxeles de la pantalla se puede pasar de largo.
        let inside = Size::new((margin.width - 1.0).max(0.0), (margin.height - 1.0).max(0.0));
        if s.is_free && s.min != s.max {
            page.scroll(s.node, somewhere(rng, (s.min, s.max), s.offset, inside));
        }
        page.scrolled(s.node)
    };
    roll.scrollers().iter().map(|s| to(s, page, rng)).collect()
}

fn lines(list: &DisplayList) -> String {
    let mut depth = 0;
    let line = |(i, item): (usize, &faro_paint::Item)| {
        depth -= usize::from(matches!(item.draw, Draw::End));
        let pad = "  ".repeat(depth);
        depth += usize::from(matches!(item.draw, Draw::Begin(_)));
        let draw: String = format!("{:?}", item.draw).chars().take(300).collect();
        format!("{i} {pad}{:?} {:?} {draw}\n", item.bounds, list.space(item.space))
    };
    list.items().iter().enumerate().map(line).collect()
}

/// En qué se distinguen dos listas que se ven igual.
fn other(a: &DisplayList, b: &DisplayList) -> String {
    let line = |list: &DisplayList, i: usize| {
        let item = list.items().get(i)?;
        let draw = format!("{:?}", item.draw);
        // El final de un grupo cambia si dentro hay algo de más: lo que interesa es qué.
        let draw = if let Draw::Begin(_) = item.draw { draw.split("end: ").next().unwrap_or_default() } else { &draw };
        let draw: String = draw.chars().take(400).collect();
        let draw = if let Draw::Begin(_) | Draw::End = item.draw { draw } else { format!("{:?} {draw}", item.bounds) };
        Some(format!("{:?} {draw}", list.space(item.space)))
    };
    let most = a.items().len().max(b.items().len());
    let at = (0..most).find(|i| line(a, *i) != line(b, *i));
    let show = |list: &DisplayList| {
        let Some(at) = at else { return String::new() };
        let mut open = Vec::new();
        for (i, item) in list.items().iter().enumerate().take(at) {
            match item.draw {
                Draw::Begin(_) => open.push(i),
                Draw::End => drop(open.pop()),
                _ => {}
            }
        }
        let around =
            open.iter().map(|i| format!("  [{i}] {:?} {:?}\n", list.items()[*i].bounds, list.items()[*i].draw));
        around.collect::<String>() + &(at..at + 2).filter_map(|i| line(list, i)).collect::<Vec<_>>().join("\n")
    };
    format!(
        "cambia {:?} y tienen {} y {} órdenes; la {at:?} es\n    {}\n    {}",
        a.changes_since(b),
        a.items().len(),
        b.items().len(),
        show(a),
        show(b)
    )
}

struct Checker {
    fonts: Fonts,
    rasterizer: Rasterizer,
    wrong: Vec<String>,
    seen: usize,
    /// En cuántas ha dicho el rollo que era exacto.
    exact: usize,
    /// En cuántas, en 3D, parecía que había cambiado algo que se ve igual.
    needless: usize,
}

impl Checker {
    fn new() -> Checker {
        Checker {
            fonts: Fonts::for_tests(),
            rasterizer: Rasterizer::new(),
            wrong: Vec::new(),
            seen: 0,
            exact: 0,
            needless: 0,
        }
    }

    /// Escribe el rollo de una página en un sitio y lo mira desde varios.
    fn check(&mut self, name: &str, html: &str, mut page: Loaded, margin: Size, rng: &mut Rng) {
        let is_tilted = html.contains("perspective");
        for turn in 0..2 {
            if turn > 0 {
                wander(&mut page, rng);
            }
            let start: Vec<(NodeId, Point<Lu>)> =
                page.movable().iter().map(|(node, ..)| (*node, page.scrolled(*node))).collect();
            let roll = page.roll(&self.fonts, margin);
            for step in 0..3 {
                let offsets = if step == 0 { Vec::new() } else { travel(&mut page, &roll, margin, rng) };
                let list = roll.through(&offsets);
                let expected = page.list_of(&self.fonts, Some(page.window()));
                let (found, wanted) = (page.draw(&list, &self.rasterizer), page.draw(&expected, &self.rasterizer));
                let is_exact = roll.is_exact(&offsets);
                assert!(is_exact || step > 0, "{name}: donde se ha escrito es exacto siempre");
                self.seen += 1;
                self.exact += usize::from(is_exact);
                // Las letras caen en píxeles de CSS: a 2x, una que cambia de sitio se mueve dos de la pantalla.
                let reach = page.scale().ceil() as usize;
                let mut wrong = match is_exact {
                    true => difference(&found, &wanted),
                    // En perspectiva, un píxel de más puede verse de cualquier tamaño.
                    false if is_tilted => None,
                    false => difference_nearby(&found, &wanted, LEVEL, 20, reach),
                };
                if wrong.is_none() && is_exact && list.changes_since(&expected).is_some() {
                    // En cuántos trozos se parte un plano depende de los que se hayan escrito alrededor, aunque no se vean.
                    match is_tilted {
                        true => self.needless += 1,
                        false => wrong = Some(format!("se ven igual, pero {}", other(&list, &expected))),
                    }
                }
                if let Some(wrong) = wrong {
                    let id = format!("{name}-{turn}{step}");
                    self.keep(&id, html, &list, &expected, &found, &wanted);
                    self.wrong.push(format!("{id}: {wrong}"));
                }
                start.iter().for_each(|(node, at)| page.scroll(*node, *at));
            }
        }
    }

    fn keep(&self, id: &str, html: &str, list: &DisplayList, expected: &DisplayList, found: &Image, wanted: &Image) {
        let Some(folder) = std::env::var_os("GUARDAR").map(PathBuf::from).filter(|f| f.is_absolute()) else { return };
        let write =
            |end: &str, data: &[u8]| std::fs::write(folder.join(format!("{id}{end}")), data).expect("se escribe");
        write(".html", html.as_bytes());
        write(".antes.png", &faro_image::png::encode(wanted));
        write(".ahora.png", &faro_image::png::encode(found));
        write(".lista.txt", lines(list).as_bytes());
        write(".tenia.txt", lines(expected).as_bytes());
    }

    fn finish(self) {
        let Checker { wrong, seen, exact, needless, .. } = self;
        assert!(exact * 4 >= seen, "solo {exact} de {seen} son exactos: apenas se comprueba nada");
        assert!(wrong.is_empty(), "{} de {seen} no se ven igual:\n{}", wrong.len(), wrong.join("\n"));
        assert!(needless <= 3 + seen / 50, "{needless} de {seen} se volverían a dibujar sin falta");
    }
}

#[test]
fn desde_otro_sitio_se_ve_lo_mismo() {
    let only: Option<u64> = std::env::var("SEMILLA").ok().and_then(|n| n.parse().ok());
    let count: u64 = std::env::var("PAGINAS").ok().and_then(|n| n.parse().ok()).unwrap_or(40);
    let mut checker = Checker::new();
    let near = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/paginas/fondos/x.html");
    for seed in only.map_or(0..count, |seed| seed..seed + 1) {
        for scale in [1.0, 2.0, 1.25] {
            let mut rng = Rng::new(seed);
            let html = azar::page(&mut rng);
            let page = Loaded::written(&html, &near, Size::new(400.0, 300.0), scale, &checker.fonts);
            let margin = *rng.pick(&[Size::new(200.0, 1000.0), Size::new(30.0, 90.0), Size::new(4000.0, 4000.0)]);
            checker.check(&format!("azar{seed}@{scale}"), &html, page, margin, &mut rng);
        }
    }
    checker.finish();
}

#[test]
fn lo_que_no_se_escribe_no_se_echa_en_falta() {
    let only: Option<u64> = std::env::var("SEMILLA").ok().and_then(|n| n.parse().ok());
    let mut checker = Checker::new();
    let near = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/paginas/fondos/x.html");
    for seed in only.map_or(0..60, |seed| seed..seed + 1) {
        let mut rng = Rng::new(seed);
        let html = azar::page(&mut rng);
        let mut page = Loaded::written(&html, &near, Size::new(400.0, 300.0), 1.0, &checker.fonts);
        for step in 0..3 {
            if step > 0 {
                wander(&mut page, &mut rng);
            }
            let (list, whole) = (page.list_of(&checker.fonts, Some(page.window())), page.list(&checker.fonts));
            let (found, wanted) = (page.draw(&list, &checker.rasterizer), page.draw(&whole, &checker.rasterizer));
            (checker.seen, checker.exact) = (checker.seen + 1, checker.exact + 1);
            let is_tilted = html.contains("perspective");
            let wrong = difference(&found, &wanted)
                .filter(|_| !is_tilted || difference_nearby(&found, &wanted, TILTED_LEVEL, 400, 1).is_some());
            if let Some(wrong) = wrong {
                let id = format!("azar{seed}-{step}");
                checker.keep(&id, &html, &list, &whole, &found, &wanted);
                checker.wrong.push(format!("{id}: {wrong}"));
            }
        }
    }
    checker.finish();
}

/// Las cajas con barra de una página de 400 por 300, con el `id` de su elemento. La ventana no tiene.
fn scrollers_of(html: &str) -> Vec<(String, Scroller)> {
    let fonts = Fonts::for_tests();
    let page = Loaded::written(html, Path::new("x.html"), Size::new(400.0, 300.0), 1.0, &fonts);
    let roll = page.roll(&fonts, Size::new(100.0, 500.0));
    roll.scrollers().iter().map(|s| (page.name_of(s.node), s.clone())).collect()
}

/// La que tiene ese `id`.
fn find(scrollers: &[(String, Scroller)], id: &str) -> Option<Scroller> {
    scrollers.iter().find(|(name, _)| name == id).map(|(_, scroller)| scroller.clone())
}

const TALL: &str = "<div style='height:900px'>alto</div>";

#[test]
fn la_persona_mueve_un_campo_de_texto_salvo_si_esconde_lo_que_le_sobra() {
    let words = "una línea\n".repeat(40);
    let html = format!(
        "<!DOCTYPE html><textarea id=corriente>{words}</textarea><textarea id=oculto style='overflow:hidden'>{words}</textarea>
        <textarea id=ancho style='overflow-x:hidden'>{words}</textarea>"
    );
    let all = scrollers_of(&html);
    let of = |id: &str| find(&all, id).map(|s| (s.is_for_person, s.min.y < s.max.y, s.min.x < s.max.x));
    assert_eq!(of("corriente"), Some(([true; 2], true, false)));
    assert_eq!(of("oculto"), Some(([false; 2], true, false)), "tiene recorrido, pero solo para los guiones");
    assert_eq!(of("ancho"), Some(([false, true], true, false)));
}

#[test]
fn la_que_se_queda_con_lo_que_sobra_sale_aunque_no_se_pueda_mover() {
    let html = format!(
        "<!DOCTYPE html><style>div>div{{height:40px}}</style>
        <div id=oculta style='overflow:hidden;overscroll-behavior:contain'><div>cabe</div></div>
        <div id=llena style='overflow:auto;overscroll-behavior-y:none'><div>cabe</div></div>
        <div id=encadena style='overflow:auto;overscroll-behavior:auto'><div>cabe</div></div>
        <div id=recorta style='overflow:clip;overscroll-behavior:contain'><div>no es una caja con barra</div></div>{TALL}"
    );
    let all = scrollers_of(&html);
    let of = |id: &str| find(&all, id).map(|s| (s.keeps_rest, s.is_for_person, s.min == s.max, s.parent));
    assert_eq!(of("oculta"), Some(([true; 2], [false; 2], true, Some(0))));
    assert_eq!(of("llena"), Some(([false, true], [true; 2], true, Some(0))));
    assert_eq!((of("encadena"), of("recorta")), (None, None));
}

#[test]
fn lo_que_le_sobra_a_la_ventana_lo_decide_html() {
    let with = |html: &str, body: &str| {
        let page = format!("<!DOCTYPE html><html style='{html}'><body style='{body}'>{TALL}");
        let window = scrollers_of(&page)[0].1.clone();
        (window.keeps_rest, window.is_for_person)
    };
    assert_eq!(with("overscroll-behavior:none", ""), ([true; 2], [true; 2]));
    assert_eq!(with("overscroll-behavior-x:contain", "overscroll-behavior-y:contain"), ([true, false], [true; 2]));
    // El `overflow` de `<body>` sí que pasa a la ventana.
    assert_eq!(with("", "overflow:hidden;overscroll-behavior:none"), ([false; 2], [false; 2]));
}

#[test]
fn lo_que_se_mueve_con_el_numero_de_otra_no_se_mueve_solo() {
    let html = format!(
        "<!DOCTYPE html><style>#doble::before{{content:'a\\a b\\a c\\a d';white-space:pre;display:block;height:20px;overflow:auto}}</style>
        <div id=doble style='overflow:auto;height:90px'>{TALL}</div><div id=sola style='overflow:auto;height:90px'>{TALL}</div>"
    );
    let all = scrollers_of(&html);
    let of = |id: &str| all.iter().filter(|(name, _)| name == id).map(|(_, s)| s.is_free).collect::<Vec<_>>();
    assert_eq!(of("doble"), [false, false], "la suya y la de su ::before");
    assert_eq!(of("sola"), [true]);
}

#[test]
fn se_redondea_como_al_dibujar_la_pagina() {
    let fonts = Fonts::for_tests();
    let html = format!(
        "<!DOCTYPE html><div id=a dir=rtl style='overflow:auto;width:200px;height:100px'><p style='width:900px'>{TALL}</div>{TALL}"
    );
    for scale in [1.0, 1.25, 2.0] {
        let mut page = Loaded::written(&html, Path::new("x.html"), Size::new(400.0, 300.0), scale, &fonts);
        let roll = page.roll(&fonts, Size::new(4000.0, 4000.0));
        let free: Vec<_> = roll.scrollers().iter().map(|s| (s.node, s.min, s.max)).collect();
        for step in 0..60 {
            // De un cuarto de píxel en un cuarto, hacia los dos lados: justo las mitades son las que se pueden redondear de dos maneras.
            let part = Lu::from_raw(step * 16);
            let exact: Vec<Point<Lu>> = free
                .iter()
                .map(|(_, min, max)| {
                    Point::new(if min.x < Lu::ZERO { -part } else { part.min(max.x) }, part.min(max.y))
                })
                .collect();
            for ((node, ..), at) in free.iter().zip(&exact) {
                page.scroll(*node, *at);
            }
            let list = roll.through(&exact);
            assert_eq!(
                list.changes_since(&page.list_of(&fonts, Some(page.window()))),
                None,
                "{exact:?} a escala {scale}"
            );
        }
    }
}

#[test]
fn una_cabecera_que_se_pega_o_se_suelta_no_ha_cambiado() {
    let fonts = Fonts::for_tests();
    // La cabecera lleva otra dentro, y las dos empiezan a un número entero de píxeles de donde se pegan.
    let html = "<!DOCTYPE html><style>body{margin:0;height:3000px}div{position:sticky;height:40px;background:#fd8}</style>
        <p style='margin:0;height:60px'>antes</p><div style='top:10px;height:200px'><div style='top:30px;margin-top:8px'>dentro</div></div>";
    let at = |y: i32| Point::new(Lu::ZERO, Lu::from_raw(y * Lu::SCALE));
    for scale in [1.0, 1.25, 1.5, 2.0] {
        let mut page = Loaded::written(html, Path::new("x.html"), Size::new(400.0, 300.0), scale, &fonts);
        let window = page.movable()[0].0;
        // Escrita antes de pegarse, con una pegada y con las dos.
        for from in [0, 60, 300] {
            page.scroll(window, at(from));
            let roll = page.roll(&fonts, Size::new(4000.0, 4000.0));
            for to in [0, 20, 60, 72, 300, 900] {
                page.scroll(window, at(to));
                let changed = roll.through(&[at(to)]).changes_since(&page.list_of(&fonts, Some(page.window())));
                assert!(!roll.is_exact(&[at(to)]) || changed.is_none(), "de {from} a {to}, a {scale}: {changed:?}");
                // Lo que se ha movido son 50, 62 y 12: a 1,25 y a 1,5 no siempre son píxeles enteros de la pantalla.
                assert!(scale.fract() != 0.0 || roll.is_exact(&[at(to)]), "de {from} a {to}, a {scale}");
            }
        }
    }
}

#[test]
fn las_paginas_de_chromium_tambien() {
    let mut checker = Checker::new();
    let mut all = Vec::new();
    let tests = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests");
    ["paginas", "asoman"].iter().for_each(|dir| pages(&tests.join(dir), &mut all));
    for path in all {
        let html = std::fs::read_to_string(&path).expect("se puede leer");
        let name = path.file_stem().expect("tiene nombre").display().to_string();
        for scale in [1.0, 2.0] {
            // Con la ventana pequeña, para que haya a dónde ir.
            let page = Loaded::open(&path, Size::new(320.0, 200.0), scale, &checker.fonts);
            let mut rng = Rng::new(3);
            checker.check(&format!("{name}@{scale}"), &html, page, Size::new(300.0, 600.0), &mut rng);
        }
    }
    checker.finish();
}
