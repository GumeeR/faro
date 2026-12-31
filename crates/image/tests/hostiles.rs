//! Archivos cortados, dañados y sin sentido: ni pánicos, ni cuelgues, ni memoria sin límite.

mod comun;

use std::time::{Duration, Instant};

use comun::cases;
use faro_base::rng::{Rng, check};
use faro_image::{Error, Options, decode_with, dimensions};

/// Con un cuarto de megapíxel, lo peor que puede hacer un archivo es pequeño.
const SMALL: Options = Options { max_pixels: 250_000, max_animation_pixels: 500_000, icon_size: None };

/// Decodifica y comprueba lo que se promete de cualquier resultado.
fn examine(name: &str, data: &[u8]) {
    let start = Instant::now();
    if let Ok(decoded) = decode_with(data, &SMALL) {
        let (width, height) = (decoded.image().width(), decoded.image().height());
        assert!(u64::from(width) * u64::from(height) <= SMALL.max_pixels, "{name}");
        let total = decoded.frames.len() as u64 * u64::from(width) * u64::from(height);
        assert!(total <= SMALL.max_animation_pixels, "{name}: {total} píxeles");
        for frame in &decoded.frames {
            assert_eq!((frame.image.width(), frame.image.height()), (width, height), "{name}");
            let area = frame.area;
            assert!(area.x + area.width <= width && area.y + area.height <= height, "{name}: {area:?}");
        }
    }
    let _ = dimensions(data);
    assert!(start.elapsed() < Duration::from_secs(5), "{name} tarda {:?}", start.elapsed());
}

#[test]
fn cortados_en_cualquier_byte() {
    for case in cases() {
        // Todos los cortes de los pequeños y una muestra de los de los grandes.
        let step = (case.file.len() / 300).max(1);
        let whole = dimensions(case.file);
        for cut in (0..case.file.len()).step_by(step) {
            let piece = &case.file[..cut];
            examine(&format!("{} cortado en {cut}", case.name), piece);
            // Las medidas no cambian a medida que llega el archivo, salvo las de un GIF que las declara mal y las de un icono, que
            // dependen de qué imágenes de la lista hayan llegado.
            let fixed = !case.name.ends_with(".ico") && !case.name.contains("primero-mayor");
            if fixed && let (Ok(early), Ok(size)) = (dimensions(piece), &whole) {
                let turned = (early.1, early.0);
                assert!(early == *size || (case.name.contains("exif") && turned == *size), "{} en {cut}", case.name);
            }
        }
    }
}

fn mutate(rng: &mut Rng, data: &mut Vec<u8>) {
    for _ in 0..1 + rng.below(6) {
        if data.is_empty() {
            return;
        }
        // La mitad de las veces en la cabecera, que es donde están las medidas y las longitudes.
        let reach = if rng.chance(0.5) { data.len().min(80) } else { data.len() };
        let at = rng.below(reach);
        match rng.below(6) {
            0 => data[at] ^= 1 << rng.below(8),
            1 => data[at] = *rng.pick(&[0, 1, 0x7f, 0x80, 0xff]),
            2 => data[at] = rng.below(256) as u8,
            3 => data.truncate(at),
            4 => {
                let end = (at + 1 + rng.below(20)).min(data.len());
                data.drain(at..end);
            }
            _ => {
                let end = (at + 1 + rng.below(40)).min(data.len());
                let piece = data[at..end].to_vec();
                let to = rng.below(data.len());
                data.splice(to..to, piece);
            }
        }
    }
}

/// Las sumas de comprobación de PNG pararían casi todos los daños: se vuelven a calcular para que lleguen adentro.
fn repair_checksums(data: &mut [u8]) {
    let mut at = 8;
    while let Some(head) = data.get(at..at + 8) {
        let len = u32::from_be_bytes([head[0], head[1], head[2], head[3]]) as usize;
        let Some(end) = at.checked_add(8 + len).filter(|end| end + 4 <= data.len()) else { return };
        let sum = faro_compress::crc32(&data[at + 4..end]);
        data[end..end + 4].copy_from_slice(&sum.to_be_bytes());
        at = end + 4;
    }
}

#[test]
fn danados_al_azar() {
    let cases = cases();
    check("mutaciones", 40_000, |rng| {
        let case = rng.pick(&cases);
        let mut data = case.file.to_vec();
        mutate(rng, &mut data);
        if case.name.ends_with(".png") && rng.chance(0.8) {
            repair_checksums(&mut data);
        }
        examine(&case.name, &data);
    });
}

#[test]
fn basura_con_buena_cabecera() {
    let starts: [&[u8]; 9] = [
        b"\x89PNG\r\n\x1a\n\0\0\0\x0dIHDR\0\0\0\x40\0\0\0\x40\x08\x06\0\0\0",
        b"\xff\xd8\xff\xc0\0\x0b\x08\0\x40\0\x40\x01\x01\x11\0",
        b"GIF89a\x40\0\x40\0\xf7\0\0",
        b"RIFF\xff\xff\0\0WEBPVP8L\xff\x7f\0\0\x2f\x3f\xc0\x0f\0",
        b"RIFF\xff\xff\0\0WEBPVP8 \xff\x7f\0\0\x10\x20\0\x9d\x01\x2a\x40\0\x40\0",
        b"BM\0\0\0\0\0\0\0\0\x36\0\0\0\x28\0\0\0\x40\0\0\0\x40\0\0\0\x01\0\x08\0\x01\0\0\0",
        b"\0\0\x01\0\x02\0\x10\x10\0\0\x01\0\x20\0\0\x10\0\0\x26\0\0\0",
        b"\0\0\x02\0\xff\xff",
        b"",
    ];
    check("basura", 40_000, |rng| {
        let mut data = rng.pick(&starts).to_vec();
        let len = rng.below(600);
        data.extend(rng.bytes(len));
        examine("basura", &data);
    });
}

