//! El cuerpo a trozos de HTTP/1.1 (RFC 9112 §7.1): cada uno con su tamaño en hexadecimal, y uno de tamaño cero al final.

use crate::error::{Error, Result};

/// Lo más que puede medir la línea del tamaño, contando sus extensiones, que nadie usa.
const MAX_SIZE_LINE: usize = 16 * 1024;
/// Lo más que pueden medir las cabeceras que van detrás del cuerpo.
const MAX_TRAILERS: usize = 64 * 1024;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum State {
    /// Leyendo las cifras del tamaño.
    Size {
        digits: u8,
        value: u64,
    },
    /// Detrás de las cifras: espacios y extensiones hasta el final de la línea.
    Extension,
    /// Dentro de un trozo al que le faltan estos bytes.
    Data(u64),
    /// El salto de línea que cierra un trozo.
    DataEnd,
    /// Remolques: lo que mide la línea en curso.
    Trailer {
        line: usize,
    },
    Done,
}

/// Quita el envoltorio. Las cabeceras de detrás del cuerpo se leen y se descartan: los navegadores no las enseñan a nadie, y mezclarlas con
/// las de delante permitiría cambiar la respuesta cuando ya se ha empezado a usar.
#[derive(Debug)]
pub(super) struct Decoder {
    state: State,
    size: u64,
    /// Bytes gastados en la línea del tamaño o en los remolques, para ponerles tope.
    overhead: usize,
}

impl Decoder {
    pub fn new() -> Decoder {
        Decoder { state: State::Size { digits: 0, value: 0 }, size: 0, overhead: 0 }
    }

    pub fn is_done(&self) -> bool {
        self.state == State::Done
    }

    /// Lee todo lo que pueda, añade a `out` los datos y devuelve cuántos bytes ha usado: todos, salvo que el cuerpo acabe antes.
    pub fn push(&mut self, data: &[u8], out: &mut Vec<u8>) -> Result<usize> {
        let mut at = 0;
        while at < data.len() && !self.is_done() {
            if let State::Data(left) = self.state {
                let take = usize::try_from(left).unwrap_or(usize::MAX).min(data.len() - at);
                out.extend_from_slice(&data[at..at + take]);
                at += take;
                let left = left - take as u64;
                self.state = if left == 0 { State::DataEnd } else { State::Data(left) };
                continue;
            }
            self.step(data[at])?;
            at += 1;
        }
        Ok(at)
    }

    /// Un byte del envoltorio. Se admite `\n` sin `\r` delante, como en el resto del protocolo.
    fn step(&mut self, byte: u8) -> Result<()> {
        self.overhead += 1;
        let limit = if matches!(self.state, State::Trailer { .. }) { MAX_TRAILERS } else { MAX_SIZE_LINE };
        if self.overhead > limit {
            return Err(Error::protocol("la respuesta tiene un envoltorio de trozos demasiado largo"));
        }
        self.state = match (self.state, byte) {
            (State::Size { digits, value }, _) if byte.is_ascii_hexdigit() => {
                // Con 15 cifras no se puede desbordar un `u64`, y sobran para cualquier respuesta.
                if digits == 15 {
                    return Err(Error::protocol("la respuesta anuncia un trozo de tamaño imposible"));
                }
                let digit = char::from(byte).to_digit(16).unwrap_or(0);
                State::Size { digits: digits + 1, value: value * 16 + u64::from(digit) }
            }
            // Un tamaño vacío no es cero: si lo fuera, una respuesta estropeada parecería completa.
            (State::Size { digits: 1.., value }, b'\n' | b'\r' | b' ' | b'\t' | b';') => {
                self.size = value;
                if byte == b'\n' { self.after_size_line() } else { State::Extension }
            }
            (State::Extension, b'\n') => self.after_size_line(),
            (State::Extension, _) => State::Extension,
            (State::DataEnd, b'\r') => State::DataEnd,
            (State::DataEnd, b'\n') => {
                self.overhead = 0;
                State::Size { digits: 0, value: 0 }
            }
            (State::Trailer { line: 0 }, b'\n') => State::Done,
            (State::Trailer { .. }, b'\n') => State::Trailer { line: 0 },
            (State::Trailer { line }, b'\r') => State::Trailer { line },
            (State::Trailer { line }, _) => State::Trailer { line: line + 1 },
            _ => return Err(Error::protocol("la respuesta viene en trozos mal formados")),
        };
        Ok(())
    }

    fn after_size_line(&mut self) -> State {
        self.overhead = 0;
        if self.size == 0 { State::Trailer { line: 0 } } else { State::Data(self.size) }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn decode(data: &[u8], step: usize) -> Result<(Vec<u8>, usize, bool)> {
        let (mut decoder, mut out, mut used) = (Decoder::new(), Vec::new(), 0);
        for piece in data.chunks(step) {
            used += decoder.push(piece, &mut out)?;
        }
        Ok((out, used, decoder.is_done()))
    }

    #[test]
    fn da_igual_por_donde_se_parta() {
        let cases: [(&[u8], &[u8]); 5] = [
            (b"4\r\nWiki\r\n6;a=\"b\"\r\npedia \r\nB\r\nin \r\nchunks\r\n0\r\n\r\n", b"Wikipedia in \r\nchunks"),
            (b"0\r\nX: y\r\nZ: w\r\n\r\n", b""),
            (b"000003 \r\nabc\r\n00\r\n\r\n", b"abc"),
            (b"3\nabc\n0\n\n", b"abc"),
            (b"1 ; x\r\na\r\n0;y\r\n\r\n", b"a"),
        ];
        for (wire, body) in cases {
            for step in [1, 2, 3, 7, 1000] {
                let mut data = wire.to_vec();
                data.extend_from_slice(b"HTTP/1.1");
                assert_eq!(decode(&data, step), Ok((body.to_vec(), wire.len(), true)), "{}", wire.escape_ascii());
            }
        }
    }

    #[test]
    fn envoltorios_que_se_rechazan() {
        let cases: [&[u8]; 9] = [
            b"\r\n",
            b"0x3\r\nabc",
            b"-1\r\n",
            b"+3\r\nabc",
            b"g\r\n",
            b"3\r\nabcd\r\n",
            b" 3\r\nabc",
            b"1000000000000000\r\n",
            b";a\r\n",
        ];
        for wire in cases {
            assert!(decode(wire, 1).is_err(), "{}", wire.escape_ascii());
        }
        let endless = [b"3;".as_slice(), &vec![b'a'; MAX_SIZE_LINE]].concat();
        assert!(decode(&endless, 1000).is_err());
        let endless = [b"0\r\n".as_slice(), &b"a: b\r\n".repeat(MAX_TRAILERS / 6 + 1)].concat();
        assert!(decode(&endless, 1000).is_err());
    }
}
