//! Redibujar solo lo que cambia tiene que dar, píxel a píxel, lo mismo que redibujarlo todo. Se admite una unidad de las 255 de cada color: un
//! desenfoque redondea distinto según dónde empieza el trozo.
//!
//! Se cogen las páginas con las que se prueba el pintado, que tienen un poco de todo, y se les van cambiando cosas al azar.

use std::path::{Path, PathBuf};
use std::rc::Rc;
use std::time::Duration;

use faro_base::json::Json;
use faro_base::{Rect, Rng, Sides, Size};
use faro_gfx::Surface;
use faro_paint::{DisplayList, Rasterizer, Update};
use faro_url::Url;
use faro_web::{Answer, Offline, Options, Page, STACK_SIZE, read_local};

const SCALE: f32 = 2.0;
const STEPS: usize = 14;
const MARGIN: u8 = 1;

/// Cambia algo de un elemento cualquiera. El azar sale de `n`, así que siempre se hace lo mismo.
const CHANGE: &str = "(n => {
  const all = [...document.body.querySelectorAll('*')].filter((e) => !/^(script|style|link)$/i.test(e.localName)), pick = (list, k) => list[(n * k) % list.length];
  if (!all.length) return;
  const e = pick(all, 7919), [name, value] = pick([['color', 'red'], ['background', 'rgb(0 90 200 / .6)'], ['opacity', '.5'], ['display', 'none'], ['transform', 'rotate(9deg)'],
    ['outline', '3px solid green'], ['boxShadow', '4px 5px 9px navy'], ['filter', 'blur(3px)'], ['borderRadius', '40%'], ['visibility', 'hidden'], ['marginLeft', '7px'],
    ['backdropFilter', 'blur(4px)'], ['clipPath', 'circle(30%)'], ['zIndex', '3'], ['mixBlendMode', 'multiply']], 104729);
  if (e.style) e.style[name] = e.style[name] ? '' : value;
  if (n % 5 === 0) scrollBy(0, n % 2 ? 13 : -8);
})";

fn full(list: &DisplayList, size: (u32, u32)) -> Surface {
    let mut surface = Surface::new(size.0, size.1);
    Rasterizer::new().draw(list, &mut surface, SCALE);
    surface
}

fn open(path: &Path) -> Page {
    let url = Url::parse(&format!("file://{}", path.display())).expect("es una dirección");
    start(&read_local(&url).expect("se puede leer"))
}

fn start(answer: &Answer) -> Page {
    let options = Options { scale: SCALE, ..Options::new(Size::new(400.0, 300.0)) };
    let mut page = Page::open(answer, Rc::new(Offline), options);
    page.run_until(Duration::from_millis(50));
    page
}

/// El primer píxel que se aparta más de lo que se admite: dónde está, cómo es y cómo tenía que ser.
fn difference(found: &Surface, expected: &Surface, margin: u8) -> Option<(usize, usize, [u8; 4], [u8; 4])> {
    let is_other = |(a, b): (&[u8; 4], &[u8; 4])| a.iter().zip(b).any(|(a, b)| a.abs_diff(*b) > margin);
    let at = found.pixels().iter().zip(expected.pixels()).position(is_other)?;
    let width = found.width() as usize;
    Some((at % width, at / width, found.pixels()[at], expected.pixels()[at]))
}

/// Cuántas veces ha bastado con un trozo.
fn check(path: &Path) -> usize {
    let mut page = open(path);
    let size = (800, 600);
    let rasterizer = Rasterizer::new();
    let mut old = page.paint();
    let mut surface = full(&old, size);
    let mut count = 0;
    for step in 1..=STEPS {
        page.evaluate(&format!("{CHANGE}({step})")).unwrap_or_else(|error| panic!("{}: {error}", path.display()));
        page.run_until(Duration::from_millis(50 + 40 * step as u64));
        let list = page.paint();
        if let Some(area) = list.changes_since(&old) {
            let area = Rect::new(area.x * SCALE, area.y * SCALE, area.width * SCALE, area.height * SCALE);
            let area = area.outset(Sides::all(1.0)).round_out();
            count += usize::from(area.width < 800 || area.height < 600);
            rasterizer.draw_part(&list, &mut surface, SCALE, area);
        }
        let expected = full(&list, size);
        if let Some((x, y, a, b)) = difference(&surface, &expected, MARGIN) {
            panic!(
                "{} paso {step}: el píxel {x},{y} es {a:?} y tenía que ser {b:?}; cambia {:?}",
                path.display(),
                list.changes_since(&old)
            );
        }
        old = list;
    }
    count
}

