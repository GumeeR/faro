//! Los decodificadores frente al `TextDecoder` de Chromium: ver `herramientas/html_decodificadores.mjs`.

use faro_base::Json;
use faro_html::encoding::{Decoder, Encoding, PageDecoder, decode_page};

fn data() -> Json {
    Json::parse(include_str!("datos/codificaciones.json")).expect("JSON válido")
}

fn rows(data: &Json, key: &str) -> Vec<Vec<Json>> {
    let rows = data.get(key).and_then(Json::as_array).expect("lista");
    rows.iter().map(|row| row.as_array().expect("fila").to_vec()).collect()
}

fn text(value: &Json) -> &str {
    value.as_str().expect("texto")
}

fn from_hex(hex: &str) -> Vec<u8> {
    (0..hex.len()).step_by(2).map(|i| u8::from_str_radix(&hex[i..i + 2], 16).expect("hexadecimal")).collect()
}

#[test]
fn las_etiquetas_son_las_de_chromium() {
    for row in rows(&data(), "etiquetas") {
        let found = Encoding::for_label(text(&row[0])).expect("todas valen");
        // `TextDecoder` no admite las retiradas, y da los nombres en minúsculas.
        let expected = row[1].as_str().unwrap_or("replacement");
        assert_eq!(found.name().to_ascii_lowercase(), expected, "{}", text(&row[0]));
        assert_eq!(Encoding::for_label(&found.name().to_ascii_uppercase()), Some(found));
    }
}

#[test]
fn todas_las_parejas_de_bytes() {
    for row in rows(&data(), "parejas") {
        let encoding = Encoding::for_label(text(&row[0])).expect("conocida");
        let mut bytes = from_hex(text(&row[1]));
        let start = bytes.len();
        bytes.extend([0, 0]);
        let mut hash = 0x811c_9dc5_u32;
        for pair in 0..=0xffff_u16 {
            if encoding == Encoding::Iso2022Jp && pair >> 8 == 0x1b {
                continue;
            }
            bytes[start..].copy_from_slice(&pair.to_be_bytes());
            for byte in encoding.decode(&bytes).bytes().chain(*b"\n") {
                hash = (hash ^ u32::from(byte)).wrapping_mul(0x0100_0193);
            }
        }
        assert_eq!(Some(f64::from(hash)), row[2].as_f64(), "{encoding} detrás de «{}»", text(&row[1]));
    }
}

#[test]
fn bytes_al_azar_enteros_y_partidos_por_cualquier_sitio() {
    for row in rows(&data(), "casos") {
        let (encoding, bytes) = (Encoding::for_label(text(&row[0])).expect("conocida"), from_hex(text(&row[1])));
        let expected = text(&row[2]);
        assert_eq!(encoding.decode(&bytes), expected, "{encoding} {}", text(&row[1]));
        for size in 1..=4 {
            let mut decoder = Decoder::new(encoding);
            let mut out: String = bytes.chunks(size).map(|chunk| decoder.decode(chunk, false)).collect();
            out.push_str(&decoder.decode(&[], true));
            assert_eq!(out, expected, "{encoding} {} de {size} en {size}", text(&row[1]));
        }
    }
}

#[test]
fn las_secuencias_de_escape_de_iso_2022_jp() {
    // Según el algoritmo de la norma, que Chromium no sigue al pie de la letra: lo que hay detrás de un ESC malo se vuelve a leer.
    for (bytes, expected) in [
        (&b"\x1b$\x80"[..], "\u{fffd}$\u{fffd}"),
        (b"\x1b$A", "\u{fffd}$A"),
        (b"\x1b", "\u{fffd}"),
        (b"\x1b$B\x1b$", "\u{fffd}\u{fffd}"),
        (b"\x1b(I\x1b(", "\u{fffd}ｨ"),
        // Dos cambios de modo seguidos son un error, pero el segundo vale.
        (b"\x1b$B\x1b(BA", "\u{fffd}A"),
        (b"\x1b$B$\x1b(BA", "\u{fffd}A"),
        (b"\x1b(J\\~\x1b(B\\~", "¥‾\\~"),
        (b"\x1b$BF|K\\\x1b(B!", "日本!"),
    ] {
        assert_eq!(Encoding::Iso2022Jp.decode(bytes), expected, "{}", bytes.escape_ascii());
    }
}

#[test]
fn las_retiradas_dan_un_solo_caracter() {
    let mut decoder = Decoder::new(Encoding::for_label("ISO-2022-KR").expect("conocida"));
    let out: Vec<String> = [&b""[..], b"<p>", b"x"].iter().map(|bytes| decoder.decode(bytes, false)).collect();
    assert_eq!(out, ["", "\u{fffd}", ""]);
    assert_eq!(Encoding::Replacement.decode(b""), "");
}

#[test]
fn una_pagina_partida_da_lo_mismo_que_entera() {
    let mut page =
        b"<!DOCTYPE html><script>'<meta charset=big5>'</script><!--<meta charset=big5>--><meta charset=x>".to_vec();
    page.extend(b"<meta http-equiv=content-type content='text/html; charset=windows-1251'><title>\xcf\xf0\xe8</title>");
    let whole = decode_page(&page, None);
    assert_eq!(whole.1, Encoding::Windows1251);
    assert!(whole.0.ends_with("<title>При</title>"));
    for size in [1, 2, 7, 50] {
        let mut decoder = PageDecoder::new(None);
        let mut out: String = page.chunks(size).map(|chunk| decoder.push(chunk)).collect();
        out.push_str(&decoder.finish());
        assert_eq!((out, decoder.encoding()), whole);
    }
}

#[test]
fn la_codificacion_de_una_pagina_es_la_que_elige_chromium() {
    let rows = Json::parse(include_str!("datos/charset.json")).expect("JSON válido");
    let mut wrong = Vec::new();
    for row in rows.as_array().expect("lista") {
        let row = row.as_array().expect("fila");
        let bytes = from_hex(text(&row[0]));
        let http = row[1].as_str().and_then(Encoding::for_label);
        let found = decode_page(&bytes, http).1.name();
        if found != text(&row[2]) {
            let start: String = bytes[..bytes.len().min(120)].escape_ascii().to_string();
            wrong.push(format!(
                "{start} ({} bytes, {:?}): Chromium {}, Faro {found}",
                bytes.len(),
                row[1].as_str(),
                text(&row[2])
            ));
        }
    }
    assert!(wrong.is_empty(), "{} distintas\n{}", wrong.len(), wrong.join("\n"));
}
