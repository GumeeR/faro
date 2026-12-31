//! Lo que comparten las pruebas que repiten las escenas de Chromium.

mod contexto;

use std::path::Path;

use faro_base::{Image, Json};
use faro_gfx::Surface;

pub use contexto::Context;

/// Una escena con lo que dibujó Chromium.
pub struct Scene {
    pub name: String,
    pub width: u32,
    pub height: u32,
    pub ops: Vec<Json>,
    /// A su tamaño, con la diferencia admitida: media y máxima.
    pub plain: Reference,
    /// Dibujada 16 veces más grande y promediada: el área exacta, salvo un par de niveles.
    pub fine: Option<Reference>,
}

pub struct Reference {
    pub image: Image,
    pub mean: f64,
    pub max: f64,
}

/// Todas las imágenes y escenas de `tests/datos`.
pub struct Scenes {
    pub images: Vec<(String, Image)>,
    pub all: Vec<Scene>,
}

fn number(json: &Json) -> f64 {
    json.as_f64().unwrap_or_else(|| panic!("no es un número: {json}"))
}

fn field<'a>(json: &'a Json, key: &str) -> &'a Json {
    json.get(key).unwrap_or_else(|| panic!("falta «{key}»"))
}

pub fn load() -> Scenes {
    let folder = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/datos");
    let text = std::fs::read_to_string(folder.join("escenas.json")).expect("no se puede leer escenas.json");
    let pixels = std::fs::read(folder.join("escenas.bin")).expect("no se puede leer escenas.bin");
    let json = Json::parse(&text).expect("escenas.json no es JSON");

    let images = field(&json, "imagenes").as_object().unwrap().iter().map(|(name, image)| {
        let hex = field(image, "hex").as_str().unwrap();
        let data = (0..hex.len() / 2).map(|i| u8::from_str_radix(&hex[2 * i..2 * i + 2], 16).unwrap()).collect();
        let (w, h) = (number(field(image, "w")) as u32, number(field(image, "h")) as u32);
        (name.clone(), Image::from_rgba(w, h, data).expect("imagen incompleta"))
    });

    let mut at = 0;
    let mut take = |json: &Json, w: u32, h: u32| {
        let len = number(json) as usize;
        at += len;
        Image::from_rgba(w, h, decode(&pixels[at - len..at])).expect("faltan píxeles")
    };
    let all = field(&json, "escenas").as_array().unwrap().iter().map(|e| {
        let (width, height) = (number(field(e, "w")) as u32, number(field(e, "h")) as u32);
        let bytes = field(e, "bytes").as_array().unwrap();
        let (mean, max) = (number(field(e, "media")), number(field(e, "max")));
        Scene {
            name: field(e, "nombre").as_str().unwrap().to_owned(),
            width,
            height,
            ops: field(e, "ops").as_array().unwrap().to_vec(),
            plain: Reference { image: take(&bytes[0], width, height), mean, max },
            fine: e.get("fina").and_then(Json::as_array).map(|limits| Reference {
                image: take(&bytes[1], width, height),
                mean: number(&limits[0]),
                max: number(&limits[1]),
            }),
        }
    });
    Scenes { images: images.collect(), all: all.collect() }
}

/// Deshace las instrucciones de QOI (qoiformat.org).
fn decode(data: &[u8]) -> Vec<u8> {
    let (mut out, mut table, mut p) = (Vec::new(), [[0u8; 4]; 64], [0, 0, 0, 255u8]);
    let mut i = 0;
    while i < data.len() {
        let op = data[i];
        i += 1;
        let mut times = 1;
        match op {
            0xfe => {
                p[..3].copy_from_slice(&data[i..i + 3]);
                i += 3;
            }
            0xff => {
                p.copy_from_slice(&data[i..i + 4]);
                i += 4;
            }
            _ if op >> 6 == 0 => p = table[op as usize],
            _ if op >> 6 == 1 => {
                let delta = |shift: u8| (op >> shift & 3).wrapping_sub(2);
                p = [p[0].wrapping_add(delta(4)), p[1].wrapping_add(delta(2)), p[2].wrapping_add(delta(0)), p[3]];
            }
            _ if op >> 6 == 2 => {
                let green = (op & 63).wrapping_sub(32);
                let (red, blue) = ((data[i] >> 4).wrapping_sub(8), (data[i] & 15).wrapping_sub(8));
                i += 1;
                p[0] = p[0].wrapping_add(green).wrapping_add(red);
                p[1] = p[1].wrapping_add(green);
                p[2] = p[2].wrapping_add(green).wrapping_add(blue);
            }
            _ => times = (op & 63) + 1,
        }
        let hash = p[0] as usize * 3 + p[1] as usize * 5 + p[2] as usize * 7 + p[3] as usize * 11;
        table[hash % 64] = p;
        (0..times).for_each(|_| out.extend(p));
    }
    out
}

/// Diferencia media y máxima entre dos dibujos, en niveles de 255 y con el color premultiplicado: el color de un píxel casi
/// transparente apenas se ve.
pub fn difference(got: &Surface, expected: &Image) -> (f64, f64) {
    let expected = Surface::from_image(expected);
    let pairs = got.bytes().iter().zip(expected.bytes());
    let (mut sum, mut max) = (0.0, 0.0f64);
    for (a, b) in pairs {
        let d = f64::from(a.abs_diff(*b));
        sum += d;
        max = max.max(d);
    }
    (sum / got.bytes().len().max(1) as f64, max)
}
