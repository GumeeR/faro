//! WOFF y WOFF2: lo que sale de ellos tiene que ser la fuente que se metió.
//!
//! Los archivos los escribe `tests/datos/envolver.mjs`, y Chromium los abre.

use std::sync::Arc;

use faro_base::Rng;
use faro_font::{Error, Face, Font, FontFile};

fn read(name: &str) -> Vec<u8> {
    let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/datos").join(name);
    std::fs::read(path).expect("la escribe tests/datos/envolver.mjs")
}

fn open(name: &str, index: u32) -> Font {
    let file = Arc::new(FontFile::from_bytes(read(name)).expect(name));
    Font::new(Arc::new(Face::new(&file, index).expect(name)), 100.0, &[])
}

/// Los mismos caracteres, con los mismos dibujos, colores y avances.
fn assert_same(a: &Font, b: &Font) {
    assert_eq!(a.metrics(), b.metrics());
    let mut seen = 0;
    for c in ('\0'..='\u{ffff}').filter(|c| a.face().glyph(*c).is_some() || b.face().glyph(*c).is_some()) {
        assert_eq!(a.face().glyph(c), b.face().glyph(c), "{c:?}");
        let glyph = a.face().glyph(c).expect("está en las dos");
        assert_eq!(a.outline(glyph).cmds(), b.outline(glyph).cmds(), "{c:?}");
        assert_eq!(format!("{:?}", a.color_glyph(glyph, 1.0)), format!("{:?}", b.color_glyph(glyph, 1.0)), "{c:?}");
        let text = c.to_string();
        let shape = |font: &Font| font.shape_run(&text, 0, text.len(), &Default::default());
        assert_eq!(shape(a), shape(b), "{c:?}");
        seen += 1;
    }
    assert!(seen > 0);
}

#[test]
fn lo_envuelto_es_la_misma_fuente() {
    assert_same(&open("faro-test.woff", 0), &open("faro-test.ttf", 0));
    assert_same(&open("faro-test.woff2", 0), &open("faro-test.ttf", 0));
    assert_same(&open("faro-variable.woff2", 0), &open("faro-variable.ttf", 0));
}

#[test]
fn una_coleccion_con_tablas_compartidas() {
    assert_eq!(FontFile::from_bytes(read("faro-coleccion.woff2")).expect("se abre").face_count(), 2);
    assert_same(&open("faro-coleccion.woff2", 0), &open("faro-test.ttf", 0));
    assert_same(&open("faro-coleccion.woff2", 1), &open("faro-capas.ttf", 0));
}

/// Cortados o con bytes cambiados: un error o una fuente, pero ni pánicos ni memoria sin límite.
#[test]
fn archivos_estropeados() {
    let files = ["faro-test.woff", "faro-test.woff2", "faro-coleccion.woff2"].map(read);
    let try_open = |data: Vec<u8>| {
        if let Ok(file) = FontFile::from_bytes(data).map(Arc::new)
            && let Ok(face) = Face::new(&file, 0)
        {
            let font = Font::new(Arc::new(face), 20.0, &[]);
            font.metrics();
            (0..40).for_each(|glyph| drop(font.outline(glyph)));
        }
    };
    for file in &files {
        assert!((4..file.len() - 3).all(|len| FontFile::from_bytes(file[..len].to_vec()).is_err()));
    }
    let mut rng = Rng::new(3);
    for _ in 0..4000 {
        let mut data = rng.pick(&files).clone();
        // Los primeros bytes son los que dicen cuánto ocupa cada cosa.
        let reach = [160, data.len()][rng.below(2)];
        for _ in 0..=rng.below(3) {
            data[4 + rng.below(reach - 4)] = [0, 0x7f, 0x80, 0xff, rng.below(256) as u8][rng.below(5)];
        }
        try_open(data);
    }
}

/// Un archivo diminuto que dice ocupar gigabytes se rechaza antes de reservar nada.
#[test]
fn tamanos_disparatados() {
    let mut woff = read("faro-test.woff");
    woff[44 + 12..44 + 16].copy_from_slice(&0xffff_fff0u32.to_be_bytes());
    assert!(matches!(FontFile::from_bytes(woff).err(), Some(Error::Packed(_))));

    // Cuatro tablas de 200 MB que no están.
    let mut woff2 = b"wOF2\0\x01\0\0".to_vec();
    woff2.extend([0, 0, 0, 90, 0, 4, 0, 0, 0, 0, 0, 0, 0, 0, 0, 10]);
    woff2.extend([0; 24]);
    (0..4).for_each(|tag| woff2.extend([tag, 0xdf, 0xff, 0xff, 0x7f]));
    woff2.extend([0; 10]);
    assert_eq!(FontFile::from_bytes(woff2).err(), Some(Error::Packed("ocupa demasiado")));
}
