//! Leer y escribir los mensajes de TLS: enteros con el byte alto primero y listas precedidas por su longitud (RFC 8446, 3).

use std::collections::BTreeSet;

use crate::error::{Alert, Error};

/// Recorre unos bytes recibidos. Si falta algo, el error es siempre el mismo: un mensaje mal formado.
#[derive(Debug, Clone, Copy)]
pub(crate) struct Reader<'a>(&'a [u8]);

fn malformed() -> Error {
    Error::protocol(Alert::DECODE_ERROR, "un mensaje del servidor está mal formado")
}

impl<'a> Reader<'a> {
    pub(crate) fn new(bytes: &'a [u8]) -> Reader<'a> {
        Reader(bytes)
    }

    pub(crate) fn is_empty(&self) -> bool {
        self.0.is_empty()
    }

    pub(crate) fn take(&mut self, len: usize) -> Result<&'a [u8], Error> {
        let (head, tail) = self.0.split_at_checked(len).ok_or_else(malformed)?;
        self.0 = tail;
        Ok(head)
    }

    pub(crate) fn array<const N: usize>(&mut self) -> Result<[u8; N], Error> {
        let (head, tail) = self.0.split_first_chunk().ok_or_else(malformed)?;
        self.0 = tail;
        Ok(*head)
    }

    pub(crate) fn u8(&mut self) -> Result<u8, Error> {
        self.array().map(|[b]| b)
    }

    pub(crate) fn u16(&mut self) -> Result<u16, Error> {
        self.array().map(u16::from_be_bytes)
    }

    fn u24(&mut self) -> Result<usize, Error> {
        self.array().map(|[a, b, c]| usize::from(a) << 16 | usize::from(b) << 8 | usize::from(c))
    }

    pub(crate) fn u32(&mut self) -> Result<u32, Error> {
        self.array().map(u32::from_be_bytes)
    }

    /// Una lista con la longitud en un byte.
    pub(crate) fn vec8(&mut self) -> Result<&'a [u8], Error> {
        let len = self.u8()?;
        self.take(usize::from(len))
    }

    /// Una lista con la longitud en dos bytes.
    pub(crate) fn vec16(&mut self) -> Result<&'a [u8], Error> {
        let len = self.u16()?;
        self.take(usize::from(len))
    }

    /// Una lista con la longitud en tres bytes.
    pub(crate) fn vec24(&mut self) -> Result<&'a [u8], Error> {
        let len = self.u24()?;
        self.take(len)
    }

    /// Comprueba que no sobra nada.
    pub(crate) fn finish(self) -> Result<(), Error> {
        if self.is_empty() { Ok(()) } else { Err(malformed()) }
    }

    /// El bloque de extensiones: tipo y contenido. Ninguna puede repetirse.
    pub(crate) fn extensions(&mut self) -> Result<Vec<(u16, Reader<'a>)>, Error> {
        let mut list = Reader(self.vec16()?);
        let (mut out, mut seen) = (Vec::new(), BTreeSet::new());
        while !list.is_empty() {
            let (kind, body) = (list.u16()?, list.vec16()?);
            if !seen.insert(kind) {
                return Err(Error::protocol(Alert::ILLEGAL_PARAMETER, "el servidor repite una extensión"));
            }
            out.push((kind, Reader(body)));
        }
        Ok(out)
    }
}

/// Escribe `body` precedido de su longitud en `N` bytes.
///
/// Solo se usa con mensajes propios, que caben de sobra.
pub(crate) fn with_length<const N: usize>(out: &mut Vec<u8>, body: impl FnOnce(&mut Vec<u8>)) {
    let start = out.len();
    out.extend_from_slice(&[0; N]);
    body(out);
    let len = (out.len() - start - N) as u64;
    debug_assert!(len < 1 << (8 * N));
    out[start..start + N].copy_from_slice(&len.to_be_bytes()[8 - N..]);
}

/// Un mensaje del saludo: su tipo, su longitud y su contenido.
pub(crate) fn handshake_message(kind: u8, body: impl FnOnce(&mut Vec<u8>)) -> Vec<u8> {
    let mut out = vec![kind];
    with_length::<3>(&mut out, body);
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn listas_y_restos() {
        let mut reader = Reader::new(&[2, 7, 8, 0, 1, 9, 5]);
        assert_eq!(reader.vec8(), Ok(&[7, 8][..]));
        assert_eq!(reader.vec16(), Ok(&[9][..]));
        assert!(reader.finish().is_err());
        assert_eq!(reader.u16(), Err(malformed()));
        assert_eq!(reader.u8(), Ok(5));
        assert_eq!(reader.finish(), Ok(()));
        assert_eq!(Reader::new(&[0, 0, 2, 1]).vec24(), Err(malformed()));
    }

    #[test]
    fn extensiones_repetidas() {
        let list = [0, 8, 0, 5, 0, 0, 0, 6, 0, 0];
        assert_eq!(Reader::new(&list).extensions().unwrap().len(), 2);
        let repeated = [0, 8, 0, 5, 0, 0, 0, 5, 0, 0];
        assert!(matches!(
            Reader::new(&repeated).extensions(),
            Err(Error::Protocol { alert: Alert::ILLEGAL_PARAMETER, .. })
        ));
    }

    #[test]
    fn longitudes_anidadas() {
        let message = handshake_message(1, |out| with_length::<2>(out, |out| out.extend_from_slice(b"hola")));
        assert_eq!(message, [1, 0, 0, 6, 0, 4, b'h', b'o', b'l', b'a']);
    }
}
