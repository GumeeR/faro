//! Entradas al azar: ida y vuelta, basura, límites y daños.

use faro_base::rng::{Rng, check};
use faro_compress::deflate::Level;
use faro_compress::{Decoder, Encoder, Error, Format, decompress, deflate, gzip, inflate, zlib};

const FORMATS: [Format; 5] = [Format::Deflate, Format::Zlib, Format::Gzip, Format::Brotli, Format::HttpDeflate];

/// Datos con repeticiones a todas las distancias, tramos de azar y tramos de un solo byte.
fn sample(rng: &mut Rng, max: usize) -> Vec<u8> {
    let len = rng.below(max + 1);
    let mut data = Vec::with_capacity(len);
    let letters = 1 + rng.below(255);
    while data.len() < len {
        let scale = rng.below(12);
        let n = (1 + rng.below(1 << scale)).min(len - data.len());
        match rng.below(4) {
            0 => data.extend(rng.bytes(n)),
            1 if !data.is_empty() => {
                let from = data.len() - 1 - rng.below(data.len());
                (0..n).for_each(|i| data.push(data[from + i]));
            }
            2 => data.extend(std::iter::repeat_n(rng.below(256) as u8, n)),
            _ => data.extend((0..n).map(|_| rng.below(letters) as u8)),
        }
    }
    data
}

#[test]
fn ida_y_vuelta() {
    check("deflate e inflate", 300, |rng| {
        let max = if rng.chance(0.1) { 300_000 } else { 5000 };
        let data = sample(rng, max);
        for level in [Level::Store, Level::Fast, Level::Default, Level::Best] {
            let packed = deflate::compress(&data, level);
            assert!(packed.len() <= data.len() + 5 * data.len().div_ceil(65535).max(1) + 1, "nunca crece");
            assert!(inflate::decompress(&packed, data.len() as u64).unwrap() == data, "{level:?}");
        }
        assert!(gzip::decompress(&gzip::compress(&data, Level::Fast), 1 << 20).unwrap() == data);
        let packed = zlib::compress(&data, Level::Default);
        assert!(zlib::decompress(&packed, 1 << 20).unwrap() == data);
        assert!(decompress(Format::HttpDeflate, &packed, 1 << 20).unwrap() == data);
        assert!(decompress(Format::HttpDeflate, &packed[2..packed.len() - 4], 1 << 20).unwrap() == data);
    });
}

#[test]
fn a_trozos_con_la_ventana_deslizandose() {
    check("trozos", 40, |rng| {
        let data = sample(rng, 400_000);
        let packed = gzip::compress(&data, Level::Default);
        let (mut decoder, mut out, mut rest) = (Decoder::new(Format::Gzip, 1 << 20), Vec::new(), &packed[..]);
        while !rest.is_empty() {
            let (piece, after) = rest.split_at((1 + rng.below(3000)).min(rest.len()));
            decoder.push(piece, &mut out).unwrap();
            rest = after;
        }
        decoder.finish().unwrap();
        assert!(out == data);
        assert_eq!(decoder.produced(), data.len() as u64);
    });
}

#[test]
fn la_basura_no_rompe_nada() {
    check("basura", 4000, |rng| {
        let len = rng.below(400);
        let mut data = rng.bytes(len);
        // Con la cabecera buena se llega más adentro.
        match rng.below(4) {
            0 => data.splice(..0, [0x78, 0x9c]).for_each(drop),
            1 => data.splice(..0, [0x1f, 0x8b, 8, 0, 0, 0, 0, 0, 0, 3]).for_each(drop),
            _ => {}
        }
        for format in FORMATS {
            let whole = decompress(format, &data, 100_000);
            let (mut decoder, mut out) = (Decoder::new(format, 100_000), Vec::new());
            let pieces = data.chunks(1 + rng.below(50)).try_for_each(|c| decoder.push(c, &mut out));
            let end = pieces.and_then(|()| decoder.finish());
            assert!(out.len() <= 100_000);
            match whole {
                Ok(whole) => assert!(end.is_ok() && whole == out),
                Err(e) => assert_eq!(end, Err(e), "{format:?}"),
            }
        }
    });
}

