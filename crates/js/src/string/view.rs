//! Lectura del contenido de una cadena, con uno o dos bytes por unidad.

use std::borrow::Cow;
use std::cmp::Ordering;
use std::fmt::{self, Write};

/// Contenido de una cadena. Las dos formas representan unidades UTF-16; la de un byte solo llega hasta U+00FF.
#[derive(Debug, Clone, Copy)]
pub enum StrView<'a> {
    /// Un byte por unidad.
    Latin1(&'a [u8]),
    /// Dos bytes por unidad.
    Utf16(&'a [u16]),
}

/// Ejecuta la misma expresión con cualquiera de las dos formas.
macro_rules! each {
    ($view:expr, $slice:ident => $body:expr) => {
        match $view {
            StrView::Latin1($slice) => $body,
            StrView::Utf16($slice) => $body,
        }
    };
}

impl<'a> StrView<'a> {
    /// Número de unidades.
    #[inline]
    pub fn len(self) -> usize {
        each!(self, s => s.len())
    }

    /// Verdadero si no hay ninguna.
    pub fn is_empty(self) -> bool {
        self.len() == 0
    }

    /// Una unidad.
    #[inline]
    pub fn get(self, index: usize) -> Option<u16> {
        match self {
            StrView::Latin1(s) => s.get(index).map(|&b| u16::from(b)),
            StrView::Utf16(s) => s.get(index).copied(),
        }
    }

    /// Las unidades `start..end`.
    ///
    /// # Panics
    ///
    /// Si se salen de la cadena.
    pub fn slice(self, start: usize, end: usize) -> StrView<'a> {
        match self {
            StrView::Latin1(s) => StrView::Latin1(&s[start..end]),
            StrView::Utf16(s) => StrView::Utf16(&s[start..end]),
        }
    }

    /// Recorre las unidades.
    pub fn units(self) -> impl DoubleEndedIterator<Item = u16> + ExactSizeIterator + Clone + use<'a> {
        (0..self.len()).map(move |i| match self {
            StrView::Latin1(s) => u16::from(s[i]),
            StrView::Utf16(s) => s[i],
        })
    }

    /// El punto de código que empieza en `index` y cuántas unidades ocupa. Un sustituto suelto se devuelve tal cual.
    pub fn code_point_at(self, index: usize) -> Option<(u32, usize)> {
        let first = self.get(index)?;
        if first & 0xfc00 == 0xd800
            && let Some(second) = self.get(index + 1)
            && second & 0xfc00 == 0xdc00
        {
            return Some((0x1_0000 + ((u32::from(first) & 0x3ff) << 10) + (u32::from(second) & 0x3ff), 2));
        }
        Some((u32::from(first), 1))
    }

    /// Recorre los puntos de código, con los sustitutos sueltos tal cual.
    pub fn code_points(self) -> impl Iterator<Item = u32> + use<'a> {
        let mut at = 0;
        std::iter::from_fn(move || {
            let (code, len) = self.code_point_at(at)?;
            at += len;
            Some(code)
        })
    }

    /// Resumen del contenido, igual para las dos formas y nunca 0.
    pub(crate) fn hash_code(self) -> u32 {
        each!(self, s => hash_units(s.iter().map(|&u| u32::from(u))))
    }

    /// Copia a UTF-8, con U+FFFD en lugar de los sustitutos sueltos.
    pub fn to_std_string(self) -> String {
        match self {
            StrView::Latin1(s) => match std::str::from_utf8(s) {
                Ok(ascii) if ascii.is_ascii() => ascii.to_owned(),
                _ => s.iter().map(|&b| char::from(b)).collect(),
            },
            StrView::Utf16(s) => String::from_utf16_lossy(s),
        }
    }

    /// Posición de la primera aparición de `needle` a partir de `from`. La vacía aparece en cualquier posición válida.
    pub fn find(self, needle: StrView<'_>, from: usize) -> Option<usize> {
        if needle.is_empty() {
            return (from <= self.len()).then_some(from);
        }
        if from >= self.len() {
            return None;
        }
        each!(self, h => each!(needle, n => search(&h[from..], n))).map(|at| at + from)
    }

    /// Posición de la última aparición de `needle` que empieza en `from` o antes.
    pub fn rfind(self, needle: StrView<'_>, from: usize) -> Option<usize> {
        let last = self.len().checked_sub(needle.len())?.min(from);
        (0..=last).rev().find(|&at| self.slice(at, at + needle.len()) == needle)
    }

    /// Verdadero si `needle` está justo en `at`.
    pub fn starts_with_at(self, needle: StrView<'_>, at: usize) -> bool {
        at.checked_add(needle.len()).is_some_and(|end| end <= self.len() && self.slice(at, end) == needle)
    }

    /// Quita el espacio en blanco de los lados que se pidan.
    pub fn trim(self, start: bool, end: bool) -> StrView<'a> {
        let (mut from, mut to) = (0, self.len());
        while start && from < to && self.get(from).is_some_and(is_whitespace) {
            from += 1;
        }
        while end && from < to && self.get(to - 1).is_some_and(is_whitespace) {
            to -= 1;
        }
        self.slice(from, to)
    }

    /// El contenido, si todo es ASCII. Se copia si está guardado con dos bytes por unidad, como le pasa al número de
    /// `"\u{2003}12"`.
    pub(crate) fn as_ascii(self) -> Option<Cow<'a, str>> {
        match self {
            StrView::Latin1(s) if s.is_ascii() => std::str::from_utf8(s).ok().map(Cow::Borrowed),
            StrView::Utf16(s) if s.iter().all(|&unit| unit < 0x80) => {
                Some(Cow::Owned(s.iter().map(|&unit| char::from(unit as u8)).collect()))
            }
            _ => None,
        }
    }
}

