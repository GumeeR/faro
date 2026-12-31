//! Deshacer `Content-Encoding` según llega el cuerpo.

use faro_compress::{Decoder, Format};

use crate::error::{Error, ErrorKind, Result};
use crate::headers::Headers;

/// Cuántas compresiones se deshacen, una dentro de otra. Los servidores no usan más de una; más serían un ataque.
const MAX_CODINGS: usize = 3;
/// Lo descomprimido se entrega en trozos de este tamaño, poco más o menos. Es lo único que se junta: así quien recibe marca el ritmo, y unos
/// pocos bytes que se inflan hasta gigas no llegan a ocupar memoria.
const CHUNK: usize = 64 * 1024;

/// Los descompresores de una respuesta, en el orden en que se aplican.
pub(crate) struct BodyDecoder(Vec<Decoder>);

impl BodyDecoder {
    /// `limit` es lo más que puede medir el cuerpo descomprimido. Si no hay nada que deshacer, no se aplica.
    ///
    /// Con una compresión que no se conoce se entrega el cuerpo tal cual, como hacen los navegadores.
    pub fn new(headers: &Headers, limit: u64) -> Result<BodyDecoder> {
        let codings: Vec<&str> =
            headers.list("content-encoding").filter(|c| !c.eq_ignore_ascii_case("identity")).collect();
        if codings.len() > MAX_CODINGS {
            return Err(Error::new(ErrorKind::Decode, "la respuesta está comprimida demasiadas veces"));
        }
        // La última que se aplicó es la primera que se deshace.
        let formats: Option<Vec<Format>> =
            codings.iter().rev().map(|coding| Format::from_content_encoding(coding)).collect();
        Ok(BodyDecoder(formats.unwrap_or_default().into_iter().map(|format| Decoder::new(format, limit)).collect()))
    }

    /// Descomprime otro trozo y va dando lo que sale. `emit` devuelve falso para parar.
    pub fn push(&mut self, data: Vec<u8>, mut emit: impl FnMut(Vec<u8>) -> bool) -> Result<()> {
        if self.0.is_empty() {
            emit(data);
            return Ok(());
        }
        let mut ready = Vec::new();
        let result = feed(&mut self.0, &data, &mut |plain| {
            ready.extend_from_slice(plain);
            ready.len() < CHUNK || emit(std::mem::take(&mut ready))
        });
        let is_wanted = *result.as_ref().unwrap_or(&true);
        if is_wanted && !ready.is_empty() && !emit(ready) {
            return Ok(());
        }
        result.map(drop).map_err(describe)
    }
}

/// Pasa unos datos por todos los descompresores, cada uno a continuación del otro y sin juntar lo que sale de ninguno. Devuelve falso si
/// `sink` no quiere más.
fn feed(
    stages: &mut [Decoder],
    data: &[u8],
    sink: &mut dyn FnMut(&[u8]) -> bool,
) -> Result<bool, faro_compress::Error> {
    let Some((stage, rest)) = stages.split_first_mut() else { return Ok(sink(data)) };
    let mut outcome = Ok(true);
    let own = stage.push_with(data, &mut |piece| {
        outcome = feed(rest, piece, sink);
        // Si el siguiente ya ha terminado, seguir inflando este sería trabajo para nada.
        matches!(outcome, Ok(true)) && !rest.first().is_some_and(Decoder::is_done)
    });
    outcome.and_then(|is_wanted| own.map(|()| is_wanted))
}

fn describe(error: faro_compress::Error) -> Error {
    match error {
        faro_compress::Error::TooLarge { .. } => {
            Error::new(ErrorKind::TooLarge, "la respuesta ocupa demasiado al descomprimirla")
        }
        other => Error::new(ErrorKind::Decode, format!("la respuesta está mal comprimida: {other}")),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use faro_compress::{gzip, zlib};

    fn decode(coding: &str, data: &[u8], step: usize, limit: u64) -> (Vec<u8>, Result<()>) {
        let mut decoder = BodyDecoder::new(&Headers::from([("Content-Encoding", coding)]), limit).unwrap();
        let mut out = Vec::new();
        for piece in data.chunks(step) {
            let result = decoder.push(piece.to_vec(), |plain| {
                assert!(!plain.is_empty());
                out.extend(plain);
                true
            });
            if result.is_err() {
                return (out, result);
            }
        }
        (out, Ok(()))
    }

    #[test]
    fn una_o_varias_compresiones() {
        let text = "hola, faro. ".repeat(20_000).into_bytes();
        let (once, zlib) = (gzip::compress(&text, Default::default()), zlib::compress(&text, Default::default()));
        let twice = gzip::compress(&zlib, Default::default());
        for (coding, data) in
            [("GZip", &once), ("deflate", &zlib), ("deflate, gzip", &twice), ("identity", &text), ("inventada", &text)]
        {
            for step in [1, 1000, usize::MAX] {
                assert_eq!(decode(coding, data, step, 1 << 20), (text.clone(), Ok(())), "{coding} {step}");
            }
        }
        assert!(BodyDecoder::new(&Headers::from([("Content-Encoding", "gzip, gzip, gzip, gzip")]), 1).is_err());
    }

    /// Una bomba dentro de otra y sin tope, como en un `EventSource`: sale en trozos pequeños y se puede parar en cualquiera.
    #[test]
    fn una_bomba_doble_no_se_junta() {
        let inner = gzip::compress(&vec![0; 30_000_000], Default::default());
        let bomb = gzip::compress(&inner, Default::default());
        assert!(bomb.len() < 1000, "{} bytes", bomb.len());
        let mut decoder = BodyDecoder::new(&Headers::from([("Content-Encoding", "gzip, gzip")]), u64::MAX).unwrap();
        let (mut total, mut largest) = (0, 0);
        decoder
            .push(bomb.clone(), |plain| {
                (total, largest) = (total + plain.len(), largest.max(plain.len()));
                true
            })
            .unwrap();
        assert_eq!(total, 30_000_000);
        assert!(largest <= 2 * CHUNK, "un trozo de {largest}");

        let mut decoder = BodyDecoder::new(&Headers::from([("Content-Encoding", "gzip, gzip")]), u64::MAX).unwrap();
        let mut calls = 0;
        decoder
            .push(bomb, |_| {
                calls += 1;
                false
            })
            .unwrap();
        assert_eq!(calls, 1);
    }

    #[test]
    fn lo_que_llega_bien_se_entrega() {
        let text = "hola, faro. ".repeat(2000).into_bytes();
        let mut data = gzip::compress(&text, Default::default());
        assert_eq!(
            decode("gzip", &data[..data.len() - 4], 50, 1 << 20),
            (text.clone(), Ok(())),
            "le falta la suma del final"
        );
        let last = data.len() - 6;
        data[last] ^= 1;
        let (out, result) = decode("gzip", &data, 50, 1 << 20);
        assert_eq!((out, result.unwrap_err().kind()), (text, ErrorKind::Decode));
        let (out, result) = decode("gzip", &gzip::compress(&vec![0; 1 << 20], Default::default()), 50, 1000);
        assert_eq!((out.len(), result.unwrap_err().kind()), (1000, ErrorKind::TooLarge));
    }
}