#[test]
fn el_limite_se_respeta_al_byte() {
    let data = vec![b'x'; 100_000];
    for packed in [gzip::compress(&data, Level::Default), gzip::compress(&data, Level::Store)] {
        assert_eq!(decompress(Format::Gzip, &packed, 100_000).unwrap(), data);
        for limit in [0, 1, 1023, 99_999] {
            let error = Err(Error::TooLarge { limit });
            assert_eq!(decompress(Format::Gzip, &packed, limit), error);
            let (mut decoder, mut out) = (Decoder::new(Format::Gzip, limit), Vec::new());
            assert_eq!(decoder.push(&packed, &mut out), Err(Error::TooLarge { limit }));
            assert_eq!(out.len() as u64, limit, "se entrega todo lo permitido");
            assert_eq!(decoder.push(&[0], &mut out), Err(Error::TooLarge { limit }), "el error se queda");
        }
    }
    // Un gzip que se infla mil veces no reserva más que el límite.
    let bomb = gzip::compress(&vec![0; 20_000_000], Level::Best);
    assert!(bomb.len() < 25_000);
    assert_eq!(decompress(Format::Gzip, &bomb, 1000), Err(Error::TooLarge { limit: 1000 }));
}

/// Sin tope en el total, una bomba se entrega en trozos pequeños y se para en cuanto quien recibe se cansa.
#[test]
fn una_bomba_sin_limite_se_entrega_a_trozos() {
    let zeros = gzip::compress(&vec![0; 20_000_000], Level::Best);
    let brotli = brotli_bomb();
    for (format, bomb, whole) in [(Format::Gzip, &zeros, 20_000_000), (Format::Brotli, &brotli, 1 << 24)] {
        let mut decoder = Decoder::new(format, u64::MAX);
        let (mut total, mut largest) = (0, 0);
        decoder
            .push_with(bomb, &mut |piece| {
                assert!(!piece.is_empty());
                (total, largest) = (total + piece.len(), largest.max(piece.len()));
                true
            })
            .unwrap();
        assert_eq!((total, decoder.finish()), (whole, Ok(())), "{format:?}");
        assert!(largest <= 64 * 1024, "{format:?}: un trozo de {largest}");

        let (mut decoder, mut calls) = (Decoder::new(format, u64::MAX), 0);
        let mut refuse = |_: &[u8]| {
            calls += 1;
            false
        };
        decoder.push_with(bomb, &mut refuse).unwrap();
        decoder.push_with(bomb, &mut refuse).unwrap();
        assert_eq!((calls, decoder.is_done()), (1, true), "{format:?}: después de decir que no, nada más");
    }
}

/// Un flujo Brotli de dieciocho bytes que da 2²⁴ ceros.
fn brotli_bomb() -> Vec<u8> {
    const WHOLE: u32 = (1 << 24) - 1;
    // Un código de prefijo con un solo símbolo, que después no gasta ningún bit.
    let single = |symbol: u32, width: usize| [(1, 2), (0, 2), (symbol, width)];
    let mut fields = vec![
        (0b1111, 4), // Ventana de 16 MB.
        (0b01, 2),   // El último metabloque, que no está vacío.
        (2, 2),      // Su longitud ocupa seis cifras hexadecimales.
        (WHOLE, 24),
        (0, 3 + 6 + 2 + 2), // Bloques, distancias y contextos: lo más sencillo.
    ];
    fields.extend(single(0, 8));
    // La orden de poner un literal y hacer la copia más larga, y la distancia más corta.
    fields.extend(single(384 + 8 + 7, 10));
    fields.extend(single(16, 6));
    fields.extend([(WHOLE - 2118, 24), (0, 1)]);
    let bits: Vec<u32> = fields.iter().flat_map(|&(value, count)| (0..count).map(move |i| value >> i & 1)).collect();
    bits.chunks(8).map(|byte| byte.iter().rev().fold(0, |all, bit| all << 1 | *bit as u8)).collect()
}