/// Unos pocos bytes que declaran la imagen más grande posible.
#[test]
fn las_medidas_se_comprueban_antes_de_reservar() {
    let png =
        b"\x89PNG\r\n\x1a\n\0\0\0\x0dIHDR\x7f\xff\xff\xff\x7f\xff\xff\xff\x10\x06\0\0\0\0\0\0\0\0\0\0\x02IDAT\x78\x9c";
    let gif = b"GIF89a\xff\xff\xff\xff\x80\0\0\0\0\0\xff\xff\xff,\0\0\0\0\xff\xff\xff\xff\0\x02\x02\x4c\x01\0;";
    let bmp = b"BM\0\0\0\0\0\0\0\0\x36\0\0\0\x28\0\0\0\xff\xff\xff\x7f\xff\xff\xff\x7f\x01\0\x18\0\0\0\0\0";
    let jpeg = b"\xff\xd8\xff\xc2\0\x11\x08\xff\xff\xff\xff\x03\x01\x44\0\x02\x11\0\x03\x11\0";
    let webp = b"RIFF\x1a\0\0\0WEBPVP8L\x0d\0\0\0\x2f\xff\xff\xff\x0f\0\x88\x88\x08\0\0\0\0\0";
    for data in [&png[..], gif, bmp, jpeg, webp] {
        let options = Options { max_pixels: 1_000_000, ..SMALL };
        match decode_with(data, &options) {
            Err(Error::TooLarge { .. } | Error::Truncated | Error::Invalid(_)) => {}
            other => panic!("{:?}: {other:?}", String::from_utf8_lossy(&data[..6])),
        }
    }
}

fn png_chunk(kind: &[u8; 4], data: &[u8]) -> Vec<u8> {
    let body = [kind, data].concat();
    [&(data.len() as u32).to_be_bytes()[..], &body, &faro_compress::crc32(&body).to_be_bytes()].concat()
}

/// Un PNG gris de 1×1 con unos trozos de más delante de los píxeles.
fn tiny_png(extra: &[u8]) -> Vec<u8> {
    let pixels = faro_compress::zlib::compress(&[0, 77], Default::default());
    let header = png_chunk(b"IHDR", &[0, 0, 0, 1, 0, 0, 0, 1, 8, 0, 0, 0, 0]);
    let end = [png_chunk(b"IDAT", &pixels), png_chunk(b"IEND", &[])].concat();
    [b"\x89PNG\r\n\x1a\n", &header[..], extra, &end].concat()
}

/// Un icono con todas las entradas que caben, y todas la misma imagen larga: mirarla entera por cada una costaría horas.
#[test]
fn miles_de_iconos_con_los_mismos_datos() {
    let png = tiny_png(&png_chunk(b"eXIf", &vec![0; 2_000_000]));
    let mut icon = vec![0, 0, 1, 0, 0xff, 0xff];
    for _ in 0..0xffff {
        icon.extend([0, 0, 0, 0, 1, 0, 32, 0]);
        icon.extend((png.len() as u32).to_le_bytes());
        icon.extend((6 + 16 * 0xffffu32).to_le_bytes());
    }
    icon.extend(&png);
    examine("icono repetido", &icon);
    assert_eq!(dimensions(&icon), Ok((1, 1)));
    assert_eq!(decode_with(&icon, &SMALL).unwrap().image().pixel(0, 0), Some([77, 77, 77, 255]));
}

/// Cada perfil de color puede inflarse hasta cuatro megas, y preparar una conversión cuesta milésimas: solo se mira el primero.
#[test]
fn miles_de_perfiles_de_color() {
    let bomb = [b"x\0\0", &faro_compress::zlib::compress(&vec![0; 4 << 20], Default::default())[..]].concat();
    let png = tiny_png(&png_chunk(b"iCCP", &bomb).repeat(4000));
    examine("perfiles de PNG", &png);
    assert!(decode_with(&png, &SMALL).unwrap().complete);
}

/// Una pasada secuencial recorre la imagen entera y no hace falta más que una por componente.
#[test]
fn un_jpeg_secuencial_no_se_recorre_sin_fin() {
    let file = cases().into_iter().find(|c| c.name.ends_with("jpg") && c.file.windows(2).any(|w| w == [0xff, 0xc0]));
    let file = file.expect("hay un JPEG secuencial").file;
    let scan = file.windows(2).position(|w| w == [0xff, 0xda]).unwrap();
    let (head, body) = file[..file.len() - 2].split_at(scan);
    let whole = decode_with(file, &SMALL).unwrap();
    let with_scans = |n: usize| decode_with(&[head, &body.repeat(n), b"\xff\xd9"].concat(), &SMALL).unwrap();
    assert_eq!(with_scans(2), whole);
    let repeated = with_scans(100);
    assert_eq!((repeated.image(), repeated.complete), (whole.image(), false));
}