/// Pone al día el lienzo moviendo lo que ya tiene. Devuelve cuántas veces se ha movido algo, y de los píxeles de la ventana cuántos se han vuelto a
/// dibujar por término medio en ellas.
fn check_moving(mut page: Page, name: &str, steps: usize, change: &str, margin: u8) -> (usize, f64) {
    let (size, rasterizer) = ((800, 600), Rasterizer::new());
    let mut old = page.paint();
    let mut surface = full(&old, size);
    let (mut count, mut drawn) = (0, 0);
    for step in 1..=steps {
        page.evaluate(&format!("({change})({step})")).unwrap_or_else(|error| panic!("{name}: {error}"));
        page.run_until(Duration::from_millis(50 + 40 * step as u64));
        let list = page.paint();
        let update = list.update_since(&old, SCALE, Size::new(800, 600));
        let expected = full(&list, size);
        if let Some(Update { moved, dirty }) = &update {
            if let Some((area, rows)) = moved {
                surface.slide(*area, *rows);
                count += 1;
                drawn += dirty.iter().map(|r| (r.width * r.height) as usize).sum::<usize>();
            }
            rasterizer.draw_parts(&list, &mut surface, SCALE, dirty);
        } else {
            surface = full(&list, size);
        }
        if let Some((x, y, a, b)) = difference(&surface, &expected, margin) {
            panic!("{name} paso {step}: el píxel {x},{y} es {a:?} y tenía que ser {b:?}; {update:?}");
        }
        old = list;
    }
    (count, drawn as f64 / (count.max(1) * 800 * 600) as f64)
}

/// Hace algo en un hilo con la pila que necesita una página.
fn with_stack<T: Send + 'static>(work: impl FnOnce() -> T + Send + 'static) -> T {
    let thread = std::thread::Builder::new().stack_size(STACK_SIZE).spawn(work).expect("hay memoria");
    thread.join().unwrap_or_else(|panic| std::panic::resume_unwind(panic))
}

#[test]
fn mover_lo_dibujado_queda_igual_que_dibujarlo_entero() {
    let folder = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/mover");
    for (name, least, most) in [("articulo", 60, 0.6), ("chat", 60, 0.6), ("apartados", 60, 0.6), ("filtros", 60, 0.6)]
    {
        let path = folder.join(format!("{name}.html"));
        let (count, drawn) = with_stack(move || check_moving(open(&path), name, 120, "paso", MARGIN));
        eprintln!("{name}: se mueve {count} veces de 120, y se dibuja el {:.0} %", drawn * 100.0);
        assert!(count >= least && drawn < most, "{name}: se mueve {count} veces y se dibuja {drawn:.2}");
    }
}

/// Una página hecha con las de maquetar al azar, unas debajo de otras, que a cada paso cambia y se desplaza al azar.
fn random_page(seed: u64) -> String {
    const LOOKS: &str = "['', 'background:#eef', 'background:rgb(0 90 200 / .3);border-radius:12px', 'box-shadow:3px 4px 9px navy', 'overflow:auto;height:90px',
        'position:sticky;top:4px;background:#fee', 'opacity:.6', 'filter:blur(2px)', 'transform:translateY(5px)', 'border:3px dashed green', 'clip-path:circle(40%)',
        'position:relative;z-index:2;overflow:hidden;border-radius:20px', 'backdrop-filter:blur(3px)', 'mix-blend-mode:multiply', 'position:fixed;top:30px;right:9px']";
    const THEMES: [&str; 9] =
        ["apilamiento", "bloques", "flex", "flotantes", "grid", "lineas", "mezcla", "posicion", "tablas"];
    let (mut rng, mut out) = (Rng::new(seed), String::new());
    for _ in 0..14 {
        let folder = Path::new(env!("CARGO_MANIFEST_DIR")).join("../layout/tests/azar");
        let text = std::fs::read_to_string(folder.join(*rng.pick(&THEMES)).with_extension("json")).expect("se lee");
        let data = Json::parse(&text).expect("es JSON");
        let case = rng.pick(data.get("casos").and_then(Json::as_array).expect("tiene casos"));
        out += &format!("<section>{}</section>", case.get("html").and_then(Json::as_str).unwrap_or_default());
    }
    format!(
        "<!DOCTYPE html><style>body {{ margin: 0; font: 13px/1.4 Arial }} section {{ min-height: 60px }}</style>{out}<script>
        let seed = {seed}; const LOOKS = {LOOKS}, any = (n) => (seed = seed * 48271 % 2147483647) % n;
        document.querySelectorAll('section').forEach((e) => {{ e.style.cssText = LOOKS[any(LOOKS.length)] }});
        function paso() {{
          for (let k = any(3); k >= 0; k--) {{
            const all = document.body.querySelectorAll('*:not(script)'), e = all[any(all.length)];
            if (!e) return;
            switch (any(9)) {{
              case 0: case 1: case 2: scrollBy(0, [any(40), -any(40), any(200), -any(200), any(90) + .37][any(5)]); break;
              case 3: e.scrollTop += any(40) - 15; break;
              case 4: e.style.cssText = LOOKS[any(LOOKS.length)]; break;
              case 5: if (all.length < 900) e.before(e.cloneNode(true)); break;
              case 6: e.remove(); break;
              case 7: e.style.background = ['', '#fda', 'rgb(0 0 0 / .2)'][any(3)]; break;
              case 8: e.prepend('texto nuevo '); break;
            }}
          }}
        }}
        </script>"
    )
}

