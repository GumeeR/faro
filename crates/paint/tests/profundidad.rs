//! Lo que está en 3D se pulsa donde se ve: en cada punto, lo que da la búsqueda bajo el ratón es lo que se ha dibujado delante.
//!
//! Son cajas al azar de un color cada una, unas dentro de otras, giradas y a distintas profundidades. Con `SEMILLA=n` se prueba solo una.

mod comun;

use std::fmt::Write;
use std::path::Path;

use comun::{Fonts, Loaded};
use faro_base::{Point, Rng, Size};
use faro_paint::Rasterizer;

const SIZE: Size = Size::new(400.0, 300.0);

/// Una caja con otras dentro. Se llama como su color.
fn block(rng: &mut Rng, depth: usize, count: &mut u32, out: &mut String) {
    *count += 1;
    let color = format!("{:06x}", *count * 0x1b_3d57 % 0xff_ffff);
    let [x, y, z] = [60, 60, 120].map(|most| rng.below(most * 2) as i32 - most as i32);
    let turn = *rng.pick(&[
        "",
        "rotateY(35deg)",
        "rotateX(-50deg)",
        "rotateZ(20deg)",
        "rotate3d(1,2,1,70deg)",
        "rotateY(140deg)",
        "rotateY(90deg)",
    ]);
    let style = *rng.pick(&[
        "transform-style:preserve-3d",
        "transform-style:preserve-3d",
        "",
        "overflow:hidden",
        "perspective:300px",
    ]);
    let place = rng.pick(&["transform", "transform", "transform", "x"]);
    let (width, height) = (rng.between(40, 160), rng.between(40, 130));
    let _ = write!(
        out,
        "<div id=c{color} style='left:{}px;top:{}px;width:{width}px;height:{height}px;background:#{color};{style};{place}:translate3d({x}px,{y}px,{z}px) {turn}'>",
        rng.below(80),
        rng.below(60),
    );
    for _ in 0..if depth < 3 { rng.below(4) } else { 0 } {
        block(rng, depth + 1, count, out);
    }
    *out += "</div>";
}

#[test]
fn se_pulsa_lo_que_se_ve() {
    let only: Option<u64> = std::env::var("SEMILLA").ok().and_then(|n| n.parse().ok());
    let (fonts, rasterizer) = (Fonts::for_tests(), Rasterizer::new());
    let (mut wrong, mut seen, mut thin) = (Vec::new(), 0, 0);
    for seed in only.map_or(0..24, |seed| seed..seed + 1) {
        let mut rng = Rng::new(seed);
        let mut html = String::from(
            "<!DOCTYPE html><style>body{margin:0}div{position:absolute;pointer-events:none}div div{pointer-events:auto}</style>",
        );
        let _ = write!(
            html,
            "<div style='left:120px;top:80px;width:160px;height:140px;perspective:{}px;transform-style:preserve-3d'>",
            rng.between(250, 900)
        );
        let mut count = 0;
        for _ in 0..4 {
            block(&mut rng, 0, &mut count, &mut html);
        }
        let page = Loaded::written(&html, Path::new("x.html"), SIZE, 1.0, &fonts);
        let image = page.draw(&page.list(&fonts), &rasterizer);
        let pixels = image.data().as_chunks::<4>().0;
        let width = image.width() as usize;
        for y in (2..298).step_by(7) {
            for x in (2..398).step_by(7) {
                let own = pixels[y * width + x];
                // Cerca de un borde puede ser de uno o de otro.
                let is_inside =
                    (y - 2..y + 3).all(|y| pixels[y * width + x - 2..y * width + x + 3].iter().all(|p| *p == own));
                if !is_inside {
                    continue;
                }
                seen += 1;
                let name = page.name_at(Point::new(x as f32 + 0.5, y as f32 + 0.5));
                let drawn = if own[..3] == [255; 3] {
                    String::new()
                } else {
                    format!("c{:02x}{:02x}{:02x}", own[0], own[1], own[2])
                };
                if drawn.is_empty() && !name.is_empty() {
                    // Lo que está casi de canto no llega a manchar un píxel, pero ahí está.
                    thin += 1;
                } else if name != drawn {
                    wrong.push(format!("{seed}: en {x},{y} se ve «{drawn}» y se pulsa «{name}»"));
                }
            }
        }
    }
    assert!(seen > 1000, "solo se han mirado {seen} puntos");
    assert!(thin * 1000 < seen, "en {thin} de {seen} puntos se pulsa algo que no se ve");
    // Junto a donde se cruzan dos planos, la profundidad de los dos es la misma: un punto suelto puede ser de cualquiera.
    assert!(
        wrong.len() * 10_000 < seen,
        "{} de {seen} puntos:\n{}",
        wrong.len(),
        wrong[..wrong.len().min(40)].join("\n")
    );
}
