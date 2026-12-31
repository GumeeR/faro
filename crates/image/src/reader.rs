//! Lectura de números de un archivo sin salirse de él.

use crate::{Error, Result};

/// Una posición dentro de unos datos. Leer más allá del final da [`Error::Truncated`].
#[derive(Clone, Copy)]
pub(crate) struct Reader<'a> {
    data: &'a [u8],
    pos: usize,
}

impl<'a> Reader<'a> {
    pub fn new(data: &'a [u8]) -> Reader<'a> {
        Reader { data, pos: 0 }
    }

    pub fn at(data: &'a [u8], pos: usize) -> Reader<'a> {
        Reader { data, pos: pos.min(data.len()) }
    }

    pub fn pos(&self) -> usize {
        self.pos
    }

    /// Lo que queda por leer.
    pub fn rest(&self) -> &'a [u8] {
        &self.data[self.pos..]
    }

    pub fn take(&mut self, n: usize) -> Result<&'a [u8]> {
        let (taken, _) = self.rest().split_at_checked(n).ok_or(Error::Truncated)?;
        self.pos += n;
        Ok(taken)
    }

    /// Hasta `n` bytes, o los que queden.
    pub fn take_up_to(&mut self, n: usize) -> &'a [u8] {
        let taken = &self.rest()[..n.min(self.rest().len())];
        self.pos += taken.len();
        taken
    }

    pub fn array<const N: usize>(&mut self) -> Result<[u8; N]> {
        let array = *self.rest().first_chunk().ok_or(Error::Truncated)?;
        self.pos += N;
        Ok(array)
    }

    pub fn u8(&mut self) -> Result<u8> {
        self.array().map(|[b]| b)
    }

    pub fn u16_be(&mut self) -> Result<u16> {
        self.array().map(u16::from_be_bytes)
    }

    pub fn u32_be(&mut self) -> Result<u32> {
        self.array().map(u32::from_be_bytes)
    }

    pub fn u16_le(&mut self) -> Result<u16> {
        self.array().map(u16::from_le_bytes)
    }

    /// Tres bytes, que es como guarda WebP las medidas.
    pub fn u24_le(&mut self) -> Result<u32> {
        self.array().map(|[a, b, c]| u32::from_le_bytes([a, b, c, 0]))
    }

    pub fn u32_le(&mut self) -> Result<u32> {
        self.array().map(u32::from_le_bytes)
    }
}