#[test]
fn mover_paginas_al_azar_queda_igual_que_dibujarlas_enteras() {
    let from: u64 = std::env::var("SEMILLA").ok().and_then(|n| n.parse().ok()).unwrap_or(1);
    let count: u64 = std::env::var("PAGINAS").ok().and_then(|n| n.parse().ok()).unwrap_or(6);
    let moved = with_stack(move || {
        let check = |seed: u64| {
            let url = Url::parse("https://faro.example/").expect("es una dirección");
            let answer = Answer::local(url, Some("text/html"), random_page(seed).into_bytes());
            let page = start(&Answer { charset: Some("utf-8".into()), ..answer });
            // Lo torcido redondea distinto según dónde caiga, y puede haber varias cosas así unas encima de otras.
            check_moving(page, &format!("semilla {seed}"), 40, "paso", MARGIN + 1).0
        };
        (from..from + count).map(check).sum::<usize>()
    });
    eprintln!("{moved} veces de {} se ha movido algo", count * 40);
    assert!(moved as u64 > count * 8, "casi nunca se mueve nada: {moved} de {}", count * 40);
}

#[test]
fn un_trozo_queda_igual_que_el_dibujo_entero() {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../paint/tests/paginas");
    let mut pages: Vec<PathBuf> = Vec::new();
    let mut folders = vec![root];
    while let Some(folder) = folders.pop() {
        for entry in std::fs::read_dir(folder).expect("existe").flatten() {
            let path = entry.path();
            if path.is_dir() {
                folders.push(path);
            } else if path.extension().is_some_and(|e| e == "html") {
                pages.push(path);
            }
        }
    }
    pages.sort();
    assert!(pages.len() > 20, "faltan las páginas");
    let next = std::sync::atomic::AtomicUsize::new(0);
    let work = || {
        let mut count = 0;
        while let Some(path) = pages.get(next.fetch_add(1, std::sync::atomic::Ordering::Relaxed)) {
            count += check(path);
            check_moving(open(path), &path.display().to_string(), STEPS, CHANGE, MARGIN);
        }
        count
    };
    let count: usize = std::thread::scope(|scope| {
        let threads: Vec<_> = (0..4)
            .map(|_| std::thread::Builder::new().stack_size(STACK_SIZE).spawn_scoped(scope, work).expect("hay memoria"))
            .collect();
        threads.into_iter().map(|thread| thread.join().unwrap_or_else(|panic| std::panic::resume_unwind(panic))).sum()
    });
    assert!(count * 3 > pages.len() * STEPS, "casi nunca basta con un trozo: {count} de {}", pages.len() * STEPS);
}

#[test]
fn una_pagina_quieta_no_cambia() {
    let thread = std::thread::Builder::new().stack_size(STACK_SIZE).spawn(|| {
        let path = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../recursos/paginas/articulo.html");
        let url = Url::parse(&format!("file://{}", path.display())).expect("es una dirección");
        let mut page = Page::open(
            &read_local(&url).expect("se puede leer"),
            Rc::new(Offline),
            Options::new(Size::new(900.0, 700.0)),
        );
        page.run_until(Duration::from_millis(500));
        let one = page.paint();
        assert_eq!(page.paint().changes_since(&one), None);
        // Y al cambiar una cosa pequeña, cambia poco.
        page.evaluate("document.querySelector('h1').style.color = 'red'").expect("se puede");
        page.run_until(Duration::from_millis(600));
        let area = page.paint().changes_since(&one).expect("ha cambiado");
        assert!(area.height < 200.0, "{area:?}");
    });
    if let Err(panic) = thread.expect("hay memoria").join() {
        std::panic::resume_unwind(panic);
    }
}
