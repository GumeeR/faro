//! Trozos de archivo compartidos y lectura comprobada de enteros.
//!
//! Todo lo que hay en una fuente son enteros en orden de red y desplazamientos que apuntan a cualquier parte. Aquí cada
//! lectura devuelve `Option`: un desplazamiento falso da `None` y no un pánico, y quien lee decide qué se pierde.

use std::ops::{Deref, Range};
use std::sync::Arc;

/// Parte de un bloque de memoria, que se clona y se recorta sin copiarlo.
#[derive(Clone)]
pub(crate) struct Bytes {
    data: Arc<[u8]>,
    start: usize,
    end: usize,
}

impl Bytes {
    pub fn new(data: Vec<u8>) -> Bytes {
        let end = data.len();
        Bytes { data: data.into(), start: 0, end }
    }

    pub fn empty() -> Bytes {
        Bytes::new(Vec::new())
    }

    /// El trozo pedido, o `None` si se sale.
    pub fn slice(&self, range: Range<usize>) -> Option<Bytes> {
        (range.start <= range.end && range.end <= self.len()).then(|| Bytes {
            data: self.data.clone(),
            start: self.start + range.start,
            end: self.start + range.end,
        })
    }
}

impl Deref for Bytes {
    type Target = [u8];
    fn deref(&self) -> &[u8] {
        &self.data[self.start..self.end]
    }
}

/// Lectura de los tipos básicos de OpenType en una posición cualquiera.
pub(crate) trait Read {
    /// `N` bytes a partir de `at`.
    fn array_at<const N: usize>(&self, at: usize) -> Option<[u8; N]>;
    /// Lo que hay desde `at` hasta el final.
    fn tail(&self, at: usize) -> Option<&[u8]>;
    /// `len` bytes a partir de `at`.
    fn part(&self, at: usize, len: usize) -> Option<&[u8]>;

    fn u8_at(&self, at: usize) -> Option<u8> {
        self.array_at::<1>(at).map(|b| b[0])
    }
    fn i8_at(&self, at: usize) -> Option<i8> {
        self.u8_at(at).map(|b| b as i8)
    }
    fn u16_at(&self, at: usize) -> Option<u16> {
        self.array_at(at).map(u16::from_be_bytes)
    }
    fn i16_at(&self, at: usize) -> Option<i16> {
        self.array_at(at).map(i16::from_be_bytes)
    }
    fn u24_at(&self, at: usize) -> Option<u32> {
        self.array_at::<3>(at).map(|[a, b, c]| u32::from_be_bytes([0, a, b, c]))
    }
    fn u32_at(&self, at: usize) -> Option<u32> {
        self.array_at(at).map(u32::from_be_bytes)
    }
    fn i32_at(&self, at: usize) -> Option<i32> {
        self.array_at(at).map(i32::from_be_bytes)
    }
    /// Entero de 16 bits, como índice o desplazamiento.
    fn offset16_at(&self, at: usize) -> Option<usize> {
        self.u16_at(at).map(usize::from)
    }
    /// Entero de 32 bits, como índice o desplazamiento.
    fn offset32_at(&self, at: usize) -> Option<usize> {
        self.u32_at(at).map(|v| v as usize)
    }
    /// Número con 16 bits de parte entera y 16 de decimales.
    fn fixed_at(&self, at: usize) -> Option<f32> {
        self.i32_at(at).map(|v| (f64::from(v) / 65536.0) as f32)
    }
}

impl Read for [u8] {
    fn array_at<const N: usize>(&self, at: usize) -> Option<[u8; N]> {
        self.get(at..)?.first_chunk().copied()
    }

    fn tail(&self, at: usize) -> Option<&[u8]> {
        self.get(at..)
    }

    fn part(&self, at: usize, len: usize) -> Option<&[u8]> {
        self.get(at..)?.get(..len)
    }
}

/// Los enteros de 16 bits seguidos que hay en `data`.
pub(crate) fn u16s(data: &[u8]) -> impl DoubleEndedIterator<Item = u16> + ExactSizeIterator + '_ {
    data.as_chunks::<2>().0.iter().map(|b| u16::from_be_bytes(*b))
}

/// Busca en una lista ordenada de `count` elementos de `size` bytes. `compare` recibe los bytes de un elemento y dice
/// cómo queda lo buscado respecto a él.
pub(crate) fn binary_search<'a>(
    data: &'a [u8],
    count: usize,
    size: usize,
    mut compare: impl FnMut(&'a [u8]) -> Option<std::cmp::Ordering>,
) -> Option<(usize, &'a [u8])> {
    let (mut lo, mut hi) = (0, count.min(data.len() / size.max(1)));
    while lo < hi {
        let mid = lo + (hi - lo) / 2;
        let item = data.part(mid * size, size)?;
        match compare(item)? {
            std::cmp::Ordering::Less => hi = mid,
            std::cmp::Ordering::Greater => lo = mid + 1,
            std::cmp::Ordering::Equal => return Some((mid, item)),
        }
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn leer_fuera_da_none() {
        let data: &[u8] = &[0x12, 0x34, 0x56, 0x78, 0x9a];
        assert_eq!(data.u16_at(0), Some(0x1234));
        assert_eq!(data.u24_at(1), Some(0x0034_5678));
        assert_eq!(data.u32_at(1), Some(0x3456_789a));
        assert_eq!(data.u32_at(2), None);
        assert_eq!(data.u8_at(usize::MAX), None);
        assert_eq!(data.part(3, usize::MAX), None);
        assert_eq!(data.tail(5), Some(&[][..]));
        assert_eq!(data.tail(6), None);
    }

    #[test]
    fn recortar_no_copia_ni_se_sale() {
        let all = Bytes::new((0..10).collect());
        let part = all.slice(2..8).unwrap();
        assert_eq!(&*part, &[2, 3, 4, 5, 6, 7]);
        assert_eq!(&*part.slice(1..3).unwrap(), &[3, 4]);
        assert!(part.slice(0..7).is_none());
        assert!(part.slice(Range { start: 3, end: 2 }).is_none());
    }

    #[test]
    fn busqueda_binaria() {
        let data: Vec<u8> = [2u16, 5, 9, 12].iter().flat_map(|v| v.to_be_bytes()).collect();
        let find = |v: u16| binary_search(&data, 4, 2, |item| Some(v.cmp(&item.u16_at(0)?))).map(|(i, _)| i);
        assert_eq!([2, 5, 9, 12].map(find), [Some(0), Some(1), Some(2), Some(3)]);
        assert_eq!([0, 3, 20].map(find), [None; 3]);
        assert!(binary_search(&data, 99, 2, |_| Some(std::cmp::Ordering::Greater)).is_none(), "no se fía del número");
    }
}
