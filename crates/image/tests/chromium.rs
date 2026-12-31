//! Contra lo que decodifica Chromium. Los casos los escribe `herramientas/image_casos.mjs`, que explica el formato del archivo.

mod comun;

use faro_base::Json;
use faro_compress::{crc32, zlib};
use faro_image::{Decoded, decode, dimensions};

use comun::{Case, cases};

/// Diferencias aceptadas, con su motivo.
const KNOWN: &[(&str, &str)] = &[
    ("cortado-entrelazado-0.2.png", "de los mismos datos, aquí sale una fila más"),
    ("rle8-sin-final.bmp", "Chromium no enseña la fila que quedó a medias"),
    ("desplazamiento-cero.bmp", "Chromium toma la cabecera por píxeles y sale descolocada"),
    ("medidas-falsas.ico", "Chromium cree al directorio; aquí manda la propia imagen"),
    ("cortado-0.5.jpg", "Chromium no enseña la última fila de bloques si no le siguen más datos; aquí sí"),
    ("cortado-0.99.jpg", "lo mismo"),
    ("sin-eoi.jpg", "lo mismo: por dos bytes que faltan, Chromium pierde las últimas dieciocho filas"),
    (
        "basura-en-un-tramo.jpg",
        "coeficientes disparatados: libjpeg-turbo tampoco da lo mismo con y sin instrucciones vectoriales",
    ),
    ("cortado-sin-perdidas-0.3.webp", "Chromium enseña un WebP a medias mientras llega, pero no si ya se ha acabado"),
    ("cortado-sin-perdidas-0.7.webp", "lo mismo"),
    ("cortado-0.7.webp", "lo mismo"),
    ("cortado-0.3.webp", "lo mismo: Chromium sabe lo que mide y no enseña nada; aquí es un error"),
];

fn premultiplied(decoded: &Decoded, frames: usize) -> Vec<u8> {
    let pixels = decoded.frames[..frames].iter().flat_map(|f| f.image.data().as_chunks::<4>().0);
    let scale = |v: u8, a: u8| ((u32::from(v) * u32::from(a) * 2 + 255) / 510) as u8;
    pixels.flat_map(|&[r, g, b, a]| [scale(r, a), scale(g, a), scale(b, a), a]).collect()
}

/// Lo que no coincide, o nada si todo está bien.
fn compare(case: &Case) -> Result<(), String> {
    let expected = &case.expected;
    let number = |key: &str| expected.get(key).and_then(Json::as_f64).map(|v| v as u32);
    let decoded = decode(case.file);
    let decoded = match (number("ancho"), decoded) {
        (None, Err(_)) => return Ok(()),
        (None, Ok(_)) => return Err("Chromium no la abre".into()),
        (Some(_), Err(e)) => return Err(format!("no se abre: {e}")),
        (Some(_), Ok(decoded)) => decoded,
    };
    let size = (decoded.image().width(), decoded.image().height());
    let wanted = (number("ancho").unwrap(), number("alto").unwrap());
    if size != wanted {
        return Err(format!("mide {size:?} y en Chromium {wanted:?}"));
    }
    if dimensions(case.file) != Ok(size) {
        return Err(format!("dimensions() dice {:?}", dimensions(case.file)));
    }
    let mut frames = 1;
    if let Some(durations) = expected.get("duraciones").and_then(Json::as_array) {
        frames = durations.len();
        if decoded.frames.len() != frames {
            return Err(format!("{} fotogramas y en Chromium {frames}", decoded.frames.len()));
        }
        if frames > 1 {
            let got: Vec<f64> = decoded.frames.iter().map(|f| f.duration.as_secs_f64() * 1000.0).collect();
            // Las muy cortas las alarga quien anima, no el decodificador al que se le pregunta aquí.
            let shown = |ms: f64| if ms <= 10.0 { 100.0 } else { ms };
            let wanted: Vec<f64> = durations.iter().filter_map(Json::as_f64).map(shown).collect();
            if got.iter().zip(&wanted).any(|(a, b)| (a - b).abs() >= 1.0) {
                return Err(format!("duraciones {got:?} y en Chromium {wanted:?}"));
            }
            if decoded.plays != number("vueltas") {
                return Err(format!("vueltas {:?} y en Chromium {:?}", decoded.plays, number("vueltas")));
            }
        }
    }
    let got = premultiplied(&decoded, frames);
    if let Some(sum) = number("crc") {
        return if crc32(&got) == sum { Ok(()) } else { Err("píxeles distintos".into()) };
    }
    let wanted = zlib::decompress(case.pixels, 1 << 26).unwrap();
    let tolerance = number("tolerancia").unwrap() as u8;
    match got.iter().zip(&wanted).position(|(&a, &b)| a.abs_diff(b) > tolerance) {
        None => Ok(()),
        Some(i) => Err(format!(
            "en el píxel {} hay {:?} y en Chromium {:?}",
            i / 4,
            &got[i & !3..][..4],
            &wanted[i & !3..][..4]
        )),
    }
}

#[test]
fn como_en_chromium() {
    let cases = cases();
    let (mut wrong, mut stale) = (Vec::new(), Vec::new());
    for case in &cases {
        let known = KNOWN.iter().find(|(name, _)| *name == case.name);
        match (compare(case), known) {
            (Err(e), None) => wrong.push(format!("{}: {e}", case.name)),
            (Ok(()), Some(_)) => stale.push(&case.name),
            _ => {}
        }
    }
    assert!(wrong.is_empty(), "{} de {} distintos:\n{}", wrong.len(), cases.len(), wrong.join("\n"));
    assert!(stale.is_empty(), "ya coinciden y siguen en la lista de diferencias: {stale:?}");
}
