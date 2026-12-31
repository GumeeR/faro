//! El codificador PNG: lo que escribe se lee igual, ocupa poco y es reproducible.

use faro_base::Image;
use faro_base::rng::{Rng, check};
use faro_compress::deflate::Level;
use faro_image::{Animation, Error, Format, Options, decode, decode_with, png};

fn random_image(rng: &mut Rng) -> Image {
    let (width, height) = (1 + rng.below(40) as u32, 1 + rng.below(30) as u32);
    let colors = *rng.pick(&[1, 2, 3, 4, 5, 16, 17, 255, 256, 257, 5000]);
    let (gray, opaque) = (rng.chance(0.3), rng.chance(0.5));
    let palette: Vec<[u8; 4]> = (0..colors)
        .map(|_| {
            let [r, g, b, a] = [0; 4].map(|_: u8| rng.below(256) as u8);
            let a = if opaque { 255 } else { a };
            if gray { [r, r, r, a] } else { [r, g, b, a] }
        })
        .collect();
    let pixels = (0..width * height).flat_map(|_| *rng.pick(&palette)).collect();
    Image::from_rgba(width, height, pixels).unwrap()
}

#[test]
fn ida_y_vuelta_exacta() {
    check("PNG", 600, |rng| {
        let image = random_image(rng);
        let level = *rng.pick(&[Level::Store, Level::Fast, Level::Default, Level::Best]);
        let bytes = png::encode_with(&image, level);
        let decoded = decode(&bytes).unwrap();
        assert!(*decoded.image() == image, "{image:?}");
        assert!(decoded.complete);
        assert_eq!(bytes, png::encode_with(&image, level), "siempre el mismo archivo");
    });
}

#[test]
fn elige_el_tipo_de_color_mas_pequeno() {
    let paint = |f: &dyn Fn(u32) -> [u8; 4]| Image::from_rgba(64, 64, (0..4096).flat_map(f).collect()).unwrap();
    // Tipo de color y bits, en los bytes 24 y 25.
    let kind = |image: &Image| <[u8; 2]>::try_from(&png::encode(image)[24..26]).unwrap();
    assert_eq!(kind(&paint(&|i| if i % 7 == 0 { [0; 4] } else { [9, 8, 7, 255] })), [1, 3]);
    assert_eq!(kind(&paint(&|i| [i as u8 % 16, 0, 0, 255])), [4, 3]);
    assert_eq!(kind(&paint(&|i| [i as u8; 4].map(|v| v | 1))), [8, 3]);
    assert_eq!(kind(&paint(&|i| [i as u8, i as u8, i as u8, 255])), [8, 0]);
    assert_eq!(kind(&paint(&|i| [i as u8, i as u8, i as u8, (i >> 8) as u8])), [8, 4]);
    assert_eq!(kind(&paint(&|i| [i as u8, (i >> 8) as u8, 0, 255])), [8, 2]);
    assert_eq!(kind(&paint(&|i| [i as u8, (i >> 8) as u8, 0, i as u8])), [8, 6]);
    // Un degradado de 4096 colores: sin filtros ocuparía más de diez veces esto.
    let gradient = paint(&|i| [(i % 64 * 4) as u8, (i / 64 * 4) as u8, 128, 255]);
    assert!(png::encode(&gradient).len() < 500, "{}", png::encode(&gradient).len());
}

#[test]
fn formatos_y_limites() {
    let image = Image::new(100, 100);
    let bytes = png::encode(&image);
    assert_eq!(Format::detect(&bytes), Some(Format::Png));
    assert_eq!(decode(b"<svg xmlns='http://www.w3.org/2000/svg'/>"), Err(Error::UnknownFormat));
    let tight = Options { max_pixels: 9999, ..Options::default() };
    assert_eq!(decode_with(&bytes, &tight), Err(Error::TooLarge { width: 100, height: 100 }));
    let exact = Options { max_pixels: 10_000, ..Options::default() };
    assert!(decode_with(&bytes, &exact).is_ok());
    assert!(matches!(Animation::new(b"BM"[..].into(), &exact), Err(Error::Unsupported(_))));
}
