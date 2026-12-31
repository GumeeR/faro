//! Leer números de un trozo de memoria sin salirse.

use crate::{Error, SECOND, Time};

#[derive(Clone, Copy)]
pub(crate) struct Reader<'a> {
    data: &'a [u8],
}

impl<'a> Reader<'a> {
    pub fn new(data: &'a [u8]) -> Reader<'a> {
        Reader { data }
    }

    pub fn rest(&self) -> &'a [u8] {
        self.data
    }

    pub fn is_empty(&self) -> bool {
        self.data.is_empty()
    }

    pub fn take(&mut self, count: usize) -> Result<&'a [u8], Error> {
        let (head, rest) = self.data.split_at_checked(count).ok_or(Error::Broken("se acaba antes de tiempo"))?;
        self.data = rest;
        Ok(head)
    }

    /// Un número con el octeto de más peso delante, de ocho como mucho.
    pub fn number(&mut self, bytes: usize) -> Result<u64, Error> {
        Ok(self.take(bytes)?.iter().fold(0, |n, b| n << 8 | u64::from(*b)))
    }

    pub fn u8(&mut self) -> Result<u8, Error> {
        Ok(self.number(1)? as u8)
    }

    pub fn u16(&mut self) -> Result<u16, Error> {
        Ok(self.number(2)? as u16)
    }

    pub fn u32(&mut self) -> Result<u32, Error> {
        Ok(self.number(4)? as u32)
    }

    pub fn u64(&mut self) -> Result<u64, Error> {
        self.number(8)
    }
}

/// Pasa a microsegundos una cantidad de unidades de las que hay `scale` en un segundo.
pub(crate) fn to_time(units: i64, scale: u32) -> Time {
    let (units, scale) = (i128::from(units), i128::from(scale.max(1)));
    (units * i128::from(SECOND)).div_euclid(scale).clamp(-(1 << 60), 1 << 60) as Time
}
