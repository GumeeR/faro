//! Contra el zlib y el Brotli que lleva Node. Los casos los escribe `herramientas/compress_casos.mjs`.

use faro_compress::{Decoder, Error, Format, crc32, decompress};

struct Case {
    format: Format,
    data: &'static [u8],
    /// Longitud y CRC-32 de la salida, o `None` si Node rechaza los datos.
    expected: Option<(usize, u32)>,
}

fn cases() -> Vec<Case> {
    let mut rest: &'static [u8] = include_bytes!("datos/casos.bin");
    let mut cases = Vec::new();
    while let Some((head, tail)) = rest.split_first_chunk::<13>() {
        let number = |i: usize| u32::from_le_bytes(head[i..i + 4].try_into().unwrap());
        let format = [Format::Deflate, Format::Zlib, Format::Gzip, Format::Brotli][usize::from(head[0])];
        let (data, after) = tail.split_at(number(1) as usize);
        let expected = (number(5) != u32::MAX).then(|| (number(5) as usize, number(9)));
        cases.push(Case { format, data, expected });
        rest = after;
    }
    assert!(cases.len() > 1000);
    cases
}

/// Diferencias aceptadas con Node, por contenido: basura detrás de un gzip completo. Node la rechaza; `gzip` y los navegadores la ignoran,
/// y hay servidores que la mandan.
fn is_known_difference(case: &Case) -> bool {
    case.format == Format::Gzip && case.data.ends_with(b"basura")
}

/// Descomprime en trozos de los tamaños que diga `sizes`, que se repiten.
fn in_pieces(format: Format, mut data: &[u8], sizes: &[usize]) -> (Vec<u8>, Result<(), Error>) {
    let mut decoder = Decoder::new(format, 1 << 24);
    let mut out = Vec::new();
    for &size in sizes.iter().cycle() {
        if data.is_empty() {
            break;
        }
        let (piece, rest) = data.split_at(size.min(data.len()));
        if let Err(e) = decoder.push(piece, &mut out) {
            return (out, Err(e));
        }
        data = rest;
    }
    let end = decoder.finish();
    (out, end)
}

#[test]
fn coincide_con_node_de_una_vez_y_a_trozos() {
    let mut wrong = Vec::new();
    for (i, case) in cases().iter().enumerate() {
        let whole = decompress(case.format, case.data, 1 << 24);
        let got = whole.as_ref().ok().map(|out| (out.len(), crc32(out)));
        if got != case.expected && !is_known_difference(case) {
            wrong.push(format!(
                "{i} ({:?}, {} bytes): {got:?} {:?}, Node {:?}",
                case.format,
                case.data.len(),
                whole.as_ref().err(),
                case.expected
            ));
            continue;
        }
        for sizes in [&[1][..], &[7, 1, 64, 3], &[1000]] {
            let (out, end) = in_pieces(case.format, case.data, sizes);
            match &whole {
                Ok(whole) => assert!(end.is_ok() && out == *whole, "caso {i}, trozos de {sizes:?}: {end:?}"),
                Err(e) => assert_eq!(end, Err(*e), "caso {i}, trozos de {sizes:?}"),
            }
        }
    }
    assert!(wrong.is_empty(), "{} casos distintos de Node:\n{}", wrong.len(), wrong.join("\n"));
}

/// Cortado en cualquier byte, un flujo da el principio correcto de la salida y dice que falta el resto.
#[test]
fn truncado_en_cada_byte() {
    for (i, case) in cases().iter().enumerate().filter(|(_, c)| c.expected.is_some() && c.data.len() < 700) {
        let whole = decompress(case.format, case.data, 1 << 24).unwrap();
        let mut decoder = Decoder::new(case.format, 1 << 24);
        let mut so_far = Vec::new();
        for cut in 0..case.data.len() {
            let ended = decoder.finish();
            if ended.is_ok() {
                // Ya ha terminado: lo que queda es otro miembro de gzip o sobra.
                assert!(case.format == Format::Gzip || so_far == whole, "caso {i} acaba en {cut} con otra salida");
            } else if cut % 5 == 0 || case.data.len() < 100 {
                assert_eq!(ended, Err(Error::Truncated), "caso {i} cortado en {cut}");
                assert_eq!(decompress(case.format, &case.data[..cut], 1 << 24), Err(Error::Truncated));
            }
            assert!(whole.starts_with(&so_far));
            decoder.push(&case.data[cut..=cut], &mut so_far).unwrap();
        }
        assert_eq!(so_far, whole);
    }
}