/// FNV-1a sobre unidades de 16 bits.
pub(crate) fn hash_units(units: impl Iterator<Item = u32>) -> u32 {
    units.fold(0x811c_9dc5_u32, |h, u| (h ^ u).wrapping_mul(0x0100_0193)).max(1)
}

/// Verdadero para lo que JavaScript considera espacio en blanco o final de línea.
pub fn is_whitespace(unit: u16) -> bool {
    matches!(unit,
        9..=13 | 0x20 | 0xa0 | 0x1680 | 0x2000..=0x200a | 0x2028 | 0x2029 | 0x202f | 0x205f | 0x3000 | 0xfeff)
}

/// Busca `needle`, que no está vacía.
///
/// Empieza con la búsqueda directa, la más rápida en textos normales. Con entradas como `"aaaa…"` y `"aaa…b"` sería
/// cuadrática, así que al pasar de un trabajo proporcional a la longitud continúa con Knuth-Morris-Pratt.
fn search<H, N>(haystack: &[H], needle: &[N]) -> Option<usize>
where
    H: Copy + PartialEq,
    N: Copy + PartialEq + Into<u32>,
    u32: From<H>,
{
    let same = |h: H, n: N| u32::from(h) == n.into();
    let last = haystack.len().checked_sub(needle.len())?;
    let mut budget = 4 * haystack.len() + 64;
    let mut at = 0;
    while at <= last {
        at += haystack[at..=last].iter().position(|&h| same(h, needle[0]))?;
        let matched = haystack[at..].iter().zip(needle).take_while(|&(&h, &n)| same(h, n)).count();
        if matched == needle.len() {
            return Some(at);
        }
        at += 1;
        budget = budget.saturating_sub(matched);
        if budget == 0 {
            return search_kmp(&haystack[at..], needle).map(|found| found + at);
        }
    }
    None
}

fn search_kmp<H, N>(haystack: &[H], needle: &[N]) -> Option<usize>
where
    H: Copy,
    N: Copy + PartialEq + Into<u32>,
    u32: From<H>,
{
    // `borders[i]`: longitud del mayor prefijo propio de `needle[..=i]` que también es sufijo.
    let mut borders = vec![0; needle.len()];
    let mut len = 0;
    for i in 1..needle.len() {
        while len > 0 && needle[i] != needle[len] {
            len = borders[len - 1];
        }
        len += usize::from(needle[i] == needle[len]);
        borders[i] = len;
    }
    let mut matched = 0;
    for (i, &h) in haystack.iter().enumerate() {
        while matched > 0 && u32::from(h) != needle[matched].into() {
            matched = borders[matched - 1];
        }
        matched += usize::from(u32::from(h) == needle[matched].into());
        if matched == needle.len() {
            return Some(i + 1 - matched);
        }
    }
    None
}

