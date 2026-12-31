//! El mismo dibujo en un `<canvas>` de Chromium y en el nuestro.
//!
//! Los datos los genera `herramientas/gfx-escenas.mjs`. Con `ESCENAS=mezcla/` se prueban solo las que empiezan así y se
//! escribe lo que difiere cada una; si además `ESCENAS_DIR` es una carpeta, deja en ella una imagen de cada una con lo
//! nuestro, lo de Chromium y la diferencia multiplicada por ocho.

mod comun;

use comun::{Context, Reference, Scene, difference};
use faro_base::Image;
use faro_gfx::Surface;

#[test]
fn las_escenas_se_ven_como_en_chromium() {
    let scenes = comun::load();
    let filter = std::env::var("ESCENAS").ok();
    let mut failures = Vec::new();
    for scene in &scenes.all {
        if !filter.as_ref().is_none_or(|f| scene.name.starts_with(f.as_str())) {
            continue;
        }
        let mut context = Context::new(scene.width, scene.height, &scenes.images);
        context.run(&scene.ops);
        let mut line = String::new();
        for (kind, reference) in [("", Some(&scene.plain)), ("fina", scene.fine.as_ref())] {
            let Some(Reference { image, mean, max }) = reference else { continue };
            let (got_mean, got_max) = difference(&context.surface, image);
            let bad = got_mean > *mean || got_max > *max;
            line += &format!("  {kind} {got_mean:.3}/{mean} {got_max}/{max}{}", if bad { " MAL" } else { "" });
        }
        if filter.is_some() {
            println!("{:<44}{line}", scene.name);
        }
        if let Ok(folder) = std::env::var("ESCENAS_DIR") {
            save(&folder, scene, &context.surface);
        }
        if line.contains("MAL") {
            failures.push(format!("{:<44}{line}", scene.name));
        }
    }
    assert!(failures.is_empty(), "{} escenas (media/tope máximo/tope):\n{}", failures.len(), failures.join("\n"));
}

/// Guarda lo nuestro, lo esperado y la diferencia, uno al lado de otro y ampliados, como PPM.
fn save(folder: &str, scene: &Scene, got: &Surface) {
    const ZOOM: u32 = 6;
    let (got, expected) = (got.to_image(), &scene.plain.image);
    let on_white = |image: &Image, x: u32, y: u32| {
        let p = image.pixel(x, y).unwrap();
        [0, 1, 2].map(|c| (u32::from(p[c]) * u32::from(p[3]) + 255 * (255 - u32::from(p[3]))) / 255)
    };
    let mut out = format!("P6 {} {} 255\n", (scene.width * 3 + 2) * ZOOM, scene.height * ZOOM).into_bytes();
    for y in 0..scene.height * ZOOM {
        for x in 0..(scene.width * 3 + 2) * ZOOM {
            let (panel, x, y) = (x / ZOOM / (scene.width + 1), x / ZOOM % (scene.width + 1), y / ZOOM);
            let color = if x == scene.width {
                [128; 3]
            } else {
                let (a, b) = (on_white(&got, x, y), on_white(expected, x, y));
                match panel {
                    0 => a,
                    1 => b,
                    _ => [0, 1, 2].map(|c| (a[c].abs_diff(b[c]) * 8).min(255)),
                }
            };
            out.extend(color.map(|v| v as u8));
        }
    }
    std::fs::write(format!("{folder}/{}.ppm", scene.name.replace('/', "_")), out).expect("no se puede escribir");
}
