//! Lo que comparten las pruebas con fuentes del equipo.
#![allow(dead_code)] // Cada archivo de pruebas usa una parte.

use std::path::Path;

use faro_base::Json;
use faro_font::{Family, FontContext, GenericFamily};

/// Lee un archivo de `tests/datos`.
pub fn data(name: &str) -> Json {
    let path = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/datos").join(name);
    let text = std::fs::read_to_string(&path).unwrap_or_else(|error| panic!("{}: {error}", path.display()));
    Json::parse(&text).unwrap_or_else(|error| panic!("{}: {error}", path.display()))
}

/// Las fuentes del equipo, o `None` con un aviso si no son las de macOS, que es donde se tomaron los datos.
pub fn system_fonts() -> Option<FontContext> {
    let fonts = FontContext::system();
    let missing =
        ["Times-Roman", "Helvetica", "Menlo-Regular", "PingFangSC-Regular", "AppleColorEmoji"].into_iter().find(
            |name| fonts.add_local(faro_font::FaceRule::new("comprobación"), name).map(|id| fonts.remove(id)).is_none(),
        );
    if let Some(name) = missing {
        eprintln!("prueba omitida: no está la fuente {name}, y los datos son de un macOS que la tiene");
        return None;
    }
    Some(fonts)
}

/// Una familia de CSS. Entre comillas nunca es genérica.
pub fn family(name: &str) -> Family {
    let generic = match name {
        "serif" => GenericFamily::Serif,
        "sans-serif" => GenericFamily::SansSerif,
        "monospace" => GenericFamily::Monospace,
        "cursive" => GenericFamily::Cursive,
        "fantasy" => GenericFamily::Fantasy,
        "system-ui" => GenericFamily::SystemUi,
        "math" => GenericFamily::Math,
        _ => return Family::Named(name.trim_matches('\'').into()),
    };
    Family::Generic(generic)
}

/// `Arial, 'Times New Roman'`.
pub fn families(list: &str) -> Vec<Family> {
    list.split(',').map(|name| family(name.trim())).collect()
}

/// El nombre con el que se comparan las fuentes. Las internas de Apple salen de un mismo archivo con muchos nombres
/// (`.SFNS-Regular_wdth_opsz…`, `.PingFangUIDisplaySC-Regular`), y cuál toca solo cambia el tamaño óptico, que se
/// comprueba midiendo.
pub fn font_name(name: &str) -> String {
    let name = name.split("_wght").next().unwrap_or(name);
    match name.strip_prefix('.') {
        Some(internal) => {
            internal.split(['-', '_']).next().unwrap_or(internal).replace("Display", "").replace("Text", "")
        }
        None => name.to_owned(),
    }
}

/// Los tramos de caracteres que tiene una fuente inventada de `harfbuzz-silabas.json`.
pub fn invented_ranges(font: &Json) -> Vec<(u32, u32)> {
    let end = |range: &Json, i: usize| range.as_array().and_then(|ends| ends[i].as_f64()).expect("carácter") as u32;
    let ranges = font.get("caracteres").and_then(Json::as_array).expect("caracteres");
    ranges.iter().map(|range| (end(range, 0), end(range, 1))).collect()
}

/// Una fuente inventada de `harfbuzz-silabas.json`. No tiene dibujos: el glifo 1 es su primer carácter, el 2 el segundo
/// y así todos, y detrás van los que solo salen de sus reglas.
pub fn invented_font(font: &Json) -> Vec<u8> {
    let words = |values: &[u16]| values.iter().flat_map(|v| v.to_be_bytes()).collect::<Vec<u8>>();
    let longs = |values: &[u32]| values.iter().flat_map(|v| v.to_be_bytes()).collect::<Vec<u8>>();
    let padded = |mut table: Vec<u8>, len: usize| {
        table.resize(len, 0);
        table
    };
    let glyph_count = font.get("glifos").and_then(Json::as_f64).expect("glifos") as usize;
    let mut groups = Vec::new();
    let mut glyph = 1;
    for (first, last) in invented_ranges(font) {
        groups.extend([first, last, glyph]);
        glyph += last - first + 1;
    }
    let count = groups.len() as u32 / 3;
    let digits = font.get("gsub").and_then(Json::as_str).expect("reglas");
    let byte = |i: usize| u8::from_str_radix(&digits[i..i + 2], 16).expect("dos cifras hexadecimales");
    let gsub: Vec<u8> = (0..digits.len()).step_by(2).map(byte).collect();
    let mut tables = vec![
        (b"cmap", [words(&[0, 1, 3, 10, 0, 12, 12, 0]), longs(&[16 + count * 12, 0, count]), longs(&groups)].concat()),
        (b"glyf", vec![0; 4]),
        // 1024 unidades por em, y desplazamientos de 32 bits en `loca`.
        (b"head", [padded(longs(&[0x10000, 0, 0, 0x5f0f_3cf5, 1024]), 50), words(&[1, 0])].concat()),
        (b"hhea", [padded(words(&[1, 0, 800, -200_i16 as u16]), 34), words(&[1])].concat()),
        (b"hmtx", padded(words(&[1000]), glyph_count * 2 + 2)),
        (b"loca", vec![0; glyph_count * 4 + 4]),
        (b"maxp", padded(words(&[1, 0, glyph_count as u16]), 32)),
    ];
    if !gsub.is_empty() {
        tables.insert(0, (b"GSUB", gsub));
    }

    let mut head = [longs(&[0x10000]), words(&[tables.len() as u16, 0, 0, 0])].concat();
    let start = head.len() + tables.len() * 16;
    let mut body = Vec::new();
    for (tag, table) in &tables {
        head.extend(*tag);
        head.extend(longs(&[0, (start + body.len()) as u32, table.len() as u32]));
        body.extend(table);
        body.resize(body.len().next_multiple_of(4), 0);
    }
    [head, body].concat()
}
