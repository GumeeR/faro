//! Envoltorios comprimidos: WOFF y WOFF2.
//!
//! Dentro de cualquiera de los dos hay una fuente corriente con las tablas comprimidas. [`unpack`] es la única puerta:
//! el resto de la crate solo ve la fuente ya desenvuelta.
//!
//! Unos pocos kilobytes comprimidos pueden dar gigabytes, así que nada se descomprime sin saber antes cuánto va a ocupar
//! todo, y eso no puede pasar de [`MAX_SIZE`]. Los navegadores rechazan entera una fuente con el envoltorio mal hecho, y
//! aquí también: es más probable que se haya cortado al descargarla que que se pueda aprovechar.

mod glyphs;
mod woff;
mod woff2;

use crate::Error;
use crate::bytes::Read;

/// Lo que puede ocupar una fuente desenvuelta. Las mayores que se usan, las chinas con varios pesos, rondan los 30 MB.
const MAX_SIZE: usize = 64 << 20;

/// Devuelve la fuente sin envoltorio. Lo que no está envuelto pasa tal cual.
pub(crate) fn unpack(data: Vec<u8>) -> Result<Vec<u8>, Error> {
    match data.first_chunk() {
        Some(b"wOFF") => woff::unpack(&data),
        Some(b"wOF2") => woff2::unpack(&data, MAX_SIZE),
        _ => Ok(data),
    }
}

/// Un archivo que se contradice o está cortado.
const DAMAGED: Error = Error::Packed("está estropeado");
const TOO_LARGE: Error = Error::Packed("ocupa demasiado");

/// Dónde ha quedado una tabla en el archivo que se monta.
#[derive(Clone, Copy)]
struct Placed {
    tag: [u8; 4],
    offset: usize,
    len: usize,
}

/// Escribe el directorio de una fuente en el sitio que se le había guardado.
fn write_directory(out: &mut [u8], at: usize, flavor: [u8; 4], tables: &[Placed]) {
    let count = tables.len() as u16;
    // Tres campos para buscar por bisección, que nadie mira.
    let power = count.checked_ilog2().unwrap_or(0) as u16;
    let range = 16u16.wrapping_shl(power.into());
    let head = [count, range, power, count.wrapping_mul(16).wrapping_sub(range)];
    let mut bytes = flavor.to_vec();
    bytes.extend(head.iter().flat_map(|v| v.to_be_bytes()));
    for table in tables {
        bytes.extend(table.tag);
        // La suma de comprobación no se comprueba en ningún sitio.
        bytes.extend([0; 4]);
        bytes.extend((table.offset as u32).to_be_bytes());
        bytes.extend((table.len as u32).to_be_bytes());
    }
    out[at..at + bytes.len()].copy_from_slice(&bytes);
}

/// Lo que ocupa el directorio de una fuente con esas tablas.
fn directory_size(tables: usize) -> usize {
    12 + 16 * tables
}

/// Añade ceros hasta que la siguiente tabla empiece en un múltiplo de cuatro.
fn pad(out: &mut Vec<u8>) {
    out.resize(out.len().next_multiple_of(4), 0);
}

/// Un trozo del archivo que se va leyendo. Pedir más de lo que hay es un error y no un pánico.
#[derive(Clone, Copy)]
struct Cursor<'a> {
    rest: &'a [u8],
}

impl<'a> Cursor<'a> {
    fn new(rest: &'a [u8]) -> Cursor<'a> {
        Cursor { rest }
    }

    fn take(&mut self, len: usize) -> Result<&'a [u8], Error> {
        let (taken, rest) = self.rest.split_at_checked(len).ok_or(DAMAGED)?;
        self.rest = rest;
        Ok(taken)
    }

    fn u8(&mut self) -> Result<u8, Error> {
        Ok(self.take(1)?[0])
    }

    fn u16(&mut self) -> Result<u16, Error> {
        self.take(2)?.u16_at(0).ok_or(DAMAGED)
    }

    fn u32(&mut self) -> Result<u32, Error> {
        self.take(4)?.u32_at(0).ok_or(DAMAGED)
    }

    /// `255UInt16`: los números pequeños, en un byte.
    fn short(&mut self) -> Result<usize, Error> {
        Ok(match self.u8()? {
            253 => usize::from(self.u16()?),
            254 => 506 + usize::from(self.u8()?),
            255 => 253 + usize::from(self.u8()?),
            small => usize::from(small),
        })
    }

    /// `UIntBase128`: siete bits por byte, y el octavo dice si hay más.
    fn long(&mut self) -> Result<usize, Error> {
        let mut value = 0u32;
        for i in 0..5 {
            let byte = self.u8()?;
            // Ni ceros de sobra delante ni números de más de 32 bits.
            if (i == 0 && byte == 0x80) || value >> 25 != 0 {
                return Err(DAMAGED);
            }
            value = value << 7 | u32::from(byte & 0x7f);
            if byte & 0x80 == 0 {
                return Ok(value as usize);
            }
        }
        Err(DAMAGED)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn numeros_de_longitud_variable() {
        let short = |bytes: &[u8]| Cursor::new(bytes).short();
        assert_eq!([short(&[252]), short(&[255, 0]), short(&[254, 0])], [Ok(252), Ok(253), Ok(506)]);
        assert_eq!([short(&[255, 253]), short(&[253, 1, 250]), short(&[253, 1])], [Ok(506), Ok(506), Err(DAMAGED)]);
        let long = |bytes: &[u8]| Cursor::new(bytes).long();
        assert_eq!(
            [long(&[0x3f]), long(&[0x81, 0]), long(&[0x8f, 0xff, 0xff, 0xff, 0x7f])],
            [Ok(63), Ok(128), Ok(u32::MAX as usize)]
        );
        for wrong in [&[0x80, 1][..], &[0x90, 0x80, 0x80, 0x80, 0], &[0x81; 6], &[0x81]] {
            assert_eq!(long(wrong), Err(DAMAGED), "{wrong:x?}");
        }
    }
}