#[test]
fn errores_precisos() {
    let packed = zlib::compress(b"unos datos cualesquiera", Level::Default);
    let mut wrong = packed.clone();
    *wrong.last_mut().unwrap() ^= 1;
    assert!(matches!(zlib::decompress(&wrong, 100), Err(Error::Checksum { .. })));
    assert!(matches!(zlib::decompress(b"<!DOCTYPE html>", 100), Err(Error::Header(_))));
    assert!(matches!(gzip::decompress(b"<!DOCTYPE html>", 100), Err(Error::Header(_))));
    assert!(matches!(gzip::decompress(b"<", 100), Err(Error::Header(_))));
    assert!(matches!(zlib::decompress(&[0x78, 0xbb, 0, 0, 0, 1], 100), Err(Error::Header(_))), "pide diccionario");
    assert_eq!(inflate::decompress(&[7], 100), Err(Error::Data("tipo de bloque")));
    assert_eq!(gzip::decompress(b"", 100), Err(Error::Truncated));
    // Una copia que apunta antes del principio: código fijo, longitud 3, distancia 1.
    assert_eq!(inflate::decompress(&[0x03, 0x02, 0x00], 100), Err(Error::Data("distancia mayor que lo ya escrito")));
    assert_eq!(Format::from_content_encoding(" BR "), Some(Format::Brotli));
    assert_eq!(Format::from_content_encoding("identity"), None);
}

/// Un miembro de gzip no puede copiar datos del anterior.
#[test]
fn cada_miembro_empieza_de_cero() {
    let mut two = gzip::compress(b"abcdefgh", Level::Default);
    two.extend([0x1f, 0x8b, 8, 0, 0, 0, 0, 0, 0, 3, 0x03, 0x02, 0x00]);
    assert_eq!(gzip::decompress(&two, 100), Err(Error::Data("distancia mayor que lo ya escrito")));
}

#[test]
fn comprimir_a_trozos() {
    check("compresor a trozos", 60, |rng| {
        let data = sample(rng, 500_000);
        for format in [Format::Deflate, Format::Zlib, Format::Gzip] {
            for level in [Level::Store, Level::Default] {
                let mut encoder = Encoder::new(format, level).unwrap();
                let (mut packed, mut rest) = (Vec::new(), &data[..]);
                while !rest.is_empty() {
                    let (piece, after) = rest.split_at((1 + rng.below(200_000)).min(rest.len()));
                    encoder.push(piece, &mut packed);
                    rest = after;
                }
                encoder.finish(&mut packed);
                assert!(decompress(format, &packed, data.len() as u64).unwrap() == data, "{format:?} {level:?}");
                let whole = deflate::compress(&data, level).len();
                assert!(packed.len() <= whole + whole / 50 + 200, "{} frente a {whole}", packed.len());
            }
        }
    });
    assert!(Encoder::new(Format::Brotli, Level::Default).is_none());
}

#[test]
fn lo_que_sobra_detras() {
    let one = gzip::compress(b"uno", Level::Default);
    let two = [&one[..], &one[..]].concat();
    for format in [Format::Gzip, Format::Zlib, Format::Deflate] {
        let packed = match format {
            Format::Gzip => one.clone(),
            Format::Zlib => zlib::compress(b"uno", Level::Default),
            _ => deflate::compress(b"uno", Level::Default),
        };
        for step in [1, 7, 100] {
            let (mut decoder, mut out) = (Decoder::single(format, 100), Vec::new());
            packed.chunks(step).for_each(|piece| decoder.push(piece, &mut out).unwrap());
            assert_eq!((decoder.finish(), &out[..]), (Ok(()), &b"uno"[..]));
            assert_eq!(decoder.push(&[], &mut out), Ok(()));
            assert_eq!(decoder.push(&[0], &mut out), Err(Error::Trailing));
            assert_eq!(decoder.finish(), Err(Error::Trailing));
        }
        let more = [&packed[..], &[1]].concat();
        let (mut decoder, mut out) = (Decoder::single(format, 100), Vec::new());
        assert_eq!((decoder.push(&more, &mut out), &out[..]), (Err(Error::Trailing), &b"uno"[..]));
    }
    let (mut decoder, mut out) = (Decoder::single(Format::Gzip, 100), Vec::new());
    assert_eq!(decoder.push(&two, &mut out), Err(Error::Trailing));
    assert_eq!(gzip::decompress(&two, 100).unwrap(), b"unouno");
}
