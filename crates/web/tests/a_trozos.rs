//! Redibujar solo lo que cambia tiene que dar, píxel a píxel, lo mismo que redibujarlo todo. Se admite una unidad de las 255 de cada color: un
//! desenfoque redondea distinto según dónde empieza el trozo.
//!
//! Se cogen las páginas con las que se prueba el pintado, que tienen un poco de todo, y se les van cambiando cosas al azar.

use std::path::{Path, PathBuf};
use std::rc::Rc;
use std::time::Duration;

use faro_base::{Rect, Sides, Size};
use faro_gfx::Surface;
use faro_paint::{DisplayList, Rasterizer};
use faro_url::Url;
use faro_web::{Offline, Options, Page, STACK_SIZE, read_local};

const SCALE: f32 = 2.0;
const STEPS: usize = 14;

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

/// Cuántas veces ha bastado con un trozo.
fn check(path: &Path) -> usize {
    let url = Url::parse(&format!("file://{}", path.display())).expect("es una dirección");
    let mut page = Page::open(
        &read_local(&url).expect("se puede leer"),
        Rc::new(Offline),
        Options { scale: SCALE, ..Options::new(Size::new(400.0, 300.0)) },
    );
    page.run_until(Duration::from_millis(50));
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
        let wrong = surface
            .pixels()
            .iter()
            .zip(expected.pixels())
            .position(|(a, b)| a.iter().zip(b).any(|(a, b)| a.abs_diff(*b) > 1));
        if let Some(at) = wrong {
            let (a, b) = (surface.pixels()[at], expected.pixels()[at]);
            panic!(
                "{} paso {step}: el píxel {},{} es {a:?} y tenía que ser {b:?}; cambia {:?}",
                path.display(),
                at % 800,
                at / 800,
                list.changes_since(&old)
            );
        }
        old = list;
    }
    count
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