impl PartialEq for StrView<'_> {
    fn eq(&self, other: &StrView<'_>) -> bool {
        match (*self, *other) {
            (StrView::Latin1(a), StrView::Latin1(b)) => a == b,
            (StrView::Utf16(a), StrView::Utf16(b)) => a == b,
            (StrView::Latin1(a), StrView::Utf16(b)) | (StrView::Utf16(b), StrView::Latin1(a)) => {
                a.len() == b.len() && a.iter().zip(b).all(|(&a, &b)| u16::from(a) == b)
            }
        }
    }
}

impl Eq for StrView<'_> {}

impl PartialEq<str> for StrView<'_> {
    fn eq(&self, other: &str) -> bool {
        self.units().eq(other.encode_utf16())
    }
}

impl PartialOrd for StrView<'_> {
    fn partial_cmp(&self, other: &StrView<'_>) -> Option<Ordering> {
        Some(self.cmp(other))
    }
}

impl Ord for StrView<'_> {
    fn cmp(&self, other: &StrView<'_>) -> Ordering {
        match (*self, *other) {
            (StrView::Latin1(a), StrView::Latin1(b)) => a.cmp(b),
            (StrView::Utf16(a), StrView::Utf16(b)) => a.cmp(b),
            (a, b) => a.units().cmp(b.units()),
        }
    }
}

impl fmt::Display for StrView<'_> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        if let Some(ascii) = self.as_ascii() {
            return f.write_str(&ascii);
        }
        char::decode_utf16(self.units()).try_for_each(|c| f.write_char(c.unwrap_or(char::REPLACEMENT_CHARACTER)))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::JsString;

    #[test]
    fn la_busqueda_coincide_con_la_ingenua() {
        // Alfabeto mínimo: es lo que produce coincidencias parciales largas.
        let mut state = 12345_u32;
        let mut next = |n: u32| {
            state = state.wrapping_mul(1_103_515_245).wrapping_add(12345);
            (state >> 16) % n
        };
        for _ in 0..3000 {
            let h: Vec<u16> = (0..next(60)).map(|_| [97, 98, 0x20ac][next(3) as usize]).collect();
            let n: Vec<u16> = (0..next(5)).map(|_| [97, 98, 0x20ac][next(3) as usize]).collect();
            let from = next(8) as usize;
            let naive = (from..=h.len()).find(|&i| h[i..].starts_with(&n));
            let naive_last = (0..=h.len().min(from)).rev().find(|&i| h[i..].starts_with(&n));
            let (h, n) = (JsString::from_utf16(&h), JsString::from_utf16(&n));
            assert_eq!(h.view().find(n.view(), from), naive, "{n:?} en {h:?} desde {from}");
            assert_eq!(h.view().rfind(n.view(), from), naive_last, "{n:?} en {h:?} hasta {from}");
        }
    }

    #[test]
    fn la_busqueda_no_es_cuadratica() {
        let haystack = [b'a'; 400_000];
        let mut needle = vec![b'a'; 200_000];
        needle.push(b'b');
        assert_eq!(search(&haystack, &needle), None);
        assert_eq!(search_kmp(&haystack, &needle[..200_000]), Some(0));
    }

    #[test]
    fn puntos_de_codigo_con_sustitutos_sueltos() {
        let units = [0x61, 0xd83d, 0xde00, 0xd83d, 0x62, 0xde00];
        let view = StrView::Utf16(&units);
        assert_eq!(view.code_points().collect::<Vec<_>>(), [0x61, 0x1f600, 0xd83d, 0x62, 0xde00]);
        assert_eq!(view.code_point_at(6), None);
    }

    #[test]
    fn recorta_todos_los_blancos_de_la_norma() {
        let s = JsString::new("\u{feff}\u{3000}\u{2028}\n a b \u{a0}\t\u{1680}");
        assert_eq!(s.view().trim(true, true), *"a b");
        assert_eq!(s.view().trim(false, true).len(), 8);
        assert_eq!(JsString::new(" \n ").view().trim(true, true).len(), 0);
        // U+180E dejó de ser un espacio en Unicode 6.3, y U+200B nunca lo fue.
        assert!(!is_whitespace(0x180e) && !is_whitespace(0x200b));
    }
}
