//! Animaciones fotograma a fotograma, iconos con varios tamaños y límites.

mod comun;

use comun::cases;
use faro_image::{Animation, Options, decode, decode_with};

fn file(name: &str) -> &'static [u8] {
    cases().into_iter().find(|c| c.name == name).unwrap_or_else(|| panic!("falta {name}")).file
}

#[test]
fn de_uno_en_uno_igual_que_de_una_vez() {
    let mut animated = 0;
    for case in cases().iter().filter(|c| c.name.starts_with("anim")) {
        let whole = decode(case.file).unwrap();
        let mut animation = Animation::new(case.file.into(), &Options::default()).unwrap();
        assert_eq!(animation.size(), (whole.image().width(), whole.image().height()));
        for _ in 0..2 {
            let mut frames = Vec::new();
            while let Some(frame) = animation.next_frame().unwrap() {
                frames.push(frame);
            }
            assert!(animation.next_frame().unwrap().is_none(), "sigue acabada");
            assert_eq!(frames.len(), whole.frames.len(), "{}", case.name);
            // La duración de una imagen fija es cero solo cuando ya se sabe que lo es.
            assert!(frames.iter().zip(&whole.frames).all(|(a, b)| a.image == b.image && a.area == b.area));
            assert_eq!(animation.plays(), whole.plays);
            animation.rewind();
        }
        animated += usize::from(whole.is_animated());
    }
    assert!(animated > 15);
}

#[test]
fn una_animacion_larga_se_corta_en_el_limite() {
    let data = file("anim-retirar1.gif");
    let whole = decode(data).unwrap();
    let frame = u64::from(whole.image().width()) * u64::from(whole.image().height());
    let options = Options { max_animation_pixels: frame * 2, ..Options::default() };
    let cut = decode_with(data, &options).unwrap();
    assert_eq!(cut.frames[..], whole.frames[..2]);
    assert!(whole.complete && !cut.complete);
    // El primero se da siempre: una imagen que no se puede animar se puede enseñar.
    assert_eq!(decode_with(data, &Options { max_animation_pixels: 1, ..options }).unwrap().frames.len(), 1);
}

#[test]
fn el_icono_se_elige_por_tamano() {
    let data = file("varios-tamanos.ico");
    let side = |icon_size| decode_with(data, &Options { icon_size, ..Options::default() }).unwrap().image().width();
    assert_eq!(side(None), 32);
    assert_eq!([1, 16, 17, 24, 30, 32, 64].map(|n| side(Some(n))), [16, 16, 24, 24, 32, 32, 32]);
    assert_eq!(decode(file("cursor.cur")).unwrap().hotspot, Some((3, 7)));
    assert_eq!(decode(data).unwrap().hotspot, None);
}

#[test]
fn lo_que_falta_queda_transparente() {
    let decoded = decode(file("cortado-0.6.png")).unwrap();
    assert!(!decoded.complete);
    let image = decoded.image();
    assert_eq!(image.pixel(0, 0).unwrap()[3], 255);
    assert_eq!(image.pixel(0, image.height() - 1), Some([0; 4]));
}
